//! Shared lifecycle, display-pool assignment, geometry, and timing primitives for all
//! non-activating Rune overlay panels (Workspace HUD, Window Overlay, Focus Cues, Drag Outline,
//! and Desk Switcher).

use std::{collections::HashMap, time::Duration};

use rune::{DisplayTarget, NativeDisplayId};
use spaceman::{Rect, app::HUD_MAX_DISPLAYS};

/// Every multi-display overlay pool holds up to `HUD_MAX_DISPLAYS` (8) panels so secondary
/// overlays never truncate displays that the HUD and runtime already manage.
pub const PANEL_POOL_SIZE: usize = HUD_MAX_DISPLAYS;

/// While an overlay panel is visible, how often it checks that its target display is still
/// connected so unplugging a monitor never strands a panel onto the main display.
pub const DISPLAY_CHECK_MS: u64 = 250;
pub const DISPLAY_CHECK: Duration = Duration::from_millis(DISPLAY_CHECK_MS);

/// Brief reveal fade (>= 33 ms) used in place of `show()` so AppKit marks the panel visible
/// before Rune's occlusion check runs (avoiding its 250 ms retry), while the panel's own
/// entrance spring carries the visual motion.
pub const REVEAL_FADE: Duration = Duration::from_millis(33);

pub const HUD_PANEL_NAMES: [&str; PANEL_POOL_SIZE] = [
    "SpaceFred HUD",
    "SpaceFred HUD 2",
    "SpaceFred HUD 3",
    "SpaceFred HUD 4",
    "SpaceFred HUD 5",
    "SpaceFred HUD 6",
    "SpaceFred HUD 7",
    "SpaceFred HUD 8",
];

pub const WINDOW_OVERLAY_PANEL_NAMES: [&str; PANEL_POOL_SIZE] = [
    "SpaceFred Window Overlay",
    "SpaceFred Window Overlay 2",
    "SpaceFred Window Overlay 3",
    "SpaceFred Window Overlay 4",
    "SpaceFred Window Overlay 5",
    "SpaceFred Window Overlay 6",
    "SpaceFred Window Overlay 7",
    "SpaceFred Window Overlay 8",
];

pub const DIM_PANEL_NAMES: [&str; PANEL_POOL_SIZE] = [
    "SpaceFred Focus Dim",
    "SpaceFred Focus Dim 2",
    "SpaceFred Focus Dim 3",
    "SpaceFred Focus Dim 4",
    "SpaceFred Focus Dim 5",
    "SpaceFred Focus Dim 6",
    "SpaceFred Focus Dim 7",
    "SpaceFred Focus Dim 8",
];

pub const GHOST_PANEL_NAMES: [&str; PANEL_POOL_SIZE] = [
    "SpaceFred Ghost Slots",
    "SpaceFred Ghost Slots 2",
    "SpaceFred Ghost Slots 3",
    "SpaceFred Ghost Slots 4",
    "SpaceFred Ghost Slots 5",
    "SpaceFred Ghost Slots 6",
    "SpaceFred Ghost Slots 7",
    "SpaceFred Ghost Slots 8",
];

/// State transition returned by single-panel overlay reducers (Drag Outline, Focus Border,
/// Focus Dim).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PanelAction {
    Noop,
    Show {
        display: u32,
        retarget: bool,
        instant: bool,
    },
    Update {
        display: u32,
        retarget: bool,
        instant: bool,
    },
    Hide {
        instant: bool,
    },
}

/// Which display each panel in a pool shows: every display a panel already showed and `wanted`
/// still lists stays put, the rest are freed, and new displays take free panels in order.
/// Displays past the pool size get none.
#[must_use]
pub fn assign_panels<T: Clone + PartialEq>(current: &[Option<T>], wanted: &[T]) -> Vec<Option<T>> {
    let mut panels: Vec<Option<T>> = current
        .iter()
        .map(|display| display.clone().filter(|id| wanted.contains(id)))
        .collect();
    for id in wanted {
        if panels.iter().any(|display| display.as_ref() == Some(id)) {
            continue;
        }
        if let Some(free) = panels.iter_mut().find(|display| display.is_none()) {
            *free = Some(id.clone());
        }
    }
    panels
}

/// Converts a global `frame` on a display whose full desktop bounds are `screen` into
/// display-local `(x, y, width, height)` points.
#[must_use]
pub const fn local_rect(frame: Rect, screen: Rect) -> (f32, f32, f32, f32) {
    (
        (frame.x - screen.x) as f32,
        (frame.y - screen.y) as f32,
        frame.width as f32,
        frame.height as f32,
    )
}

#[must_use]
pub const fn native(id: u32) -> DisplayTarget {
    DisplayTarget::Native(NativeDisplayId::MacOS(id))
}

#[cfg(target_os = "macos")]
#[must_use]
pub fn display_ids() -> HashMap<String, u32> {
    spaceman::macos::display_ids()
}

#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn display_ids() -> HashMap<String, u32> {
    HashMap::new()
}

/// Whether macOS still reports native display `id` as connected.
#[must_use]
pub fn display_is_connected(id: u32) -> bool {
    display_ids().values().any(|&connected| connected == id)
}

#[cfg(target_os = "macos")]
#[must_use]
pub fn reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn reduce_motion() -> bool {
    false
}

/// Dispatches bridge overlay news across the Switcher, HUD, Window Overlay, Drag Outline,
/// Focus Cues, and Ghost Slots drivers on the main thread.
pub(crate) fn apply_news(ui: &crate::Ui, news: &mut spaceman::app::UiNews) {
    if let (Some(switcher_state), Some(driver)) = (news.switcher.take(), &ui.switcher_driver) {
        if switcher_state.open
            && let Some(hud) = &ui.hud_driver
        {
            hud.dismiss();
        }
        driver.apply(switcher_state);
    }
    let switcher_open = ui
        .switcher_driver
        .as_ref()
        .is_some_and(crate::switcher::SwitcherDriver::is_open);
    if !switcher_open && let Some(driver) = &ui.hud_driver {
        if let Some(hud_scrub) = news.hud_scrub.take() {
            driver.scrub(hud_scrub);
        }
        if let Some(hud_event) = news.hud.take() {
            driver.trigger(hud_event);
        }
        if let Some(toast) = news.toast.take() {
            driver.trigger_toast(toast);
        }
    }
    if let (Some(overlay), Some(driver)) = (news.window_overlay.take(), &ui.window_overlay) {
        driver.apply(overlay);
    }
    if let (Some(drag_outline), Some(driver)) = (news.drag_outline.take(), &ui.drag_overlay) {
        driver.apply(drag_outline);
    }
    if let (Some(focus_cues), Some(driver)) = (news.focus_cues.take(), &ui.focus_overlay) {
        driver.apply(focus_cues);
    }
    crate::ghost_overlay::sync_live(
        ui.ghost_overlay.as_ref(),
        news.ghost_displays.take(),
        switcher_open,
        ui.agent.as_ref(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_pools_match_hud_max_displays() {
        assert_eq!(HUD_PANEL_NAMES.len(), HUD_MAX_DISPLAYS);
        assert_eq!(WINDOW_OVERLAY_PANEL_NAMES.len(), HUD_MAX_DISPLAYS);
        assert_eq!(DIM_PANEL_NAMES.len(), HUD_MAX_DISPLAYS);
        assert_eq!(GHOST_PANEL_NAMES.len(), HUD_MAX_DISPLAYS);
        assert_eq!(PANEL_POOL_SIZE, 8);
    }

    #[test]
    fn assign_panels_preserves_existing_slots_and_caps_at_pool_size() {
        let current = vec![Some(10u32), Some(20u32), None];
        assert_eq!(
            assign_panels(&current, &[20, 30, 40, 50]),
            vec![Some(30), Some(20), Some(40)]
        );

        let names = vec![Some("main".to_owned()), Some("left".to_owned())];
        assert_eq!(
            assign_panels(&names, &["left".to_owned(), "right".to_owned()]),
            vec![Some("right".to_owned()), Some("left".to_owned())]
        );
    }

    #[test]
    fn local_rect_handles_negative_display_origins() {
        let screen = Rect {
            x: -1440,
            y: -200,
            width: 1440,
            height: 2560,
        };
        let frame = Rect {
            x: -720,
            y: -170,
            width: 720,
            height: 2530,
        };
        assert_eq!(local_rect(frame, screen), (720.0, 30.0, 720.0, 2530.0));
    }
}
