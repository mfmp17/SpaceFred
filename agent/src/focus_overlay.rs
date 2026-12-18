//! Non-activating click-through focus cues for `[labs] focus_border` and
//! `[labs] dim_inactive_displays` (#886).
//!
//! Draws two independent, zero-title visual cues with `OverlayInput::None` at
//! `spaceman::macos::CLICK_THROUGH_OVERLAY_LEVEL` (below Dock, Spotlight, Menu Bar,
//! Workspace HUD, Window Overlay, and Desk Switcher; skipped by Focus follows mouse):
//! - A crisp rounded focus ring over the active window on its display (`Spaceman Focus Border`).
//! - A subtle dark veil over each inactive display when multiple displays are connected
//!   (`Spaceman Focus Dim 1..4`).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use rune::{
    Color, Cx, DisplayTarget, El, KeyPolicy, NativeDisplayId, OverlayHandle, OverlayInput,
    OverlayOptions, OverlayPlacement, OverlaySpec, Spring, Tx, el,
};
use spaceman::{
    app::{UiFocusBorder, UiFocusCues},
    macos::CLICK_THROUGH_OVERLAY_LEVEL,
};

use crate::overlay::{self, DIM_PANEL_NAMES, DISPLAY_CHECK, PanelAction, REVEAL_FADE};

/// Matches macOS window corners (`window_overlay::dim::RADIUS` and `drag_overlay::RADIUS`).
pub const RADIUS: f32 = 12.0;
pub const BORDER_WIDTH: f32 = 2.0;
pub const BORDER_ALPHA: f32 = 0.92;
/// Subtle dark veil over inactive displays: dark enough that your eyes snap to the active
/// monitor, light enough that reference docs and chat stay readable.
pub const DIM_ALPHA: f32 = 0.24;
/// Travel spring between focused windows on the same display.
pub const TRAVEL: Spring = Spring::new(0.14, 0.0);

const BORDER_LEAVE_FADE: Duration = Duration::from_millis(90);
const DIM_FADE: Duration = Duration::from_millis(110);

#[derive(Default)]
struct BorderState {
    border: Option<UiFocusBorder>,
    display: Option<u32>,
    visible: bool,
    reduce_motion: bool,
    topology_poll: Option<Arc<dyn Fn() + Send + Sync>>,
    watch_topology: bool,
}

impl BorderState {
    fn apply(
        &mut self,
        next: Option<(UiFocusBorder, u32)>,
        connected_ids: &[u32],
        reduce_motion: bool,
        watch_topology: bool,
    ) -> PanelAction {
        self.watch_topology = watch_topology;
        match next {
            Some((border, display)) => {
                let retarget = self.display != Some(display);
                let was_visible = self.visible;
                if was_visible
                    && !retarget
                    && self.border.as_ref() == Some(&border)
                    && self.reduce_motion == reduce_motion
                {
                    return PanelAction::Noop;
                }
                self.display = Some(display);
                self.visible = true;
                self.border = Some(border);
                self.reduce_motion = reduce_motion;
                let instant = !was_visible || retarget || reduce_motion;
                if was_visible {
                    PanelAction::Update {
                        display,
                        retarget,
                        instant,
                    }
                } else {
                    PanelAction::Show {
                        display,
                        retarget,
                        instant,
                    }
                }
            }
            None => {
                if !self.visible {
                    return PanelAction::Noop;
                }
                // Keep `self.border` mounted so the NSPanel fade-out animates the painted
                // ring cleanly in WindowServer instead of snapping to an empty tree. Hide
                // immediately if the panel's display disconnected so macOS never fades a
                // relocated panel out over the surviving display.
                let disconnected = self.display.is_some_and(|id| !connected_ids.contains(&id));
                self.visible = false;
                self.display = None;
                self.reduce_motion = reduce_motion;
                PanelAction::Hide {
                    instant: reduce_motion || disconnected,
                }
            }
        }
    }
}

#[derive(Default)]
struct DimState {
    display: Option<u32>,
    visible: bool,
    reduce_motion: bool,
}

impl DimState {
    fn apply(
        &mut self,
        next: Option<u32>,
        connected_ids: &[u32],
        reduce_motion: bool,
    ) -> PanelAction {
        match next {
            Some(display) => {
                let retarget = self.display != Some(display);
                let was_visible = self.visible;
                if was_visible && !retarget && self.reduce_motion == reduce_motion {
                    return PanelAction::Noop;
                }
                self.display = Some(display);
                self.visible = true;
                self.reduce_motion = reduce_motion;
                let instant = !was_visible || retarget || reduce_motion;
                if was_visible {
                    PanelAction::Update {
                        display,
                        retarget,
                        instant,
                    }
                } else {
                    PanelAction::Show {
                        display,
                        retarget,
                        instant,
                    }
                }
            }
            None => {
                if !self.visible {
                    return PanelAction::Noop;
                }
                let disconnected = self.display.is_some_and(|id| !connected_ids.contains(&id));
                self.visible = false;
                self.display = None;
                self.reduce_motion = reduce_motion;
                PanelAction::Hide {
                    instant: reduce_motion || disconnected,
                }
            }
        }
    }
}

#[must_use]
pub fn local_rect(border: &UiFocusBorder) -> (f32, f32, f32, f32) {
    overlay::local_rect(border.frame, border.screen)
}

#[must_use]
pub fn border_el(border: &UiFocusBorder, ring: Color) -> El {
    let (x, y, width, height) = local_rect(border);
    el().key(format!("focus-border-{}", border.display_id))
        .absolute(x, y)
        .size(width, height)
        .radius(RADIUS)
        .continuous_corners()
        .border(BORDER_WIDTH, ring.alpha(BORDER_ALPHA))
        .motion(TRAVEL)
        .a11y_hidden()
}

struct SharedPanels {
    dims: Vec<OverlayHandle<DimState>>,
    assigned: Vec<Option<u32>>,
    desired: UiFocusCues,
    last_connected: HashMap<String, u32>,
}

#[derive(Clone)]
pub struct FocusOverlayDriver {
    border: OverlayHandle<BorderState>,
    shared: Arc<Mutex<SharedPanels>>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn install<S: 'static>(app: &mut rune::App<S>) -> FocusOverlayDriver {
    let border_spec = OverlaySpec::new("Spaceman Focus Border", (800.0, 600.0), border_view)
        .options(OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            input: OverlayInput::None,
            keys: KeyPolicy::None,
            prewarm: false,
            ..Default::default()
        })
        .macos_level(CLICK_THROUGH_OVERLAY_LEVEL as isize)
        .animate_reveal()
        .release_gpu_when_hidden()
        .poll(topology_poll);
    let border = app.overlay(border_spec, BorderState::default());

    let dims: Vec<OverlayHandle<DimState>> = DIM_PANEL_NAMES
        .iter()
        .map(|&name| {
            let spec = OverlaySpec::new(name, (800.0, 600.0), dim_view)
                .options(OverlayOptions {
                    placement: Some(OverlayPlacement::FullScreen),
                    input: OverlayInput::None,
                    keys: KeyPolicy::None,
                    prewarm: false,
                    ..Default::default()
                })
                .macos_level(CLICK_THROUGH_OVERLAY_LEVEL as isize)
                .release_gpu_when_hidden();
            app.overlay(spec, DimState::default())
        })
        .collect();
    let assigned = vec![None; dims.len()];

    let driver = FocusOverlayDriver {
        border: border.clone(),
        shared: Arc::new(Mutex::new(SharedPanels {
            dims,
            assigned,
            desired: UiFocusCues::default(),
            last_connected: HashMap::new(),
        })),
    };
    let poll_driver = driver.clone();
    border.update(move |state, _| {
        state.topology_poll = Some(Arc::new(move || poll_driver.recheck_topology()));
    });
    driver
}

impl FocusOverlayDriver {
    /// Call on the main thread, where connected displays and Reduce Motion are read.
    pub fn apply(&self, cues: UiFocusCues) {
        let connected = overlay::display_ids();
        let reduce_motion = overlay::reduce_motion();
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        shared.desired = cues;
        shared.last_connected.clone_from(&connected);
        self.reconcile_locked(&mut shared, &connected, reduce_motion);
    }

    fn recheck_topology(&self) {
        let connected = overlay::display_ids();
        let reduce_motion = overlay::reduce_motion();
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        if shared.last_connected == connected {
            return;
        }
        shared.last_connected.clone_from(&connected);
        self.reconcile_locked(&mut shared, &connected, reduce_motion);
    }

    fn reconcile_locked(
        &self,
        shared: &mut SharedPanels,
        connected: &HashMap<String, u32>,
        reduce_motion: bool,
    ) {
        let watch_topology =
            shared.desired.border.is_some() || !shared.desired.dimmed_displays.is_empty();
        let connected_ids: Vec<u32> = connected.values().copied().collect();
        let border_connected = connected_ids.clone();
        let next_border = shared.desired.border.as_ref().and_then(|border| {
            let native = *connected.get(&border.display_id)?;
            Some((border.clone(), native))
        });
        let border_handle = self.border.clone();
        self.border.update_if(move |state, tx| {
            let was_watching = state.watch_topology;
            let action = state.apply(
                next_border,
                &border_connected,
                reduce_motion,
                watch_topology,
            );
            if watch_topology && (!was_watching || action != PanelAction::Noop) {
                tx.wake_after(DISPLAY_CHECK);
            }
            match action {
                PanelAction::Noop => false,
                PanelAction::Show {
                    display,
                    retarget,
                    instant,
                } => {
                    if retarget {
                        border_handle
                            .set_display(DisplayTarget::Native(NativeDisplayId::MacOS(display)));
                    }
                    if instant {
                        tx.instant();
                    }
                    if reduce_motion {
                        border_handle.show();
                    } else {
                        border_handle.fade_in(REVEAL_FADE);
                    }
                    true
                }
                PanelAction::Update {
                    display,
                    retarget,
                    instant,
                } => {
                    if retarget {
                        border_handle
                            .set_display(DisplayTarget::Native(NativeDisplayId::MacOS(display)));
                    }
                    if instant {
                        tx.instant();
                    }
                    true
                }
                PanelAction::Hide { instant } => {
                    if instant {
                        tx.instant();
                        border_handle.hide();
                    } else {
                        border_handle.fade_out(BORDER_LEAVE_FADE);
                    }
                    false
                }
            }
        });

        let mut wanted_dims: Vec<u32> = shared
            .desired
            .dimmed_displays
            .iter()
            .filter_map(|id| connected.get(id).copied())
            .collect();
        wanted_dims.sort_unstable();
        wanted_dims.dedup();
        let next_assigned = overlay::assign_panels(&shared.assigned, &wanted_dims);
        shared.assigned.clone_from(&next_assigned);
        for (handle, target) in shared.dims.iter().zip(next_assigned) {
            let panel = handle.clone();
            let dim_connected = connected_ids.clone();
            handle.update_if(move |state, tx| {
                match state.apply(target, &dim_connected, reduce_motion) {
                    PanelAction::Noop => false,
                    PanelAction::Show {
                        display,
                        retarget,
                        instant,
                    } => {
                        if retarget {
                            panel.set_display(DisplayTarget::Native(NativeDisplayId::MacOS(
                                display,
                            )));
                        }
                        if instant {
                            tx.instant();
                        }
                        if reduce_motion {
                            panel.show();
                        } else {
                            panel.fade_in(DIM_FADE);
                        }
                        true
                    }
                    PanelAction::Update {
                        display,
                        retarget,
                        instant,
                    } => {
                        if retarget {
                            panel.set_display(DisplayTarget::Native(NativeDisplayId::MacOS(
                                display,
                            )));
                        }
                        if instant {
                            tx.instant();
                        }
                        true
                    }
                    PanelAction::Hide { instant } => {
                        if instant {
                            tx.instant();
                            panel.hide();
                        } else {
                            panel.fade_out(DIM_FADE);
                        }
                        false
                    }
                }
            });
        }
    }
}

fn topology_poll(state: &mut BorderState, _clock: f64, tx: &mut Tx) -> bool {
    if !state.watch_topology {
        return false;
    }
    if let Some(check) = state.topology_poll.clone() {
        check();
    }
    if state.watch_topology {
        tx.wake_after(DISPLAY_CHECK);
    }
    false
}

fn border_view(state: &BorderState, cx: &mut Cx<BorderState>) -> El {
    if state.reduce_motion {
        cx.reduced_motion(true);
    }
    let ring = rune_theme_opencode::kit(cx.system_dark()).c.border_focus;
    let content = state.border.as_ref().map(|border| border_el(border, ring));
    el().key("focus-border-overlay")
        .w_full()
        .h_full()
        .a11y_hidden()
        .children(content)
}

fn dim_view(_state: &DimState, _cx: &mut Cx<DimState>) -> El {
    // Painted unconditionally so AppKit's `fade_in`/`fade_out` animates a static
    // solid veil cleanly in WindowServer with zero flex collapse or GPU redraws.
    el().key("focus-dim-overlay")
        .w_full()
        .h_full()
        .fill(Color::BLACK.alpha(DIM_ALPHA))
        .a11y_hidden()
}

#[cfg(test)]
mod tests {
    use super::*;
    use spaceman::Rect;

    fn sample(display_id: &str, screen: Rect, frame: Rect) -> UiFocusBorder {
        UiFocusBorder {
            display_id: display_id.into(),
            screen,
            frame,
        }
    }

    #[test]
    fn assign_dim_panels_keeps_existing_slots_stable_and_clears_active_display() {
        // Initially empty -> assigns displays 2 and 3 to slots 0 and 1.
        let first = overlay::assign_panels(&[None, None, None, None], &[2, 3]);
        assert_eq!(first, vec![Some(2), Some(3), None, None]);

        // Focus moves from display 1 to display 2 -> display 3 stays in slot 1 without moving,
        // and display 1 takes slot 0.
        let second = overlay::assign_panels(&first, &[1, 3]);
        assert_eq!(second, vec![Some(1), Some(3), None, None]);

        // Clearing hides all panels.
        assert_eq!(
            overlay::assign_panels(&second, &[]),
            vec![None, None, None, None]
        );
    }

    #[test]
    fn border_state_glides_on_same_display_snaps_across_displays_and_preserves_frame_on_hide() {
        let screen_a = Rect {
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let screen_b = Rect {
            x: 2560,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let left = sample(
            "a",
            screen_a,
            Rect {
                x: 0,
                y: 30,
                width: 1280,
                height: 1410,
            },
        );
        let right = sample(
            "a",
            screen_a,
            Rect {
                x: 1280,
                y: 30,
                width: 1280,
                height: 1410,
            },
        );
        let other = sample(
            "b",
            screen_b,
            Rect {
                x: 2560,
                y: 30,
                width: 2560,
                height: 1410,
            },
        );

        let both = [1, 2];
        let mut state = BorderState::default();
        assert_eq!(state.apply(None, &both, false, false), PanelAction::Noop);
        assert_eq!(
            state.apply(Some((left.clone(), 1)), &both, false, true),
            PanelAction::Show {
                display: 1,
                retarget: true,
                instant: true,
            }
        );
        assert_eq!(
            state.apply(Some((left, 1)), &both, false, true),
            PanelAction::Noop
        );
        assert_eq!(
            state.apply(Some((right, 1)), &both, false, true),
            PanelAction::Update {
                display: 1,
                retarget: false,
                instant: false,
            }
        );
        assert_eq!(
            state.apply(Some((other.clone(), 2)), &both, false, true),
            PanelAction::Update {
                display: 2,
                retarget: true,
                instant: true,
            }
        );
        // Hiding while display stays connected preserves `state.border` for smooth fade_out.
        assert_eq!(
            state.apply(None, &both, false, false),
            PanelAction::Hide { instant: false }
        );
        assert!(!state.visible);
        assert_eq!(state.border, Some(other.clone()));
        assert_eq!(state.apply(None, &both, false, false), PanelAction::Noop);

        // Unplugging the panel's display hides immediately so macOS never fades a relocated panel.
        assert_eq!(
            state.apply(Some((other, 2)), &both, false, true),
            PanelAction::Show {
                display: 2,
                retarget: true,
                instant: true,
            }
        );
        assert_eq!(
            state.apply(None, &[1], false, false),
            PanelAction::Hide { instant: true }
        );
    }

    #[test]
    fn dim_state_tracks_visibility_retarget_and_disconnect_hide() {
        let all = [1, 2, 3];
        let mut state = DimState::default();
        assert_eq!(state.apply(None, &all, false), PanelAction::Noop);
        assert_eq!(
            state.apply(Some(2), &all, false),
            PanelAction::Show {
                display: 2,
                retarget: true,
                instant: true,
            }
        );
        assert_eq!(state.apply(Some(2), &all, false), PanelAction::Noop);
        assert_eq!(
            state.apply(Some(3), &all, false),
            PanelAction::Update {
                display: 3,
                retarget: true,
                instant: true,
            }
        );
        assert_eq!(
            state.apply(None, &all, false),
            PanelAction::Hide { instant: false }
        );
        assert!(!state.visible);
        assert_eq!(state.apply(None, &all, false), PanelAction::Noop);

        // Unplugging display 3 hides instantaneously rather than fading over the surviving screen.
        assert_eq!(
            state.apply(Some(3), &all, false),
            PanelAction::Show {
                display: 3,
                retarget: true,
                instant: true,
            }
        );
        assert_eq!(
            state.apply(None, &[1, 2], false),
            PanelAction::Hide { instant: true }
        );
    }
}
