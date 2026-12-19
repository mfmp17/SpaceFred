//! The Desk Switcher's commit: show a workspace and focus one exact window on it, in one
//! worker turn. The target becomes the workspace's remembered focus before anything moves, so
//! the switch's own entry focus lands on it (incoming windows revealed, outgoing parked, then
//! the target focused) and no other window of the workspace takes focus on the way. The
//! switch guards the focus it leaves, so a lagging Accessibility report cannot pull a focus
//! follow back to the workspace it came from. A failed switch puts the workspace's remembered
//! focus back as it found it.

use super::super::commands::{CommandOrigin, WorkspaceFocusOutcome};
use super::*;
use crate::window_mru::SwitchWindowTarget;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Without a target this is a menu or HUD selection: a switch that keeps the focus a
    /// window of the workspace already has instead of cycling its tiles.
    pub(in crate::app) fn switch_target(
        &mut self,
        workspace: WorkspaceId,
        target: Option<SwitchWindowTarget>,
        outputs: macos::DisplayOutputs,
        cancelled: &AtomicBool,
        origin: CommandOrigin,
    ) -> Result<CycleStatus, WorkerError> {
        let Some(target) = target else {
            let prior = self.active_always_on_choice();
            let mut status = self.switch_with(
                workspace,
                outputs.clone(),
                cancelled,
                RepeatSwitch::KeepFocus,
                origin,
            )?;
            let had_choice = self.focus.empty_choice().is_some();
            self.note_workspace_choice(workspace, &outputs, prior);
            if self.focus.empty_choice().is_some() != had_choice {
                let visible = self.visible_workspaces(&outputs);
                status.menu = self.workspace_menu(&visible, &outputs).into_boxed_slice();
            }
            return Ok(status);
        };
        self.ensure_managed_workspace(workspace)?;
        let window = self
            .switch_target_window(workspace, target)
            .ok_or_else(|| format!("Workspace {workspace} has no {target}"))?;
        let intent = self.workspaces.focus_intent(workspace);
        self.workspaces.remember_focus(workspace, &window);
        let result = if self.is_visible(workspace, &outputs) {
            self.focus_shown_target(workspace, &window, &outputs, origin)
        } else {
            self.switch_with(
                workspace,
                outputs.clone(),
                cancelled,
                RepeatSwitch::KeepFocus,
                origin,
            )
            .and_then(|mut status| {
                if self.settle_target_focus(workspace, &window, &outputs)? {
                    let visible = self.visible_workspaces(&outputs);
                    status.menu = self.workspace_menu(&visible, &outputs).into_boxed_slice();
                }
                Ok(status)
            })
        };
        if result.is_err() {
            self.workspaces.restore_focus_intent(workspace, intent);
            drop(self.persist_workspace_state_if_changed());
        }
        result
    }

    /// A workspace already on screen (here or on another display) only moves focus.
    fn focus_shown_target(
        &mut self,
        workspace: WorkspaceId,
        window: &crate::PhysicalWindowId,
        outputs: &macos::DisplayOutputs,
        origin: CommandOrigin,
    ) -> Result<CycleStatus, WorkerError> {
        let reported = self.backend.focused_window();
        let departing = self.effective_focus(reported.clone());
        self.remember_departing_visible_focus(departing, workspace, workspace, outputs);
        let frontmost = self.backend.frontmost_application();
        let candidates = std::slice::from_ref(window);
        let outcome =
            self.focus_workspace_entry(workspace, candidates, reported, frontmost, false, outputs);
        if matches!(outcome, WorkspaceFocusOutcome::Failed) {
            return Err(
                format!("Workspace {workspace} could not focus the window asked for").into(),
            );
        }
        let output = output_for(&self.workspaces, workspace, outputs);
        self.follow_pointer_for_workspace(origin, workspace, output, outcome, outputs);
        self.record_focused_workspace(workspace);
        self.persist_workspace_state_if_changed()?;
        let mut status = self.status(0, outputs);
        status.hud = Some(self.hud_for(workspace, UiHudKind::Workspace, None, outputs));
        Ok(status)
    }

    /// The switch kept a window of the workspace that already had focus (one left focused
    /// while hidden): the target takes focus from it.
    fn settle_target_focus(
        &mut self,
        workspace: WorkspaceId,
        window: &crate::PhysicalWindowId,
        outputs: &macos::DisplayOutputs,
    ) -> Result<bool, WorkerError> {
        let reported = self.backend.focused_window();
        if self.effective_focus(reported.clone()).as_ref() == Some(window) {
            return Ok(false);
        }
        if self.request_focus(window, [reported]) {
            if self.stays_on_screen(window) {
                self.note_requested_shown_focus(window, workspace, outputs);
            }
            Ok(true)
        } else {
            log_event!("switch target: could not focus {:?}", window);
            Err(format!("Workspace {workspace} could not focus the window asked for").into())
        }
    }
}
