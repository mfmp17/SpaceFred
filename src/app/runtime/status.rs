use super::*;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    pub(in crate::app) fn status(
        &self,
        failed: usize,
        outputs: &macos::DisplayOutputs,
    ) -> CycleStatus {
        self.status_for_visible(failed, &self.visible_workspaces(outputs), outputs)
    }

    pub(super) fn preview_layout(
        &self,
        workspace: WorkspaceId,
        output: crate::Rect,
    ) -> Vec<crate::Rect> {
        let mut layout = self.workspaces.engine(workspace).preview(output);
        if self.workspaces.deck(workspace).is_monocle() {
            layout.fill(output);
        }
        layout
    }

    pub(in crate::app) fn status_for_visible(
        &self,
        failed: usize,
        visible: &[ResolvedWorkspace],
        outputs: &macos::DisplayOutputs,
    ) -> CycleStatus {
        let active: Vec<_> = visible
            .iter()
            .filter(|resolved| self.scope.manages_selector(&resolved.selector))
            .map(|resolved| resolved.workspace)
            .collect();
        let drag_outline = self
            .gesture
            .as_ref()
            .and_then(|gesture| gesture.active_drag_outline(visible, &self.workspaces));
        CycleStatus {
            missing_frontmost_window: None,
            close_recheck: self.earliest_pending_launch_expiry(),
            space_hold_until: None,
            layouts: self.status_layouts(visible, outputs).into_boxed_slice(),
            menu: self.workspace_menu(visible, outputs).into_boxed_slice(),
            active,
            failed,
            hud: None,
            window_overlay: None,
            drag_outline,
            ghost_displays: self.ghost_displays(visible).into_boxed_slice(),
        }
    }

    /// A display's managed, enabled workspaces in configured order.
    fn managed_workspaces_for_display(
        &self,
        display_id: &str,
        outputs: &macos::DisplayOutputs,
    ) -> Vec<WorkspaceId> {
        self.ordered_workspaces_for_display(display_id, outputs)
            .into_iter()
            .filter(|workspace| {
                let selector = self.workspaces.assignment(*workspace);
                self.workspaces.is_enabled(*workspace)
                    && self.scope.manages_selector(selector)
                    && outputs.resolve(selector).id == display_id
            })
            .collect()
    }

    /// A display's visible workspace and every other one holding windows, in order:
    /// the rows of the HUD and the stops of a swipe.
    pub(in crate::app) fn listed_workspaces(
        &self,
        display_id: &str,
        current: Option<WorkspaceId>,
        outputs: &macos::DisplayOutputs,
    ) -> Vec<WorkspaceId> {
        self.managed_workspaces_for_display(display_id, outputs)
            .into_iter()
            .filter(|workspace| {
                current == Some(*workspace) || !self.workspaces.windows(*workspace).is_empty()
            })
            .collect()
    }

    /// A display's status-menu rows: its visible and occupied workspaces, plus its first empty
    /// enabled workspace (in configured order) when the visible workspace already holds windows,
    /// so clicking the menu bar can switch straight into an empty workspace.
    pub(in crate::app) fn menu_workspaces(
        &self,
        display_id: &str,
        current: Option<WorkspaceId>,
        outputs: &macos::DisplayOutputs,
    ) -> Vec<WorkspaceId> {
        let eligible = self.managed_workspaces_for_display(display_id, outputs);
        let next_empty = current
            .filter(|workspace| {
                !eligible.contains(workspace) || !self.workspaces.windows(*workspace).is_empty()
            })
            .and_then(|_| {
                eligible
                    .iter()
                    .copied()
                    .find(|workspace| self.workspaces.windows(*workspace).is_empty())
            });
        eligible
            .into_iter()
            .filter(|workspace| {
                current == Some(*workspace)
                    || next_empty == Some(*workspace)
                    || !self.workspaces.windows(*workspace).is_empty()
            })
            .collect()
    }

    /// `workspace`'s menu-bar glyph, its tiles in `preview` space.
    pub(in crate::app) fn workspace_preview(
        &self,
        workspace: WorkspaceId,
        preview: crate::Rect,
    ) -> UiHudLayout {
        if self.workspaces.deck(workspace).is_monocle() {
            UiHudLayout::Fullscreen
        } else {
            UiHudLayout::Split(self.preview_layout(workspace, preview))
        }
    }
}
