//! #894 workspace-switch, rollback, and display-move modal rescue transitions.

use super::*;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Switches to `workspace` via focus-follow for an off-screen modal dialog, rescuing the
    /// dialog onto screen and keeping focus on it if it lands on screen and accepts focus.
    pub(in crate::app) fn switch_for_offscreen_modal(
        &mut self,
        workspace: WorkspaceId,
        outputs: macos::DisplayOutputs,
        cancelled: &AtomicBool,
        dialog: crate::PhysicalWindowId,
    ) -> Result<CycleStatus, WorkerError> {
        self.switch_impl(
            workspace,
            outputs,
            cancelled,
            super::super::switching::RepeatSwitch::KeepFocus,
            super::super::commands::CommandOrigin::Passive,
            Some(dialog),
        )
    }

    /// Rescues off-screen modals for apps whose windows were restored during a workspace switch
    /// (plus an explicit off-screen modal follow target, if any), returning `(rescued_ids, failed)`.
    pub(in crate::app) fn rescue_switch_modals(
        &mut self,
        parked_outgoing: &[crate::PhysicalWindowId],
        restored: &[crate::PhysicalWindowId],
        live_incoming: &[crate::PhysicalWindowId],
        offscreen_modal: Option<&crate::PhysicalWindowId>,
        output: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> (HashSet<u32>, usize) {
        self.prune_parked_app_dialogs(Some(outputs));
        for parked in parked_outgoing {
            self.clear_recently_restored_if_hidden(&parked.app, outputs);
        }
        let mut rescue_apps = HashMap::new();
        for window in restored {
            if live_incoming.contains(window) && !self.backend.confirms_set_aside(window) {
                rescue_apps.entry(window.app.clone()).or_insert(output);
                self.note_restored_app(window.app.clone(), output);
            }
        }
        let dialog_has_live_parent = offscreen_modal.is_some_and(|dialog| {
            live_incoming.iter().any(|live| {
                live.app == dialog.app
                    && !self.stays_on_screen(live)
                    && !self.backend.confirms_set_aside(live)
            })
        });
        if let Some(dialog) = offscreen_modal
            && dialog_has_live_parent
        {
            rescue_apps.entry(dialog.app.clone()).or_insert(output);
            self.note_restored_app(dialog.app.clone(), output);
        }
        let mut attempted = HashSet::new();
        let mut confirmed = HashSet::new();
        if !rescue_apps.is_empty() {
            self.prune_parked_app_dialogs(Some(outputs));
            self.clear_departure_guard_for_returning_apps(&rescue_apps);
        }
        let mut failed = if rescue_apps.is_empty() {
            0
        } else {
            self.rescue_offscreen_app_windows_inner(
                &rescue_apps,
                outputs,
                &mut attempted,
                Some(&mut confirmed),
                None,
                DepartureFilter::Strict,
            )
        };
        // If `rescue_offscreen_app_windows_inner` did not attempt the explicit follow target
        // (parent closed/set aside during reveal, or skipped by `parked_app_dialogs`), validate
        // and rescue the focused dialog itself onto `output` without adding `dialog.app` to
        // `recently_restored_apps` or touching any sibling windows parked on other workspaces.
        if let Some(dialog) = offscreen_modal
            && !attempted.contains(&dialog.window_id)
        {
            let (on_screen, err) = self.rescue_single_offscreen_dialog(dialog, output, outputs);
            if on_screen {
                confirmed.insert(dialog.window_id);
            }
            failed += err;
        }
        (confirmed, failed)
    }

    /// Validates and rescues a single explicit off-screen `dialog` onto `target_display` without
    /// modifying `recently_restored_apps` or touching sibling windows of `dialog.app`.
    /// Returns `(confirmed_on_screen, failed)`.
    fn rescue_single_offscreen_dialog(
        &mut self,
        dialog: &crate::PhysicalWindowId,
        target_display: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> (bool, usize) {
        let Some((frame, layer)) = self.backend.modal_window_frame(dialog) else {
            return (false, 0);
        };
        let target_display = Self::connected_display_for(target_display, outputs);
        match self.backend.is_rescuable_offscreen_window(dialog) {
            Ok(true) => {}
            Ok(false) => return (false, 0),
            Err(_) => return (false, 1),
        }
        if self.config.has_ignore_rules() {
            match self.stale_window_ignored(dialog, frame) {
                Some(false) => {}
                Some(true) => return (false, 0),
                None => return (false, 1),
            }
        }
        let screens = outputs.screens();
        if screens.iter().any(|s| s.contains_center(frame)) {
            return (false, 0);
        }
        if !Self::is_offscreen_modal_geometry(frame, &screens, target_display) {
            return (false, 0);
        }
        let target = crate::geometry::center_on(frame, target_display);
        let outcome = self.backend.set_position(dialog, target);
        log_event!(
            "rescue off-screen dialog {:?} (layer {}) from {:?} to {:?} ({:?})",
            dialog,
            layer,
            frame,
            target,
            outcome
        );
        match outcome {
            macos::ApplyOutcome::Applied | macos::ApplyOutcome::Constrained => (true, 0),
            macos::ApplyOutcome::Gone => (false, 0),
            macos::ApplyOutcome::Unavailable | macos::ApplyOutcome::Deferred => (false, 1),
        }
    }

    /// Keeps focus on a rescued off-screen modal dialog when it was confirmed rescued onto screen
    /// (or is a live, rescuable, on-screen dialog for a non-set-aside app on `workspace`) and
    /// accepts `focus_window`.
    pub(in crate::app) fn preserve_rescued_dialog_focus(
        &mut self,
        dialog: Option<crate::PhysicalWindowId>,
        rescued_dialogs: &HashSet<u32>,
        live_incoming: &[crate::PhysicalWindowId],
        workspace: WorkspaceId,
        outputs: &macos::DisplayOutputs,
    ) -> Option<super::super::commands::WorkspaceFocusOutcome> {
        let dialog = dialog?;
        let confirmed_rescued = rescued_dialogs.contains(&dialog.window_id);
        let on_screen = if confirmed_rescued {
            true
        } else {
            let target_output = output_for(&self.workspaces, workspace, outputs);
            let mut server_frames = None;
            let mut has_live_parent = false;
            for live in live_incoming {
                if live.app == dialog.app
                    && self.is_visible_unhidden_window_cached(live, None, &mut server_frames)
                    && (!self.stays_on_screen(live)
                        || self.pinned_window_display_cached(
                            live,
                            workspace,
                            None,
                            &mut server_frames,
                            outputs,
                        ) == target_output)
                {
                    has_live_parent = true;
                    break;
                }
            }
            if !has_live_parent {
                return None;
            }
            let target_screen = outputs
                .displays()
                .iter()
                .zip(outputs.screens())
                .find(|(out, _)| out.frame == target_output)
                .map_or(target_output, |(_, screen)| screen);
            let (frame, _) = self.backend.modal_window_frame(&dialog)?;
            if !target_screen.contains_center(frame) && !target_output.contains_center(frame) {
                return None;
            }
            if self.backend.is_rescuable_offscreen_window(&dialog) != Ok(true) {
                return None;
            }
            if self.config.has_ignore_rules()
                && self.stale_window_ignored(&dialog, frame) != Some(false)
            {
                return None;
            }
            true
        };
        if !on_screen || !self.backend.focus_window(&dialog) {
            return None;
        }
        self.focus.end_request();
        self.clear_suppressed_focus();
        self.focus.note_shown_focus(dialog.clone(), workspace);
        self.focus.settle_fullscreen(workspace);
        Some(super::super::commands::WorkspaceFocusOutcome::Focused(
            dialog,
        ))
    }

    /// Rescues any off-screen modal dialog belonging to `windows` (or an explicit
    /// `offscreen_modal` follow target, rescued standalone when its app is not in `windows`) that
    /// may be blocking parent restoration during a rolled-back switch or workspace move, then
    /// reconciles `recently_restored_apps` so rolled-back apps do not linger.
    pub(in crate::app) fn rescue_blocking_modals(
        &mut self,
        windows: &[crate::PhysicalWindowId],
        required_in: Option<&[crate::PhysicalWindowId]>,
        exclude: &[crate::PhysicalWindowId],
        offscreen_modal: Option<&crate::PhysicalWindowId>,
        output: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) {
        let mut rescue_apps = HashMap::new();
        let mut eligible_windows = HashSet::new();
        for window in windows {
            if required_in.is_none_or(|allowed| allowed.contains(window))
                && !exclude.contains(window)
                && !self.inaccessible_since.contains_key(window)
                && !self.backend.confirms_set_aside(window)
            {
                rescue_apps.entry(window.app.clone()).or_insert(output);
                eligible_windows.insert(window.clone());
            }
        }
        let mut attempted = HashSet::new();
        let mut failed_ids = HashSet::new();
        if !rescue_apps.is_empty() {
            // `rollback_switch` calls `guard_reported_focus()` just before this runs; bypass
            // `DepartureGuard` for this rollback while keeping unrelated parked siblings' dialogs
            // untouched via `eligible_windows`.
            let _ = self.rescue_offscreen_app_windows_inner(
                &rescue_apps,
                outputs,
                &mut attempted,
                None,
                Some(&mut failed_ids),
                DepartureFilter::BlockingRollback {
                    eligible_parents: &eligible_windows,
                    explicit_modal: offscreen_modal,
                },
            );
        }
        if let Some(dialog) = offscreen_modal
            && !attempted.contains(&dialog.window_id)
            && !rescue_apps.contains_key(&dialog.app)
        {
            let (_, err) = self.rescue_single_offscreen_dialog(dialog, output, outputs);
            if err > 0 {
                failed_ids.insert(dialog.window_id);
            }
        }
        if let Some(guarded) = self.focus.guarded_window().cloned()
            && failed_ids.contains(&guarded.window_id)
            && self.workspaces.workspace_of_any(&guarded).is_none()
            && !self.workspaces.scratchpad().contains(&guarded)
            && self
                .parked_app_dialogs
                .get(&guarded.window_id)
                .is_none_or(|parent| {
                    eligible_windows.contains(parent) || offscreen_modal == Some(&guarded)
                })
        {
            self.focus.mark_modal_rescue_pending();
        }
        for app in rescue_apps.keys() {
            self.clear_recently_restored_if_hidden(app, outputs);
        }
        if let Some(dialog) = offscreen_modal {
            self.clear_recently_restored_if_hidden(&dialog.app, outputs);
        }
    }

    /// Reconciles `recently_restored_apps` and rescues off-screen modals after
    /// `move_workspace_to_display` commits its new display visibility. Reconciles existing
    /// entries first so newly unparked `restored_source` apps are not clobbered by a sibling
    /// on `moved_ws`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn reconcile_moved_workspace_modals(
        &mut self,
        restored_source: &[crate::PhysicalWindowId],
        restored_moved_floating: &[crate::PhysicalWindowId],
        parked_displaced: &[crate::PhysicalWindowId],
        moved_ws: WorkspaceId,
        source_output: crate::Rect,
        target_output: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> usize {
        self.prune_parked_app_dialogs(Some(outputs));
        for window in parked_displaced {
            self.clear_recently_restored_if_hidden(&window.app, outputs);
        }
        for window in self.workspaces.windows(moved_ws) {
            self.clear_recently_restored_if_hidden(&window.app, outputs);
        }
        let shown_on_moved: Vec<_> = self
            .workspaces
            .scratchpad()
            .entries()
            .iter()
            .filter(|entry| entry.shown_on == Some(moved_ws))
            .map(|entry| entry.window.app.clone())
            .collect();
        for app in shown_on_moved {
            self.clear_recently_restored_if_hidden(&app, outputs);
        }
        let mut rescue_apps = HashMap::new();
        for window in restored_source {
            if !self.backend.confirms_set_aside(window) {
                self.note_restored_app(window.app.clone(), source_output);
                rescue_apps
                    .entry(window.app.clone())
                    .or_insert(source_output);
            }
        }
        for window in restored_moved_floating {
            if !self.backend.confirms_set_aside(window) {
                self.note_restored_app(window.app.clone(), target_output);
                rescue_apps
                    .entry(window.app.clone())
                    .or_insert(target_output);
            }
        }
        if rescue_apps.is_empty() {
            return 0;
        }
        self.prune_parked_app_dialogs(Some(outputs));
        self.clear_departure_guard_for_returning_apps(&rescue_apps);
        let mut rescued = HashSet::new();
        self.rescue_offscreen_app_windows(&rescue_apps, outputs, &mut rescued)
    }

    /// Focuses a rescued (or explicit) incoming modal dialog after a workspace switch, falling
    /// back to `focus_workspace_entry` without re-guarding a returning unmanaged child modal whose
    /// rescue transiently failed.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn focus_after_switch_modals(
        &mut self,
        workspace: WorkspaceId,
        live_incoming: &[crate::PhysicalWindowId],
        restored: &[crate::PhysicalWindowId],
        parked_outgoing: &[crate::PhysicalWindowId],
        offscreen_modal: Option<crate::PhysicalWindowId>,
        rescued_dialogs: &HashSet<u32>,
        reported_focused_before: Option<crate::PhysicalWindowId>,
        frontmost_before: Option<AppInstanceId>,
        outputs: &macos::DisplayOutputs,
    ) -> super::super::commands::WorkspaceFocusOutcome {
        let incoming_modal_reported = reported_focused_before.as_ref().is_some_and(|reported| {
            offscreen_modal.as_ref() == Some(reported)
                || (self.workspaces.workspace_of_any(reported).is_none()
                    && !self.workspaces.scratchpad().contains(reported)
                    && !self.stays_on_screen(reported)
                    && !self.parked_app_dialogs.contains_key(&reported.window_id)
                    && restored
                        .iter()
                        .any(|w| w.app == reported.app && live_incoming.contains(w))
                    && !parked_outgoing.iter().any(|w| w.app == reported.app))
        });
        let dialog_to_focus = offscreen_modal.or_else(|| {
            reported_focused_before
                .as_ref()
                .filter(|w| rescued_dialogs.contains(&w.window_id))
                .cloned()
        });
        self.preserve_rescued_dialog_focus(
            dialog_to_focus,
            rescued_dialogs,
            live_incoming,
            workspace,
            outputs,
        )
        .unwrap_or_else(|| {
            let (reported, frontmost) = if incoming_modal_reported {
                let keep_frontmost = frontmost_before
                    .filter(|app| parked_outgoing.iter().any(|parked| &parked.app == app));
                (None, keep_frontmost)
            } else {
                (reported_focused_before, frontmost_before)
            };
            self.focus_workspace_entry(workspace, live_incoming, reported, frontmost, true, outputs)
        })
    }

    pub(in crate::app) fn clear_departure_guard_for_returning_apps(
        &mut self,
        returning_apps: &HashMap<AppInstanceId, crate::Rect>,
    ) {
        let workspaces = &self.workspaces;
        let parked = &self.parked;
        let parked_app_dialogs = &self.parked_app_dialogs;
        let is_returning_dialog = |window: &crate::PhysicalWindowId| {
            returning_apps.contains_key(&window.app)
                && workspaces.workspace_of_any(window).is_none()
                && !workspaces.scratchpad().contains(window)
                && !workspaces.is_pinned(window)
                && !parked.is_exempt(window)
                && !parked_app_dialogs.contains_key(&window.window_id)
        };
        if self.focus.guarded_window().is_some_and(is_returning_dialog) {
            self.focus.clear_guard();
        }
        self.focus.prune_stale_matching(is_returning_dialog);
    }
}
