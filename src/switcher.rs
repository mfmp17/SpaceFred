//! `[labs] command_tab`: one `⌘Tab` switcher session, pure and platform-neutral like
//! [`crate::window_overlay`]. The agent feeds it Carbon's `⌘Tab` and `⌘⇧Tab` presses, the
//! passive key tap's `⌘` releases, the scoped HID tap's keys, a `⌘` reading each tick, and the
//! time; it answers with what to switch to and whether what the switcher shows changed.
//!
//! | Phase    | Shown        | Scoped key tap | Leaves when                                           |
//! | -------- | ------------ | -------------- | ----------------------------------------------------- |
//! | `Closed` | nothing      | off            | `⌘Tab`: `Armed` (`⌘` already up: a quick switch)      |
//! | `Armed`  | nothing      | off            | `⌘` up: quick switch; held 120 ms or a 2nd `Tab`: Open |
//! | `Open`   | the switcher | on             | `⌘` up: commit; `Esc`, a hold or a tap timeout: cancel |
//!
//! A quick tap never shows anything: it goes straight to the most recent window other than the
//! focused one, in one `switch-target`. While open, `Tab` / `⇧Tab` step through the apps most
//! recent first (each at its most recent window), `\`` / `⇧\`` through the selected app's
//! windows, `D` keeps only the current workspace's, `←/→` (`H`/`L`) move between workspaces,
//! `↓` (`J`) moves into the desk tray and then between one workspace's windows, `↑` (`K`) back
//! to the apps, `1`-`9` pick a workspace, `M` brings the window to the current workspace, `F`
//! floats or tiles it in place, `Q` quits its app and `⇧H` hides it. A pointer drop moves a
//! window to another workspace, or floats or tiles it, and the switcher stays open on it.

use std::time::{Duration, Instant};

use crate::{WorkspaceId, window_mru::SwitchWindowTarget};

/// How long `⌘` stays down after `⌘Tab` before the switcher shows.
pub const HOLD_TO_OPEN: Duration = Duration::from_millis(120);
/// A Carbon `Tab` this soon after the scoped tap's own is the same press.
const SAME_PRESS: Duration = Duration::from_millis(30);

/// A window the switcher can go to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Choice {
    pub workspace: WorkspaceId,
    pub target: SwitchWindowTarget,
    /// Its app, for `Q` and `⇧H`, and the app it groups under.
    pub bundle: Option<String>,
    /// Its window number: the selection follows it when a move or float changes its target.
    pub window: u32,
}

/// What one session chooses from, read once as it starts.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Choices {
    /// Managed windows, most recently focused first, then the ones never focused.
    pub windows: Vec<Choice>,
    /// The focused window, in `windows`, while its workspace shows.
    pub active: Option<usize>,
    /// The workspaces in the switcher's order, display by display.
    pub workspaces: Vec<WorkspaceId>,
    /// The workspace the user is on: what `D` keeps and where `M` brings a window.
    pub current: Option<WorkspaceId>,
    /// The workspaces on screen, one per display: only their windows float or tile.
    pub shown: Vec<WorkspaceId>,
}

/// What the switcher points at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Selection {
    /// A window, by its place in [`Choices::windows`].
    Window(usize),
    /// A workspace with no window to go to.
    Workspace(WorkspaceId),
}

/// Which half of the switcher the keyboard is in: the app row, or the desk tray below it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Zone {
    #[default]
    Apps,
    Desks,
}

/// One app in the switcher's row, by bundle ID (a window without one is its own app).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppGroup {
    pub bundle: Option<String>,
    /// Its windows by their place in [`Choices::windows`], most recent first.
    pub windows: Vec<usize>,
}

/// A key the scoped tap heard while the switcher is open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitcherKey {
    Tab {
        backward: bool,
    },
    Escape,
    /// `\`` / `⇧\``: the selected app's next (or previous) window.
    Grave {
        backward: bool,
    },
    /// `D`: only the current workspace's windows, or every window again.
    ThisDesk,
    /// `F`: float the selected window in place, or tile it again.
    Float,
    Left,
    Right,
    Up,
    Down,
    /// `1`-`9`.
    Workspace(u8),
    /// `M`: bring the window to the current workspace.
    Bring,
    /// `Q`: quit the window's app.
    Quit,
    /// `⇧H`: hide the window's app.
    Hide,
}

/// What the agent does for the user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SwitcherCommand {
    /// Show `workspace` and focus `target` on it (or its entry window) in one step.
    Switch {
        workspace: WorkspaceId,
        target: Option<SwitchWindowTarget>,
    },
    /// Move `target` from `workspace` to `to` and focus it there.
    Bring {
        workspace: WorkspaceId,
        target: SwitchWindowTarget,
        to: WorkspaceId,
    },
    /// Put `target` on `to` (its own workspace too), floating (`Some(true)`), tiled
    /// (`Some(false)`) or as it is, without switching: the switcher stays open on it.
    Place {
        workspace: WorkspaceId,
        target: SwitchWindowTarget,
        to: WorkspaceId,
        float: Option<bool>,
    },
    /// Quit the app with this bundle ID.
    Quit(String),
    /// Hide the app with this bundle ID.
    Hide(String),
}

/// What one input did.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Outcome {
    pub command: Option<SwitcherCommand>,
    /// What the switcher shows changed: it opened, closed, or its selection moved.
    pub changed: bool,
}

impl Outcome {
    const fn changed() -> Self {
        Self {
            command: None,
            changed: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Closed,
    Armed { since: Instant },
    Open,
}

/// One `⌘Tab` session at a time.
#[derive(Debug)]
pub struct Switcher {
    phase: Phase,
    choices: Choices,
    selection: Option<Selection>,
    /// `D` is on: only the current workspace's windows.
    current_only: bool,
    zone: Zone,
    /// The scoped tap's last `Tab`, to drop Carbon's report of the same press.
    tap_tab_at: Option<Instant>,
}

impl Default for Switcher {
    fn default() -> Self {
        Self {
            phase: Phase::Closed,
            choices: Choices::default(),
            selection: None,
            current_only: false,
            zone: Zone::Apps,
            tap_tab_at: None,
        }
    }
}

impl Switcher {
    /// The switcher shows, and the scoped key tap must be on.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open)
    }

    /// A session is under way, shown or not.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Closed)
    }

    #[must_use]
    pub const fn selection(&self) -> Option<Selection> {
        self.selection
    }

    #[must_use]
    pub const fn choices(&self) -> &Choices {
        &self.choices
    }

    #[must_use]
    pub const fn current_only(&self) -> bool {
        self.current_only
    }

    #[must_use]
    pub const fn zone(&self) -> Zone {
        self.zone
    }

    /// The apps on show, in the order their most recent window was focused, each with its
    /// windows most recent first.
    #[must_use]
    pub fn apps(&self) -> Vec<AppGroup> {
        let mut apps: Vec<AppGroup> = Vec::new();
        for index in self.visible() {
            let bundle = &self.choices.windows[index].bundle;
            match apps
                .iter_mut()
                .find(|app| bundle.is_some() && app.bundle == *bundle)
            {
                Some(app) => app.windows.push(index),
                None => apps.push(AppGroup {
                    bundle: bundle.clone(),
                    windows: vec![index],
                }),
            }
        }
        apps
    }

    /// Where the selection goes: its workspace and window.
    #[must_use]
    pub fn selected(&self) -> Option<(WorkspaceId, Option<SwitchWindowTarget>)> {
        match self.selection? {
            Selection::Window(index) => {
                let choice = self.choices.windows.get(index)?;
                Some((choice.workspace, Some(choice.target)))
            }
            Selection::Workspace(workspace) => Some((workspace, None)),
        }
    }

    /// Carbon delivered `⌘Tab` (`backward`: `⌘⇧Tab`). `command_held` is `⌘` as read now: up
    /// already means its release arrived first, so the press was a quick tap. `choices` is read
    /// only when the press starts a session.
    pub fn press(
        &mut self,
        now: Instant,
        backward: bool,
        command_held: bool,
        choices: impl FnOnce() -> Choices,
    ) -> Outcome {
        match self.phase {
            Phase::Closed => {
                self.choices = choices();
                self.current_only = false;
                self.tap_tab_at = None;
                self.selection = self.first(backward);
                if !command_held {
                    return self.commit();
                }
                self.phase = Phase::Armed { since: now };
                Outcome::default()
            }
            Phase::Armed { .. } => {
                self.phase = Phase::Open;
                self.step(backward);
                Outcome::changed()
            }
            Phase::Open => {
                let same_press = self
                    .tap_tab_at
                    .is_some_and(|at| now.saturating_duration_since(at) < SAME_PRESS);
                if same_press {
                    return Outcome::default();
                }
                self.step(backward);
                Outcome::changed()
            }
        }
    }

    /// A key the scoped tap swallowed. Only an open switcher has keys.
    pub fn key(&mut self, now: Instant, key: SwitcherKey) -> Outcome {
        if !self.is_open() {
            return Outcome::default();
        }
        match key {
            SwitcherKey::Tab { backward } => {
                self.tap_tab_at = Some(now);
                self.step(backward);
            }
            SwitcherKey::Escape => return self.cancel(),
            SwitcherKey::Grave { backward } => {
                self.zone = Zone::Apps;
                self.step_app_window(backward);
            }
            SwitcherKey::ThisDesk => {
                self.current_only = !self.current_only && self.choices.current.is_some();
                let kept = match self.selection {
                    Some(Selection::Window(index)) => self.visible().contains(&index),
                    _ => false,
                };
                if !kept {
                    self.selection = self.first(false);
                }
            }
            SwitcherKey::Float => {
                let shown = |choice: &&Choice| self.choices.shown.contains(&choice.workspace);
                let command =
                    self.selected_window()
                        .filter(shown)
                        .map(|choice| SwitcherCommand::Place {
                            workspace: choice.workspace,
                            target: choice.target,
                            to: choice.workspace,
                            float: Some(!matches!(choice.target, SwitchWindowTarget::Window(_))),
                        });
                return Outcome {
                    command,
                    changed: false,
                };
            }
            SwitcherKey::Left => self.step_workspace(true),
            SwitcherKey::Right => self.step_workspace(false),
            SwitcherKey::Up if self.zone == Zone::Desks => self.zone = Zone::Apps,
            SwitcherKey::Up => return Outcome::default(),
            SwitcherKey::Down if self.zone == Zone::Apps => self.zone = Zone::Desks,
            SwitcherKey::Down => self.step_in_workspace(false),
            SwitcherKey::Workspace(number) => {
                let anchor = self.selected_workspace().or(self.choices.current);
                let order = self.order();
                let preferred = anchor
                    .and_then(|ws| ws.with_number(number))
                    .filter(|ws| order.contains(ws))
                    .or_else(|| order.iter().copied().find(|ws| ws.number() == Some(number)));
                match preferred {
                    Some(workspace) => self.select_workspace(workspace),
                    None => return Outcome::default(),
                }
            }
            SwitcherKey::Bring => {
                let command = self.bring_command();
                let closed = self.close();
                return Outcome { command, ..closed };
            }
            SwitcherKey::Quit | SwitcherKey::Hide => {
                let bundle = self
                    .selected_window()
                    .and_then(|choice| choice.bundle.clone());
                let command = bundle.map(|bundle| match key {
                    SwitcherKey::Quit => SwitcherCommand::Quit(bundle),
                    _ => SwitcherCommand::Hide(bundle),
                });
                return Outcome {
                    command,
                    changed: false,
                };
            }
        }
        Outcome::changed()
    }

    /// `⌘` came up (the key tap's report, or the tick's reading): go where the selection is.
    pub fn command_up(&mut self) -> Outcome {
        if self.is_active() {
            self.commit()
        } else {
            Outcome::default()
        }
    }

    /// One main-thread tick: opens a held session once [`HOLD_TO_OPEN`] passes, and commits one
    /// whose `⌘` release the key tap missed.
    pub fn tick(&mut self, now: Instant, command_held: bool) -> Outcome {
        match self.phase {
            Phase::Closed => Outcome::default(),
            _ if !command_held => self.commit(),
            Phase::Armed { since } if now.saturating_duration_since(since) >= HOLD_TO_OPEN => {
                self.phase = Phase::Open;
                Outcome::changed()
            }
            Phase::Armed { .. } | Phase::Open => Outcome::default(),
        }
    }

    /// Pointer hovered a tile, floating chip or workspace card while open: updates selection
    /// so releasing `⌘` commits the hovered item and subsequent `Tab` steps from it.
    pub fn hover(&mut self, workspace: WorkspaceId, target: Option<SwitchWindowTarget>) -> Outcome {
        if !self.is_open() {
            return Outcome::default();
        }
        let next =
            match target {
                Some(target) => {
                    let Some(index) = self.choices.windows.iter().position(|choice| {
                        choice.workspace == workspace && choice.target == target
                    }) else {
                        return Outcome::default();
                    };
                    Selection::Window(index)
                }
                None => Selection::Workspace(workspace),
            };
        if self.selection == Some(next) {
            return Outcome::default();
        }
        self.selection = Some(next);
        Outcome::changed()
    }

    /// Pointer clicked a tile, floating chip or workspace card while open: closes the switcher
    /// and switches directly to that target.
    pub fn click(&mut self, workspace: WorkspaceId, target: Option<SwitchWindowTarget>) -> Outcome {
        if !self.is_open() {
            return Outcome::default();
        }
        let closed = self.close();
        Outcome {
            command: Some(SwitcherCommand::Switch { workspace, target }),
            ..closed
        }
    }

    /// A pointer drop while open: `target` goes to `to`, floating, tiled or as it is, and stays
    /// selected there. The switcher stays open.
    pub fn place(
        &mut self,
        workspace: WorkspaceId,
        target: SwitchWindowTarget,
        to: WorkspaceId,
        float: Option<bool>,
    ) -> Outcome {
        if !self.is_open() {
            return Outcome::default();
        }
        if let Some(index) = self
            .choices
            .windows
            .iter()
            .position(|choice| choice.workspace == workspace && choice.target == target)
        {
            self.selection = Some(Selection::Window(index));
        }
        self.zone = Zone::Desks;
        Outcome {
            command: Some(SwitcherCommand::Place {
                workspace,
                target,
                to,
                float,
            }),
            changed: true,
        }
    }

    /// Ends the session without switching: `Esc`, a hold on the hotkeys, tiling stopping, or
    /// macOS turning a tap off.
    pub fn cancel(&mut self) -> Outcome {
        if self.is_active() {
            self.close()
        } else {
            Outcome::default()
        }
    }

    /// The worker's newer snapshot while a session runs: the same window stays selected.
    pub fn refresh(&mut self, choices: Choices) -> Outcome {
        if !self.is_active() {
            return Outcome::default();
        }
        let choices = in_session_order(&self.choices.windows, choices);
        if choices == self.choices {
            return Outcome::default();
        }
        let selected = self.selected();
        let followed = self.selected_window().map(|choice| choice.window);
        self.choices = choices;
        let by_number = followed.filter(|&window| window != 0).and_then(|window| {
            self.choices
                .windows
                .iter()
                .position(|choice| choice.window == window)
        });
        self.selection = match (by_number, selected) {
            (Some(index), _) => Some(Selection::Window(index)),
            (None, Some((workspace, Some(target)))) => self
                .choices
                .windows
                .iter()
                .position(|choice| choice.workspace == workspace && choice.target == target)
                .map(Selection::Window),
            (None, Some((workspace, None))) => Some(Selection::Workspace(workspace)),
            (None, None) => None,
        }
        .or_else(|| self.first(false));
        Outcome {
            command: None,
            changed: self.is_open(),
        }
    }

    fn commit(&mut self) -> Outcome {
        let command = self
            .selected()
            .map(|(workspace, target)| SwitcherCommand::Switch { workspace, target });
        let closed = self.close();
        Outcome { command, ..closed }
    }

    fn close(&mut self) -> Outcome {
        let was_open = self.is_open();
        *self = Self::default();
        Outcome {
            command: None,
            changed: was_open,
        }
    }

    /// The windows on show, most recent first.
    fn visible(&self) -> Vec<usize> {
        let current = self.choices.current;
        (0..self.choices.windows.len())
            .filter(|&index| {
                !self.current_only || Some(self.choices.windows[index].workspace) == current
            })
            .collect()
    }

    /// Where a session starts: the most recent window other than the focused one (so a quick
    /// tap goes back and forth between the last two), or going backward the least recent app's
    /// most recent window.
    fn first(&self, backward: bool) -> Option<Selection> {
        let others = |index: &usize| Some(*index) != self.choices.active;
        let index = if backward {
            self.apps()
                .iter()
                .rev()
                .find_map(|app| app.windows.iter().copied().find(others))
        } else {
            self.visible().into_iter().find(others)
        };
        index.map(Selection::Window)
    }

    /// `Tab` / `⇧Tab`: the next (or previous) app, at its most recent window.
    fn step(&mut self, backward: bool) {
        self.zone = Zone::Apps;
        let apps = self.apps();
        if apps.is_empty() {
            return;
        }
        let at = match self.selection {
            Some(Selection::Window(index)) => {
                apps.iter().position(|app| app.windows.contains(&index))
            }
            _ => None,
        };
        let len = apps.len();
        let next = match (at, backward) {
            (Some(at), false) => (at + 1) % len,
            (Some(at), true) => (at + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        self.selection = Some(Selection::Window(apps[next].windows[0]));
    }

    /// `\`` / `⇧\``: the selected app's next (or previous) window, most recent first.
    fn step_app_window(&mut self, backward: bool) {
        let Some(Selection::Window(index)) = self.selection else {
            self.selection = self.first(backward);
            return;
        };
        let Some(app) = self
            .apps()
            .into_iter()
            .find(|app| app.windows.contains(&index))
        else {
            return;
        };
        self.step_among(&app.windows, backward);
    }

    fn selected_window(&self) -> Option<&Choice> {
        match self.selection? {
            Selection::Window(index) => self.choices.windows.get(index),
            Selection::Workspace(_) => None,
        }
    }

    fn step_among(&mut self, among: &[usize], backward: bool) {
        if among.is_empty() {
            return;
        }
        let at = match self.selection {
            Some(Selection::Window(index)) => among.iter().position(|&known| known == index),
            _ => None,
        };
        let len = among.len();
        let next = match (at, backward) {
            (Some(at), false) => (at + 1) % len,
            (Some(at), true) => (at + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        self.selection = Some(Selection::Window(among[next]));
    }

    /// Every workspace in order, with any a window names but the layout did not list after.
    fn order(&self) -> Vec<WorkspaceId> {
        let mut order = self.choices.workspaces.clone();
        for choice in &self.choices.windows {
            if !order.contains(&choice.workspace) {
                order.push(choice.workspace);
            }
        }
        order
    }

    fn selected_workspace(&self) -> Option<WorkspaceId> {
        self.selected()
            .map(|(workspace, _)| workspace)
            .or(self.choices.current)
    }

    fn step_workspace(&mut self, backward: bool) {
        self.zone = Zone::Desks;
        let order = self.order();
        if order.is_empty() {
            return;
        }
        let len = order.len();
        let at = self
            .selected_workspace()
            .and_then(|workspace| order.iter().position(|&known| known == workspace));
        let next = match (at, backward) {
            (Some(at), false) => (at + 1) % len,
            (Some(at), true) => (at + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        self.select_workspace(order[next]);
    }

    /// Selects `workspace`'s most recent window, or the workspace itself when it has none.
    fn select_workspace(&mut self, workspace: WorkspaceId) {
        self.zone = Zone::Desks;
        if self.choices.current != Some(workspace) {
            self.current_only = false;
        }
        let first = self
            .visible()
            .into_iter()
            .find(|&index| self.choices.windows[index].workspace == workspace);
        self.selection = Some(first.map_or(Selection::Workspace(workspace), Selection::Window));
    }

    fn step_in_workspace(&mut self, backward: bool) {
        let Some(workspace) = self.selected_workspace() else {
            return;
        };
        let among: Vec<usize> = self
            .visible()
            .into_iter()
            .filter(|&index| self.choices.windows[index].workspace == workspace)
            .collect();
        self.step_among(&among, backward);
    }

    fn bring_command(&self) -> Option<SwitcherCommand> {
        let Some(Selection::Window(index)) = self.selection else {
            return None;
        };
        let choice = self.choices.windows.get(index)?;
        let to = self.choices.current?;
        Some(if choice.workspace == to {
            SwitcherCommand::Switch {
                workspace: to,
                target: Some(choice.target),
            }
        } else {
            SwitcherCommand::Bring {
                workspace: choice.workspace,
                target: choice.target,
                to,
            }
        })
    }
}

/// `fresh` with its windows in the order `before` had them (new ones after, as they come), so
/// the app row never reshuffles under the pointer while a session runs; its focused window
/// follows.
fn in_session_order(before: &[Choice], mut fresh: Choices) -> Choices {
    let active = fresh
        .active
        .and_then(|index| fresh.windows.get(index))
        .map(|choice| (choice.workspace, choice.target));
    let place = |choice: &Choice| {
        before
            .iter()
            .position(|known| choice.window != 0 && known.window == choice.window)
            .unwrap_or(usize::MAX)
    };
    fresh.windows.sort_by_key(place);
    fresh.active = active.and_then(|(workspace, target)| {
        fresh
            .windows
            .iter()
            .position(|choice| choice.workspace == workspace && choice.target == target)
    });
    fresh
}

#[cfg(test)]
mod tests;
