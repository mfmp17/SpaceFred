//! The main thread's keyboard as one state machine: Spaceman's global hotkeys, the passive key
//! tap that checks macOS delivered them, Secure Event Input pausing them, the holds Settings ›
//! Shortcuts and the setup tour put on them, and the modifier chord the Window overlay Lab
//! watches.
//!
//! It is pure. Every reading and side effect goes through an [`InputPort`] and every call takes
//! the time, so tests drive it with a fake port and a stepped clock; the agent asks it what to
//! do and does it.
//!
//! | State         | Hotkeys                                                  | Leaves when                          |
//! | ------------- | -------------------------------------------------------- | ------------------------------------ |
//! | `Off`         | none: tiling is paused or has not started                | `start` registers them               |
//! | `Normal`      | registered and delivered                                 | Secure Input, a hold, or `stop`      |
//! | `SecureInput` | registered, but macOS skips the chords without ⌃ or ⌘    | Secure Input ends                    |
//! | `Held`        | unregistered while Settings records or the tour practices | the hold ends (recordings after 60 s) |

mod delivery;
mod hold;
pub(crate) mod secure_input;
pub(crate) mod symbolic_guard;
#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

pub(crate) use hold::HoldReason;

use self::{
    delivery::DeliveryWatch,
    secure_input::{SecureInputWatch, TapReports},
};
use crate::{
    WorkspaceId,
    app::WorkerAction,
    hotkeys::{HotkeyPlan, HotkeyTable},
    journal::JournalEvent,
    keyboard_layout::LayoutFingerprint,
    macos::{KeyEvent, secure_input::Holder},
    shortcuts::{Modifiers, Shortcuts},
    window_overlay::{HoldChange, OverlayHold},
};

/// The least time between two re-registrations caused by undelivered presses.
const HEAL_COOLDOWN: Duration = Duration::from_secs(5);
/// How often the keyboard layout is compared with the one the hotkeys were planned for.
const LAYOUT_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// Everything the supervisor reads from or does to the system.
pub(crate) trait InputPort {
    /// A live registration; dropping it unregisters its hotkeys.
    type Hotkeys: AsRef<HotkeyTable>;

    /// Plans `shortcuts` on the current keyboard layout.
    fn plan(&self, workspaces: &[WorkspaceId], shortcuts: &Shortcuts)
    -> Result<HotkeyPlan, String>;
    /// Registers a plan's hotkeys with Carbon.
    fn register(&mut self, plan: HotkeyPlan) -> Result<Self::Hotkeys, String>;
    /// The current keyboard layout.
    fn layout(&self) -> Result<LayoutFingerprint, String>;
    /// Installs the passive key tap, once.
    fn listen(&mut self);
    /// Whether any process holds Secure Event Input.
    fn secure_input(&self) -> bool;
    /// Who macOS says holds it.
    fn secure_input_holder(&self) -> Option<Holder>;
    /// The modifiers held, and whether a mouse button is down.
    fn modifiers(&self) -> (Modifiers, bool);
    fn log(&mut self, line: String);
    fn journal(&mut self, event: JournalEvent);
    /// Shows a paused toast in the Workspace HUD.
    fn toast(&mut self, message: String);
    /// Sets or clears the menu bar's Secure Input line.
    fn menu_line(&mut self, line: Option<&str>);
}

/// Where the keyboard stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InputState {
    Off,
    Normal,
    SecureInput,
    Held(HoldReason),
}

enum Keys<H> {
    Off,
    Live(H),
    /// Unregistered for a hold; `pending` is a table saved meanwhile.
    Held {
        reason: HoldReason,
        pending: Option<Shortcuts>,
    },
}

/// What a change to the registration asks of the agent.
#[must_use]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Upkeep {
    /// Nothing.
    Kept,
    /// The shortcuts registered again: a registration error is resolved.
    Registered,
    /// The saved `[shortcuts]` table is in effect, or will be at the next registration: a
    /// rejection is resolved.
    Applied,
    /// The layout or plan could not be read; the registered shortcuts keep running.
    Trouble(String),
    /// No shortcut is registered and none could be: tiling must stop.
    Lost(String),
    /// The saved table was rejected (why); the previous one still runs.
    Rejected(String),
    /// The saved table was rejected (`rejected`), and the previous one could not be registered
    /// again either (`error`): tiling must stop.
    RejectedLost { error: String, rejected: String },
}

/// What a delivered hotkey does.
#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct Pressed {
    /// Run this for the user.
    pub(crate) run: Option<WorkerAction>,
    pub(crate) overlay: Option<HoldChange>,
}

/// A press macOS saw but never delivered.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Healed {
    pub(crate) upkeep: Upkeep,
    /// The missed press's action, to run if tiling still is.
    pub(crate) run: WorkerAction,
}

pub(crate) struct InputSupervisor<P: InputPort> {
    port: P,
    workspaces: Vec<WorkspaceId>,
    /// The table registered, held, or registered next. A rejected replacement leaves it as is.
    shortcuts: Shortcuts,
    keys: Keys<P::Hotkeys>,
    /// Settings has been recording a chord since then.
    recording_since: Option<Instant>,
    delivery: DeliveryWatch,
    last_heal: Option<Instant>,
    last_layout_check: Option<Instant>,
    secure: SecureInputWatch,
    /// The menu bar line on show.
    menu_line: Option<String>,
    taps: TapReports,
    /// `[labs] window_overlay`, and whether its chord is held long enough to show it.
    overlay_lab: bool,
    overlay: OverlayHold,
}

impl<P: InputPort> InputSupervisor<P> {
    pub(crate) fn new(
        port: P,
        workspaces: Vec<WorkspaceId>,
        shortcuts: Shortcuts,
        overlay_lab: bool,
    ) -> Self {
        Self {
            port,
            workspaces,
            shortcuts,
            keys: Keys::Off,
            recording_since: None,
            delivery: DeliveryWatch::default(),
            last_heal: None,
            last_layout_check: None,
            secure: SecureInputWatch::default(),
            menu_line: None,
            taps: TapReports::default(),
            overlay_lab,
            overlay: OverlayHold::new(),
        }
    }

    pub(crate) fn state(&self) -> InputState {
        match &self.keys {
            Keys::Off => InputState::Off,
            Keys::Held { reason, .. } => InputState::Held(*reason),
            Keys::Live(_) if self.secure.active() && self.pauses_under_secure_input() => {
                InputState::SecureInput
            }
            Keys::Live(_) => InputState::Normal,
        }
    }

    pub(crate) const fn shortcuts(&self) -> &Shortcuts {
        &self.shortcuts
    }

    pub(crate) fn workspaces(&self) -> &[WorkspaceId] {
        &self.workspaces
    }

    /// Live Secure Input hold once an episode has lasted past a blip or swallowed an Option press.
    pub(crate) fn secure_input(&self) -> Option<crate::app::UiSecureInput> {
        self.secure.ui_state()
    }

    /// Whether the shortcuts are registered, or only held off.
    pub(crate) fn has_shortcuts(&self) -> bool {
        self.state() != InputState::Off
    }

    #[cfg(test)]
    pub(crate) const fn port(&self) -> &P {
        &self.port
    }

    #[cfg(test)]
    pub(crate) fn port_mut(&mut self) -> &mut P {
        &mut self.port
    }

    /// Installs the passive key tap, which reports presses to check delivery against.
    pub(crate) fn listen(&mut self) {
        self.port.listen();
    }

    /// Registers the shortcuts unless they are registered or held. Errs with the menu's status.
    pub(crate) fn start(&mut self) -> Result<(), String> {
        if self.has_shortcuts() {
            return Ok(());
        }
        let plan = self.port.plan(&self.workspaces, &self.shortcuts);
        plan.and_then(|plan| self.register(plan, "registered"))
            .map_err(|error| format!("Hotkeys unavailable: {error}"))
    }

    /// Unregisters the shortcuts as tiling stops, ending any hold. A table saved during the hold
    /// becomes the one the next start registers; returns whether there was one.
    pub(crate) fn stop(&mut self) -> bool {
        self.delivery.clear();
        match std::mem::replace(&mut self.keys, Keys::Off) {
            Keys::Held {
                pending: Some(next),
                ..
            } => {
                self.shortcuts = next;
                true
            }
            _ => false,
        }
    }

    /// Carbon delivered hotkey `id`. `automatic`: tiling runs, so the shortcut does too.
    pub(crate) fn hotkey(&mut self, now: Instant, id: u32, automatic: bool) -> Pressed {
        let overlay = self.interrupt_overlay(now);
        let Some((action, description)) = self.binding(id) else {
            // Carbon delivered a press for a table it just replaced or released.
            self.port.log(format!(
                "hotkey: dropped id {id}: no shortcut is registered for it now"
            ));
            return Pressed { run: None, overlay };
        };
        self.delivery.delivered(id, now);
        let run = if automatic {
            self.port.log(format!("hotkey: {description}"));
            Some(action)
        } else {
            self.port
                .log(format!("hotkey: {description} ignored: tiling is paused"));
            None
        };
        Pressed { run, overlay }
    }

    /// Logs a delivered hotkey that does nothing, with why.
    pub(crate) fn refuse_hotkey(&mut self, id: u32, why: &str) {
        let line = match self.binding(id) {
            Some((_, description)) => format!("hotkey: {description} ignored: {why}"),
            None => format!("hotkey: id {id} ignored: {why}"),
        };
        self.port.log(line);
    }

    /// What the passive key tap heard.
    pub(crate) fn key(&mut self, now: Instant, event: KeyEvent) -> Option<HoldChange> {
        match event {
            KeyEvent::OptionChord {
                key_code,
                modifiers,
            } => {
                let overlay = self.interrupt_overlay(now);
                if let Some(id) = self
                    .table()
                    .and_then(|table| table.id_for(key_code, modifiers))
                {
                    self.delivery.pressed(id, now);
                }
                overlay
            }
            KeyEvent::OptionDown { modifiers } => {
                self.option_down(now, modifiers);
                None
            }
            // The ⌘Tab switcher's, handled beside the supervisor.
            KeyEvent::CommandUp => None,
            KeyEvent::TapDisabled(reason) => {
                self.tap_disabled(now, reason);
                None
            }
        }
    }

    /// One main-thread tick: reads Secure Input (about 3 ns) and the overlay's chord. Returns
    /// what the overlay should do.
    pub(crate) fn tick(&mut self, now: Instant, automatic: bool) -> Option<HoldChange> {
        let overlay = self.sample_overlay(now, automatic);
        self.poll_secure_input(now);
        overlay
    }

    /// A shortcut the key tap saw but Carbon never delivered means macOS dropped the
    /// registrations: register them again (once per [`HEAL_COOLDOWN`]) and run the missed press.
    pub(crate) fn heal(&mut self, now: Instant) -> Option<Healed> {
        let id = self.delivery.missed(now)?;
        let (run, description) = self.binding(id)?;
        let cooling = self
            .last_heal
            .is_some_and(|healed| now.saturating_duration_since(healed) < HEAL_COOLDOWN);
        if cooling {
            self.port.log(format!(
                "hotkey: {description} pressed but macOS did not deliver it"
            ));
            return Some(Healed {
                upkeep: Upkeep::Kept,
                run,
            });
        }
        self.port.log(format!(
            "hotkey: {description} pressed but macOS did not deliver it; registering shortcuts again"
        ));
        self.last_heal = Some(now);
        let upkeep = match self.port.plan(&self.workspaces, &self.shortcuts) {
            Ok(plan) => self.reregister(plan),
            Err(error) => {
                self.port
                    .log(format!("hotkeys: could not plan shortcuts: {error}"));
                Upkeep::Kept
            }
        };
        Some(Healed { upkeep, run })
    }

    /// Registers the shortcuts again when the keyboard layout changed under them, at most once
    /// per [`LAYOUT_CHECK_INTERVAL`].
    pub(crate) fn check_layout(&mut self, now: Instant) -> Upkeep {
        if self
            .last_layout_check
            .is_some_and(|at| now.saturating_duration_since(at) < LAYOUT_CHECK_INTERVAL)
        {
            return Upkeep::Kept;
        }
        self.last_layout_check = Some(now);
        let Some(table) = self.table() else {
            return Upkeep::Kept;
        };
        let planned_for = table.fingerprint().clone();
        match self.port.layout() {
            Ok(current) if current == planned_for => return Upkeep::Kept,
            Ok(_) => {}
            Err(error) => return Upkeep::Trouble(format!("Hotkeys unavailable: {error}")),
        }
        // Resolve and validate while the old registrations remain active. Carbon cannot
        // register the replacement chords until those are released.
        match self.port.plan(&self.workspaces, &self.shortcuts) {
            Ok(plan) if *plan.fingerprint() != planned_for => {
                self.port.log("hotkeys: keyboard layout changed".to_owned());
                self.reregister(plan)
            }
            Ok(_) => Upkeep::Kept,
            Err(error) => Upkeep::Trouble(format!("Hotkeys unavailable: {error}")),
        }
    }

    pub(crate) fn set_overlay_lab(&mut self, on: bool) {
        self.overlay_lab = on;
    }

    pub(crate) const fn overlay_hold(&self) -> OverlayHold {
        self.overlay
    }

    /// Samples the overlay's chord, the shortcuts' base modifier with Shift: shown once held
    /// alone long enough, hidden when let go or when tiling or the Lab turns off.
    fn sample_overlay(&mut self, now: Instant, automatic: bool) -> Option<HoldChange> {
        let enabled = automatic && self.overlay_lab;
        if !enabled && self.overlay.is_idle() {
            return None;
        }
        let (held, mouse_down) = self.port.modifiers();
        // The built-in Move shortcuts' chord: the base modifier with Shift.
        let chord = self.shortcuts.modifier.with_shift();
        self.overlay.sample(now, enabled, chord, held, mouse_down)
    }

    /// A key press or hotkey: the overlay's chord was part of a shortcut.
    fn interrupt_overlay(&mut self, now: Instant) -> Option<HoldChange> {
        if self.overlay_lab {
            self.overlay.interrupt(now)
        } else {
            None
        }
    }

    fn table(&self) -> Option<&HotkeyTable> {
        match &self.keys {
            Keys::Live(hotkeys) => Some(hotkeys.as_ref()),
            Keys::Off | Keys::Held { .. } => None,
        }
    }

    fn binding(&self, id: u32) -> Option<(WorkerAction, String)> {
        let (action, description) = self.table()?.binding(id)?;
        Some((action.clone(), description.to_owned()))
    }

    /// Whether any registered shortcut stops working while Secure Input is held.
    fn pauses_under_secure_input(&self) -> bool {
        self.table()
            .is_some_and(HotkeyTable::pause_under_secure_input)
    }

    /// Replaces the registration with `plan`'s, or loses it.
    fn reregister(&mut self, plan: HotkeyPlan) -> Upkeep {
        match self.register(plan, "registered") {
            Ok(()) => Upkeep::Registered,
            Err(error) => {
                let error = format!("Hotkeys unavailable: {error}");
                self.port.log(error.clone());
                Upkeep::Lost(error)
            }
        }
    }

    /// Releases the registered hotkeys, then registers `plan`'s: Carbon cannot register a
    /// replacement chord until the old one is released. `verb` says so in the log.
    fn register(&mut self, plan: HotkeyPlan, verb: &str) -> Result<(), String> {
        self.keys = Keys::Off;
        self.delivery.clear();
        let hotkeys = self.port.register(plan)?;
        let table = hotkeys.as_ref();
        let mut lines = vec![format!("hotkeys: {verb} {} shortcuts", table.len())];
        lines.extend(
            table
                .skipped()
                .iter()
                .map(|skipped| format!("hotkeys: {skipped}")),
        );
        for line in lines {
            self.port.log(line);
        }
        self.keys = Keys::Live(hotkeys);
        Ok(())
    }
}
