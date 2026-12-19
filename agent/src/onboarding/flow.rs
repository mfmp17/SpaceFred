//! Pure state machine and owner-only persistence for Spaceman's four-step setup tour.

use std::{fs, path::Path};

use spaceman::state_file::write_atomic_owner_only;

use crate::controls::PermissionControl;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Welcome,
    /// Accessibility, and nothing else.
    Setup,
    /// The suggested arrangement of the open windows; its primary button starts tiling.
    Arrange,
    /// A few real shortcuts on the real workspaces.
    TryIt,
}

impl Step {
    pub const TOUR: [Self; 4] = [Self::Welcome, Self::Setup, Self::Arrange, Self::TryIt];

    pub fn position(self) -> usize {
        Self::TOUR
            .iter()
            .position(|step| *step == self)
            .unwrap_or(0)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Setup => "setup",
            Self::Arrange => "arrange",
            Self::TryIt => "try",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SetupState {
    pub accessibility: bool,
    pub launch_at_login: bool,
    /// Automatic tiling is on.
    pub tiling: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Continue,
    Back,
    GrantAccessibility,
    ToggleLaunchAtLogin,
    /// Arrange's Skip: leave the windows where they are.
    Skip,
    /// Try it's Undo & restore: pause, and put every window back.
    Undo,
    Status(SetupState),
    Dismiss,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    None,
    OpenAccessibility,
    SetLaunchAtLogin(bool),
    /// Accessibility just turned on: hold for a beat so the checkmark settles, then advance.
    AdvanceSoon,
    /// Apply the plan and start tiling, setting Launch at login to the chosen state.
    Arrange {
        launch_at_login: bool,
    },
    /// Pause tiling and restore every window, reverting Launch at login if Arrange turned it on.
    Undo {
        revert_launch_at_login: bool,
    },
    /// Finish the tour (`apply_launch_at_login` is `Some` when Skip committed the Arrange choice;
    /// `start_tiling` is `true` when first-run/resumed Skip starts tiling without arranging).
    Finish {
        apply_launch_at_login: Option<bool>,
        start_tiling: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct View {
    pub step: Step,
    /// `1` when moving forward, `-1` when going back, `0` on initial paint.
    pub direction: i8,
    /// Position among the dotted steps.
    pub index: usize,
    pub count: usize,
    pub accessibility: PermissionControl,
    pub launch_at_login: bool,
    pub ready: bool,
    pub tiling: bool,
    pub can_go_back: bool,
    pub manual: bool,
}

#[derive(Clone, Debug)]
pub struct Flow {
    step: Step,
    min_step: Step,
    direction: i8,
    status: SetupState,
    /// Desired Launch at login on Arrange before `SMAppService` is touched; defaults to `true`
    /// on first-run (`!manual`) and to `status.launch_at_login` when re-running from Settings.
    want_launch_at_login: bool,
    /// Whether `Arrange & start` turned Launch at login on from `false`, so `Undo & restore`
    /// reverts it cleanly when backing out to Arrange.
    arranged_enabled_login: bool,
    /// Suppresses stale in-flight `tiling: true` snapshots between `Undo & restore` and the
    /// worker's pause update so an immediate `Skip` never bounces back to `Try it` paused.
    awaiting_pause: bool,
    asked_accessibility: bool,
    advance_due: bool,
    manual: bool,
}

impl Flow {
    pub fn new(start: Step, status: SetupState, manual: bool) -> Self {
        let step = if !manual && start == Step::Setup && status.accessibility {
            // Resuming after macOS Quit & Reopen once Accessibility is granted lands on the
            // arrangement, which is what starts tiling.
            Step::Arrange
        } else if start.position() > Step::Setup.position() && !status.accessibility {
            Step::Setup
        } else {
            start
        };
        Self {
            step,
            min_step: Step::Welcome,
            direction: 0,
            status,
            want_launch_at_login: if manual { status.launch_at_login } else { true },
            arranged_enabled_login: false,
            awaiting_pause: false,
            asked_accessibility: false,
            advance_due: false,
            manual,
        }
    }

    /// Opens directly on the Arrange preview when resuming from a post-skip pause (or Setup if
    /// Accessibility permission was removed in the meantime), without a Back step to Welcome.
    pub fn resumed_arrange(status: SetupState) -> Self {
        let step = if status.accessibility {
            Step::Arrange
        } else {
            Step::Setup
        };
        Self {
            step,
            min_step: step,
            direction: 0,
            status,
            want_launch_at_login: true,
            arranged_enabled_login: false,
            awaiting_pause: false,
            asked_accessibility: false,
            advance_due: false,
            manual: false,
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn manual(&self) -> bool {
        self.manual
    }

    pub fn clear_awaiting_pause(&mut self) {
        self.awaiting_pause = false;
    }

    pub fn view(&self) -> View {
        let accessibility = if self.status.accessibility {
            PermissionControl::Allowed {
                animated: self.asked_accessibility,
            }
        } else if self.asked_accessibility {
            PermissionControl::Waiting
        } else {
            PermissionControl::Allow
        };
        View {
            step: self.step,
            direction: self.direction,
            index: self.step.position(),
            count: Step::TOUR.len(),
            accessibility,
            launch_at_login: match self.step {
                Step::TryIt => self.status.launch_at_login,
                _ => self.want_launch_at_login,
            },
            ready: self.status.accessibility,
            tiling: self.status.tiling,
            // Try it goes back with Undo & restore, which also puts the windows back.
            can_go_back: matches!(self.step, Step::Setup | Step::Arrange)
                && self.step.position() > self.min_step.position(),
            manual: self.manual,
        }
    }

    fn go(&mut self, step: Step) {
        self.direction = if step.position() > self.step.position() {
            1
        } else {
            -1
        };
        self.advance_due = false;
        self.step = step;
    }

    fn step_back_to_setup(&mut self) {
        if self.min_step.position() > Step::Setup.position() {
            self.min_step = Step::Setup;
        }
        self.go(Step::Setup);
    }

    pub fn on(&mut self, input: Input) -> Effect {
        match input {
            Input::Continue => match self.step {
                Step::Welcome => {
                    self.go(Step::Setup);
                    Effect::None
                }
                Step::Setup if !self.status.accessibility => Effect::None,
                Step::Setup => {
                    self.go(Step::Arrange);
                    Effect::None
                }
                Step::Arrange if !self.status.accessibility => {
                    self.step_back_to_setup();
                    Effect::None
                }
                Step::Arrange => {
                    let launch_at_login = self.want_launch_at_login;
                    self.arranged_enabled_login = !self.status.launch_at_login && launch_at_login;
                    self.status.launch_at_login = launch_at_login;
                    self.awaiting_pause = false;
                    self.go(Step::TryIt);
                    Effect::Arrange { launch_at_login }
                }
                Step::TryIt => Effect::Finish {
                    apply_launch_at_login: None,
                    start_tiling: false,
                },
            },
            Input::Back => {
                if self.view().can_go_back {
                    self.go(Step::TOUR[self.step.position() - 1]);
                }
                Effect::None
            }
            Input::GrantAccessibility => {
                if self.step == Step::Setup && !self.status.accessibility {
                    self.asked_accessibility = true;
                    Effect::OpenAccessibility
                } else {
                    Effect::None
                }
            }
            // The permission step asks for one thing; Arrange stages Launch at login for
            // Arrange & start or Skip, and Try it toggles it live in one click.
            Input::ToggleLaunchAtLogin if self.step == Step::Arrange => {
                self.want_launch_at_login = !self.want_launch_at_login;
                Effect::None
            }
            Input::ToggleLaunchAtLogin if self.step == Step::TryIt => {
                let next = !self.status.launch_at_login;
                self.want_launch_at_login = next;
                self.status.launch_at_login = next;
                self.arranged_enabled_login = false;
                Effect::SetLaunchAtLogin(next)
            }
            Input::ToggleLaunchAtLogin => Effect::None,
            Input::Skip if self.step != Step::Arrange => Effect::None,
            Input::Skip if !self.status.accessibility => {
                self.step_back_to_setup();
                Effect::None
            }
            // With tiling already on there is still something to try; on first-run or resumed
            // Arrange, Skip starts tiling right where open windows already are instead of leaving
            // shortcuts dead behind a silent pause (#898). A manual tour run while paused leaves
            // tiling paused.
            Input::Skip if self.status.tiling => {
                let launch_at_login = self.want_launch_at_login;
                let changed = launch_at_login != self.status.launch_at_login;
                self.arranged_enabled_login = !self.status.launch_at_login && launch_at_login;
                self.status.launch_at_login = launch_at_login;
                self.go(Step::TryIt);
                if changed {
                    Effect::SetLaunchAtLogin(launch_at_login)
                } else {
                    Effect::None
                }
            }
            Input::Skip => Effect::Finish {
                apply_launch_at_login: Some(self.want_launch_at_login),
                start_tiling: !self.manual,
            },
            Input::Undo if self.step == Step::TryIt => {
                let revert_launch_at_login = std::mem::take(&mut self.arranged_enabled_login);
                if revert_launch_at_login {
                    self.status.launch_at_login = false;
                }
                self.status.tiling = false;
                self.awaiting_pause = true;
                self.go(Step::Arrange);
                Effect::Undo {
                    revert_launch_at_login,
                }
            }
            Input::Undo => Effect::None,
            Input::Status(mut next) => {
                if self.awaiting_pause {
                    if next.tiling {
                        next.tiling = false;
                    } else {
                        self.awaiting_pause = false;
                    }
                }
                let was_ready = self.status.accessibility;
                self.status = next;
                if self.step == Step::TryIt || (self.manual && self.step != Step::Arrange) {
                    self.want_launch_at_login = next.launch_at_login;
                }
                if self.step == Step::Arrange && !next.accessibility {
                    self.step_back_to_setup();
                } else if self.step == Step::Setup && !was_ready && next.accessibility {
                    self.advance_due = true;
                }
                // Only the permission step moves on by itself. Try it never does.
                if std::mem::take(&mut self.advance_due) && self.step == Step::Setup {
                    Effect::AdvanceSoon
                } else {
                    Effect::None
                }
            }
            Input::Dismiss => Effect::Finish {
                apply_launch_at_login: None,
                start_tiling: false,
            },
        }
    }
}

pub fn launch_step(accessibility_trusted: bool) -> Option<Step> {
    let support = spaceman::config::application_support_path("onboarding-complete")?;
    let directory = support.parent()?;
    launch_step_at(directory, accessibility_trusted)
}

pub fn record_step(step: Step) {
    if let Some(path) = spaceman::config::application_support_path("onboarding-step")
        && let Some(directory) = path.parent()
    {
        drop(record_step_at(directory, step));
    }
}

pub fn record_completion() {
    if let Some(path) = spaceman::config::application_support_path("onboarding-complete")
        && let Some(directory) = path.parent()
    {
        drop(record_completion_at(directory));
    }
}

/// Decides whether a launch opens into the setup tour, and at which step.
/// Existing trusted installs with no in-progress tour record completion silently
/// so unattended `spaceman-updater` restarts stay windowless.
pub(crate) fn launch_step_at(directory: &Path, accessibility_trusted: bool) -> Option<Step> {
    if completion_recorded_at(directory) || spaceman::config::paused_after_skip_at(directory) {
        return None;
    }
    let saved = saved_step_at(directory);
    if !accessibility_trusted || saved.is_some() {
        return Some(saved.unwrap_or(Step::Welcome));
    }
    drop(record_completion_at(directory));
    None
}

pub(crate) fn completion_recorded_at(directory: &Path) -> bool {
    directory.join("onboarding-complete").is_file()
}

pub(crate) fn saved_step_at(directory: &Path) -> Option<Step> {
    match fs::read_to_string(directory.join("onboarding-step"))
        .ok()?
        .trim()
    {
        "setup" => Some(Step::Setup),
        // `rules` (removed in 0.3.2) and `done` (0.3.4's last step) were both past the
        // Accessibility grant with tiling still held: they resume at the arrangement.
        "rules" | "done" | "arrange" | "try" => Some(Step::Arrange),
        _ => None,
    }
}

pub(crate) fn record_step_at(directory: &Path, step: Step) -> Result<(), String> {
    write_atomic_owner_only(&directory.join("onboarding-step"), step.key().as_bytes())
        .map_err(|error| error.to_string())
}

pub(crate) fn record_completion_at(directory: &Path) -> Result<(), String> {
    write_atomic_owner_only(&directory.join("onboarding-complete"), b"1\n")
        .map_err(|error| error.to_string())?;
    drop(fs::remove_file(directory.join("onboarding-step")));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(accessibility: bool, launch_at_login: bool, tiling: bool) -> SetupState {
        SetupState {
            accessibility,
            launch_at_login,
            tiling,
        }
    }

    #[test]
    fn resumed_arrange_falls_back_to_setup_when_accessibility_is_missing_at_open() {
        let mut flow = Flow::resumed_arrange(status(false, false, false));
        assert_eq!(flow.step(), Step::Setup);
        assert!(!flow.view().can_go_back);
        assert_eq!(flow.on(Input::Continue), Effect::None);
        assert_eq!(flow.step(), Step::Setup);

        // Granting Accessibility advances back onto Arrange, and Back stops at Setup (never Welcome).
        assert_eq!(
            flow.on(Input::Status(status(true, false, false))),
            Effect::AdvanceSoon
        );
        assert_eq!(flow.on(Input::Continue), Effect::None);
        assert_eq!(flow.step(), Step::Arrange);
        assert!(flow.view().can_go_back);
        assert_eq!(flow.on(Input::Back), Effect::None);
        assert_eq!(flow.step(), Step::Setup);
        assert!(!flow.view().can_go_back);
    }

    #[test]
    fn losing_accessibility_mid_arrange_steps_back_to_setup_and_blocks_arrange() {
        // Status poll notices revoked Accessibility while resumed Arrange is showing.
        let mut flow = Flow::resumed_arrange(status(true, false, false));
        assert_eq!(flow.step(), Step::Arrange);
        assert!(!flow.view().can_go_back);

        assert_eq!(
            flow.on(Input::Status(status(false, false, false))),
            Effect::None
        );
        assert_eq!(flow.step(), Step::Setup);
        assert_eq!(flow.view().direction, -1);
        assert!(!flow.view().can_go_back);
        assert_eq!(flow.on(Input::Continue), Effect::None);

        // Guard on Continue also steps back if Arrange is ever entered without Accessibility.
        let mut unguarded = Flow::resumed_arrange(status(true, false, false));
        unguarded.status.accessibility = false;
        assert_eq!(unguarded.on(Input::Continue), Effect::None);
        assert_eq!(unguarded.step(), Step::Setup);
        assert!(!unguarded.view().can_go_back);
    }

    #[test]
    fn manual_tour_undo_reverts_freshly_checked_launch_at_login() {
        let mut manual = Flow::new(Step::Welcome, status(true, false, true), true);
        manual.on(Input::Continue);
        manual.on(Input::Continue);
        assert_eq!(manual.step(), Step::Arrange);
        assert!(!manual.view().launch_at_login);

        // Checking Launch at login on manual Arrange then undoing on Try it reverts cleanly.
        assert_eq!(manual.on(Input::ToggleLaunchAtLogin), Effect::None);
        assert!(manual.view().launch_at_login);
        assert_eq!(
            manual.on(Input::Continue),
            Effect::Arrange {
                launch_at_login: true
            }
        );
        assert_eq!(
            manual.on(Input::Undo),
            Effect::Undo {
                revert_launch_at_login: true
            }
        );
        assert_eq!(manual.step(), Step::Arrange);
    }

    #[test]
    fn undo_clears_tiling_synchronously_and_ignores_stale_true_snapshot_before_skip() {
        let mut flow = Flow::new(
            Step::Arrange,
            SetupState {
                accessibility: true,
                tiling: false,
                launch_at_login: false,
            },
            false,
        );
        assert_eq!(
            flow.on(Input::Continue),
            Effect::Arrange {
                launch_at_login: true,
            }
        );
        assert_eq!(flow.step(), Step::TryIt);
        flow.on(Input::Status(SetupState {
            accessibility: true,
            tiling: true,
            launch_at_login: true,
        }));
        assert!(flow.view().tiling);

        assert_eq!(
            flow.on(Input::Undo),
            Effect::Undo {
                revert_launch_at_login: true,
            }
        );
        assert_eq!(flow.step(), Step::Arrange);
        assert!(!flow.view().tiling);

        // Stale in-flight snapshot carrying `tiling: true` must not re-set `view.tiling`.
        flow.on(Input::Status(SetupState {
            accessibility: true,
            tiling: true,
            launch_at_login: false,
        }));
        assert!(!flow.view().tiling);

        assert_eq!(
            flow.on(Input::Skip),
            Effect::Finish {
                apply_launch_at_login: Some(true),
                start_tiling: true,
            }
        );
    }

    #[test]
    fn manual_tour_skip_then_undo_reverts_launch_at_login() {
        let mut flow = Flow::new(
            Step::Arrange,
            SetupState {
                accessibility: true,
                tiling: true,
                launch_at_login: false,
            },
            true,
        );
        flow.on(Input::ToggleLaunchAtLogin);
        assert_eq!(flow.on(Input::Skip), Effect::SetLaunchAtLogin(true));
        assert_eq!(flow.step(), Step::TryIt);
        assert_eq!(
            flow.on(Input::Undo),
            Effect::Undo {
                revert_launch_at_login: true,
            }
        );
        assert_eq!(flow.step(), Step::Arrange);
    }
}
