//! Non-activating `⌘Tab` Desk Switcher overlay: a prewarmed `KeyPolicy::None` Rune `NSPanel`
//! drawn in clear Liquid Glass (`NSGlassEffectView`), Dark or Light with the system: a
//! native-speed `⌘Tab` app pill at macOS's own proportions (one big icon per app, MRU order,
//! window dots, one neutral springing selection square) and, below it, one row of separate glass
//! desk capsules (miniature windows straight on the glass via `hud::grow::scale_tile_in`, a
//! concentric corner badge on each occupied desk) and one round glass orb per floating window,
//! under a springing focus ring. Hover selects, a click commits, and any window or app icon drags
//! onto another desk or onto the orbs to float while the switcher stays open. Never shows window
//! titles or steals keyboard focus.

mod backdrop;
mod cards;
mod drag;
mod layout;
mod look;
mod pill;
mod stage;
#[cfg(test)]
mod tests;
mod tiles;

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use rune::{
    Align, Cx, DisplayTarget, El, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, ScreenEdge, Tx, row,
};
use spaceman::app::{UiSwitcherDrop, UiSwitcherSelection, UiSwitcherSnapshot, UiSwitcherState};

pub(crate) use stage::{SCENES, SwitcherPreview, stage};

use crate::{
    apps,
    hud::Icons,
    overlay::{self, DISPLAY_CHECK, REVEAL_FADE},
};

/// Generous fixed panel size, centred on the active display (still below a 1440 × 900 laptop
/// screen so hidden prewarming never affects Mission Control Space thumbnails, while keeping the
/// GPU swapchain warm for < 4 ms reveals). Wide enough for ten full 128 pt apps (1,382 pt) or the
/// widest desk row and its orbs with their shadows, and tall enough that the pill sits at its
/// exact centre with the desks and their shadows below.
const PANEL_SIZE: (f32, f32) = (1440.0, 760.0);
/// Native Liquid Glass views the panel may host: the pill, every desk capsule, every float orb
/// and the drag ghost. Matches Rune's per-window `MAX_NATIVE_MATERIALS_CAP` (64); Rune creates
/// `NSGlassEffectView` instances lazily for visible surfaces only.
const MAX_GLASS: usize = 64;
/// What each glass surface's Core Animation shadow needs past its edge (14 pt drop, 32 pt blur).
const SHADOW_REACH: f32 = 48.0;

/// Fast exit fade long enough for the collapse spring to settle before ordering out.
const LEAVE_FADE: Duration = Duration::from_millis(110);
/// First frame after opening settles the focus ring in place; the next frame enables spring travel.
const FRESH_MS: u64 = 16;

/// Pointer interaction sent from the live Desk Switcher panel to the agent loop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitcherAction {
    Hover(UiSwitcherSelection),
    Commit(UiSwitcherSelection),
    /// The display hosting the panel disconnected; cancel the session and disarm the tap.
    Cancel,
    /// A window dropped on a desk or the float orbs; the switcher stays open.
    Drop(UiSwitcherDrop),
}

/// Routes pointer hover/click actions from the overlay panel back to `UiBridge`.
pub type CommandSink = Arc<dyn Fn(SwitcherAction) + Send + Sync>;

/// Live panel state held inside Rune's overlay host.
pub(super) struct SwitcherOverlay {
    state: UiSwitcherState,
    shown: bool,
    fresh: bool,
    hovered: Option<UiSwitcherSelection>,
    /// The pointer is over the desk row, which wakes it.
    dock_hovered: bool,
    drag: Option<drag::DragState>,
    icons: Icons,
    pill_icons: Icons,
    names: HashMap<String, String>,
    reduce_motion: bool,
    display: Option<u32>,
    /// Last `(native_id, top_margin.to_bits())` applied to the Rune panel, cleared whenever
    /// the panel closes or its display disconnects so reopening (including onto `Primary`) or
    /// resizing/rotating the display always re-applies `set_display` and `set_placement`.
    applied_placement: Option<(Option<u32>, u32)>,
    open_flag: Arc<AtomicBool>,
    handle: Option<OverlayHandle<SwitcherOverlay>>,
    send: CommandSink,
}

impl SwitcherOverlay {
    fn new(open_flag: Arc<AtomicBool>, send: CommandSink) -> Self {
        Self {
            state: UiSwitcherState::default(),
            shown: false,
            fresh: true,
            hovered: None,
            dock_hovered: false,
            drag: None,
            icons: Icons::new(),
            pill_icons: Icons::new(),
            names: HashMap::new(),
            reduce_motion: false,
            display: None,
            applied_placement: None,
            open_flag,
            handle: None,
            send,
        }
    }

    fn needs_placement_update(&self, native_id: Option<u32>, top_margin: f32) -> bool {
        self.applied_placement != Some((native_id, top_margin.to_bits()))
    }

    fn handle_display_disconnected(&mut self) {
        self.shown = false;
        self.display = None;
        self.applied_placement = None;
        self.hovered = None;
        self.dock_hovered = false;
        self.drag = None;
        self.open_flag.store(false, Ordering::Release);
        if let Some(handle) = &self.handle {
            handle.hide();
        }
        (self.send)(SwitcherAction::Cancel);
    }

    fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.moved)
    }

    pub(super) fn on_hover(&mut self, selection: UiSwitcherSelection, inside: bool) {
        if !self.shown || self.dragging() {
            return;
        }
        if inside {
            if self.hovered != Some(selection) {
                self.hovered = Some(selection);
                (self.send)(SwitcherAction::Hover(selection));
            }
        } else if self.hovered == Some(selection) {
            self.hovered = None;
        }
    }

    /// The pointer entered app `index` in the pill: it selects that app's most recent window,
    /// unless one of its windows is already selected (`\`` may have picked another).
    pub(super) fn on_app_hover(&mut self, index: usize, inside: bool) {
        let Some(app) = self.state.apps.get(index) else {
            return;
        };
        let selected = self.hovered.or(self.state.selected);
        if inside && selected.is_some_and(|selected| app.windows.contains(&selected)) {
            return;
        }
        if let Some(&first) = app.windows.first() {
            self.on_hover(first, inside);
        }
    }

    pub(super) fn on_dock_hover(&mut self, inside: bool) {
        self.dock_hovered = inside && self.shown;
    }

    pub(super) fn on_click(&mut self, selection: UiSwitcherSelection) {
        if !self.shown {
            return;
        }
        self.shown = false;
        self.hovered = None;
        self.dock_hovered = false;
        self.drag = None;
        if let Some(handle) = &self.handle {
            handle.fade_out(LEAVE_FADE);
        }
        (self.send)(SwitcherAction::Commit(selection));
    }
}

struct DriverInner {
    handle: OverlayHandle<SwitcherOverlay>,
    apps: apps::Catalog,
    display: Option<String>,
    /// Bundle IDs whose small icon and display name have already been forwarded into `SwitcherOverlay`.
    sent_bundles: HashSet<String>,
    /// Bundle IDs whose large pill icon has already been forwarded into `SwitcherOverlay`.
    sent_pill_bundles: HashSet<String>,
}

/// Main-thread handle to the prewarmed Desk Switcher overlay panel.
#[derive(Clone)]
pub struct SwitcherDriver {
    inner: Arc<Mutex<DriverInner>>,
    open: Arc<AtomicBool>,
}

/// Installs the single prewarmed `KeyPolicy::None` Desk Switcher panel on `app`.
pub fn install<S: 'static>(
    app: &mut rune::App<S>,
    prewarm: bool,
    send: &CommandSink,
    shared_apps: apps::SharedCatalog,
) -> SwitcherDriver {
    let spec = OverlaySpec {
        name: "SpaceFred Desk Switcher",
        size: PANEL_SIZE,
        edge: ScreenEdge::Top,
        margin: 140.0,
        align: Align::Center,
        inset: 0.0,
        interactive: false,
        view: overlay_view,
    }
    .options(OverlayOptions {
        input: OverlayInput::Regions,
        keys: KeyPolicy::None,
        level: OverlayLevel::AboveStatus,
        prewarm,
        ..Default::default()
    })
    // Blend in sRGB, as Core Animation does, so the frost over Liquid Glass reads as a CALayer's.
    .srgb_blend(true)
    // Every desk and float orb is its own NSGlassEffectView: lift Rune's default cap of 4, past
    // which desks would silently fall back to flat fills.
    .max_native_materials(MAX_GLASS)
    .animate_reveal()
    .poll(overlay_poll);

    let open = Arc::new(AtomicBool::new(false));
    let handle = app.overlay(
        spec,
        SwitcherOverlay::new(Arc::clone(&open), Arc::clone(send)),
    );
    let inner_handle = handle.clone();
    handle.update(move |overlay, _| {
        overlay.handle = Some(inner_handle);
    });

    SwitcherDriver {
        inner: Arc::new(Mutex::new(DriverInner {
            handle,
            apps: apps::Catalog::with_shared(shared_apps),
            display: None,
            sent_bundles: HashSet::new(),
            sent_pill_bundles: HashSet::new(),
        })),
        open,
    }
}

impl SwitcherDriver {
    /// Whether the Desk Switcher panel is currently open on screen.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }

    /// Applies the latest `UiSwitcherState` from `UiNews::switcher`. Must be called on the main
    /// thread where display bounds, app icons and Reduce Motion are read.
    pub fn apply(&self, state: UiSwitcherState) {
        let was_open = self.open.swap(state.open, Ordering::AcqRel);
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        if !state.open {
            inner.display = None;
            if !was_open {
                return;
            }
            inner.handle.update(move |overlay, _| {
                overlay.shown = false;
                overlay.display = None;
                overlay.applied_placement = None;
                overlay.hovered = None;
                overlay.dock_hovered = false;
                overlay.drag = None;
                if let Some(handle) = &overlay.handle {
                    handle.fade_out(LEAVE_FADE);
                }
            });
            return;
        }

        let reduce_motion = overlay::reduce_motion();
        let new_bundles = unsent_bundles(bundles(&state.snapshot), &mut inner.sent_bundles);
        let (icons, names) = if new_bundles.is_empty() {
            (HashMap::new(), HashMap::new())
        } else {
            inner.apps.icons_and_names(&new_bundles)
        };
        let new_pill_bundles = unsent_bundles(pill_bundles(&state), &mut inner.sent_pill_bundles);
        let pill_icons = if new_pill_bundles.is_empty() {
            HashMap::new()
        } else {
            inner.apps.large_icons(&new_pill_bundles)
        };
        let sizes = display_sizes();
        let placement = target_display(&state.snapshot, &sizes);
        let retarget = inner.display != placement.id;
        inner.display = placement.id;

        let handle = inner.handle.clone();
        inner.handle.update(move |overlay, tx| {
            if retarget || overlay.needs_placement_update(placement.native_id, placement.top_margin)
            {
                handle.set_display(placement.target);
                handle.set_placement(Some(OverlayPlacement::Edge {
                    edge: ScreenEdge::Top,
                    margin: placement.top_margin,
                    align: Align::Center,
                    inset: 0.0,
                }));
                overlay.applied_placement =
                    Some((placement.native_id, placement.top_margin.to_bits()));
            }
            let opening = !overlay.shown;
            overlay.display = placement.native_id;
            overlay.state = state;
            if !icons.is_empty() {
                overlay.icons.extend(icons);
            }
            if !pill_icons.is_empty() {
                overlay.pill_icons.extend(pill_icons);
            }
            if !names.is_empty() {
                overlay.names.extend(names);
            }
            overlay.reduce_motion = reduce_motion;
            // Keyboard/session state updates take precedence over stale pointer hover.
            if overlay.hovered != overlay.state.selected {
                overlay.hovered = None;
            }
            if opening {
                overlay.shown = true;
                overlay.fresh = true;
                handle.fade_in(REVEAL_FADE);
                tx.wake_after(Duration::from_millis(FRESH_MS));
            } else {
                tx.wake_after(DISPLAY_CHECK);
            }
        });
    }
}

struct TargetPlacement {
    id: Option<String>,
    native_id: Option<u32>,
    target: DisplayTarget,
    top_margin: f32,
}

/// Chooses the display holding the active window (falling back to the first display or primary)
/// and computes the vertical top margin that centers `PANEL_SIZE` on that display, so the pill,
/// centred in the panel, lands at the display's centre as macOS's `⌘Tab` does.
fn target_display(
    snapshot: &UiSwitcherSnapshot,
    sizes: &HashMap<String, (u32, (f32, f32))>,
) -> TargetPlacement {
    let active_ws = snapshot.active.as_ref().map(|window| window.workspace);
    let preferred = active_ws
        .and_then(|ws| {
            snapshot.displays.iter().find(|display| {
                display.visible == Some(ws)
                    || display.workspaces.iter().any(|entry| entry.workspace == ws)
            })
        })
        .or_else(|| snapshot.displays.first());

    if let Some(display) = preferred
        && let Some(&(native_id, (_, height))) = sizes.get(&display.id)
    {
        return TargetPlacement {
            id: Some(display.id.clone()),
            native_id: Some(native_id),
            target: overlay::native(native_id),
            top_margin: ((height - PANEL_SIZE.1) / 2.0).max(0.0),
        };
    }

    TargetPlacement {
        id: None,
        native_id: None,
        target: DisplayTarget::Primary,
        top_margin: 140.0,
    }
}

/// Collects bundle IDs not yet recorded in `sent`, inserting each new one once.
fn unsent_bundles<'a>(
    bundle_ids: impl IntoIterator<Item = &'a String>,
    sent: &mut HashSet<String>,
) -> Vec<String> {
    let mut missing = Vec::new();
    for bundle_id in bundle_ids {
        if !sent.contains(bundle_id) {
            sent.insert(bundle_id.clone());
            missing.push(bundle_id.clone());
        }
    }
    missing
}

/// The apps in the top row, whose icons draw big enough to need [`apps::Catalog::large_icons`].
pub(super) fn pill_bundles(state: &UiSwitcherState) -> impl Iterator<Item = &String> {
    state.apps.iter().filter_map(|app| app.bundle.as_ref())
}

/// Every bundle ID referenced anywhere in `snapshot` (tiles, floats, history and the rest).
pub(super) fn bundles(snapshot: &UiSwitcherSnapshot) -> impl Iterator<Item = &String> {
    let from_displays = snapshot
        .displays
        .iter()
        .flat_map(|display| &display.workspaces)
        .flat_map(|ws| {
            let tiles = ws.tiles.iter().filter_map(|t| t.tile.bundle.as_ref());
            let floats = ws.floating.iter().filter_map(|f| f.bundle.as_ref());
            tiles.chain(floats)
        });
    let from_recent = snapshot
        .recent
        .iter()
        .chain(&snapshot.unvisited)
        .filter_map(|w| w.bundle.as_ref());
    from_displays.chain(from_recent)
}

#[cfg(target_os = "macos")]
fn display_sizes() -> HashMap<String, (u32, (f32, f32))> {
    spaceman::macos::display_sizes()
}

#[cfg(not(target_os = "macos"))]
fn display_sizes() -> HashMap<String, (u32, (f32, f32))> {
    HashMap::new()
}

fn overlay_poll(overlay: &mut SwitcherOverlay, _clock: f64, tx: &mut Tx) -> bool {
    if !overlay.shown {
        return false;
    }
    if let Some(display) = overlay.display
        && !overlay::display_is_connected(display)
    {
        overlay.handle_display_disconnected();
        return true;
    }
    tx.wake_after(DISPLAY_CHECK);
    if overlay.fresh {
        overlay.fresh = false;
        return true;
    }
    false
}

fn overlay_view(overlay: &SwitcherOverlay, cx: &mut Cx<SwitcherOverlay>) -> El {
    if overlay.reduce_motion {
        cx.reduced_motion(true);
    }
    let still = cx.is_reduced_motion();
    let hair = 1.0 / cx.env().scale;
    let selected = overlay.hovered.or(overlay.state.selected);
    let view = cards::StageView {
        state: &overlay.state,
        selected,
        shown: overlay.shown,
        fresh: overlay.fresh,
        still,
        icons: &overlay.icons,
        pill_icons: &overlay.pill_icons,
        names: &overlay.names,
        hair,
        pal: look::Palette::new(cx.system_dark()),
        live: true,
        dock_hovered: overlay.dock_hovered,
        drag: overlay.drag.as_ref(),
        room: PANEL_SIZE.1 - 2.0 * SHADOW_REACH,
    };
    let content = (overlay.shown || !overlay.state.snapshot.displays.is_empty())
        .then(|| cards::render_stage(&view));
    // While dragging, the whole panel takes the pointer, so crossing the air between the pill,
    // the desks and the orbs (or their shadows) never drops the drag to the window below.
    let capture = overlay.dragging().then(|| {
        rune::el()
            .key("switcher-drag-capture")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .hit()
            .cursor(rune::Cursor::Grabbing)
    });
    rune::el()
        .key("switcher-root")
        .w_full()
        .h_full()
        .children(capture)
        .child(
            row()
                .key("switcher-center")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .children(content),
        )
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn unsent_bundles_returns_only_new_entries_across_hover_updates() {
        let safari = "com.apple.Safari".to_owned();
        let terminal = "com.apple.Terminal".to_owned();
        let notes = "com.apple.Notes".to_owned();
        let mut sent = HashSet::new();

        assert_eq!(
            unsent_bundles([&safari, &terminal, &safari], &mut sent),
            vec![safari.clone(), terminal.clone()]
        );
        assert!(unsent_bundles([&safari, &terminal], &mut sent).is_empty());
        assert_eq!(
            unsent_bundles([&safari, &notes, &terminal], &mut sent),
            vec![notes]
        );
    }
}
