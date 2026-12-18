//! The Desk Switcher's stage: the `⌘Tab` app pill on top and, [`look::PILL_GAP`] below, one
//! straight row of desks, each its own Liquid Glass capsule ([`look::glass`]) with its windows
//! straight on the glass ([`look::DESK_INSET`] in, concentric with its corners) under a
//! concentric corner badge, then, [`look::FLOAT_BREATH`] past the last desk, one round glass orb
//! per floating window, all under one critically damped springing focus ring. No tray, no header
//! row. The row's contents rest at [`look::DOCK_REST_OPACITY`] while Tab flicks through apps and
//! wake (full strength, a [`look::DOCK_LIFT`] lift) under the pointer, from the arrow keys or
//! while dragging. No footer, never a window title. Shared between the live overlay and
//! Playground scenes.

use std::collections::HashMap;

use rune::{Cursor, El, Transition, el, row, text, tok::motion::pair::SETTLE};
use spaceman::{
    WorkspaceId,
    app::{UiSwitcherSelection, UiSwitcherState},
};

use super::{
    SwitcherOverlay,
    drag::{DragState, ghost},
    layout::{CardContent, CardLayout, DropTarget, FloatSection, RingTarget},
    look,
    pill::{StageLayout, render_pill, text_width},
    tiles,
};
use crate::{apps, hud::Icons};

/// Inputs to one build of the Desk Switcher stage.
#[derive(Clone, Copy)]
pub struct StageView<'a> {
    pub state: &'a UiSwitcherState,
    /// Effective selection (local pointer hover overrides while hovered, else session selection).
    pub selected: Option<UiSwitcherSelection>,
    /// True while visible; false during exit transition.
    pub shown: bool,
    /// True on the first frame after opening so the focus ring lands immediately where it starts.
    pub fresh: bool,
    /// Reduce Motion: fade in place, cross-fade focus ring without travel.
    pub still: bool,
    pub icons: &'a Icons,
    /// Sharper icons for the top row, which draws them far bigger than [`Self::icons`] covers.
    pub pill_icons: &'a Icons,
    pub names: &'a HashMap<String, String>,
    pub hair: f32,
    /// Dark or Light appearance.
    pub pal: look::Palette,
    pub live: bool,
    /// The pointer is over the desk row.
    pub dock_hovered: bool,
    pub drag: Option<&'a DragState>,
    /// How tall a box the stage is centred in: it drops so the pill sits at that box's
    /// vertical centre, as far as the desks still fit.
    pub room: f32,
}

impl StageView<'_> {
    /// A drag past its slop is under way.
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some_and(|drag| drag.moved)
    }

    /// Where the drag would land, while dragging.
    fn drop_target(&self) -> Option<DropTarget> {
        self.drag.filter(|drag| drag.moved)?.target
    }

    fn dock_awake(&self) -> bool {
        self.state.in_desks || self.dock_hovered || self.dragging()
    }

    /// How far the desk row has lifted: what a point on its canvas needs to land where it shows.
    #[must_use]
    pub fn dock_lift(&self) -> f32 {
        if self.dock_awake() {
            look::DOCK_LIFT
        } else {
            0.0
        }
    }

    /// The `D` filter is on and `workspace` isn't the current one.
    pub(super) fn dims(&self, workspace: WorkspaceId) -> bool {
        self.state.current_only && current_workspace(self) != Some(workspace)
    }

    /// The desk holding the selection.
    fn holds_selection(&self, workspace: WorkspaceId) -> bool {
        self.selected.is_some_and(|sel| sel.workspace == workspace)
    }
}

/// Complete Desk Switcher stage wrapped in its entrance/exit motion.
pub fn render_stage(view: &StageView<'_>) -> El {
    let (spring, opacity) = if view.shown {
        (look::ENTER, 1.0)
    } else {
        (look::EXIT, 0.0)
    };
    let rest = view.shown || view.still;
    let layout = StageLayout::build(view.state, view.dragging());
    let mut stage = el()
        .key("switcher-stage")
        .size(layout.width, layout.height)
        .child(render_pill(view, &layout))
        .child(render_dock(view, &layout));
    if let Some(drag) = view.drag.filter(|drag| drag.moved) {
        stage = stage.child(ghost(view, drag, layout.width));
    }
    if view.fresh {
        stage = stage.instant_changes();
    }
    row()
        .key("switcher-slot")
        .center()
        .pt(layout.centring_lift(view.room))
        .opacity(opacity)
        .opacity_motion(spring)
        .scale(if rest { 1.0 } else { look::REST_SCALE })
        .scale_motion(spring)
        .offset(0.0, if rest { 0.0 } else { look::ENTER_DROP })
        .offset_motion(spring)
        .child(stage)
}

/// Lifts `element` with the waking desk row.
fn lifted(view: &StageView<'_>, element: El) -> El {
    element
        .offset(0.0, -view.dock_lift())
        .offset_motion(look::WAKE)
}

/// The desk row: no glass of its own, only the box the pointer wakes. Its glass capsules and
/// orbs come first, then one layer of everything drawn over the glass.
fn render_dock(view: &StageView<'_>, stage: &StageLayout) -> El {
    let [x, y, w, h] = stage.dock;
    let layout = &stage.canvas;
    let mut dock = el().key("switcher-dock").absolute(x, y).size(w, h);
    if view.live {
        dock = dock
            .hit()
            .on_background_press(|_: &mut SwitcherOverlay| {})
            .on_hover_change(|overlay: &mut SwitcherOverlay, inside, _| {
                overlay.on_dock_hover(inside);
            });
    }
    for card in &layout.cards {
        dock = dock.child(desk_glass(view, card));
    }
    if let Some(floats) = &layout.floats {
        dock = dock.children(orb_glass(view, floats));
    }
    dock.child(ink(view, stage))
}

/// Everything drawn over the glass, in canvas space: desk tints and drop highlights, empty
/// desks' numerals, every window, the corner badges and the focus ring.
fn ink(view: &StageView<'_>, stage: &StageLayout) -> El {
    let layout = &stage.canvas;
    let mut ink = el()
        .key("switcher-dock-ink")
        .absolute(0.0, 0.0)
        .size(layout.width, layout.height)
        .opacity(if view.dock_awake() {
            1.0
        } else {
            look::DOCK_REST_OPACITY
        })
        .opacity_motion(look::WAKE);
    for card in &layout.cards {
        ink = ink.children(desk_ink(view, card));
    }
    if let Some(floats) = &layout.floats {
        ink = ink.children(orb_ink(view, floats));
    }
    // Windows are the layer's own children, keyed by window, so one that moves to another desk,
    // or floats, flies there.
    for card in &layout.cards {
        ink = ink.children(tiles::windows(view, card, stage));
    }
    if let Some(floats) = &layout.floats {
        ink = ink.children(tiles::floats(view, floats, stage));
    }
    for card in &layout.cards {
        ink = ink.children(badge(view, card));
    }
    if let Some(selection) = view.selected
        && let Some(ring) = layout
            .focus_ring_for(selection)
            .or_else(|| layout.screen_ring_for(selection.workspace))
    {
        ink = ink.child(focus_ring(view, ring, selection));
    }
    lifted(view, ink)
}

/// A desk's own Liquid Glass capsule; an empty one is a target in itself.
fn desk_glass(view: &StageView<'_>, card: &CardLayout) -> El {
    let ws = card.workspace;
    let wk = ws.unique_key();
    let [sx, sy, sw, sh] = card.screen;
    let mut desk = look::glass(
        el().key(format!("desk-{wk}"))
            .absolute(sx, sy)
            .size(sw, sh)
            .opacity(if view.dims(ws) { 0.38 } else { 1.0 })
            .opacity_motion(look::HOVER),
        look::DESK_RADIUS,
        view.hair,
        view.pal,
        view.live,
    );
    if matches!(card.content, CardContent::Empty) {
        let selection = UiSwitcherSelection {
            workspace: ws,
            target: None,
        };
        desk = wire_press(
            desk,
            view.live,
            selection,
            format!("Switch to empty workspace {ws}"),
        );
    } else {
        desk = desk.a11y_hidden();
    }
    lifted(view, desk)
}

/// What a desk shows over its glass: the faint light of the desk holding the selection, or a
/// drag's highlight, and an empty desk's quiet numeral.
fn desk_ink(view: &StageView<'_>, card: &CardLayout) -> Vec<El> {
    let ws = card.workspace;
    let wk = ws.unique_key();
    let pal = view.pal;
    let [sx, sy, sw, sh] = card.screen;
    let opacity = if view.dims(ws) { 0.38 } else { 1.0 };
    let hot = view.drop_target() == Some(DropTarget::Desk(ws));
    let lit = view.holds_selection(ws) && !view.dragging();
    let mut out = Vec::new();
    if hot || lit {
        let mut light = el()
            .key(format!("desk-light-{wk}"))
            .absolute(sx, sy)
            .size(sw, sh)
            .radius(look::DESK_RADIUS)
            .continuous_corners()
            .a11y_hidden();
        light = if hot {
            let (fill, stroke) = pal.hot();
            light.fill(fill).border(1.5, stroke)
        } else {
            light.fill(pal.desk_tint())
        };
        out.push(light.transition(Transition::opacity().springs(SETTLE)));
    }
    if matches!(card.content, CardContent::Empty) {
        out.push(
            row()
                .key(format!("desk-empty-{wk}"))
                .absolute(sx, sy)
                .size(sw, sh)
                .center()
                .opacity(opacity)
                .a11y_hidden()
                .child(
                    text(ws.to_string())
                        .key(format!("desk-empty-num-{wk}"))
                        .font(look::empty_numeral_style())
                        .color(pal.empty_numeral()),
                ),
        );
    }
    out
}

/// An occupied desk's workspace badge, centred on the capsule's corner arc centre, over its
/// corner tile: solid on the desk holding the selection, soft frost elsewhere. A two-character
/// label widens it into a pill from the same left cap.
fn badge(view: &StageView<'_>, card: &CardLayout) -> Option<El> {
    if matches!(card.content, CardContent::Empty) {
        return None;
    }
    let ws = card.workspace;
    let wk = ws.unique_key();
    let label = ws.to_string();
    let active = view.holds_selection(ws);
    let (fill, ink) = view.pal.badge(active);
    let style = look::badge_style(active);
    let width = if label.chars().count() > 1 {
        (text_width(&label, style.size, style.weight) + 2.0 * look::BADGE_PAD_X).max(look::BADGE_D)
    } else {
        look::BADGE_D
    };
    let (x, y) = card.badge_origin();
    Some(
        row()
            .key(format!("desk-badge-{wk}"))
            .absolute(x, y)
            .size(width, look::BADGE_D)
            .radius(look::BADGE_R)
            .fill(fill)
            .center()
            .opacity(if view.dims(ws) { 0.38 } else { 1.0 })
            .a11y_hidden()
            .child(
                text(label)
                    .key(format!("desk-badge-num-{wk}"))
                    .font(style)
                    .color(ink),
            ),
    )
}

/// Every round glass orb past the desks: one per float, the `+N`, or a drag's drop orb.
fn orb_glass(view: &StageView<'_>, floats: &FloatSection) -> Vec<El> {
    let orb = |key: String, [x, y, w, h]: [f32; 4]| {
        lifted(
            view,
            look::glass(
                el().key(key).absolute(x, y).size(w, h).a11y_hidden(),
                look::ORB_RADIUS,
                view.hair,
                view.pal,
                view.live,
            ),
        )
    };
    let mut out: Vec<El> = floats
        .orbs
        .iter()
        .map(|float| {
            let ws = float.workspace;
            orb(format!("orb-{}", float.window_id), float.rect)
                .opacity(if view.dims(ws) { 0.38 } else { 1.0 })
                .opacity_motion(look::HOVER)
        })
        .collect();
    if let Some((rect, _)) = floats.more {
        out.push(orb("orb-more".to_owned(), rect));
    }
    if let Some(rect) = floats.pocket {
        out.push(
            orb("orb-drop".to_owned(), rect)
                .label("Float")
                .transition(Transition::opacity().springs(SETTLE)),
        );
    }
    out
}

/// What the orbs show over their glass: a drag's highlight on each, the `+N`, and the drop
/// orb's float glyph.
fn orb_ink(view: &StageView<'_>, floats: &FloatSection) -> Vec<El> {
    let pal = view.pal;
    let hot = view.drop_target() == Some(DropTarget::Float);
    let mut out = Vec::new();
    if hot {
        let (fill, stroke) = pal.hot();
        let rects = floats
            .orbs
            .iter()
            .map(|float| float.rect)
            .chain(floats.more.map(|(rect, _)| rect))
            .chain(floats.pocket);
        out.extend(rects.enumerate().map(|(index, [x, y, w, h])| {
            el().key(format!("orb-hot-{index}"))
                .absolute(x, y)
                .size(w, h)
                .radius(look::ORB_RADIUS)
                .fill(fill)
                .border(1.5, stroke)
                .a11y_hidden()
        }));
    }
    if let Some(([x, y, w, h], count)) = floats.more {
        out.push(
            row()
                .key("orb-more-label")
                .absolute(x, y)
                .size(w, h)
                .center()
                .a11y_hidden()
                .child(
                    text(format!("+{count}"))
                        .key("orb-more-num")
                        .font(look::more_style())
                        .color(pal.quiet()),
                ),
        );
    }
    if let Some([x, y, w, h]) = floats.pocket {
        let ink = if hot { pal.text() } else { pal.quiet() };
        out.push(
            row()
                .key("orb-drop-glyph")
                .absolute(x, y)
                .size(w, h)
                .center()
                .a11y_hidden()
                .child(tiles::float_glyph(look::FLOAT_GLYPH, ink))
                .transition(Transition::opacity().springs(SETTLE)),
        );
    }
    out
}

/// The single springing selection focus ring: a crisp highlight on the selection's own edge,
/// above the tiles, never taking the pointer.
fn focus_ring(view: &StageView<'_>, ring: RingTarget, selection: UiSwitcherSelection) -> El {
    let key = if view.still {
        format!(
            "switcher-ring-{}-{:?}",
            selection.workspace.unique_key(),
            selection.target
        )
    } else {
        "switcher-focus-ring".to_owned()
    };
    let outset = look::RING_OUTSET;
    let mut ring_el = el()
        .key(key)
        .absolute(ring.x - outset, ring.y - outset)
        .size(ring.w + 2.0 * outset, ring.h + 2.0 * outset)
        .radius(ring.radius + outset)
        .continuous_corners()
        .border(look::RING_STROKE, view.pal.ring())
        .opacity(if view.dragging() { 0.0 } else { 1.0 })
        .opacity_motion(look::HOVER)
        .transition(Transition::opacity().springs(SETTLE))
        .a11y_hidden();
    if !view.still && !view.fresh {
        ring_el = ring_el
            .motion(look::RING)
            .lead(look::RING_LEAD, look::RING_TRAIL);
    }
    ring_el
}

/// The workspace the user is on.
pub(super) fn current_workspace(view: &StageView<'_>) -> Option<WorkspaceId> {
    view.state
        .snapshot
        .active
        .as_ref()
        .map(|w| w.workspace)
        .or_else(|| view.state.snapshot.displays.first().and_then(|d| d.visible))
}

/// A target that only hovers and presses: an empty desk.
pub(super) fn wire_press(
    element: El,
    live: bool,
    selection: UiSwitcherSelection,
    label: String,
) -> El {
    let element = element.role("button").label(label);
    if !live {
        return element;
    }
    element
        .cursor(Cursor::Pointer)
        .on_hover_change(move |overlay: &mut SwitcherOverlay, inside, _| {
            overlay.on_hover(selection, inside);
        })
        .on_press_tx(move |overlay: &mut SwitcherOverlay, _| {
            overlay.on_click(selection);
        })
}

/// The app's display name (never a window title).
pub(super) fn app_name(view: &StageView<'_>, bundle: Option<&str>) -> String {
    bundle.map_or_else(
        || "Window".to_owned(),
        |bundle| {
            view.names
                .get(bundle)
                .cloned()
                .unwrap_or_else(|| apps::fallback_name(bundle))
        },
    )
}

pub(super) fn app_icon(icons: &Icons, bundle: &str, size: f32) -> El {
    let base = el().key(format!("icon-{bundle}")).size(size, size);
    match icons.get(bundle) {
        Some(pixels) => base.pixels(pixels),
        None => {
            let initial = apps::fallback_name(bundle)
                .chars()
                .next()
                .map(String::from)
                .unwrap_or_default();
            base.radius(size * 0.24)
                .continuous_corners()
                .fill(rune::oklch(0.62, 0.02, 255.0))
                .center()
                .child(
                    text(initial)
                        .font(rune::TextStyle::new((size * 0.58).max(7.0), 600.0))
                        .color(look::white(0.95)),
                )
        }
    }
}
