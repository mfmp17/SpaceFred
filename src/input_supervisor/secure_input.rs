//! When Secure Event Input pauses Spaceman's shortcuts, and what to say about it.
//!
//! macOS skips every hotkey without ⌘ or ⌃ while any process holds Secure Input, and the key
//! reaches the focused app (⌥1 types `¡`). Apps also hold it for a tenth of a second during
//! routine work, so nothing here speaks up on its own for a blip: a toast answers a ⌥ press
//! the pause swallowed, and the menu bar notes a pause only once it has lasted
//! [`INDICATOR_AFTER`]. The key tap turning off is reported here too: macOS stops it on a
//! stalled main thread, and it is what hears Option go down.

use std::time::{Duration, Instant};

use super::{InputPort, InputSupervisor};
use crate::{
    app::UiSecureInput,
    hotkeys::pauses_under_secure_input,
    journal::{JournalEvent, SecureInputState, TapDisabledReason},
    macos::{TapDisabled, secure_input::Holder},
};

/// A Secure Input episode this long shows in the menu bar and is journaled.
pub(crate) const INDICATOR_AFTER: Duration = crate::journal::SECURE_INPUT_LONG;
/// The least time between two toasts, so repeated presses don't flash one after another.
pub(crate) const TOAST_COOLDOWN: Duration = Duration::from_secs(5);

/// The least time between two journaled tap shutdowns: a stalled main thread can trip the
/// timeout over and over.
const TAP_REPORT_INTERVAL: Duration = Duration::from_secs(60);

/// Apps macOS names when it cannot tell who holds Secure Input.
const UNRELIABLE_HOLDERS: [&str; 2] = ["loginwindow", "Finder"];

#[derive(Debug, Default)]
pub(crate) struct SecureInputWatch {
    episode: Option<Episode>,
    last_toast: Option<Instant>,
}

#[derive(Debug)]
struct Episode {
    began: Instant,
    holder: Option<Holder>,
    /// It has lasted [`INDICATOR_AFTER`].
    long: bool,
    /// A ⌥ press during it was journaled.
    blocked: bool,
}

/// A change worth logging and journaling. Blips that end before [`INDICATOR_AFTER`] are none.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Change {
    /// Held for [`INDICATOR_AFTER`]: `held` so far.
    Long {
        holder: Option<Holder>,
        held: Duration,
    },
    /// A long episode ended after `held`.
    Ended {
        holder: Option<Holder>,
        held: Duration,
    },
}

/// A ⌥ press Secure Input swallowed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Blocked {
    pub(crate) holder: Option<Holder>,
    /// Show the toast now (outside [`TOAST_COOLDOWN`]).
    pub(crate) toast: bool,
    /// The first in its episode, so worth a journal line.
    pub(crate) journal: bool,
}

impl SecureInputWatch {
    /// One reading of `IsSecureEventInputEnabled`. `resolve` names the holder, and runs only
    /// when an episode starts and when it becomes long: the first reading may have named
    /// whoever was frontmost as it started.
    pub(crate) fn poll(
        &mut self,
        now: Instant,
        enabled: bool,
        mut resolve: impl FnMut() -> Option<Holder>,
    ) -> Option<Change> {
        if !enabled {
            let episode = self.episode.take()?;
            return episode.long.then(|| Change::Ended {
                holder: episode.holder,
                held: now.saturating_duration_since(episode.began),
            });
        }
        let episode = self.episode.get_or_insert_with(|| Episode {
            began: now,
            holder: resolve(),
            long: false,
            blocked: false,
        });
        let held = now.saturating_duration_since(episode.began);
        if episode.long || held < INDICATOR_AFTER {
            return None;
        }
        episode.long = true;
        if let Some(holder) = resolve() {
            episode.holder = Some(holder);
        }
        Some(Change::Long {
            holder: episode.holder.clone(),
            held,
        })
    }

    /// Option went down with `modifiers` held. Reports a press Secure Input swallowed when it
    /// is held, the chord has neither ⌘ nor ⌃, and `shortcuts_pause` (some registered shortcut
    /// pauses under it).
    pub(crate) fn option_pressed(
        &mut self,
        now: Instant,
        enabled: bool,
        modifiers: u32,
        shortcuts_pause: bool,
        resolve: impl FnOnce() -> Option<Holder>,
    ) -> Option<Blocked> {
        if !enabled || !shortcuts_pause || !pauses_under_secure_input(modifiers) {
            return None;
        }
        // The press can land before the next tick notices the episode.
        let episode = self.episode.get_or_insert_with(|| Episode {
            began: now,
            holder: resolve(),
            long: false,
            blocked: false,
        });
        let journal = !std::mem::replace(&mut episode.blocked, true);
        let toast = self
            .last_toast
            .is_none_or(|last| now.saturating_duration_since(last) >= TOAST_COOLDOWN);
        if toast {
            self.last_toast = Some(now);
        }
        Some(Blocked {
            holder: episode.holder.clone(),
            toast,
            journal,
        })
    }

    /// Whether Secure Input is held, as last read.
    pub(crate) const fn active(&self) -> bool {
        self.episode.is_some()
    }

    /// The holder of an episode that has lasted [`INDICATOR_AFTER`], while it lasts.
    pub(crate) fn long_holder(&self) -> Option<Option<&Holder>> {
        let episode = self.episode.as_ref().filter(|episode| episode.long)?;
        Some(episode.holder.as_ref())
    }

    /// Live Secure Input state once an episode has lasted [`INDICATOR_AFTER`] or swallowed an
    /// Option press; `None` while off or during a brief routine blip.
    pub(crate) fn ui_state(&self) -> Option<UiSecureInput> {
        let episode = self
            .episode
            .as_ref()
            .filter(|episode| episode.long || episode.blocked)?;
        Some(ui_secure_input(episode.holder.as_ref()))
    }
}

/// Key tap shutdowns since the last one reported.
#[derive(Debug, Default)]
pub(super) struct TapReports {
    last: Option<Instant>,
    unreported: usize,
}

impl<P: InputPort> InputSupervisor<P> {
    /// Reads Secure Input and keeps the menu bar line in step with it.
    pub(super) fn poll_secure_input(&mut self, now: Instant) {
        let enabled = self.port.secure_input();
        let port = &self.port;
        let change = self
            .secure
            .poll(now, enabled, || port.secure_input_holder());
        match change {
            Some(Change::Long { holder, held }) => {
                self.port.log(format!(
                    "secure input: held by {} for {} ms; shortcuts without ⌃ or ⌘ are paused",
                    describe(holder.as_ref()),
                    held.as_millis()
                ));
                self.journal_secure_input(SecureInputState::Begin, holder.as_ref(), Some(held));
            }
            Some(Change::Ended { holder, held }) => {
                self.port.log(format!(
                    "secure input: released by {} after {}",
                    describe(holder.as_ref()),
                    crate::journal::human_duration(duration_ms(held))
                ));
                self.journal_secure_input(SecureInputState::End, holder.as_ref(), Some(held));
            }
            None => {}
        }
        let line = if self.pauses_under_secure_input() {
            self.secure.long_holder().map(status_line)
        } else {
            None
        };
        if line != self.menu_line {
            self.port.menu_line(line.as_deref());
            self.menu_line = line;
        }
    }

    /// Option went down: when Secure Input swallows the shortcut it starts, say so at once.
    pub(super) fn option_down(&mut self, now: Instant, modifiers: u32) {
        let pause = self.pauses_under_secure_input();
        let enabled = self.port.secure_input();
        let port = &self.port;
        let Some(blocked) = self
            .secure
            .option_pressed(now, enabled, modifiers, pause, || {
                port.secure_input_holder()
            })
        else {
            return;
        };
        if blocked.toast {
            self.port.toast(toast_message(blocked.holder.as_ref()));
        }
        if blocked.journal {
            self.port.log(format!(
                "secure input: a ⌥ press reached the focused app instead of a shortcut; held by {}",
                describe(blocked.holder.as_ref())
            ));
            self.journal_secure_input(SecureInputState::Blocked, blocked.holder.as_ref(), None);
        }
    }

    /// macOS turned the key tap off; it is already back on. Reported at most once a minute.
    pub(super) fn tap_disabled(&mut self, now: Instant, reason: TapDisabled) {
        let reason = match reason {
            TapDisabled::Timeout => TapDisabledReason::Timeout,
            TapDisabled::UserInput => TapDisabledReason::UserInput,
        };
        // The tap missed presses while it was off, so a pending one proves nothing.
        self.delivery.clear();
        let taps = &mut self.taps;
        if taps
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < TAP_REPORT_INTERVAL)
        {
            taps.unreported += 1;
            return;
        }
        taps.last = Some(now);
        let earlier = std::mem::take(&mut taps.unreported);
        self.port.log(if earlier > 0 {
            format!(
                "key tap: macOS turned it off ({}), {earlier} more times since the last report; turned back on",
                reason.label()
            )
        } else {
            format!(
                "key tap: macOS turned it off ({}); turned back on",
                reason.label()
            )
        });
        self.port.journal(JournalEvent::EventTapDisabled { reason });
    }

    fn journal_secure_input(
        &mut self,
        state: SecureInputState,
        holder: Option<&Holder>,
        held: Option<Duration>,
    ) {
        self.port.journal(JournalEvent::SecureInput {
            state,
            pid: holder.map(|holder| holder.pid),
            app: holder.and_then(|holder| holder.name.clone()),
            duration_ms: held.map(duration_ms),
        });
    }
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The toast for a swallowed press: `⌥ shortcuts paused — Secure Input active (1Password)`.
pub(crate) fn toast_message(holder: Option<&Holder>) -> String {
    match ui_secure_input(holder) {
        UiSecureInput::App(app) => format!("⌥ shortcuts paused — Secure Input active ({app})"),
        UiSecureInput::Reported(app) => {
            format!("⌥ shortcuts paused — Secure Input active (reported: {app})")
        }
        UiSecureInput::Unknown => "⌥ shortcuts paused — Secure Input active".to_owned(),
    }
}

/// The menu bar status line: `Shortcuts paused by 1Password (Secure Input)`.
pub(crate) fn status_line(holder: Option<&Holder>) -> String {
    match ui_secure_input(holder) {
        UiSecureInput::App(app) => format!("Shortcuts paused by {app} (Secure Input)"),
        UiSecureInput::Reported(app) => {
            format!("Shortcuts paused by Secure Input (reported: {app})")
        }
        UiSecureInput::Unknown => "Shortcuts paused by Secure Input".to_owned(),
    }
}

fn ui_secure_input(holder: Option<&Holder>) -> UiSecureInput {
    match holder.and_then(|holder| holder.name.as_deref()) {
        Some(name) if UNRELIABLE_HOLDERS.contains(&name) => {
            UiSecureInput::Reported(name.to_owned())
        }
        Some(name) => UiSecureInput::App(name.to_owned()),
        None => UiSecureInput::Unknown,
    }
}

/// The holder for logs and the journal: `1Password (pid 812)`.
pub(crate) fn describe(holder: Option<&Holder>) -> String {
    match holder {
        Some(Holder {
            pid,
            name: Some(name),
        }) => format!("{name} (pid {pid})"),
        Some(Holder { pid, name: None }) => format!("pid {pid}"),
        None => "an unreported process".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkeys::{COMMAND_KEY, CONTROL_KEY, OPTION_KEY, SHIFT_KEY};

    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    fn holder(name: &str) -> Option<Holder> {
        Some(Holder {
            pid: 812,
            name: Some(name.to_owned()),
        })
    }

    #[test]
    fn a_blip_shorter_than_the_threshold_changes_nothing() {
        let start = Instant::now();
        let mut watch = SecureInputWatch::default();
        let mut resolved = 0;
        for millis in (0..=125).step_by(25) {
            let change = watch.poll(at(start, millis), true, || {
                resolved += 1;
                holder("OpenCode")
            });
            assert_eq!(change, None);
        }
        // The holder is read once, when the episode starts.
        assert_eq!(resolved, 1);
        assert_eq!(watch.long_holder(), None);
        assert_eq!(watch.poll(at(start, 150), false, || unreachable!()), None);
        assert_eq!(watch.long_holder(), None);
    }

    #[test]
    fn a_long_episode_reports_once_then_its_end() {
        let start = Instant::now();
        let mut watch = SecureInputWatch::default();
        // macOS first names the frontmost app, then the real holder once it settles.
        assert_eq!(watch.poll(start, true, || holder("Safari")), None);
        assert_eq!(watch.poll(at(start, 1_475), true, || unreachable!()), None);
        assert_eq!(
            watch.poll(at(start, 1_500), true, || holder("1Password")),
            Some(Change::Long {
                holder: holder("1Password"),
                held: INDICATOR_AFTER,
            })
        );
        assert_eq!(watch.long_holder(), Some(holder("1Password").as_ref()));
        assert_eq!(watch.poll(at(start, 9_000), true, || unreachable!()), None);
        assert_eq!(
            watch.poll(at(start, 100_000), false, || unreachable!()),
            Some(Change::Ended {
                holder: holder("1Password"),
                held: Duration::from_secs(100),
            })
        );
        assert_eq!(watch.long_holder(), None);
        // Staying off reports nothing more.
        assert_eq!(
            watch.poll(at(start, 100_025), false, || unreachable!()),
            None
        );
    }

    #[test]
    fn an_option_press_under_secure_input_toasts_when_shortcuts_pause() {
        let start = Instant::now();
        let mut watch = SecureInputWatch::default();
        assert_eq!(
            watch.option_pressed(start, false, OPTION_KEY, true, || unreachable!()),
            None,
            "no Secure Input, nothing to say"
        );
        assert_eq!(
            watch.option_pressed(start, true, OPTION_KEY, false, || unreachable!()),
            None,
            "every shortcut holds ⌘ or ⌃, so none paused"
        );
        for trusted in [CONTROL_KEY | OPTION_KEY, COMMAND_KEY | OPTION_KEY] {
            assert_eq!(
                watch.option_pressed(start, true, trusted, true, || unreachable!()),
                None,
                "a chord with ⌘ or ⌃ still works"
            );
        }
        // The press lands before the tick notices the episode: it starts the episode.
        assert_eq!(
            watch.option_pressed(start, true, OPTION_KEY | SHIFT_KEY, true, || holder(
                "1Password"
            )),
            Some(Blocked {
                holder: holder("1Password"),
                toast: true,
                journal: true,
            })
        );
        assert_eq!(watch.poll(at(start, 25), true, || unreachable!()), None);
    }

    #[test]
    fn repeated_presses_toast_once_per_cooldown_and_journal_once_per_episode() {
        let start = Instant::now();
        let mut watch = SecureInputWatch::default();
        watch.poll(start, true, || holder("Ghostty"));
        let press = |watch: &mut SecureInputWatch, millis| {
            watch
                .option_pressed(at(start, millis), true, OPTION_KEY, true, || unreachable!())
                .map(|blocked| (blocked.toast, blocked.journal))
        };
        assert_eq!(press(&mut watch, 100), Some((true, true)));
        assert_eq!(press(&mut watch, 400), Some((false, false)));
        assert_eq!(press(&mut watch, 5_099), Some((false, false)));
        assert_eq!(press(&mut watch, 5_100), Some((true, false)));
        // A new episode journals its first press again; the toast still waits out its cooldown.
        watch.poll(at(start, 6_000), false, || unreachable!());
        watch.poll(at(start, 6_025), true, || holder("Ghostty"));
        assert_eq!(press(&mut watch, 6_050), Some((false, true)));
        assert_eq!(press(&mut watch, 10_100), Some((true, false)));
    }

    #[test]
    fn a_long_episode_keeps_its_first_holder_when_the_second_reading_names_none() {
        let start = Instant::now();
        let mut watch = SecureInputWatch::default();
        watch.poll(start, true, || holder("Ghostty"));
        assert_eq!(
            watch.poll(at(start, 2_000), true, || None),
            Some(Change::Long {
                holder: holder("Ghostty"),
                held: Duration::from_secs(2),
            })
        );
    }

    #[test]
    fn copy_names_the_holder_and_hedges_when_macos_cannot_tell() {
        assert_eq!(
            toast_message(holder("1Password").as_ref()),
            "⌥ shortcuts paused — Secure Input active (1Password)"
        );
        assert_eq!(
            status_line(holder("1Password").as_ref()),
            "Shortcuts paused by 1Password (Secure Input)"
        );
        assert_eq!(
            toast_message(holder("loginwindow").as_ref()),
            "⌥ shortcuts paused — Secure Input active (reported: loginwindow)"
        );
        assert_eq!(
            status_line(holder("Finder").as_ref()),
            "Shortcuts paused by Secure Input (reported: Finder)"
        );
        let unnamed = Holder { pid: 9, name: None };
        assert_eq!(
            toast_message(Some(&unnamed)),
            "⌥ shortcuts paused — Secure Input active"
        );
        assert_eq!(status_line(None), "Shortcuts paused by Secure Input");
        assert_eq!(
            describe(holder("1Password").as_ref()),
            "1Password (pid 812)"
        );
        assert_eq!(describe(Some(&unnamed)), "pid 9");
        assert_eq!(describe(None), "an unreported process");
    }

    #[test]
    fn ui_state_ignores_blips_and_reports_sustained_or_blocked_episodes() {
        let start = Instant::now();
        let mut watch = SecureInputWatch::default();
        assert_eq!(watch.ui_state(), None);

        // A short blip stays invisible to Settings.
        watch.poll(at(start, 0), true, || holder("1Password"));
        assert_eq!(watch.ui_state(), None);

        // Once sustained past INDICATOR_AFTER, Settings sees the holding app.
        watch.poll(at(start, 1_500), true, || holder("1Password"));
        assert_eq!(
            watch.ui_state(),
            Some(UiSecureInput::App("1Password".into()))
        );

        // Releasing Secure Input clears the live state immediately.
        watch.poll(at(start, 1_600), false, || None);
        assert_eq!(watch.ui_state(), None);

        // A swallowed Option press surfaces immediately even before INDICATOR_AFTER,
        // and unreliable holders are tagged as reported.
        watch.option_pressed(at(start, 2_000), true, OPTION_KEY, true, || {
            holder("loginwindow")
        });
        assert_eq!(
            watch.ui_state(),
            Some(UiSecureInput::Reported("loginwindow".into()))
        );
    }
}
