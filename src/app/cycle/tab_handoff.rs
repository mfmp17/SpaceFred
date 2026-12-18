//! A native-tab switch caught mid-handoff under a route-every-window rule (#706).
//!
//! Routing runs before any display is reconciled, so a rule that routes every new window
//! decides on one snapshot. An incoming native tab can show up at its tile's frame while the
//! outgoing tab is still listed, or before focus reaches it. That snapshot can't prove a
//! replacement yet, and routing it would send the tab to the rule's workspace and retire
//! its tile. Such a window is held instead, its app left unreconciled, for a bounded settle;
//! a window still unexplained after that is routed as new.

use super::*;

/// How long an incoming tab at its tile's frame may wait for the evidence of a replacement.
pub(in crate::app) const TAB_HANDOFF_SETTLE: Duration = Duration::from_secs(1);

/// Per-cycle record of exact windows held mid-handoff so `tab_handoffs`
/// retains only windows that actually entered a hold this cycle.
#[derive(Default)]
pub(super) struct HandoffHolds {
    pub(super) windows: HashSet<crate::PhysicalWindowId>,
    pub(super) recheck: Option<Instant>,
}

impl HandoffHolds {
    pub(super) fn record(
        &mut self,
        window: &crate::PhysicalWindowId,
        deadline: Instant,
    ) -> super::affinity::FrozenWindowAffinity {
        self.windows.insert(window.clone());
        self.recheck = Some(self.recheck.map_or(deadline, |at| at.min(deadline)));
        super::affinity::FrozenWindowAffinity::Ignored
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Whether `window` was held mid-handoff and its settle window has now
    /// expired, so a frame-matched single-slot replacement can proceed even if
    /// `AXFocusedWindow` stayed lagged (#718/#763).
    pub(super) fn tab_handoff_settled(&self, window: &crate::PhysicalWindowId) -> bool {
        self.tab_handoffs
            .get(window)
            .is_some_and(|since| self.backend.now() >= *since + TAB_HANDOFF_SETTLE)
    }

    /// When `window`, unbound and at the frame of one of its app's tiles on the visible
    /// workspace it opened over, is held mid-handoff: the deadline its hold ends.
    pub(super) fn hold_tab_handoff(
        &mut self,
        window: &crate::ObservedWindow,
        focused: Option<&crate::PhysicalWindowId>,
        windows: &[crate::ObservedWindow],
        visible: &[ResolvedWorkspace],
    ) -> Option<Instant> {
        if !self.has_positive_tab_evidence(&window.id, focused) {
            return None;
        }
        let resolved = visible
            .iter()
            .find(|resolved| resolved.screen.contains_center(window.frame))?;
        let pending = self
            .workspaces
            .engine(resolved.workspace)
            .native_tab_handoff_pending(&self.layout_settings(resolved.output), window, windows);
        if !pending {
            return None;
        }
        self.begin_tab_handoff_hold(&window.id, resolved.workspace)
    }

    /// Holds an unbound window of a non-routed app when it sits at one of its
    /// app's tiles mid-handoff (#763): either focus has not yet reached
    /// `window`, or the outgoing tile's window is already omitted/ordered out.
    /// Does not delay a genuinely new focused window opened on top of an
    /// on-screen sibling tile.
    pub(super) fn hold_non_routed_tab_handoff(
        &mut self,
        window: &crate::ObservedWindow,
        focused: Option<&crate::PhysicalWindowId>,
        windows: &[crate::ObservedWindow],
        visible: &[ResolvedWorkspace],
        onscreen: &mut Option<Option<HashMap<u32, crate::Rect>>>,
    ) -> Option<Instant> {
        let resolved = visible
            .iter()
            .find(|resolved| resolved.screen.contains_center(window.frame))?;
        let outgoing = self
            .workspaces
            .engine(resolved.workspace)
            .native_tab_handoff_target(&self.layout_settings(resolved.output), window, windows)?;
        let outgoing_listed = windows.iter().any(|other| other.id == outgoing);
        if outgoing_listed {
            // While the outgoing window is still on screen in WindowServer,
            // another window at the same frame is a newly opened sibling, not
            // an ordered-out native tab mid-handoff.
            let frames = onscreen.get_or_insert_with(|| self.backend.onscreen_window_frames());
            if frames
                .as_ref()
                .is_none_or(|frames| frames.contains_key(&outgoing.window_id))
            {
                return None;
            }
        } else if focused == Some(&window.id) {
            // Focus is already on the incoming tab and the outgoing tab is gone:
            // reconciliation can replace the slot immediately without waiting.
            return None;
        }
        self.begin_tab_handoff_hold(&window.id, resolved.workspace)
    }

    fn begin_tab_handoff_hold(
        &mut self,
        window: &crate::PhysicalWindowId,
        workspace: WorkspaceId,
    ) -> Option<Instant> {
        let now = self.backend.now();
        let since = *self.tab_handoffs.entry(window.clone()).or_insert_with(|| {
            log_event!(
                "hold {:?}: a native tab mid-handoff at workspace {}'s tile",
                window,
                workspace
            );
            now
        });
        let deadline = since + TAB_HANDOFF_SETTLE;
        (now < deadline).then_some(deadline)
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Before `app`'s window affinities freeze: the app's own "Move Tab to New Window" (#756).
    ///
    /// An AppKit tab group moves the detached tab's own window out, still keyed, and shows its
    /// next tab's window in place. That window is held as a handoff at the tile's frame, but the
    /// outgoing window never leaves the list. Once the settle runs out with the tile's window
    /// still listed there and focused, the held window is the group: it takes over the tile, and
    /// the window that left it is the new one, returned with its route's workspace. A genuinely
    /// new window there takes focus, so it still routes as new.
    pub(super) fn claim_app_detached_tab(
        &mut self,
        app: &crate::ObservedApplication,
        focused: Option<&crate::PhysicalWindowId>,
        windows: &[crate::ObservedWindow],
        visible: &[ResolvedWorkspace],
    ) -> Option<(crate::PhysicalWindowId, WorkspaceId)> {
        let focused = focused?;
        let source = windows.iter().find(|window| &window.id == focused)?;
        let owner = self.workspaces.workspace_of(&source.id)?;
        let resolved = visible.iter().find(|resolved| {
            resolved.workspace == owner && resolved.screen.contains_center(source.frame)
        })?;
        if !self.config.routes_every_window(&app.bundle_id, source) {
            return None;
        }
        let target = self
            .config
            .patch(&app.bundle_id, source)
            .home
            .filter(|target| *target != owner)?;
        let settings = self.layout_settings(resolved.output);
        let now = self.backend.now();
        let engine = self.workspaces.engine(owner);
        let remaining = windows.iter().find(|window| {
            window.id != source.id
                && self
                    .tab_handoffs
                    .get(&window.id)
                    .is_some_and(|since| now >= *since + TAB_HANDOFF_SETTLE)
                && self.workspaces.residency(&window.id).is_none()
                && window
                    .frame
                    .approximately_equals(source.frame, settings.frame_tolerance)
                && engine.native_tab_handoff_pending(&settings, window, windows)
        })?;
        let remaining = remaining.id.clone();
        if !self.hand_slot_to(&source.id, &remaining) {
            return None;
        }
        self.tab_handoffs.remove(&remaining);
        log_event!(
            "app detached {:?} from its tab group: {remaining:?} keeps workspace {owner}'s tile; \
             routing it to workspace {target}",
            source.id
        );
        Some((source.id.clone(), target))
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Whether `window` is a previously tiled window waiting to return from native fullscreen
    /// (#884), a macOS Desktop Space round trip (#826), or a `⌘M`/`⌘H` set-aside (#668).
    pub(super) fn is_released_tile(&self, window: &crate::PhysicalWindowId) -> bool {
        self.fullscreen_home(window).is_some()
            || self
                .space_transition
                .departed_layouts
                .contains_window(window)
            || self.released_set_aside_tiles.contains(window)
    }

    /// Whether an unowned window should default to floating under `settings.float_new_windows`.
    /// Sits strictly below explicit `[[rules]]`, recalled relaunch placements, setup tour targets,
    /// saved Desktop Space round trips (#826), released set-aside tiles (#668), and native
    /// fullscreen returns (#884).
    pub(super) fn should_default_float(
        &self,
        window: &crate::PhysicalWindowId,
        rule_management: Option<crate::config::Management>,
        already_floating: bool,
        has_recall: bool,
    ) -> bool {
        self.config.float_new_windows()
            && self.workspaces.residency(window).is_none()
            && rule_management.is_none()
            && !already_floating
            && !has_recall
            && self.arranged_target(window).is_none()
            && !self.is_released_tile(window)
    }

    /// Gives an already-tiled app's native-tab switches a chance to replace or reserve a slot
    /// before `settings.float_new_windows` floats an unbound window (#905).
    #[expect(
        clippy::too_many_arguments,
        reason = "shares per-cycle handoff caches and deferred-float tracking"
    )]
    pub(super) fn defer_default_float_for_tab(
        &mut self,
        app: &crate::ObservedApplication,
        window: &crate::ObservedWindow,
        route_home: Option<WorkspaceId>,
        focused: Option<&crate::PhysicalWindowId>,
        windows: &[crate::ObservedWindow],
        visible: &[ResolvedWorkspace],
        onscreen: &mut Option<Option<HashMap<u32, crate::Rect>>>,
        holds: &mut HandoffHolds,
        deferred: &mut HashSet<crate::PhysicalWindowId>,
    ) -> Option<super::affinity::FrozenWindowAffinity> {
        let routes_all =
            route_home.is_some() && self.config.routes_every_window(&app.bundle_id, window);
        if routes_all {
            if self.replaces_native_tab(&app.bundle_id, window, focused, windows, visible) {
                return Some(super::affinity::FrozenWindowAffinity::CurrentDisplay);
            }
            if let Some(deadline) = self.hold_tab_handoff(window, focused, windows, visible) {
                return Some(holds.record(&window.id, deadline));
            }
            return None;
        }
        if let Some(resolved) = visible
            .iter()
            .find(|resolved| resolved.screen.contains_center(window.frame))
        {
            let has_missing_or_unresolved = self
                .workspaces
                .engine(resolved.workspace)
                .model()
                .workspace
                .slots
                .iter()
                .any(|slot| {
                    slot.identity_window().app == app.id
                        && slot
                            .bound_window()
                            .is_none_or(|bound| !windows.iter().any(|obs| obs.id == *bound))
                });
            if has_missing_or_unresolved {
                deferred.insert(window.id.clone());
                return Some(super::affinity::FrozenWindowAffinity::CurrentDisplay);
            }
        }
        let deadline =
            self.hold_non_routed_tab_handoff(window, focused, windows, visible, onscreen)?;
        Some(holds.record(&window.id, deadline))
    }

    /// Turns any `deferred_default_floats` candidate that reconciliation emitted as a brand-new
    /// `WindowInserted` (neither replacing a slot nor reserved as `Unresolved`) into a manual
    /// float before layout writes run (#905).
    pub(super) fn float_inserted_deferred(
        &mut self,
        workspace: WorkspaceId,
        decisions: &[Decision],
        deferred: &HashSet<crate::PhysicalWindowId>,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
    ) -> HashSet<crate::PhysicalWindowId> {
        let mut floated = HashSet::new();
        for decision in decisions {
            match decision {
                Decision::WindowRemoved { window, .. }
                    if !self.parked.contains_key(window)
                        && !self.released_set_aside_tiles.contains(window)
                        && server_frames
                            .is_some_and(|frames| frames.contains_key(&window.window_id))
                        && self.backend.confirms_set_aside(window) =>
                {
                    self.released_set_aside_tiles.insert(window.clone());
                }
                Decision::WindowInserted { window, .. } if deferred.contains(window) => {
                    self.forget_window(workspace, window);
                    self.workspaces.float(
                        window.clone(),
                        workspace,
                        crate::workspace::FloatCause::Manual,
                    );
                    self.note_placement(window, crate::journal::PlacementSource::Active, workspace);
                    log_event!(
                        "adopt deferred floating {:?} -> workspace {}",
                        window,
                        workspace
                    );
                    floated.insert(window.clone());
                }
                _ => {}
            }
        }
        floated
    }

    pub(super) fn replaces_native_tab(
        &mut self,
        bundle_id: &str,
        window: &crate::ObservedWindow,
        focused: Option<&crate::PhysicalWindowId>,
        windows: &[crate::ObservedWindow],
        visible: &[ResolvedWorkspace],
    ) -> bool {
        if !self.has_positive_tab_evidence(&window.id, focused) {
            return false;
        }
        if focused != Some(&window.id) && !self.tab_handoff_settled(&window.id) {
            return false;
        }
        let Some(resolved) = visible
            .iter()
            .find(|resolved| resolved.screen.contains_center(window.frame))
        else {
            return false;
        };
        // The app's windows that workspace's reconciliation would see as new. It never sees
        // an ignored window, so an ignored one left open on this display must not make the
        // incoming tab look ambiguous (#598).
        let unbound: Vec<_> = windows
            .iter()
            .filter(|other| {
                resolved.screen.contains_center(other.frame)
                    && self.workspaces.workspace_of_any(&other.id).is_none()
                    && !self.config.patch(bundle_id, other).is_ignored()
            })
            .map(|other| other.id.clone())
            .collect();
        self.workspaces
            .engine(resolved.workspace)
            .replaces_native_tab(
                &self.layout_settings(resolved.output),
                windows,
                &unbound,
                focused,
            )
    }
}
