//! Windows released after a settled omission while the window server still showed them. An app
//! can drop a live window from its Accessibility snapshot past [`OMISSION_SETTLE`] and list it
//! again under the same ID; adopted as new each time, it would split its app's tile again. Back
//! that way, a released tile floats in place until observed steadily, then tiles; a released
//! manual float floats by hand again. A record ends when the window settles anywhere else, its
//! app terminates, or the window server stops listing it.

use super::*;
use crate::workspace::{FloatCause, Residency};

pub(in crate::app) struct SettledOmission {
    /// Whether the window was a manual float (Toggle Float) when it was released.
    manual_float: bool,
    /// Whether that manual float was pinned by hand.
    pinned: bool,
    /// The workspace it floats on in place while it waits to be observed steadily.
    held_on: Option<WorkspaceId>,
    /// When a snapshot listed it again with no omission since.
    relisted_since: Option<Instant>,
}

/// Whether `record` still waits to be observed steadily, scheduling a wake for when it will be.
fn waits(record: &mut SettledOmission, now: Instant, recheck: &mut Option<Instant>) -> bool {
    let steady_at = *record.relisted_since.get_or_insert(now) + OMISSION_SETTLE;
    if now >= steady_at {
        return false;
    }
    *recheck = Some(recheck.map_or(steady_at, |other| other.min(steady_at)));
    true
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Remembers `window`, released this cycle after a settled omission while on screen.
    pub(super) fn note_settled_omission(
        &mut self,
        window: &crate::PhysicalWindowId,
        manual_float: bool,
        pinned: bool,
    ) {
        self.settled_omissions
            .entry(window.clone())
            .or_insert(SettledOmission {
                manual_float,
                pinned,
                held_on: None,
                relisted_since: None,
            });
    }

    /// Drops records of windows that settled elsewhere, closed, or whose app exited, and
    /// restarts the steady wait of a window omitted again. A held float the user moved or
    /// pinned stays where they put it, floating by hand.
    pub(super) fn sweep_settled_omissions(
        &mut self,
        observation: &crate::NativeObservation,
        server_snapshot: Option<&HashMap<u32, crate::Rect>>,
    ) {
        let mut taken_by_hand = Vec::new();
        let workspaces = &self.workspaces;
        self.settled_omissions.retain(|window, record| {
            if server_snapshot.is_some_and(|frames| !frames.contains_key(&window.window_id)) {
                return false;
            }
            match workspaces.residency(window) {
                None => record.held_on = None,
                Some(Residency::Floating {
                    workspace,
                    cause: FloatCause::Automatic,
                    pin,
                }) if record.held_on.is_some() => {
                    if record.held_on != Some(workspace) || pin.by_hand {
                        taken_by_hand.push((window.clone(), workspace));
                        return false;
                    }
                }
                Some(_) => return false,
            }
            for application in &observation.applications {
                if application.app_id() != &window.app {
                    continue;
                }
                match application {
                    crate::AppObservation::Terminated { .. } => return false,
                    crate::AppObservation::Complete { windows, .. } => {
                        if !windows.iter().any(|observed| observed.id == *window) {
                            record.relisted_since = None;
                        }
                    }
                    crate::AppObservation::Unavailable { .. } => {}
                }
            }
            true
        });
        for (window, workspace) in taken_by_hand {
            self.workspaces.float(window, workspace, FloatCause::Manual);
        }
    }

    /// Floats `window`, a released tile about to tile beside its app's tile again, where it is
    /// on the workspace showing it until it is observed steadily. A tile rule or a released
    /// tile's own return (a Desktop Space round trip, a set-aside tile) decides instead.
    pub(super) fn float_relisted_in_place(
        &mut self,
        window: &crate::ObservedWindow,
        tile_rule: bool,
        app_owns_tiled: bool,
        visible: &[ResolvedWorkspace],
        recheck: &mut Option<Instant>,
    ) -> Option<FrozenWindowAffinity> {
        let record = self.settled_omissions.get(&window.id)?;
        if record.manual_float {
            return None;
        }
        if tile_rule || !app_owns_tiled || self.is_released_tile(&window.id) {
            self.settled_omissions.remove(&window.id);
            return None;
        }
        let workspace = visible
            .iter()
            .find(|resolved| resolved.screen.contains_center(window.frame))?
            .workspace;
        let now = self.backend.now();
        let record = self.settled_omissions.get_mut(&window.id)?;
        if !waits(record, now, recheck) {
            self.settled_omissions.remove(&window.id);
            return None;
        }
        record.held_on = Some(workspace);
        log_event!(
            "{:?} listed again after a settled omission; floating it in place on workspace {} until steady",
            window.id,
            workspace
        );
        self.workspaces
            .float(window.id.clone(), workspace, FloatCause::Automatic);
        Some(FrozenWindowAffinity::Floating)
    }

    /// Whether `window` keeps floating in place: held on its workspace, not yet observed
    /// steadily there. Its wait restarts while that workspace is hidden.
    pub(super) fn keeps_relisted_float(
        &mut self,
        window: &crate::PhysicalWindowId,
        visible: &[ResolvedWorkspace],
        recheck: &mut Option<Instant>,
    ) -> bool {
        let now = self.backend.now();
        let Some(record) = self.settled_omissions.get_mut(window) else {
            return false;
        };
        let Some(held_on) = record.held_on else {
            return false;
        };
        if !visible.iter().any(|resolved| resolved.workspace == held_on) {
            record.relisted_since = None;
            return true;
        }
        if waits(record, now, recheck) {
            return true;
        }
        self.settled_omissions.remove(window);
        false
    }

    /// For `window`, a manual float released after a settled omission and now listed again:
    /// whether it was pinned by hand, so it floats again with that pin. Consumes the record.
    pub(super) fn revive_manual_float(&mut self, window: &crate::PhysicalWindowId) -> Option<bool> {
        if !self
            .settled_omissions
            .get(window)
            .is_some_and(|record| record.manual_float)
        {
            return None;
        }
        self.settled_omissions
            .remove(window)
            .map(|record| record.pinned)
    }
}
