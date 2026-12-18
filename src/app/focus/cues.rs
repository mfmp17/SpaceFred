//! Live visual focus cues for `[labs] focus_border` and `[labs] dim_inactive_displays` (#886).
//!
//! Computes the focused window's live on-screen frame and the set of inactive displays using
//! only display IDs and window-server geometry (never window titles). Returns empty cues with
//! zero native queries whenever both Labs are off.

use crate::app::*;

/// Minimum window dimension in points eligible for a focus border; excludes tiny helper strips
/// or invisible 1 px surfaces.
const MIN_BORDER_EXTENT: i32 = 40;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Attributes a fresh click on an empty desktop / Finder wallpaper (when `focused` is `None`)
    /// to the clicked display's visible managed workspace, without clearing any active
    /// `DepartureGuard` holding back a hidden-workspace app (#886).
    pub(in crate::app) fn settle_empty_desktop_click(
        &mut self,
        visible: &[ResolvedWorkspace],
        outputs: &macos::DisplayOutputs,
    ) {
        let now = self.backend.now();
        if self.empty_choice_stands(None) || self.focus.in_flight(now).is_some() {
            return;
        }
        let clicked_since = self.backend.mouse_down()
            || self.backend.recent_input().is_some_and(|input| {
                input.mouse_down <= input.key_down
                    && self.focus.last_focus_at().is_none_or(|since| {
                        input.mouse_down < now.saturating_duration_since(since).as_secs_f64()
                    })
            });
        if clicked_since && let Some(point) = self.backend.pointer_location() {
            self.focus.note_focus_at(now);
            let clicked_display = outputs.display_for_point(point);
            if let Some(resolved) = visible.iter().find(|resolved| {
                resolved.display_id == clicked_display.id
                    && self.scope.manages_selector(&resolved.selector)
            }) {
                self.record_focused_workspace(resolved.workspace);
            }
        }
    }

    /// Computes the current [`UiFocusCues`] for `outputs` and the reported/effective focus.
    ///
    /// Returns [`UiFocusCues::default`] immediately when both focus Labs are disabled, during
    /// Mission Control / App Exposé / Show Desktop, or when no active display can be determined.
    #[cfg(test)]
    pub(in crate::app) fn focus_cues(
        &mut self,
        outputs: &macos::DisplayOutputs,
        reported: Option<&crate::PhysicalWindowId>,
        focused: Option<&crate::PhysicalWindowId>,
    ) -> UiFocusCues {
        self.focus_cues_with(outputs, reported, focused, None)
    }

    pub(in crate::app) fn focus_cues_with(
        &mut self,
        outputs: &macos::DisplayOutputs,
        reported: Option<&crate::PhysicalWindowId>,
        focused: Option<&crate::PhysicalWindowId>,
        cache: Option<&CycleCuesCache>,
    ) -> UiFocusCues {
        let labs = self.config.labs();
        if !labs.focus_border && !labs.dim_inactive_displays {
            return UiFocusCues::default();
        }
        let mc_clear = cache.is_some_and(|c| c.mission_control_clear);
        if !mc_clear && self.backend.mission_control_active(outputs) {
            return UiFocusCues::default();
        }
        let screens = outputs.screens();
        let displays: Vec<(&macos::DisplayOutput, crate::Rect)> =
            outputs.displays().iter().zip(screens).collect();
        let visible = self.visible_workspaces(outputs);
        let history_display = |runtime: &Self| {
            runtime
                .focus
                .history()
                .current
                .and_then(|workspace| {
                    visible
                        .iter()
                        .find(|resolved| resolved.workspace == workspace)
                })
                .map(|resolved| resolved.display_id.clone())
        };

        let (active_display_id, border) = if self.empty_choice_stands(reported) {
            let display_id = self
                .focus
                .empty_choice()
                .and_then(|choice| {
                    visible
                        .iter()
                        .find(|resolved| resolved.workspace == choice.workspace)
                })
                .map(|resolved| resolved.display_id.clone())
                .or_else(|| history_display(self));
            (display_id, None)
        } else if let Some(window) = focused {
            if self.parked.contains_key(window) || self.focus.guarded_window() == Some(window) {
                (history_display(self), None)
            } else {
                let frame = cache
                    .and_then(|c| c.onscreen_frames.as_ref())
                    .map(|frames| frames.get(&window.window_id).copied())
                    .unwrap_or_else(|| {
                        self.backend
                            .onscreen_window_frames()
                            .and_then(|frames| frames.get(&window.window_id).copied())
                    });
                match frame.and_then(|frame| {
                    let (display, screen) = display_for_frame(&displays, frame)?;
                    Some((display, screen, frame))
                }) {
                    Some((display, screen, frame)) => {
                        let managed = self.scope.manages_selector(&outputs.selector_for(display));
                        let own_process = window.app.pid == std::process::id() as i32;
                        let native_fullscreen = labs.focus_border
                            && managed
                            && !own_process
                            && self.backend.confirms_native_fullscreen(window);
                        let border = (labs.focus_border
                            && managed
                            && !own_process
                            && !native_fullscreen
                            && eligible_border_frame(frame, screen))
                        .then(|| UiFocusBorder {
                            display_id: display.id.clone(),
                            screen,
                            frame,
                        });
                        (Some(display.id.clone()), border)
                    }
                    None => (history_display(self), None),
                }
            }
        } else {
            (history_display(self), None)
        };

        let managed_displays: Vec<&macos::DisplayOutput> = outputs
            .displays()
            .iter()
            .filter(|display| self.scope.manages_selector(&outputs.selector_for(display)))
            .collect();
        let dimmed_displays = if labs.dim_inactive_displays && managed_displays.len() >= 2 {
            if let Some(active) = active_display_id.as_deref() {
                managed_displays
                    .iter()
                    .filter(|display| display.id != active)
                    .map(|display| display.id.clone())
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        UiFocusCues {
            border,
            dimmed_displays,
        }
    }
}

/// Finds the display owning `frame`: the one containing its center, else the display with the
/// greatest overlapping area.
fn display_for_frame<'a>(
    displays: &[(&'a macos::DisplayOutput, crate::Rect)],
    frame: crate::Rect,
) -> Option<(&'a macos::DisplayOutput, crate::Rect)> {
    let screens: Vec<crate::Rect> = displays.iter().map(|(_, screen)| *screen).collect();
    let owner = crate::geometry::display_for_frame(frame, &screens, 0)?;
    displays
        .iter()
        .copied()
        .find(|(_, screen)| *screen == owner)
}

fn eligible_border_frame(frame: crate::Rect, screen: crate::Rect) -> bool {
    frame.width >= MIN_BORDER_EXTENT
        && frame.height >= MIN_BORDER_EXTENT
        && screen.contains_center(frame)
}
