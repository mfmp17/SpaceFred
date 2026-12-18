//! The desk row's miniature windows: calm translucent rounded rectangles straight on each desk's
//! glass with the app's icon centred, no border or window chrome, Fullscreen stack decks, and each
//! floating window's icon dead centre in its orb. The selected window gets the focus ring's crisp
//! highlight and a brighter fill; the selected app's other windows a soft outline. Each is keyed
//! by its window, so a window moved to another desk, or floated, flies there on the reflow spring.

use rune::{Color, Cursor, El, el, row};
use spaceman::{SlotId, WorkspaceId, app::UiSwitcherSelection, window_mru::SwitchWindowTarget};

use super::{
    cards::{StageView, app_icon, app_name},
    drag::{DragSource, wire_drag},
    layout::{CardContent, CardLayout, FloatBox, FloatSection, TileBox},
    look,
    pill::StageLayout,
};

/// The floating-window glyph, `size` wide: two overlapping rounded sheets.
pub(super) fn float_glyph(size: f32, color: Color) -> El {
    let unit = size / 10.0;
    let (w, h, r, stroke) = (6.5 * unit, 6.0 * unit, 1.5 * unit, (unit * 1.1).max(1.0));
    el().key("float-glyph")
        .size(size, 9.0 * unit)
        .child(
            el().key("float-glyph-back")
                .absolute(0.0, 0.0)
                .size(w, h)
                .radius(r)
                .border(stroke, color.alpha(color.a * 0.6)),
        )
        .child(
            el().key("float-glyph-front")
                .absolute(3.5 * unit, 3.0 * unit)
                .size(w, h)
                .radius(r)
                .fill(color.alpha(color.a * 0.3))
                .border(stroke, color),
        )
        .a11y_hidden()
}

/// How one miniature window reads against the selection.
#[derive(Clone, Copy, PartialEq)]
enum Lit {
    Selected,
    /// Another window of the selected app.
    Sibling,
    Plain,
}

/// The selected window's app, for outlining its siblings.
fn selected_bundle<'a>(view: &StageView<'a>) -> Option<&'a str> {
    let selected = view.selected?;
    view.state
        .apps
        .iter()
        .find(|app| app.windows.contains(&selected))?
        .bundle
        .as_deref()
}

fn lit(view: &StageView<'_>, selection: UiSwitcherSelection, bundle: Option<&str>) -> Lit {
    if view.selected == Some(selection) && !view.dragging() {
        Lit::Selected
    } else if bundle.is_some() && bundle == selected_bundle(view) {
        Lit::Sibling
    } else {
        Lit::Plain
    }
}

/// Every window drawn on `card`: its tiles or Fullscreen deck.
pub(super) fn windows(view: &StageView<'_>, card: &CardLayout, stage: &StageLayout) -> Vec<El> {
    match &card.content {
        CardContent::Empty => Vec::new(),
        CardContent::Split(tiles) => tiles
            .iter()
            .map(|tile| tile_el(view, card, tile, stage, false))
            .collect(),
        CardContent::FullscreenSingle(tile) => vec![tile_el(view, card, tile, stage, false)],
        CardContent::FullscreenDeck {
            hero_rect,
            front_slot,
            chips,
        } => {
            let mut out = vec![hero(view, card, *hero_rect, *front_slot, chips)];
            out.extend(
                chips
                    .iter()
                    .map(|chip| tile_el(view, card, chip, stage, true)),
            );
            out
        }
    }
}

/// Every float's icon, each dead centre in its orb.
pub(super) fn floats(view: &StageView<'_>, section: &FloatSection, stage: &StageLayout) -> Vec<El> {
    section
        .orbs
        .iter()
        .map(|float| float_el(view, float, stage))
        .collect()
}

fn tile_key(ws: WorkspaceId, slot: u64, window: Option<u32>) -> String {
    window.map_or_else(
        || format!("tile-{}-{slot}", ws.unique_key()),
        |window| format!("win-{window}"),
    )
}

/// A window's body straight on the glass: a calm translucent fill and no border, brighter when
/// selected (the focus ring draws its highlight), softly outlined as a sibling.
fn body(element: El, lit: Lit, pal: look::Palette, radius: f32) -> El {
    let element = element
        .radius(radius)
        .continuous_corners()
        .fill(pal.sheet(lit == Lit::Selected));
    if lit == Lit::Sibling {
        element.border(1.0, pal.sibling())
    } else {
        element
    }
}

/// The lift, dim and reflow spring every window shares, then its pointer wiring.
fn finish(
    view: &StageView<'_>,
    element: El,
    selection: UiSwitcherSelection,
    bundle: Option<String>,
    origin: (f32, f32),
    key: String,
) -> El {
    let lifted = view.drag.is_some_and(|drag| drag.lifts(selection));
    let mut element = element
        .opacity(if lifted {
            0.36
        } else if view.dims(selection.workspace) {
            0.38
        } else {
            1.0
        })
        .opacity_motion(look::HOVER);
    if !view.still && !view.fresh {
        element = element.motion(look::REFLOW);
    }
    wire_window(
        view,
        element,
        selection,
        bundle,
        view_origin(view, origin),
        key,
    )
}

/// A canvas point in stage space, the desk row's lift included.
fn view_origin(view: &StageView<'_>, (x, y): (f32, f32)) -> (f32, f32) {
    (x, y - view.dock_lift())
}

/// Where an icon `want` points across sits in a tile at `[x, y, w, h]` (canvas space), as
/// `[left, top, size]` in the tile's own space: centred, unless that would slide it under the
/// desk's corner badge, which then keeps it in the larger free strip beside or below the badge,
/// shrunk to fit.
#[must_use]
pub(super) fn icon_spot([x, y, w, h]: [f32; 4], want: f32, card: &CardLayout) -> [f32; 3] {
    const CLEAR: f32 = 2.0;
    let centred = [(w - want) / 2.0, (h - want) / 2.0, want];
    let (bx, by) = card.badge_origin();
    let (bx, by) = (bx - x, by - y);
    let [ix, iy, _] = centred;
    let badge_end = (bx + look::BADGE_D + CLEAR, by + look::BADGE_D + CLEAR);
    let clear_of_badge =
        ix >= badge_end.0 || iy >= badge_end.1 || ix + want <= bx || iy + want <= by;
    if matches!(card.content, CardContent::Empty) || clear_of_badge {
        return centred;
    }
    let right = [badge_end.0.max(0.0), 0.0, w - badge_end.0.max(0.0), h];
    let below = [0.0, badge_end.1.max(0.0), w, h - badge_end.1.max(0.0)];
    let fit = |[sx, sy, sw, sh]: [f32; 4]| {
        let size = want.min(sw - 2.0 * CLEAR).min(sh - 2.0 * CLEAR).floor();
        [sx + (sw - size) / 2.0, sy + (sh - size) / 2.0, size]
    };
    let (a, b) = (fit(right), fit(below));
    if a[2] >= b[2] { a } else { b }
}

/// `icon` placed at `spot` (from [`icon_spot`]) inside its tile.
fn placed_icon(key: String, icons: &crate::hud::Icons, bundle: &str, [x, y, size]: [f32; 3]) -> El {
    el().key(key)
        .absolute(x, y)
        .size(size, size)
        .child(app_icon(icons, bundle, size))
}

fn tile_el(
    view: &StageView<'_>,
    card: &CardLayout,
    tile: &TileBox,
    stage: &StageLayout,
    chip: bool,
) -> El {
    let ws = card.workspace;
    let [x, y, w, h] = tile.rect;
    let selection = UiSwitcherSelection {
        workspace: ws,
        target: Some(SwitchWindowTarget::Slot(SlotId(tile.slot))),
    };
    let bundle = tile.bundle.as_deref();
    let lit = lit(view, selection, bundle);
    let radius = if chip {
        look::STACK_CHIP_RADIUS
    } else {
        look::TILE_RADIUS
    };
    let key = tile_key(ws, tile.slot, tile.window);
    let mut tile_el = body(
        el().key(key.clone()).absolute(x, y).size(w, h),
        lit,
        view.pal,
        radius,
    );
    if let Some(bundle) = bundle {
        let icon = if chip {
            (w.min(h) * 0.68).clamp(11.0, 15.0)
        } else {
            (w * 0.42).min(h * 0.56).clamp(12.0, 28.0).round()
        };
        tile_el = tile_el.child(placed_icon(
            format!("{key}-icon"),
            view.icons,
            bundle,
            icon_spot(tile.rect, icon, card),
        ));
    }
    let (cx, cy) = stage.canvas_origin;
    finish(
        view,
        tile_el,
        selection,
        tile.bundle.clone(),
        (cx + x, cy + y),
        key,
    )
}

/// A Fullscreen deck's hero sheet, previewing the selected stacked window, else the front one.
fn hero(
    view: &StageView<'_>,
    card: &CardLayout,
    hero_rect: [f32; 4],
    front_slot: Option<u64>,
    chips: &[TileBox],
) -> El {
    let ws = card.workspace;
    let wk = ws.unique_key();
    let [hx, hy, hw, hh] = hero_rect;
    let slot_of = |chip: &TileBox| UiSwitcherSelection {
        workspace: ws,
        target: Some(SwitchWindowTarget::Slot(SlotId(chip.slot))),
    };
    let hero_chip = chips
        .iter()
        .find(|chip| view.selected == Some(slot_of(chip)))
        .or_else(|| front_slot.and_then(|slot| chips.iter().find(|chip| chip.slot == slot)))
        .or_else(|| chips.first());
    let bundle = hero_chip.and_then(|chip| chip.bundle.as_deref());
    let lit = hero_chip.map_or(Lit::Plain, |chip| lit(view, slot_of(chip), bundle));
    let lit = if lit == Lit::Selected {
        Lit::Plain
    } else {
        lit
    };
    let mut hero = body(
        el().key(format!("fs-hero-{wk}"))
            .absolute(hx, hy)
            .size(hw, hh),
        lit,
        view.pal,
        look::TILE_RADIUS,
    )
    .opacity(if view.dims(ws) { 0.38 } else { 1.0 })
    .a11y_hidden();
    if let Some(bundle) = bundle {
        hero = hero.child(placed_icon(
            format!("fs-hero-icon-{wk}"),
            view.icons,
            bundle,
            icon_spot(hero_rect, (hh * 0.56).clamp(16.0, 28.0).round(), card),
        ));
    }
    hero
}

/// A floating window: its app's icon dead centre in its orb (the glass is drawn below), the
/// orb's whole circle its target.
fn float_el(view: &StageView<'_>, float: &FloatBox, stage: &StageLayout) -> El {
    let [x, y, w, h] = float.rect;
    let selection = UiSwitcherSelection {
        workspace: float.workspace,
        target: Some(SwitchWindowTarget::Window(float.window_id)),
    };
    let key = format!("win-{}", float.window_id);
    let mut orb = el()
        .key(key.clone())
        .absolute(x, y)
        .size(w, h)
        .radius(look::ORB_RADIUS);
    if lit(view, selection, float.bundle.as_deref()) == Lit::Sibling {
        orb = orb.border(1.0, view.pal.sibling());
    }
    if let Some(bundle) = float.bundle.as_deref() {
        orb = orb.child(
            row()
                .key(format!("{key}-icon"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(app_icon(view.icons, bundle, look::ORB_ICON)),
        );
    }
    let (cx, cy) = stage.canvas_origin;
    finish(
        view,
        orb,
        selection,
        float.bundle.clone(),
        (cx + x, cy + y),
        key,
    )
}

/// A window target: hover selects it, a click commits, a drag moves it.
fn wire_window(
    view: &StageView<'_>,
    element: El,
    selection: UiSwitcherSelection,
    bundle: Option<String>,
    origin: (f32, f32),
    key: String,
) -> El {
    let name = app_name(view, bundle.as_deref());
    let element = element
        .role("button")
        .label(format!("{name} on workspace {}", selection.workspace))
        .help("Click to switch, or drag to another workspace or onto the floating windows to float it");
    if !view.live {
        return element;
    }
    let source = DragSource::of(view.state, selection, bundle);
    let element = element.cursor(Cursor::Grab).on_hover_change(
        move |overlay: &mut super::SwitcherOverlay, inside, _| {
            overlay.on_hover(selection, inside);
        },
    );
    wire_drag(element, source, origin, key)
}
