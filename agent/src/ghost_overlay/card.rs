//! Pure Rune view functions for Ghost Slots: a single continuous squircle recessed well,
//! real macOS icon (with geometric reticle fallback), title-free app display name, and
//! breathing `"Launching…"` indicator.

use std::collections::HashMap;

use rune::{El, LineCap, Shadow, Shape, SpringPair, TextStyle, Transition, col, el, row, text};
use spaceman::Rect;

use super::{
    ENTER, EXIT, GhostDisplay, GhostSlot, Palette, RADIUS, REST_SCALE, SlotTier, TRAVEL,
    display_name_for, local_rect, look,
};
use crate::hud::Icons;

/// Renders the app's real macOS icon at `size` with softly muted presence, or a crisp geometric
/// squircle reticle with the app's initial when the app isn't installed locally.
#[must_use]
pub fn app_icon_el(
    icons: &Icons,
    bundle_id: &str,
    display_name: &str,
    size: f32,
    hair: f32,
    pal: Palette,
) -> El {
    let key = format!("ghost-icon-{bundle_id}");
    if let Some(pixels) = icons.get(bundle_id) {
        return el()
            .key(key)
            .size(size, size)
            .layer_opacity(pal.icon_opacity())
            .pixels(pixels)
            .a11y_hidden();
    }

    let ((bg_top, bg_bottom), (rim_top, rim_bottom), guide) = pal.fallback_squircle();
    let radius = (size * 0.225).round().max(4.0);
    let (mid, ring_r, inset) = (size / 2.0, size * 0.31, size * 0.16);
    let circle: Vec<[f32; 2]> = (0..=24)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 24.0;
            [mid + ring_r * a.cos(), mid + ring_r * a.sin()]
        })
        .collect();
    let reticle = Shape::new()
        .stroke_with(circle, true, hair.max(0.75), LineCap::Round, guide)
        .line(
            [mid, inset],
            [mid, size - inset],
            hair,
            LineCap::Butt,
            guide,
        )
        .line(
            [inset, mid],
            [size - inset, mid],
            hair,
            LineCap::Butt,
            guide,
        );
    let initial = display_name
        .chars()
        .next()
        .map(String::from)
        .unwrap_or_else(|| "A".to_owned());

    el().key(key)
        .size(size, size)
        .radius(radius)
        .continuous_corners()
        .fill(bg_bottom)
        .gradient(bg_top, bg_bottom)
        .border_gradient(hair, rim_top, rim_bottom)
        .layer_opacity(pal.icon_opacity())
        .a11y_hidden()
        .child(
            el().key("reticle")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .shape(reticle),
        )
        .child(
            row().key("initial-wrap").w_full().h_full().center().child(
                text(initial)
                    .key("initial")
                    .font(TextStyle::new((size * 0.42).max(9.0), 600.0))
                    .color(pal.quiet()),
            ),
        )
}

/// Renders one Ghost Slot as a pure Rune element positioned inside `screen`.
#[must_use]
pub fn ghost_slot_el(
    slot: &GhostSlot,
    screen: Rect,
    icons: &Icons,
    names: &HashMap<String, String>,
    hair: f32,
    pal: Palette,
    reduce_motion: bool,
) -> El {
    let (x, y, width, height) = local_rect(slot, screen);
    let tier = SlotTier::classify(width, height);
    let icon_size = tier.icon_size(width, height);
    let app_name = display_name_for(&slot.bundle_id, names);
    let (lip_top, lip_bottom) = pal.well_lip();

    let max_text_w = (width - 32.0).max(40.0);
    let hero = matches!(tier, SlotTier::Hero) || slot.status.is_hero_launch();
    let title_weight = match (pal.dark, hero) {
        (true, true) => 560.0,
        (true, false) => 540.0,
        (false, true) => 580.0,
        (false, false) => 560.0,
    };
    let (title_size, title_lh, stack_gap) = match tier {
        SlotTier::Hero => (14.5, 18.0, 14.0),
        SlotTier::Regular => (13.0, 16.0, 10.0),
        SlotTier::Compact => (12.0, 15.0, 7.0),
        SlotTier::Micro => (12.0, 15.0, 0.0),
    };
    let title_color = if hero { pal.text() } else { pal.quiet() };

    let mut center_stack = col()
        .key("slot-center")
        .w_full()
        .h_full()
        .center()
        .gap(stack_gap)
        .child(app_icon_el(
            icons,
            &slot.bundle_id,
            &app_name,
            icon_size,
            hair,
            pal,
        ));

    if tier.shows_title() {
        let mut label_block = col()
            .key("slot-labels")
            .center()
            .gap(if matches!(tier, SlotTier::Hero) {
                4.0
            } else {
                3.0
            })
            .child(
                text(app_name)
                    .key("app-name")
                    .font(TextStyle::new(title_size, title_weight).lh(title_lh))
                    .color(title_color)
                    .max_w(max_text_w)
                    .truncate(),
            );

        if tier.shows_status() {
            let dot = el()
                .key("status-dot")
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(pal.status_dot());
            let dot = if reduce_motion {
                dot.opacity(0.68)
            } else {
                dot.looping(look::BREATHE)
            };
            let (s_size, s_lh) = if matches!(tier, SlotTier::Hero) {
                (12.0, 16.0)
            } else {
                (11.0, 14.0)
            };
            label_block = label_block.child(
                row()
                    .key("status-row")
                    .gap(6.0)
                    .center_y()
                    .child(dot)
                    .child(
                        text(slot.status.label())
                            .key("status-text")
                            .font(TextStyle::new(s_size, 450.0).lh(s_lh))
                            .color(pal.faint())
                            .max_w((max_text_w - 14.0).max(28.0))
                            .truncate(),
                    ),
            );
        }
        center_stack = center_stack.child(label_block);
    }

    let springs = SpringPair::new(ENTER, EXIT);
    let transition = if reduce_motion {
        Transition::opacity().springs(springs)
    } else {
        Transition::scale(REST_SCALE).springs(springs)
    };

    let mut card = el()
        .key(format!("ghost-slot-{}", slot.key))
        .absolute(x, y)
        .size(width, height)
        .radius(RADIUS)
        .continuous_corners()
        .backdrop_blur(pal.blur())
        .fill(pal.well_bottom())
        .gradient(pal.well_top(), pal.well_bottom())
        .border_gradient(1.0, lip_top, lip_bottom)
        .box_shadow(Shadow {
            y: 2.0,
            blur: 10.0,
            color: pal.inset_shadow(),
            inset: true,
            ..Shadow::default()
        })
        .transition(transition)
        .a11y_hidden()
        .child(center_stack);

    if !reduce_motion {
        card = card.motion(TRAVEL);
    }
    card
}

/// Renders every Ghost Slot on `display` inside a display-sized click-through container.
#[must_use]
pub fn ghost_display_el(
    display: &GhostDisplay,
    icons: &Icons,
    names: &HashMap<String, String>,
    hair: f32,
    pal: Palette,
    reduce_motion: bool,
) -> El {
    el().key(format!("ghost-display-{}", display.display_id))
        .w_full()
        .h_full()
        .a11y_hidden()
        .children(display.slots.iter().map(|slot| {
            ghost_slot_el(slot, display.screen, icons, names, hair, pal, reduce_motion)
        }))
}
