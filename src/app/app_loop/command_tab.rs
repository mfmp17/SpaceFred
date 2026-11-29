//! `[labs] command_tab`, the main thread's half. While the Lab is on, tiling runs and no hold is
//! on the hotkeys, Spaceman owns `⌘Tab`: the [`SymbolicHotKeyGuard`] turns the Dock's off under
//! its watchdog, Carbon registers `⌘Tab` and `⌘⇧Tab`, and the scoped HID tap waits, off. Any of
//! those ending (a pause, a recording in Settings › Shortcuts, the setup tour, quitting, `spaceman
//! ctl restore-command-tab`) gives `⌘Tab` back at once. The [`Switcher`] decides each session;
//! the tap is on exactly while it shows.

use std::{process::Command, time::Duration};

use super::*;
use crate::{
    hotkeys::CommandTabKeys,
    input_supervisor::{
        InputState,
        symbolic_guard::{self, SymbolicHotKeyGuard},
    },
    macos::{
        switcher_tap::{self, SwitcherTap, SwitcherTapEvent},
        symbolic_hotkeys::{self, SkyLightSwitch},
    },
    switcher::{Choice, Choices, Outcome, Switcher, SwitcherCommand},
};

pub(in crate::app) struct CommandTab {
    /// `[labs] command_tab`.
    lab: bool,
    /// `spaceman ctl restore-command-tab` gave `⌘Tab` back until the Lab is switched again.
    suspended: bool,
    /// Taking `⌘Tab` failed; tried again only once the conditions change.
    failed: bool,
    armed: Option<Armed>,
    switcher: Switcher,
}

/// How long the watchdog may take to start before the Lab gives up for this run.
const WATCHDOG_START: Duration = Duration::from_secs(5);

/// Dropped in field order: the tap, then Carbon's `⌘Tab`, then the Dock's comes back.
struct Armed {
    tap: Option<SwitcherTap>,
    /// Registered once the guard has taken `⌘Tab`.
    keys: Option<CommandTabKeys>,
    guard: SymbolicHotKeyGuard<SkyLightSwitch>,
    since: Instant,
}

impl CommandTab {
    pub(in crate::app) fn new(lab: bool) -> Self {
        Self {
            lab,
            suspended: false,
            failed: false,
            armed: None,
            switcher: Switcher::default(),
        }
    }
}

/// Starts the watchdog; the Dock's `⌘Tab` stays on until it is ready.
fn arm() -> Result<Armed, String> {
    if !symbolic_hotkeys::available() {
        return Err("this macOS has no SkyLight symbolic hotkey functions".into());
    }
    let executable = std::env::current_exe()
        .map_err(|error| format!("could not find spaceman-agent for the watchdog: {error}"))?;
    let mut watchdog = Command::new(executable);
    watchdog.arg(symbolic_guard::WATCHDOG_FLAG);
    let marker = symbolic_guard::marker_path().ok_or("HOME is unavailable")?;
    Ok(Armed {
        tap: None,
        keys: None,
        guard: SymbolicHotKeyGuard::arm(SkyLightSwitch, watchdog, marker)?,
        since: Instant::now(),
    })
}

/// Once the watchdog is ready: turns the Dock's `⌘Tab` off, registers Carbon's, and creates the
/// scoped tap, off. `Ok(false)` while the watchdog starts.
fn take_over(
    armed: &mut Armed,
    actions: &Sender<Action>,
    wake: &HotkeyWake,
) -> Result<bool, String> {
    if armed.keys.is_some() {
        return Ok(true);
    }
    if !armed.guard.take_over()? {
        if armed.since.elapsed() > WATCHDOG_START {
            return Err("the ⌘Tab watchdog did not start".into());
        }
        return Ok(false);
    }
    armed.keys = Some(CommandTabKeys::install(actions.clone(), Arc::clone(wake))?);
    let sender = actions.clone();
    let wake = Arc::clone(wake);
    armed.tap = SwitcherTap::create(move |event| {
        if sender.send(Action::SwitcherTap(event)).is_ok() {
            wake();
        }
    })
    .map_err(|error| log_event!("command tab: switcher keys unavailable: {error}"))
    .ok();
    Ok(true)
}

/// What a session chooses from: the worker's latest snapshot, title-free.
fn choices(snapshot: Option<&UiSwitcherSnapshot>) -> Choices {
    let Some(snapshot) = snapshot else {
        return Choices::default();
    };
    let windows = snapshot
        .recent
        .iter()
        .map(|window| Choice {
            workspace: window.workspace,
            target: window.target,
            bundle: window.bundle.clone(),
        })
        .collect();
    let mut workspaces = Vec::new();
    for layout in snapshot
        .displays
        .iter()
        .flat_map(|display| &display.workspaces)
    {
        if !workspaces.contains(&layout.workspace) {
            workspaces.push(layout.workspace);
        }
    }
    let active = snapshot.active.as_ref();
    Choices {
        windows,
        active: active
            .and_then(|active| snapshot.recent.iter().position(|window| window == active)),
        workspaces,
        current: active.map(|window| window.workspace).or_else(|| {
            snapshot
                .displays
                .first()
                .and_then(|display| display.visible)
        }),
    }
}

impl MainThreadAgent {
    /// Takes `⌘Tab` or gives it back so it matches the Lab, tiling, holds and exits. Runs every
    /// pump; does nothing unless one of those changed.
    pub(super) fn sync_command_tab(&mut self) {
        let want = self.command_tab.lab
            && !self.command_tab.suspended
            && self.automatic
            && self.accessibility
            && self.exit_intent.is_none()
            && matches!(
                self.input.state(),
                InputState::Normal | InputState::SecureInput
            );
        if !want {
            self.command_tab.failed = false;
            if self.command_tab.armed.is_some() {
                self.cancel_switcher();
                self.command_tab.armed = None;
                log_event!("command tab: native ⌘Tab is back");
            }
            return;
        }
        if self.command_tab.failed {
            return;
        }
        if self.command_tab.armed.is_none() {
            match arm() {
                Ok(armed) => self.command_tab.armed = Some(armed),
                Err(error) => {
                    self.command_tab.failed = true;
                    log_event!("command tab: native ⌘Tab stays: {error}");
                    return;
                }
            }
        }
        let Some(armed) = self.command_tab.armed.as_mut() else {
            return;
        };
        let taken = armed.keys.is_some();
        match take_over(armed, &self.actions_sender, &self.hotkey_wake) {
            Ok(true) if !taken => log_event!(
                "command tab: ⌘Tab opens the switcher (watchdog pid {})",
                armed.guard.watchdog_pid()
            ),
            Ok(_) => {}
            Err(error) => {
                // Dropping the guard gives ⌘Tab back.
                self.command_tab.armed = None;
                self.command_tab.failed = true;
                log_event!("command tab: native ⌘Tab stays: {error}");
            }
        }
    }

    /// The config probe read `[labs] command_tab`.
    pub(super) fn set_command_tab_lab(&mut self, on: bool) {
        if self.command_tab.lab != on {
            self.command_tab.lab = on;
            self.command_tab.suspended = false;
            self.command_tab.failed = false;
            self.sync_command_tab();
        }
    }

    /// `spaceman ctl restore-command-tab`: gives `⌘Tab` back for this run of the Lab and turns
    /// the Dock's on, whoever turned it off.
    pub(super) fn restore_command_tab(&mut self) -> Result<String, String> {
        self.command_tab.suspended = true;
        self.sync_command_tab();
        let restored = symbolic_hotkeys::restore_command_tab()?;
        Ok(if self.command_tab.lab {
            format!("{restored}; the ⌘Tab switcher stays off until its Lab is switched again")
        } else {
            restored
        })
    }

    /// Carbon delivered `⌘Tab` or `⌘⇧Tab`.
    pub(super) fn command_tab_pressed(&mut self, backward: bool) {
        if self
            .command_tab
            .armed
            .as_ref()
            .is_none_or(|armed| armed.keys.is_none())
        {
            log_event!("hotkey: ⌘Tab ignored: the switcher is off");
            return;
        }
        let command_held = macos::held_modifiers().command;
        let snapshot = self.bridge.switcher();
        let outcome =
            self.command_tab
                .switcher
                .press(Instant::now(), backward, command_held, || {
                    choices(snapshot.as_ref())
                });
        self.switcher_outcome(outcome);
    }

    /// The passive key tap heard ⌘ come up.
    pub(super) fn command_released(&mut self) {
        let outcome = self.command_tab.switcher.command_up();
        self.switcher_outcome(outcome);
    }

    /// Pointer hovered a tile, float chip or workspace card in the Desk Switcher panel.
    pub(super) fn switcher_hover(&mut self, selection: UiSwitcherSelection) {
        let outcome = self
            .command_tab
            .switcher
            .hover(selection.workspace, selection.target);
        self.switcher_outcome(outcome);
    }

    /// Pointer clicked a tile, float chip or workspace card in the Desk Switcher panel.
    pub(super) fn switcher_commit(&mut self, selection: UiSwitcherSelection) {
        let outcome = self
            .command_tab
            .switcher
            .click(selection.workspace, selection.target);
        self.switcher_outcome(outcome);
    }

    /// What the scoped tap heard while the switcher showed.
    pub(super) fn switcher_tap(&mut self, event: SwitcherTapEvent) {
        let outcome = match event {
            SwitcherTapEvent::Key(key) => self.command_tab.switcher.key(Instant::now(), key),
            SwitcherTapEvent::Disabled => {
                log_event!("command tab: macOS turned the switcher's key tap off; closing it");
                self.command_tab.switcher.cancel()
            }
        };
        self.switcher_outcome(outcome);
    }

    /// One tick: opens a held session, and ends one whose ⌘ release the key tap missed.
    pub(super) fn tick_command_tab(&mut self) {
        if self.command_tab.switcher.is_active() {
            let held = macos::held_modifiers().command;
            let outcome = self.command_tab.switcher.tick(Instant::now(), held);
            self.switcher_outcome(outcome);
        }
    }

    /// A newer worker snapshot while a session runs.
    pub(super) fn refresh_switcher(&mut self) {
        if self.command_tab.switcher.is_active() {
            let snapshot = self.bridge.switcher();
            let outcome = self
                .command_tab
                .switcher
                .refresh(choices(snapshot.as_ref()));
            self.switcher_outcome(outcome);
        }
    }

    fn cancel_switcher(&mut self) {
        let outcome = self.command_tab.switcher.cancel();
        self.switcher_outcome(outcome);
    }

    fn switcher_outcome(&mut self, outcome: Outcome) {
        let open = self.command_tab.switcher.is_open();
        if let Some(Armed { tap: Some(tap), .. }) = &self.command_tab.armed {
            tap.set_enabled(open);
        }
        if outcome.changed {
            self.publish_switcher_state();
        }
        match outcome.command {
            Some(SwitcherCommand::Switch { workspace, target }) => {
                self.switcher_worker_action(WorkerAction::SwitchTarget { workspace, target });
            }
            Some(SwitcherCommand::Bring {
                workspace,
                target,
                to,
            }) => {
                self.switcher_worker_action(WorkerAction::SwitcherBring {
                    workspace,
                    target,
                    to,
                });
            }
            Some(SwitcherCommand::Quit(bundle)) => switcher_tap::quit_application(&bundle),
            Some(SwitcherCommand::Hide(bundle)) => switcher_tap::hide_application(&bundle),
            None => {}
        }
    }

    fn switcher_worker_action(&mut self, action: WorkerAction) {
        if self.automatic {
            self.queue_worker_input(QueuedInput::Action(action));
        }
    }

    fn publish_switcher_state(&self) {
        let switcher = &self.command_tab.switcher;
        let state = if switcher.is_open() {
            UiSwitcherState {
                open: true,
                selected: switcher
                    .selected()
                    .map(|(workspace, target)| UiSwitcherSelection { workspace, target }),
                current_only: switcher.current_only(),
                snapshot: self.bridge.switcher().unwrap_or_default(),
            }
        } else {
            UiSwitcherState::default()
        };
        self.bridge.publish_switcher_state(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window_mru::SwitchWindowTarget;

    fn window(workspace: u8, slot: u64) -> UiSwitcherWindow {
        UiSwitcherWindow {
            workspace: WorkspaceId::new(workspace).unwrap(),
            target: SwitchWindowTarget::Slot(crate::SlotId(slot)),
            bundle: None,
        }
    }

    #[test]
    fn a_snapshot_becomes_the_session_s_choices() {
        assert_eq!(choices(None), Choices::default());
        let display = |visible: u8, listed: &[u8]| UiSwitcherDisplay {
            id: "display".into(),
            visible: WorkspaceId::new(visible).ok(),
            portrait: false,
            workspaces: listed
                .iter()
                .map(|&number| UiSwitcherWorkspace {
                    workspace: WorkspaceId::new(number).unwrap(),
                    fullscreen: false,
                    tiles: Vec::new(),
                    floating: Vec::new(),
                    rank: None,
                })
                .collect(),
        };
        let snapshot = UiSwitcherSnapshot {
            active: Some(window(2, 20)),
            recent: vec![window(1, 10), window(2, 20)],
            displays: vec![display(2, &[1, 2]), display(3, &[2, 3])],
        };
        let read = choices(Some(&snapshot));
        assert_eq!(read.windows.len(), 2);
        assert_eq!(read.active, Some(1));
        assert_eq!(read.current, WorkspaceId::new(2).ok());
        let listed: Vec<_> = read.workspaces.iter().filter_map(|w| w.number()).collect();
        assert_eq!(listed, vec![1, 2, 3]);
        // With no focused window on screen, the first display's workspace is the current one.
        let idle = UiSwitcherSnapshot {
            active: None,
            ..snapshot
        };
        assert_eq!(choices(Some(&idle)).current, WorkspaceId::new(2).ok());
    }
}
