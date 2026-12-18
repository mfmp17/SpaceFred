//! Empty-workspace focus intent across displays: entered when directional focus
//! (`⌥H/J/K/L`) lands on an empty monitor or when an explicit workspace switch shows
//! an empty workspace on another display.
//!
//! Showing an empty workspace focuses no `AXWindow`, so the window on the display
//! the user came from stays reported as focused by Accessibility; while the choice
//! stands, commands treat that lagging report as no focus and act on the chosen
//! empty workspace (including adopting newly opened windows there).

use super::super::*;
use super::FocusTracker;

/// The empty workspace chosen last and the focus report(s) left behind when it was chosen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) struct EmptyChoice {
    pub(in crate::app) workspace: WorkspaceId,
    pub(in crate::app) stale: Vec<Option<crate::PhysicalWindowId>>,
    pub(in crate::app) always_on: bool,
    pub(in crate::app) chosen_at: Instant,
}

impl EmptyChoice {
    pub(in crate::app) fn explains(&self, reported: Option<&crate::PhysicalWindowId>) -> bool {
        (reported.is_none() && self.always_on)
            || self.stale.iter().any(|entry| entry.as_ref() == reported)
    }
}

impl FocusTracker {
    pub(in crate::app) const fn empty_choice(&self) -> Option<&EmptyChoice> {
        self.empty_choice.as_ref()
    }

    pub(in crate::app) fn set_empty_choice(&mut self, choice: Option<EmptyChoice>) {
        self.empty_choice = choice;
    }

    pub(in crate::app) fn add_stale_empty_choice(&mut self, window: crate::PhysicalWindowId) {
        if let Some(choice) = &mut self.empty_choice {
            let entry = Some(window);
            if !choice.stale.contains(&entry) {
                choice.stale.push(entry);
            }
        }
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Records `workspace` as the focused empty display after `Focus(direction)` crossed
    /// onto it.
    pub(in crate::app) fn note_directional_empty_choice(
        &mut self,
        workspace: WorkspaceId,
        reported: Option<crate::PhysicalWindowId>,
        origin: Option<crate::PhysicalWindowId>,
        in_flight: Vec<Option<crate::PhysicalWindowId>>,
    ) {
        let mut stale = vec![reported];
        if origin.is_some() && !stale.contains(&origin) {
            stale.push(origin);
        }
        for entry in in_flight {
            if !stale.contains(&entry) {
                stale.push(entry);
            }
        }
        let chosen_at = self.backend.now();
        self.focus.set_empty_choice(Some(EmptyChoice {
            workspace,
            stale,
            always_on: true,
            chosen_at,
        }));
    }

    pub(in crate::app) fn active_always_on_choice(&self) -> Option<EmptyChoice> {
        self.focus
            .empty_choice()
            .filter(|choice| choice.always_on)
            .cloned()
    }

    /// After an explicit switch to `workspace` (a key, `ctl switch`, the menu or the HUD),
    /// remembers it as chosen when it shows empty while a window of another visible
    /// workspace kept focus (or continues an already-active directional empty choice).
    pub(in crate::app) fn note_workspace_choice(
        &mut self,
        workspace: WorkspaceId,
        outputs: &macos::DisplayOutputs,
        prior_always_on: Option<EmptyChoice>,
    ) {
        let prev_always_on = prior_always_on.or_else(|| self.active_always_on_choice());
        let always_on = prev_always_on.is_some() || self.config.per_display_workspaces();
        let left = self.backend.focused_window();
        let kept_elsewhere = left
            .as_ref()
            .is_some_and(|window| self.focus_kept_elsewhere(window, workspace, outputs))
            || (left.is_none() && prev_always_on.is_some());
        let chosen = self.focus.history().current == Some(workspace)
            && self.is_visible(workspace, outputs)
            && self.workspaces.windows(workspace).is_empty()
            && kept_elsewhere;
        let mut stale = vec![left];
        if let Some(prev) = prev_always_on {
            for entry in prev.stale {
                if !stale.contains(&entry) {
                    stale.push(entry);
                }
            }
        }
        let chosen_at = self.backend.now();
        self.focus.set_empty_choice(chosen.then_some(EmptyChoice {
            workspace,
            stale,
            always_on,
            chosen_at,
        }));
    }

    /// Whether `window`, still focused, is seen on another visible workspace than
    /// `workspace` (whether managed, pinned, or unmanaged, #532).
    fn focus_kept_elsewhere(
        &mut self,
        window: &crate::PhysicalWindowId,
        workspace: WorkspaceId,
        outputs: &macos::DisplayOutputs,
    ) -> bool {
        let visible = self.visible_workspaces(outputs);
        self.shown_workspace_for(window, &visible, outputs)
            .is_some_and(|entry| entry.workspace != workspace)
    }

    /// Ends the choice once its workspace leaves the screen, or when the user clicks on
    /// another display (such as clicking back on the window that already kept macOS focus).
    pub(in crate::app) fn settle_empty_choice(&mut self, outputs: &macos::DisplayOutputs) {
        let Some(choice) = self.focus.empty_choice().cloned() else {
            return;
        };
        if !self.is_visible(choice.workspace, outputs) {
            self.focus.set_empty_choice(None);
            return;
        }
        let choice_display_id = &outputs
            .resolve(self.workspaces.assignment(choice.workspace))
            .id;
        if let Some(point) = self.backend.pointer_location()
            && outputs.display_for_point(point).id != *choice_display_id
        {
            let elapsed_secs = self
                .backend
                .now()
                .saturating_duration_since(choice.chosen_at)
                .as_secs_f64();
            let clicked_since = self.backend.mouse_down()
                || self
                    .backend
                    .recent_input()
                    .is_some_and(|input| input.mouse_down < elapsed_secs);
            if clicked_since {
                self.focus.set_empty_choice(None);
                self.focus.clear_guard();
            }
        }
    }

    /// Whether the empty workspace chosen last still stands for focus given
    /// what Accessibility reports now, without settling anything.
    pub(in crate::app) fn empty_choice_stands(
        &self,
        reported: Option<&crate::PhysicalWindowId>,
    ) -> bool {
        let Some(choice) = self.focus.empty_choice() else {
            return false;
        };
        let workspace = choice.workspace;
        choice.explains(reported)
            && self.focus.history().current == Some(workspace)
            && self.workspaces.windows(workspace).is_empty()
            && self
                .workspaces
                .active_lanes()
                .any(|(_, active)| active == workspace)
    }

    /// [Self::empty_choice_stands], ending the choice when it no longer does:
    /// a different report, or the workspace gaining a window or leaving the
    /// screen.
    pub(in crate::app) fn holds_empty_choice(
        &mut self,
        reported: Option<&crate::PhysicalWindowId>,
    ) -> bool {
        let holds = self.empty_choice_stands(reported);
        if !holds {
            self.focus.set_empty_choice(None);
        }
        holds
    }
}
