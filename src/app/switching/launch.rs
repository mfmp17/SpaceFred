//! Workspace switch + app launch (`[[workspaces]] launch = "<bundle_id>"`).
//!
//! Pressing a workspace's shortcut (`Option+<ws>` or `spaceman ctl switch <ws>`) switches
//! immediately, focuses the configured app's window when one is already live on that
//! workspace, and otherwise launches the app when it has no live windows anywhere — debounced
//! per `(workspace, bundle_id)` and armed with a short-lived pending route so the arriving
//! window lands on that workspace even without a separate `[[rules]]` entry.

use super::super::commands::{CommandOrigin, WorkspaceFocusOutcome};
use super::*;

/// Suppresses repeat launch calls while an app is still starting up.
pub(in crate::app) const LAUNCH_DEBOUNCE: Duration = Duration::from_millis(1500);
/// How long a workspace-triggered launch routes the app's arriving initial window.
pub(in crate::app) const LAUNCH_ROUTE_TIMEOUT: Duration = Duration::from_secs(15);

pub(in crate::app) type CachedServerFrames = Option<Option<HashMap<u32, crate::Rect>>>;

#[derive(Clone, Debug)]
pub(in crate::app) struct PendingLaunch {
    pub(in crate::app) bundle_id: String,
    pub(in crate::app) workspace: WorkspaceId,
    pub(in crate::app) launched_at: Instant,
    pub(in crate::app) order: u64,
    pub(in crate::app) ghost_slot: Option<crate::SlotId>,
    pub(in crate::app) satisfied: bool,
    pub(in crate::app) claimant: Option<crate::PhysicalWindowId>,
}

#[cfg(test)]
impl PendingLaunch {
    pub(in crate::app) fn unreserved(
        bundle_id: impl Into<String>,
        workspace: WorkspaceId,
        launched_at: Instant,
    ) -> Self {
        Self {
            bundle_id: bundle_id.into(),
            workspace,
            launched_at,
            order: 0,
            ghost_slot: None,
            satisfied: false,
            claimant: None,
        }
    }
}

struct LaunchOutcome {
    focused_existing: bool,
    launched_any: bool,
    displaced_workspaces: Vec<WorkspaceId>,
}

pub(in crate::app) struct LaunchDisposition {
    pub(in crate::app) rules: crate::config::DispositionPatch,
    pub(in crate::app) target: Option<WorkspaceId>,
    pub(in crate::app) overrides_home: bool,
    pub(in crate::app) force_route: bool,
}

impl LaunchDisposition {
    pub(in crate::app) fn routed_target(&self, target: WorkspaceId) -> Option<WorkspaceId> {
        (self.overrides_home && self.target.is_some()).then_some(target)
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    pub(in crate::app) fn switch_workspace(
        &mut self,
        workspace: WorkspaceId,
        outputs: macos::DisplayOutputs,
        cancelled: &AtomicBool,
        origin: CommandOrigin,
    ) -> Result<CycleStatus, WorkerError> {
        let prior = self.active_always_on_choice();
        let workspace = self.resolve_switch_workspace(workspace, &outputs);
        let launch_bundles = self
            .config
            .workspace_launches(workspace.canonical())
            .to_vec();
        let focus_before = self.current_focus();
        let was_focused_on_workspace = focus_before
            .as_ref()
            .is_some_and(|window| self.workspaces.workspace_of_any(window) == Some(workspace));
        let saved_intent = self.workspaces.focus_intent(workspace);
        if !was_focused_on_workspace && !launch_bundles.is_empty() {
            let allow_parked = !self.is_visible(workspace, &outputs);
            let mut pre_switch_frames = None;
            let remembered = self
                .workspaces
                .preferred_float_focus(workspace)
                .or_else(|| self.workspaces.preferred_focus(workspace));
            let mut first_live = None;
            let mut remembered_is_launch = false;
            for bundle_id in &launch_bundles {
                let candidates = self.live_bundle_windows_on(
                    workspace,
                    bundle_id,
                    allow_parked,
                    &mut pre_switch_frames,
                );
                if first_live.is_none() {
                    first_live = candidates.first().cloned();
                }
                if remembered
                    .as_ref()
                    .is_some_and(|window| candidates.contains(window))
                {
                    remembered_is_launch = true;
                    break;
                }
            }
            if !remembered_is_launch && let Some(first) = first_live.as_ref() {
                self.workspaces.remember_focus(workspace, first);
            }
        }
        let mut status = match self.switch_with(
            workspace,
            outputs.clone(),
            cancelled,
            RepeatSwitch::CycleFocus,
            origin,
        ) {
            Ok(status) => status,
            Err(error) => {
                self.workspaces
                    .restore_focus_intent(workspace, saved_intent);
                return Err(error);
            }
        };
        let had_choice = self.focus.empty_choice().is_some();
        self.note_workspace_choice(workspace, &outputs, prior);
        let mut refresh_menu = self.focus.empty_choice().is_some() != had_choice;
        if !launch_bundles.is_empty() {
            let output = output_for(&self.workspaces, workspace, &outputs);
            let outcome = self.activate_or_launch_for_workspace(
                workspace,
                &launch_bundles,
                was_focused_on_workspace,
                focus_before.as_ref(),
                origin,
                &outputs,
            )?;
            if outcome.focused_existing {
                refresh_menu = true;
            }
            let mut displaced_changed = false;
            for old_ws in outcome.displaced_workspaces {
                let old_output = output_for(&self.workspaces, old_ws, &outputs);
                let old_canvas = self.layout_settings(old_output).canvas();
                if self.claim_and_sync_ghost_stage(old_ws, old_canvas) {
                    displaced_changed = true;
                    if self.is_visible(old_ws, &outputs)
                        && !self.workspaces.engine(old_ws).bound_windows().is_empty()
                    {
                        status.failed +=
                            self.layout_workspace(old_ws, old_output, cancelled).failed;
                    }
                }
            }
            let canvas = self.layout_settings(output).canvas();
            let stage_changed = self.claim_and_sync_ghost_stage(workspace, canvas);
            if stage_changed && !self.workspaces.engine(workspace).bound_windows().is_empty() {
                status.failed += self.layout_workspace(workspace, output, cancelled).failed;
            }
            if outcome.launched_any || stage_changed || displaced_changed {
                let visible = self.visible_workspaces(&outputs);
                status.ghost_displays = self.ghost_displays(&visible).into_boxed_slice();
                status.close_recheck =
                    [status.close_recheck, self.earliest_pending_launch_expiry()]
                        .into_iter()
                        .flatten()
                        .min();
            }
        }
        if refresh_menu {
            let visible = self.visible_workspaces(&outputs);
            status.menu = self.workspace_menu(&visible, &outputs).into_boxed_slice();
        }
        Ok(status)
    }

    fn activate_or_launch_for_workspace(
        &mut self,
        workspace: WorkspaceId,
        launch_bundles: &[String],
        was_focused_on_workspace: bool,
        focus_before: Option<&crate::PhysicalWindowId>,
        origin: CommandOrigin,
        outputs: &macos::DisplayOutputs,
    ) -> Result<LaunchOutcome, String> {
        let mut server_frames: CachedServerFrames = None;
        let mut live_launch_windows = Vec::new();
        let mut first_live_target = None;
        let mut launched_any = false;
        let mut displaced_workspaces = Vec::new();

        for bundle_id in launch_bundles {
            let live_on_workspace =
                self.live_bundle_windows_on(workspace, bundle_id, false, &mut server_frames);
            if !live_on_workspace.is_empty() {
                if self.bundle_holds_route(bundle_id) {
                    self.satisfy_pending_launch(bundle_id);
                }
                if first_live_target.is_none() {
                    first_live_target = live_on_workspace.first().cloned();
                }
                live_launch_windows.extend(live_on_workspace);
                continue;
            }
            if self.bundle_has_live_window(bundle_id, &mut server_frames) {
                continue;
            }
            let key = bundle_id.to_ascii_lowercase();
            let now = self.backend.now();
            if self.pending_launches.get(&key).is_some_and(|pending| {
                pending.workspace == workspace
                    && now.saturating_duration_since(pending.launched_at) < LAUNCH_DEBOUNCE
            }) {
                log_event!("switch launch debounced: {bundle_id} for workspace {workspace}");
                continue;
            }
            if self.backend.launch_application(bundle_id) {
                log_event!("switch launch: {bundle_id} for workspace {workspace}");
                let tiled = self.bundle_launches_tiled(bundle_id);
                let preserved = self
                    .pending_launches
                    .get(&key)
                    .filter(|pending| {
                        pending.workspace == workspace
                            && self.is_pending_launch_active(pending, now)
                    })
                    .map(|pending| (pending.order, pending.ghost_slot));
                let (order, ghost_slot) = match preserved {
                    Some((order, slot)) => (
                        order,
                        tiled.then(|| {
                            slot.unwrap_or_else(|| crate::runtime::ghost::ghost_slot_id(order))
                        }),
                    ),
                    None => {
                        let seq = self.alloc_launch_seq();
                        (
                            seq,
                            tiled.then(|| crate::runtime::ghost::ghost_slot_id(seq)),
                        )
                    }
                };
                if let Some(previous) = self.pending_launches.insert(
                    key,
                    PendingLaunch {
                        bundle_id: bundle_id.clone(),
                        workspace,
                        launched_at: now,
                        order,
                        ghost_slot,
                        satisfied: false,
                        claimant: None,
                    },
                ) && previous.workspace != workspace
                    && previous.ghost_slot.is_some()
                    && !displaced_workspaces.contains(&previous.workspace)
                {
                    displaced_workspaces.push(previous.workspace);
                }
                launched_any = true;
            }
        }

        let mut focused_existing = false;
        if let Some(target) = first_live_target {
            let current = self.current_focus();
            let already_on_launch = current
                .as_ref()
                .is_some_and(|window| live_launch_windows.contains(window));
            let repeat_stepped = was_focused_on_workspace && current.as_ref() != focus_before;
            if !already_on_launch && !repeat_stepped {
                let reported = self.backend.focused_window();
                if self.request_focus(&target, [reported]) {
                    if self.stays_on_screen(&target) {
                        self.note_requested_shown_focus(&target, workspace, outputs);
                    }
                    self.workspaces.remember_focus(workspace, &target);
                    self.focus.settle_fullscreen(workspace);
                    let output = output_for(&self.workspaces, workspace, outputs);
                    self.follow_pointer_for_workspace(
                        origin,
                        workspace,
                        output,
                        WorkspaceFocusOutcome::Focused(target),
                        outputs,
                    );
                    self.persist_workspace_state_if_changed()?;
                    focused_existing = true;
                }
            }
        }

        Ok(LaunchOutcome {
            focused_existing,
            launched_any,
            displaced_workspaces,
        })
    }

    fn active_pending_launch(&self, bundle_id: &str) -> Option<&PendingLaunch> {
        let pending = self.pending_launches.get(&bundle_id.to_ascii_lowercase())?;
        let now = self.backend.now();
        if pending.satisfied
            || now.saturating_duration_since(pending.launched_at) >= LAUNCH_ROUTE_TIMEOUT
            || !self.workspaces.is_enabled(pending.workspace)
            || !self
                .scope
                .manages_selector(self.workspaces.assignment(pending.workspace))
        {
            return None;
        }
        Some(pending)
    }

    /// The workspace a recent `launch` switch armed for `bundle_id`'s arriving initial window.
    pub(in crate::app) fn pending_launch_workspace(&self, bundle_id: &str) -> Option<WorkspaceId> {
        self.active_pending_launch(bundle_id)
            .map(|pending| pending.workspace)
    }

    /// Returns `bundle_id`'s active pending-launch claimant, clearing it if the window closed
    /// (absent from the app's snapshot and neither owned nor parked).
    pub(in crate::app) fn sync_pending_launch_claimant(
        &mut self,
        bundle_id: &str,
        windows: &[crate::ObservedWindow],
    ) -> Option<crate::PhysicalWindowId> {
        let claimant = self
            .active_pending_launch(bundle_id)
            .and_then(|pending| pending.claimant.clone())?;
        if !windows.iter().any(|window| window.id == claimant)
            && self.workspaces.workspace_of_any(&claimant).is_none()
            && !self.parked.contains_key(&claimant)
        {
            self.clear_pending_launch_claimant(bundle_id);
            return None;
        }
        Some(claimant)
    }

    /// Clears a pending launch's recorded claimant without satisfying the launch.
    pub(in crate::app) fn clear_pending_launch_claimant(&mut self, bundle_id: &str) {
        if let Some(pending) = self
            .pending_launches
            .get_mut(&bundle_id.to_ascii_lowercase())
        {
            pending.claimant = None;
        }
    }

    /// Clears any pending-launch claimant belonging to a terminated app when no longer owned or parked.
    pub(in crate::app) fn clear_pending_launch_claimant_for_app(
        &mut self,
        app: &crate::AppInstanceId,
    ) {
        for pending in self.pending_launches.values_mut() {
            if pending.claimant.as_ref().is_some_and(|window| {
                &window.app == app
                    && self.workspaces.workspace_of_any(window).is_none()
                    && !self.parked.contains_key(window)
            }) {
                pending.claimant = None;
            }
        }
    }

    /// Resolves a window's rule disposition against any active pending launch for `bundle_id`.
    pub(in crate::app) fn resolve_launch_disposition(
        &mut self,
        bundle_id: &str,
        window: &crate::ObservedWindow,
        app_owns_window: bool,
        app_owns_tiled: bool,
        app_launch_satisfied: bool,
        launch_claimant: &mut Option<crate::PhysicalWindowId>,
    ) -> LaunchDisposition {
        let is_claimant = launch_claimant.as_ref() == Some(&window.id);
        let target = (!app_launch_satisfied
            && launch_claimant.as_ref().is_none_or(|c| c == &window.id))
        .then(|| self.pending_launch_workspace(bundle_id))
        .flatten();
        let launch_patch = target.map_or(crate::config::DispositionPatch::NONE, |home| {
            crate::config::DispositionPatch {
                management: None,
                home: Some(home),
            }
        });
        let config_patch = self.config.patch(bundle_id, window);
        let overrides_home =
            (is_claimant || !app_owns_window || (!config_patch.floats() && !app_owns_tiled))
                && !config_patch.is_ignored()
                && !self.config.matches_title_route(bundle_id, window);
        if is_claimant && !overrides_home {
            self.clear_pending_launch_claimant(bundle_id);
            *launch_claimant = None;
        }
        let rules = if overrides_home {
            launch_patch.over(config_patch)
        } else {
            config_patch.over(launch_patch)
        };
        LaunchDisposition {
            rules,
            target,
            overrides_home,
            force_route: is_claimant && overrides_home,
        }
    }

    /// Records the window claiming `app`'s pending launch so a rolled-back park retries the same
    /// window on the next cycle instead of losing the route to a visible sibling.
    #[expect(
        clippy::too_many_arguments,
        reason = "tracks claimant handoff between freeze_window_affinities and route_before_reconcile"
    )]
    pub(in crate::app) fn note_pending_launch_window(
        &mut self,
        app: &crate::ObservedApplication,
        window: &crate::PhysicalWindowId,
        launch_target: Option<WorkspaceId>,
        routed_target: Option<WorkspaceId>,
        expected_target: Option<WorkspaceId>,
        claimed_affinity: bool,
        launch_claimant: &mut Option<crate::PhysicalWindowId>,
        launch_candidates: &mut Vec<(String, crate::PhysicalWindowId, WorkspaceId)>,
    ) -> bool {
        if launch_target.is_none() {
            return false;
        }
        if let Some(target) = routed_target
            && claimed_affinity
        {
            if let Some(pending) = self
                .pending_launches
                .get_mut(&app.bundle_id.to_ascii_lowercase())
                && !pending.satisfied
            {
                pending.claimant = Some(window.clone());
            }
            *launch_claimant = Some(window.clone());
            launch_candidates.push((app.bundle_id.clone(), window.clone(), target));
            return true;
        }
        if launch_claimant.is_none()
            && (claimed_affinity || self.workspaces.app_holds_route(&app.id))
        {
            if let Some(expected) = self.workspaces.workspace_of_any(window).or(expected_target) {
                launch_candidates.push((app.bundle_id.clone(), window.clone(), expected));
            }
            return true;
        }
        false
    }

    /// Marks `bundle_id`'s pending launch satisfied once a non-splash window claims it.
    pub(in crate::app) fn satisfy_pending_launch(&mut self, bundle_id: &str) {
        if let Some(pending) = self
            .pending_launches
            .get_mut(&bundle_id.to_ascii_lowercase())
        {
            pending.satisfied = true;
            pending.claimant = None;
            pending.ghost_slot = None;
        }
    }

    /// Marks pending launches satisfied once their claimant lands on the launch target (or, when
    /// unclaimed, their app holds a route), and drops expired entries.
    pub(in crate::app) fn settle_pending_launches(
        &mut self,
        launch_candidates: &[(String, crate::PhysicalWindowId, WorkspaceId)],
    ) {
        if self.pending_launches.is_empty() {
            return;
        }
        let now = self.backend.now();
        let keep_for = LAUNCH_ROUTE_TIMEOUT.max(LAUNCH_DEBOUNCE);
        let keys: Vec<String> = self.pending_launches.keys().cloned().collect();
        for key in keys {
            let (already_satisfied, claimant, target) = {
                let Some(pending) = self.pending_launches.get(&key) else {
                    continue;
                };
                (
                    pending.satisfied,
                    pending.claimant.clone(),
                    pending.workspace,
                )
            };
            let settled = if already_satisfied {
                true
            } else if let Some(claimant) = claimant {
                let expected = launch_candidates
                    .iter()
                    .find(|(bundle, win, _)| bundle.eq_ignore_ascii_case(&key) && win == &claimant)
                    .map_or(target, |(_, _, resolved)| *resolved);
                self.workspaces.workspace_of_any(&claimant) == Some(expected)
            } else {
                let claimant_failed = launch_candidates.iter().any(|(bundle, win, expected)| {
                    bundle.eq_ignore_ascii_case(&key)
                        && self.workspaces.workspace_of_any(win) != Some(*expected)
                });
                !claimant_failed && self.bundle_holds_route(&key)
            };
            let Some(pending) = self.pending_launches.get_mut(&key) else {
                continue;
            };
            if settled {
                pending.satisfied = true;
                pending.claimant = None;
                pending.ghost_slot = None;
            }
            let expired = if pending.satisfied {
                now.saturating_duration_since(pending.launched_at) >= LAUNCH_DEBOUNCE
            } else {
                now.saturating_duration_since(pending.launched_at) >= keep_for
            };
            if expired {
                self.pending_launches.remove(&key);
            }
        }
    }

    fn bundle_holds_route(&self, bundle_id: &str) -> bool {
        self.memory.bundles.iter().any(|(app, known)| {
            known.eq_ignore_ascii_case(bundle_id) && self.workspaces.app_holds_route(app)
        })
    }

    fn live_bundle_windows_on(
        &mut self,
        workspace: WorkspaceId,
        bundle_id: &str,
        allow_parked: bool,
        server_frames: &mut CachedServerFrames,
    ) -> Vec<crate::PhysicalWindowId> {
        if self.workspaces.windows(workspace).is_empty() {
            return Vec::new();
        }
        let candidates = if allow_parked {
            let mut windows = self.workspaces.windows(workspace);
            let onscreen = self.backend.onscreen_window_frames();
            windows.retain(|window| {
                let not_set_aside = onscreen
                    .as_ref()
                    .is_some_and(|frames| frames.contains_key(&window.window_id))
                    || !self.backend.confirms_set_aside(window);
                let reachable = !self.parked.contains_key(window)
                    || !matches!(
                        self.backend.frame(window),
                        Err(macos::WindowAccessError::Gone)
                    );
                not_set_aside && reachable
            });
            windows
        } else {
            self.shown_focus_candidates(workspace)
        };
        candidates
            .into_iter()
            .filter(|window| {
                self.window_matches_bundle(window, bundle_id)
                    && self.window_is_alive(window, server_frames)
            })
            .collect()
    }

    fn bundle_has_live_window(
        &mut self,
        bundle_id: &str,
        server_frames: &mut CachedServerFrames,
    ) -> bool {
        for other in WorkspaceId::all_slots() {
            if !self.workspaces.is_enabled(other) {
                continue;
            }
            for window in self.workspaces.windows(other) {
                if self.window_matches_bundle(&window, bundle_id)
                    && self.window_is_alive(&window, server_frames)
                {
                    return true;
                }
            }
        }
        let scratchpad = self.workspaces.scratchpad();
        for entry in scratchpad.entries() {
            if self.window_matches_bundle(&entry.window, bundle_id)
                && self.window_is_alive(&entry.window, server_frames)
            {
                return true;
            }
        }
        false
    }

    fn window_matches_bundle(&mut self, window: &crate::PhysicalWindowId, bundle_id: &str) -> bool {
        if let Some(known) = self.bundle_id(&window.app) {
            return known.eq_ignore_ascii_case(bundle_id);
        }
        let Some(probe) = self.backend.window_rule_probe(window) else {
            return false;
        };
        let matched = probe.bundle_id.eq_ignore_ascii_case(bundle_id);
        if !probe.bundle_id.is_empty() && probe.bundle_id != "unknown" {
            self.memory
                .bundles
                .entry(window.app.clone())
                .or_insert(probe.bundle_id);
        }
        matched
    }

    pub(in crate::app) fn window_is_alive(
        &mut self,
        window: &crate::PhysicalWindowId,
        server_frames: &mut CachedServerFrames,
    ) -> bool {
        let in_server = server_frames
            .get_or_insert_with(|| self.backend.window_server_frames())
            .as_ref()
            .map(|frames| frames.contains_key(&window.window_id));
        if in_server == Some(false) {
            return false;
        }
        if !self.backend.is_process_running(&window.app) && in_server != Some(true) {
            return false;
        }
        in_server.unwrap_or_else(|| {
            !matches!(
                self.backend.frame(window),
                Err(macos::WindowAccessError::Gone)
            )
        })
    }
}
