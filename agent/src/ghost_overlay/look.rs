//! Visual tokens for Ghost Slots: cool-slate OKLCH neutrals (`HUE = 255.0`), a recessed well in
//! Dark and Light with a single continuous squircle hairline rim that feels carved into the
//! desktop rather than pasted over it, and critically damped zero-bounce springs.

use std::time::Duration;

use rune::{Color, LoopSpec, Spring, oklch};

/// Every neutral sits on Spaceman's cool slate hue (`window_overlay::look`, `switcher::look`),
/// so no grey reads warm beside another.
pub const HUE: f32 = 255.0;

/// Matches macOS window corners (`window_overlay::dim::RADIUS` and `drag_overlay::RADIUS`).
pub const RADIUS: f32 = 12.0;

pub const ENTER: Spring = Spring::new(0.14, 0.0);
pub const EXIT: Spring = Spring::new(0.11, 0.0);
pub const TRAVEL: Spring = Spring::new(0.20, 0.0);
pub const REST_SCALE: f32 = 0.985;

pub const LEAVE_FADE: Duration = Duration::from_millis(110);
pub const BREATHE: LoopSpec = LoopSpec::opacity(2.4, 0.0, 0.92, 0.30);

/// Cool-slate OKLCH palette for Dark and Light desktop appearances.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    pub dark: bool,
}

impl Palette {
    #[must_use]
    pub const fn new(dark: bool) -> Self {
        Self { dark }
    }

    #[must_use]
    pub fn pick<T>(self, dark: T, light: T) -> T {
        if self.dark { dark } else { light }
    }

    /// Primary ink: single-launch app name.
    #[must_use]
    pub fn text(self) -> Color {
        self.pick(oklch(0.925, 0.005, HUE), oklch(0.23, 0.010, HUE))
    }

    /// Secondary ink: tiled ghost slot app name.
    #[must_use]
    pub fn quiet(self) -> Color {
        self.pick(oklch(0.82, 0.007, HUE), oklch(0.35, 0.010, HUE))
    }

    /// Tertiary ink: `"Launching…"` status.
    #[must_use]
    pub fn faint(self) -> Color {
        self.pick(oklch(0.64, 0.009, HUE), oklch(0.49, 0.010, HUE))
    }

    /// Backdrop blur radius (in points) softening wallpaper noise behind the carved well.
    #[must_use]
    pub fn blur(self) -> f32 {
        self.pick(16.0, 18.0)
    }

    /// Top of the recessed well: deeper than the surrounding wallpaper in both Dark and Light so
    /// the slot reads physically carved into the desktop.
    #[must_use]
    pub fn well_top(self) -> Color {
        self.pick(
            oklch(0.125, 0.010, HUE).alpha(0.62),
            oklch(0.795, 0.014, HUE).alpha(0.42),
        )
    }

    /// Bottom of the recessed well: opens slightly toward the lower catchlight lip.
    #[must_use]
    pub fn well_bottom(self) -> Color {
        self.pick(
            oklch(0.155, 0.009, HUE).alpha(0.48),
            oklch(0.845, 0.011, HUE).alpha(0.30),
        )
    }

    /// Single continuous squircle hairline rim: soft along the upper crease, catching slightly
    /// more light along the lower lip so the slot reads calmly recessed with zero seam artifacts.
    #[must_use]
    pub fn well_lip(self) -> (Color, Color) {
        self.pick(
            (
                oklch(0.84, 0.008, HUE).alpha(0.11),
                oklch(0.88, 0.006, HUE).alpha(0.18),
            ),
            (
                oklch(0.22, 0.012, HUE).alpha(0.14),
                Color::WHITE.alpha(0.76),
            ),
        )
    }

    /// Soft inner shadow along the upper crease of the carved slot.
    #[must_use]
    pub fn inset_shadow(self) -> Color {
        self.pick(
            Color::BLACK.alpha(0.42),
            oklch(0.20, 0.012, HUE).alpha(0.11),
        )
    }

    /// Muted layer opacity for the real macOS app icon so live windows always dominate.
    #[must_use]
    pub fn icon_opacity(self) -> f32 {
        self.pick(0.72, 0.78)
    }

    /// Breathing status dot ink.
    #[must_use]
    pub fn status_dot(self) -> Color {
        self.pick(oklch(0.74, 0.010, HUE), oklch(0.44, 0.012, HUE))
    }

    /// Geometric fallback squircle gradient `(top, bottom)` and rim `(top, bottom)`.
    #[must_use]
    pub fn fallback_squircle(self) -> ((Color, Color), (Color, Color), Color) {
        self.pick(
            (
                (oklch(0.265, 0.011, HUE), oklch(0.205, 0.009, HUE)),
                (Color::WHITE.alpha(0.20), Color::WHITE.alpha(0.07)),
                Color::WHITE.alpha(0.10),
            ),
            (
                (oklch(0.945, 0.007, HUE), oklch(0.885, 0.010, HUE)),
                (
                    Color::WHITE.alpha(0.85),
                    oklch(0.20, 0.010, HUE).alpha(0.12),
                ),
                oklch(0.25, 0.010, HUE).alpha(0.10),
            ),
        )
    }
}
