//! The Desk Switcher's visual tokens: layered obsidian glass on the same cool slate hue as the
//! Window overlay, concentric radii with compile-time proofs, and critically damped zero-bounce
//! springs. Never shows window titles.

use rune::{Color, El, Shadow, Spring, TextStyle, oklch};

/// Every neutral sits on this cool slate hue, matching `window_overlay::look`.
const HUE: f32 = 255.0;

// Spatial & concentric radius tokens.
pub const STAGE_PAD: f32 = 18.0;
pub const STAGE_RADIUS: f32 = 22.0;

pub const CARD_W: f32 = 168.0;
pub const PORTRAIT_CARD_W: f32 = 104.0;
pub const CARD_H: f32 = 108.0;

pub const SCREEN_RADIUS: f32 = 11.0;
pub const SCREEN_INSET: f32 = 5.0;
pub const TILE_RADIUS: f32 = 6.0;
const _: () = assert!(TILE_RADIUS + SCREEN_INSET == SCREEN_RADIUS);

pub const TILE_GAP: f32 = 2.0;
pub const STACK_CHIP_H: f32 = 22.0;
pub const STACK_CHIP_W: f32 = 26.0;
pub const STACK_CHIP_GAP: f32 = 4.0;
pub const STACK_CHIP_RADIUS: f32 = 5.0;

pub const RING_OUTSET: f32 = 1.5;
pub const RING_STROKE: f32 = 2.0;

pub const HEADER_H: f32 = 20.0;
pub const HEADER_GAP: f32 = 6.0;

pub const FLOAT_TOP_GAP: f32 = 6.0;
pub const FLOAT_H: f32 = 26.0;
pub const FLOAT_CHIP_W: f32 = 34.0;
pub const FLOAT_GAP: f32 = 5.0;
pub const FLOAT_RADIUS: f32 = 7.0;

pub const CARD_GAP: f32 = 12.0;
pub const ROW_GAP: f32 = 14.0;
pub const DISPLAY_LABEL_H: f32 = 16.0;
pub const DISPLAY_LABEL_GAP: f32 = 6.0;
pub const DISPLAY_GAP: f32 = 18.0;
pub const MAX_CARDS_PER_ROW: usize = 5;

// Critically damped springs (zero bounce).
pub const ENTER: Spring = Spring::new(0.11, 0.0);
pub const EXIT: Spring = Spring::new(0.085, 0.0);
pub const RING: Spring = Spring::new(0.14, 0.0);
pub const RING_LEAD: Spring = Spring::new(0.115, 0.0);
pub const RING_TRAIL: Spring = Spring::new(0.155, 0.0);
pub const HOVER: Spring = Spring::new(0.07, 0.0);
pub const REST_SCALE: f32 = 0.965;
pub const ENTER_DROP: f32 = 6.0;

/// Primary ink: selected app name, bright workspace badge.
#[must_use]
pub fn text() -> Color {
    oklch(0.94, 0.004, HUE)
}

/// Secondary ink: resting workspace numbers, display labels, float names.
#[must_use]
pub fn quiet() -> Color {
    oklch(0.76, 0.007, HUE)
}

/// Tertiary ink: footer hints, separators, inactive metadata.
#[must_use]
pub fn faint() -> Color {
    oklch(0.58, 0.009, HUE)
}

/// Dark ink printed on a bright white pill (selected workspace badge).
#[must_use]
pub fn ink_on_bright() -> Color {
    oklch(0.19, 0.010, HUE)
}

/// Crisp luminous cool-white stroke for the springing selection focus ring.
#[must_use]
pub fn ring_stroke() -> Color {
    oklch(0.965, 0.003, HUE)
}

#[must_use]
pub fn white(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

#[must_use]
pub fn black(alpha: f32) -> Color {
    Color::BLACK.alpha(alpha)
}

#[must_use]
pub fn selected_app_style() -> TextStyle {
    TextStyle::new(13.0, 590.0).lh(16.0)
}

#[must_use]
pub fn selected_meta_style() -> TextStyle {
    TextStyle::new(12.0, 460.0).lh(16.0)
}

#[must_use]
pub fn ws_badge_style(selected: bool) -> TextStyle {
    TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(11.5, if selected { 640.0 } else { 540.0 }).lh(15.0)
    }
}

#[must_use]
pub fn display_label_style() -> TextStyle {
    TextStyle::new(11.0, 540.0).lh(14.0)
}

#[must_use]
pub fn float_label_style() -> TextStyle {
    TextStyle::new(11.0, 500.0).lh(14.0)
}

#[must_use]
pub fn filter_pill_style() -> TextStyle {
    TextStyle::new(11.0, 520.0).lh(14.0)
}

#[must_use]
pub fn hint_style() -> TextStyle {
    TextStyle::new(11.0, 450.0).lh(14.0)
}

#[must_use]
pub fn keycap_style() -> TextStyle {
    TextStyle::new(10.5, 550.0).lh(13.0)
}

/// The switcher's layered obsidian glass stage: top-lit cool obsidian fill, specular top-to-bottom
/// hairline rim, outer dark hairline so it holds its edge over bright white pages, and four
/// layered elevation shadows.
pub fn glass(stage: El, hair: f32) -> El {
    let shadow = |y: f32, blur: f32, spread: f32, alpha: f32| Shadow {
        y,
        blur,
        spread,
        color: black(alpha),
        ..Shadow::default()
    };
    stage
        .radius(STAGE_RADIUS)
        .continuous_corners()
        .fill(oklch(0.185, 0.008, HUE))
        .gradient(oklch(0.215, 0.008, HUE), oklch(0.175, 0.008, HUE))
        .border_gradient(hair, white(0.28), white(0.09))
        .outline(hair, 0.0, black(0.62))
        .box_shadow(shadow(1.0, 2.0, 0.0, 0.24))
        .box_shadow(shadow(8.0, 20.0, -4.0, 0.28))
        .box_shadow(shadow(22.0, 48.0, -12.0, 0.36))
        .box_shadow(shadow(44.0, 88.0, -22.0, 0.30))
}
