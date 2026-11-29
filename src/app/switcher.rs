//! The Desk Switcher's worker side: the cross-workspace window history
//! ([`crate::window_mru`]) kept on accepted focus, and the title-free
//! [`UiSwitcherSnapshot`] rebuilt after every worker command, so `⌘Tab` can draw and commit
//! without a round trip to the worker. Bundle IDs, slot keys, window numbers and preview
//! rects only: never a title, a document path or a native handle.

use super::*;
use crate::window_mru::{MruEntry, SwitchWindowTarget, WindowIdentity};

/// Everything the Desk Switcher draws, as of the worker's last command.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UiSwitcherSnapshot {
    /// The most recently focused managed window, while its workspace is on screen.
    pub active: Option<UiSwitcherWindow>,
    /// Managed windows across every workspace, most recently focused first.
    pub recent: Vec<UiSwitcherWindow>,
    /// Each display's row of workspaces, as the Workspace HUD lists them.
    pub displays: Vec<UiSwitcherDisplay>,
}

impl UiSwitcherSnapshot {
    /// Where a quick `⌘Tab` goes: the most recent window other than the active one.
    #[must_use]
    pub fn previous_target(&self) -> Option<&UiSwitcherWindow> {
        self.recent
            .iter()
            .find(|window| Some(*window) != self.active.as_ref())
    }
}

/// What the `⌘Tab` switcher shows now, published as it opens, moves and closes, for the switcher
/// panel to draw.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UiSwitcherState {
    pub open: bool,
    /// Where letting go of `⌘` goes.
    pub selected: Option<UiSwitcherSelection>,
    /// The grave key's filter is on: only the current workspace's windows.
    pub current_only: bool,
    /// The snapshot the session chooses from.
    pub snapshot: UiSwitcherSnapshot,
}

/// A workspace and, unless it has none, the window on it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiSwitcherSelection {
    pub workspace: WorkspaceId,
    pub target: Option<SwitchWindowTarget>,
}

/// One window the switcher can commit to with `switch-target`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSwitcherWindow {
    pub workspace: WorkspaceId,
    pub target: SwitchWindowTarget,
    pub bundle: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSwitcherDisplay {
    /// The display's ID, as `DisplayOutput::id` gives it.
    pub id: String,
    pub visible: Option<WorkspaceId>,
    pub portrait: bool,
    pub workspaces: Vec<UiSwitcherWorkspace>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSwitcherWorkspace {
    pub workspace: WorkspaceId,
    pub fullscreen: bool,
    /// The Workspace HUD's tiles, in its order and preview space.
    pub tiles: Vec<UiSwitcherTile>,
    /// The workspace's floats, one chip each.
    pub floating: Vec<UiSwitcherFloat>,
    /// The best rank of any window here: how recently the workspace was used.
    pub rank: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSwitcherTile {
    pub tile: UiHudTile,
    /// Its place in [`UiSwitcherSnapshot::recent`], 0 being the most recent.
    pub rank: Option<usize>,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSwitcherFloat {
    pub window_id: u32,
    pub bundle: Option<String>,
    pub rank: Option<usize>,
    pub active: bool,
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// `window` took focus the runtime accepts (a report nothing holds back, or a focus
    /// Spaceman gave it): it leads the history. Unmanaged windows and hidden Scratchpad
    /// windows are not in it.
    pub(super) fn note_mru_focus(&mut self, window: &crate::PhysicalWindowId) {
        if let Some(entry) = self.mru_entry_for(window) {
            self.focus.mru_mut().touch(entry);
        }
    }

    /// What `window` is now: a tile's slot or a float, or nothing.
    fn mru_entry_for(&self, window: &crate::PhysicalWindowId) -> Option<MruEntry> {
        if let Some(workspace) = self.workspaces.workspace_of(window) {
            let slot = self
                .workspaces
                .engine(workspace)
                .model()
                .workspace
                .slots
                .iter()
                .find(|slot| slot.identity_window() == window)?
                .id;
            return Some(MruEntry {
                identity: WindowIdentity::Tile { workspace, slot },
                workspace,
                window: window.clone(),
            });
        }
        let workspace = self.workspaces.floating_workspace_of(window)?;
        Some(MruEntry {
            identity: WindowIdentity::Float(window.clone()),
            workspace,
            window: window.clone(),
        })
    }

    /// Brings the history up to the model: a slot keeps its place across a native-tab
    /// replacement, a window that moved or floated keeps its place under its new identity,
    /// and closed, retired and hidden Scratchpad windows leave.
    pub(super) fn reconcile_mru(&mut self) {
        let mut mru = std::mem::take(self.focus.mru_mut());
        mru.retain_resolved(|entry| self.resolve_mru_entry(entry));
        *self.focus.mru_mut() = mru;
    }

    fn resolve_mru_entry(&self, entry: &MruEntry) -> Option<MruEntry> {
        match &entry.identity {
            WindowIdentity::Tile { workspace, slot } => {
                if let Some(slot) = self.workspaces.engine(*workspace).model().slot(*slot) {
                    let window = slot.bound_window().unwrap_or(&entry.window).clone();
                    return Some(MruEntry {
                        window,
                        ..entry.clone()
                    });
                }
            }
            WindowIdentity::Float(window) => {
                if let Some(workspace) = self.workspaces.floating_workspace_of(window) {
                    return Some(MruEntry {
                        workspace,
                        ..entry.clone()
                    });
                }
            }
        }
        self.mru_entry_for(&entry.window)
    }

    /// The window `target` names on `workspace`, if it is there.
    pub(super) fn switch_target_window(
        &self,
        workspace: WorkspaceId,
        target: SwitchWindowTarget,
    ) -> Option<crate::PhysicalWindowId> {
        match target {
            SwitchWindowTarget::Slot(slot) => self
                .workspaces
                .engine(workspace)
                .model()
                .slot(slot)?
                .bound_window()
                .cloned(),
            SwitchWindowTarget::Window(window_id) => self
                .workspaces
                .windows(workspace)
                .into_iter()
                .find(|window| window.window_id == window_id),
        }
    }

    /// The `⌘Tab` switcher's `M`: moves the window `target` names on `workspace` to `to`,
    /// then shows `to` with it focused.
    pub(super) fn switcher_bring(
        &mut self,
        workspace: WorkspaceId,
        target: SwitchWindowTarget,
        to: WorkspaceId,
        outputs: macos::DisplayOutputs,
        cancelled: &AtomicBool,
        origin: super::commands::CommandOrigin,
    ) -> Result<CycleStatus, String> {
        let window = self
            .switch_target_window(workspace, target)
            .ok_or_else(|| format!("Workspace {workspace} has no {target}"))?;
        let window_id = window.window_id;
        self.move_window(window, to, outputs.clone(), cancelled)?;
        let target = Some(SwitchWindowTarget::Window(window_id));
        self.switch_target(to, target, outputs, cancelled, origin)
    }

    /// The Desk Switcher's snapshot: the history and every display's workspace cards.
    pub(super) fn switcher_snapshot(&self, outputs: &macos::DisplayOutputs) -> UiSwitcherSnapshot {
        let mru = self.focus.mru();
        let visible = self.visible_workspaces(outputs);
        let front = mru.front().filter(|entry| {
            visible
                .iter()
                .any(|resolved| resolved.workspace == entry.workspace)
        });
        let active = front.map(|entry| &entry.identity);
        let displays = self
            .hud_for(WorkspaceId::ONE, UiHudKind::Workspace, None, outputs)
            .displays
            .into_iter()
            .map(|display| UiSwitcherDisplay {
                workspaces: display
                    .workspaces
                    .into_iter()
                    .map(|layout| self.switcher_workspace(layout, active))
                    .collect(),
                id: display.id,
                visible: display.visible,
                portrait: display.portrait,
            })
            .collect();
        UiSwitcherSnapshot {
            active: front.map(|entry| self.switcher_window(entry)),
            recent: mru
                .entries()
                .map(|entry| self.switcher_window(entry))
                .collect(),
            displays,
        }
    }

    fn switcher_window(&self, entry: &MruEntry) -> UiSwitcherWindow {
        UiSwitcherWindow {
            workspace: entry.workspace,
            target: entry.identity.target(),
            bundle: self.bundle_id(&entry.window.app).map(str::to_owned),
        }
    }

    fn switcher_workspace(
        &self,
        layout: UiHudWorkspace,
        active: Option<&WindowIdentity>,
    ) -> UiSwitcherWorkspace {
        let mru = self.focus.mru();
        let workspace = layout.workspace;
        let tiles: Vec<_> = layout
            .tiles
            .into_iter()
            .map(|tile| {
                let identity = WindowIdentity::Tile {
                    workspace,
                    slot: crate::SlotId(tile.key),
                };
                UiSwitcherTile {
                    rank: mru.rank(&identity),
                    active: active == Some(&identity),
                    tile,
                }
            })
            .collect();
        let mut floats: Vec<_> = self
            .workspaces
            .floating_entries()
            .filter(|(_, owner)| *owner == workspace)
            .map(|(window, _)| window.clone())
            .collect();
        floats.sort();
        floats.truncate(HUD_MAX_FLOATING);
        let floating: Vec<_> = floats
            .into_iter()
            .map(|window| {
                let identity = WindowIdentity::Float(window.clone());
                UiSwitcherFloat {
                    window_id: window.window_id,
                    bundle: self.bundle_id(&window.app).map(str::to_owned),
                    rank: mru.rank(&identity),
                    active: active == Some(&identity),
                }
            })
            .collect();
        let rank = tiles
            .iter()
            .map(|tile| tile.rank)
            .chain(floating.iter().map(|float| float.rank))
            .flatten()
            .min();
        UiSwitcherWorkspace {
            workspace,
            fullscreen: layout.fullscreen,
            tiles,
            floating,
            rank,
        }
    }
}
