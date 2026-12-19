//! Single-window parking plans and position writes (`plan_park`, `write_park`, `park_window*`,
//! and `park_from_recovery`).

use super::*;

/// Where a parked window's recovery frame points.
#[derive(Clone, Copy)]
pub(in crate::app) enum Relocate {
    /// Where it is now (or its existing recovery frame).
    Keep,
    /// Moved from the first display onto the second, same place relative to it.
    Across(crate::Rect, crate::Rect),
    /// At this frame (position and size).
    At(crate::Rect),
}

/// A park read before any write: where the window hides and what it records.
pub(in crate::app) struct ParkPlan {
    pub(in crate::app) window: crate::PhysicalWindowId,
    /// Where the window shows now, per the window server when it can say.
    frame: crate::Rect,
    /// It already had a recovery frame before this park.
    pub(in crate::app) was_parked: bool,
    /// The recovery frame it had, or the one it gets when it had none.
    original: crate::Rect,
    /// The recovery frame the park records.
    pub(in crate::app) recovery: crate::Rect,
    /// Where the window hides.
    parked: crate::Rect,
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Write a parked window's off-screen position from its recovery frame
    /// alone, without first reading it (its app may not be answering). A
    /// rolled-back switch uses it to supersede a restore the app has not yet
    /// applied: the write goes out on the window's cached handle, which an
    /// unanswering app keeps (`macos::keeps_failed_handle`).
    pub(in crate::app) fn park_from_recovery(
        &mut self,
        window: &crate::PhysicalWindowId,
        output: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> macos::ApplyOutcome {
        let Some(original) = self.parked.get(window).copied() else {
            return macos::ApplyOutcome::Applied;
        };
        if self.stays_on_screen(window) {
            return macos::ApplyOutcome::Applied;
        }
        let displays = outputs.frames().collect::<Vec<_>>();
        let park_output = Self::display_for_frame(original, &displays).unwrap_or(output);
        let target = crate::geometry::parked_frame_clear_of(
            park_output,
            &displays,
            &outputs.screens(),
            original,
        );
        let outcome = self.backend.set_parked_position(window, target);
        self.omitted_windows.remove(window);
        log_event!(
            "park from recovery: {:?} from {:?} ({:?})",
            window,
            original,
            outcome
        );
        outcome
    }

    pub(in crate::app) fn park_window(
        &mut self,
        window: &crate::PhysicalWindowId,
        output: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> macos::ApplyOutcome {
        self.park_window_toward_inner(window, output, Relocate::Keep, outputs, true)
    }

    pub(in crate::app) fn park_window_without_dialog_capture(
        &mut self,
        window: &crate::PhysicalWindowId,
        output: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> macos::ApplyOutcome {
        self.park_window_toward_inner(window, output, Relocate::Keep, outputs, false)
    }

    /// Park a window that is moving to a hidden workspace on another display.
    /// It parks off the edge of the display it currently occupies (falling
    /// back to `from`): macOS can clamp a write off another display's edge
    /// back onto the window's own display, which used to fail the whole move.
    /// Its recovery frame moves from `from` onto `to` (same size, same place
    /// relative to the display), so showing the workspace, or recovering after
    /// a crash, brings it back on the display its workspace lives on.
    pub(in crate::app) fn park_window_across(
        &mut self,
        window: &crate::PhysicalWindowId,
        from: crate::Rect,
        to: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> macos::ApplyOutcome {
        self.park_window_toward(window, from, Relocate::Across(from, to), outputs)
    }

    /// Park a window that is joining a hidden workspace with its recovery
    /// frame at `remembered` (position and size), so showing the workspace
    /// brings it back at its remembered frame.
    pub(in crate::app) fn park_window_at(
        &mut self,
        window: &crate::PhysicalWindowId,
        from: crate::Rect,
        remembered: crate::Rect,
        outputs: &macos::DisplayOutputs,
    ) -> macos::ApplyOutcome {
        self.park_window_toward(window, from, Relocate::At(remembered), outputs)
    }

    pub(super) fn park_window_toward(
        &mut self,
        window: &crate::PhysicalWindowId,
        output: crate::Rect,
        relocate: Relocate,
        outputs: &macos::DisplayOutputs,
    ) -> macos::ApplyOutcome {
        self.park_window_toward_inner(window, output, relocate, outputs, true)
    }

    fn park_window_toward_inner(
        &mut self,
        window: &crate::PhysicalWindowId,
        output: crate::Rect,
        relocate: Relocate,
        outputs: &macos::DisplayOutputs,
        capture_departing: bool,
    ) -> macos::ApplyOutcome {
        let plan = match self.plan_park(window, output, relocate, outputs, None) {
            Ok(Some(plan)) => plan,
            Ok(None) => return macos::ApplyOutcome::Applied,
            Err(outcome) => return outcome,
        };
        let departing = if capture_departing {
            let displays: Vec<_> = outputs.frames().collect();
            let from_display = Self::display_for_frame(plan.frame, &displays).unwrap_or(output);
            self.capture_departing_app_dialogs(
                std::slice::from_ref(window),
                from_display,
                None,
                outputs,
            )
        } else {
            Vec::new()
        };
        if !self.record_recovery(window, plan.recovery) {
            return macos::ApplyOutcome::Unavailable;
        }
        let outcome = self.write_park(plan);
        if matches!(outcome, macos::ApplyOutcome::Applied) && capture_departing {
            self.record_parked_app_dialogs(departing, std::slice::from_ref(window));
            self.clear_recently_restored_if_hidden(&window.app, outputs);
        }
        outcome
    }

    /// Read where parking `window` hides it and which recovery frame that
    /// records, writing nothing. `Ok(None)`: there is nothing to hide (the
    /// window stays on screen everywhere, or is already off screen by its
    /// app's own doing, or already parked and out of Accessibility's reach
    /// while the window server lists it, #844). `server_frames`, one
    /// window-server snapshot shared by a batch of parks, stands in for a
    /// per-window read.
    pub(in crate::app) fn plan_park(
        &mut self,
        window: &crate::PhysicalWindowId,
        output: crate::Rect,
        relocate: Relocate,
        outputs: &macos::DisplayOutputs,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
    ) -> Result<Option<ParkPlan>, macos::ApplyOutcome> {
        if self.stays_on_screen(window) {
            return Ok(None);
        }
        let ax_frame = match self.backend.frame(window) {
            Ok(frame) => frame,
            // A parked window the window server still lists stays parked with
            // its recovery frame and workspace; forgetting it as closed would
            // strand its record unowned and halt every cycle (#844).
            Err(macos::WindowAccessError::Gone)
                if self.parked.contains_key(window) && !self.confirm_gone(window) =>
            {
                log_event!("park skip: {:?} already parked and unreachable", window);
                return Ok(None);
            }
            Err(macos::WindowAccessError::Gone) => return Err(macos::ApplyOutcome::Gone),
            Err(macos::WindowAccessError::Unavailable) => {
                return Err(macos::ApplyOutcome::Unavailable);
            }
        };
        // Prefer the window server's frame: Accessibility reads can be stale
        // right after a move, which would misclassify the window and record a
        // wrong recovery frame.
        let server = match server_frames {
            Some(frames) => frames.get(&window.window_id).copied(),
            None => self.backend.window_server_frame(window),
        };
        let frame = server.unwrap_or(ax_frame);
        let was_parked = self.parked.contains_key(window);
        let displays = outputs.frames().collect::<Vec<_>>();
        let recovery_frame = if !crate::geometry::shows_on(frame, &displays) && !was_parked {
            if !crate::geometry::shows_on(frame, self.displays.lost_displays())
                || self.workspaces.workspace_of_any(window).is_none()
                || self.backend.confirms_set_aside(window)
            {
                // The app keeps this window off-screen itself (or it is minimized
                // / hidden). There is nothing to hide and no on-screen frame worth
                // recording for recovery.
                log_event!("park skip: {:?} already off-screen at {:?}", window, frame);
                return Ok(None);
            }
            crate::geometry::onto_displays(frame, &[], output)
        } else {
            frame
        };
        let original = self.parked.get(window).copied().unwrap_or(recovery_frame);
        let recovery = match relocate {
            Relocate::At(remembered) => remembered,
            Relocate::Across(from, to)
                if from != to
                    && (from.contains_center(original)
                        || Self::display_for_frame(original, &displays) == Some(from)) =>
            {
                super::super::move_workspace::translate_frame_to_output(original, from, to)
            }
            _ => original,
        };
        // Park off the display the window currently occupies (falling back to
        // `output` when already off-screen) so macOS does not clamp a
        // cross-display write back on-screen. Use the window's current size so
        // a grown window leaves nothing showing.
        let park_output = Self::display_for_frame(frame, &displays).unwrap_or(output);
        let park_size = crate::Rect {
            width: frame.width.max(ax_frame.width),
            height: frame.height.max(ax_frame.height),
            ..frame
        };
        let parked = crate::geometry::parked_frame_clear_of(
            park_output,
            &displays,
            &outputs.screens(),
            park_size,
        );
        Ok(Some(ParkPlan {
            window: window.clone(),
            frame,
            was_parked,
            original,
            recovery,
            parked,
        }))
    }

    /// Move a planned window off screen. Its recovery frame must already be
    /// durable. A write that does not land puts the window back where it
    /// was and its record as it was.
    pub(in crate::app) fn write_park(&mut self, plan: ParkPlan) -> macos::ApplyOutcome {
        let window = &plan.window;
        let outcome = self.backend.set_parked_position(window, plan.parked);
        log_event!(
            "park: {:?} from {:?} ({:?})",
            window,
            plan.recovery,
            outcome
        );
        if matches!(outcome, macos::ApplyOutcome::Applied) {
            self.parked
                .park_applied_from(window, self.backend.now(), plan.frame);
            self.omitted_windows.remove(window);
        } else {
            // Undo onto the frame it had, not the display it was heading to.
            // If reverting the durable record fails, `record_recovery` already rolled
            // `self.parked` back to what remains on disk (`plan.recovery`); never
            // diverge memory from disk by inserting an unpersisted frame.
            if plan.recovery != plan.original {
                let _: bool = self.record_recovery(window, plan.original);
            }
            if !plan.was_parked {
                let target = self.restore_target(plan.original);
                let _: macos::ApplyOutcome = self.restore_window_to(window, target);
            }
        }
        outcome
    }
}
