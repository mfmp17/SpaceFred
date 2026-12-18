//! The Desk Switcher's visual tokens, after macOS's own `⌘Tab`: clear Liquid Glass
//! (`NSGlassEffectView` through Rune's `SystemMaterial::Glass` live, a backdrop blur standing in
//! for it in Playground renders) with Core Animation shadows, in Dark and Light, for the app pill,
//! every desk capsule and every float orb. One neutral selection square, no colour anywhere but the
//! app icons, miniature desks of calm translucent window rectangles straight on the glass under a
//! concentric corner badge, radii proven concentric at compile time, and critically damped
//! zero-bounce springs. Never shows window titles.

use rune::{Color, El, Shadow, Spring, SystemMaterial, TextStyle, el, oklch};

/// Every neutral sits on this cool slate hue, matching `window_overlay::look`.
const HUE: f32 = 255.0;

// Top pill: the ⌘Tab app row, at Tahoe's own `Dock.app` constants (`BezelIconListLayer`,
// `BezelIconListSelectionLayer`, `BezelIconListLabelLayer`). Every size below is at a full
// 128 pt icon; once the row would pass [`ROW_MAX_W`] the icon narrows and the radii scale with
// it, while the gap and the padding stay put.
/// One app's icon image, before many apps narrow it.
pub const ICON: f32 = 128.0;
/// The air between two icons.
pub const ICON_GAP: f32 = 6.0;
/// The same inset on all four sides: `24 + 128 + 24 = 176` pt tall, no extra bottom porch.
pub const PILL_PAD: f32 = 24.0;
/// The widest the icons and their gaps may run before the icons narrow.
pub const ROW_MAX_W: f32 = 1280.0;
/// The selection square is the icon's rect inset by `ceil(icon / SELECT_INSET_DIV)` all round:
/// 4 pt at 128, so a 120 pt square 28 pt from every pill edge.
pub const SELECT_INSET_DIV: f32 = 32.0;
/// Continuous-corner radii at a 128 pt icon, scaled by `icon / 128`. Apple tunes them
/// optically rather than strictly concentric: 33.28 + 28 overshoots 58 a little, which reads
/// as concentric against a superellipse.
pub const SELECT_RADIUS: f32 = 33.28;
pub const PILL_RADIUS: f32 = 58.0;
/// The name is set 13 pt semibold on a 16 pt line whose bottom sits this far above the pill's
/// bottom edge: inside the bottom padding, directly under the icon's rect.
pub const LABEL_BOTTOM: f32 = 8.0;
pub const LABEL_LINE: f32 = 16.0;
const _: () = assert!(LABEL_BOTTOM + LABEL_LINE <= PILL_PAD);
pub const LABEL_MAX_W: f32 = 280.0;
/// Window dots, tucked inside the bottom of the selection square, this far above its edge.
pub const PIP: f32 = 3.5;
pub const PIP_GAP: f32 = 3.5;
pub const PIP_ABOVE_SQUARE: f32 = 3.0;
pub const MAX_PIPS: usize = 6;
/// Where an icon's artwork ends inside its image, from the top: the rest is grid margin.
pub const ICON_ART_BOTTOM: f32 = 0.91;
/// At full size the dots clear the icon's artwork.
const _: () =
    assert!(ICON * ICON_ART_BOTTOM <= ICON - ICON / SELECT_INSET_DIV - PIP_ABOVE_SQUARE - PIP);
/// The desks float this far below the pill, in clean air.
pub const PILL_GAP: f32 = 18.0;

// The desk row: no tray. Every desk is its own Liquid Glass capsule, and everything in the row
// shares one 22 / 15 / 7 concentric system: desk corner 22 = tile corner 15 + inset 7, the
// corner badge centred on the same (22, 22) arc centre, and float orbs 22 pt round.
/// Every desk capsule shares one height; its width follows its display's shape.
pub const SCREEN_H: f32 = 98.0;
pub const LANDSCAPE_W: f32 = 160.0;
pub const DESK_RADIUS: f32 = 22.0;
/// Tiles sit straight on the glass this far in from every edge.
pub const DESK_INSET: f32 = 7.0;
pub const TILE_RADIUS: f32 = 15.0;
const _: () = assert!(TILE_RADIUS + DESK_INSET == DESK_RADIUS);
pub const TILE_GAP: f32 = 4.0;
pub const STACK_CHIP_H: f32 = 20.0;
pub const STACK_CHIP_W: f32 = 26.0;
pub const STACK_CHIP_GAP: f32 = 4.0;
pub const STACK_CHIP_RADIUS: f32 = 6.0;
/// The widest the desk row may run before displays stack.
pub const DOCK_MAX_W: f32 = 1000.0;
/// Resting strength of the desk row's contents while Tab flicks through apps, and its lift once
/// it wakes.
pub const DOCK_REST_OPACITY: f32 = 0.92;
pub const DOCK_LIFT: f32 = 3.0;

/// An occupied desk's workspace badge, a circle centred on the desk's corner arc centre
/// (`DESK_RADIUS`, `DESK_RADIUS`): 5 pt inside the tile's 15 pt arc, 12 pt inside the glass's.
pub const BADGE_D: f32 = 20.0;
pub const BADGE_R: f32 = BADGE_D / 2.0;
/// The badge's clearance inside the corner tile's arc.
pub const BADGE_TILE_INSET: f32 = 5.0;
const _: () = assert!(DESK_INSET + BADGE_TILE_INSET + BADGE_R == DESK_RADIUS);
/// The badge's top-left inside its desk: 12 pt down and in.
pub const BADGE_AT: f32 = DESK_RADIUS - BADGE_R;
/// A two-character label (`10`) widens the badge into a pill this much past its text.
pub const BADGE_PAD_X: f32 = 6.0;

/// The springing focus ring: a crisp highlight drawn on the selection's own edge.
pub const RING_OUTSET: f32 = 0.0;
pub const RING_STROKE: f32 = 1.5;

pub const CARD_GAP: f32 = 12.0;
pub const ROW_GAP: f32 = 12.0;
pub const DISPLAY_GAP: f32 = 24.0;
/// Displays group apart from each other more than desks do.
const _: () = assert!(DISPLAY_GAP > CARD_GAP);
pub const MAX_CARDS_PER_ROW: usize = 5;

/// Floating windows: each its own round Liquid Glass orb, this far past the last desk, with its
/// app's icon dead centre. Its radius is the desk's, and its icon sits the desk's inset in.
pub const FLOAT_BREATH: f32 = 20.0;
pub const ORB_SIZE: f32 = 44.0;
pub const ORB_RADIUS: f32 = ORB_SIZE / 2.0;
pub const ORB_ICON: f32 = 30.0;
pub const ORB_INSET: f32 = (ORB_SIZE - ORB_ICON) / 2.0;
pub const ORB_GAP: f32 = 8.0;
const _: () = assert!(ORB_RADIUS == DESK_RADIUS);
const _: () = assert!(ORB_INSET == DESK_INSET);
const _: () = assert!(ORB_ICON / 2.0 + ORB_INSET == ORB_RADIUS);
/// One to three floats sit in one row; more wrap into two, still no taller than a desk.
pub const ORB_ONE_ROW: usize = 3;
const _: () = assert!(2.0 * ORB_SIZE + ORB_GAP <= SCREEN_H);
/// Columns before the last orb becomes `+N`.
pub const ORB_MAX_COLS: usize = 5;
/// The float drop orb's two-sheet glyph.
pub const FLOAT_GLYPH: f32 = 18.0;

// Drag ghost.
pub const GHOST_H: f32 = 46.0;
pub const GHOST_ICON: f32 = 30.0;
pub const GHOST_RADIUS: f32 = 15.0;
/// The ghost rides this far beside the pointer, off the target it lights.
pub const GHOST_OFFSET: f32 = 14.0;
/// How far the pointer travels before a press becomes a drag.
pub const DRAG_SLOP: f32 = 4.0;

// Motion: critically damped springs (zero bounce).
pub const ENTER: Spring = Spring::new(0.11, 0.0);
pub const EXIT: Spring = Spring::new(0.085, 0.0);
pub const SELECT: Spring = Spring::new(0.14, 0.0);
pub const RING: Spring = Spring::new(0.14, 0.0);
pub const RING_LEAD: Spring = Spring::new(0.115, 0.0);
pub const RING_TRAIL: Spring = Spring::new(0.155, 0.0);
pub const REFLOW: Spring = Spring::new(0.24, 0.0);
pub const WAKE: Spring = Spring::new(0.17, 0.0);
pub const HOVER: Spring = Spring::new(0.07, 0.0);
pub const REST_SCALE: f32 = 0.965;
pub const ENTER_DROP: f32 = 6.0;

/// The Playground's stand-in for Liquid Glass: how far it blurs what's behind, in points.
pub const GLASS_BLUR: f32 = 28.0;

/// Every colour the switcher paints, for Dark or Light appearance (`Cx::system_dark`): three
/// inks, and translucent whites and blacks over the glass so the desktop keeps showing through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
}

impl Palette {
    #[must_use]
    pub const fn new(dark: bool) -> Self {
        Self { dark }
    }

    /// Picks the Dark or Light value.
    #[must_use]
    pub fn pick<T>(self, dark: T, light: T) -> T {
        if self.dark { dark } else { light }
    }

    /// The appearance's ink at `alpha`: white in Dark, a cool near-black in Light.
    #[must_use]
    pub fn ink(self, alpha: f32) -> Color {
        self.pick(Color::WHITE, oklch(0.20, 0.010, HUE))
            .alpha(alpha)
    }

    /// Primary ink: the selected app's name, the selected desk's numeral.
    #[must_use]
    pub fn text(self) -> Color {
        self.pick(oklch(0.97, 0.003, HUE), oklch(0.20, 0.010, HUE))
    }

    /// Secondary ink: every other desk's numeral.
    #[must_use]
    pub fn quiet(self) -> Color {
        self.pick(oklch(0.84, 0.006, HUE), oklch(0.36, 0.010, HUE))
    }

    /// macOS's accent blue, for the Light focus ring and a sibling window's outline.
    fn accent(self) -> Color {
        oklch(0.60, 0.20, 258.0)
    }

    /// The springing focus ring's crisp highlight: white in Dark, the accent in Light.
    #[must_use]
    pub fn ring(self) -> Color {
        self.pick(Color::WHITE.alpha(0.78), self.accent())
    }

    /// The selection square behind the selected app: Tahoe's flat fill, no rim or light
    /// (white at 30/255 in Dark, black at 36/255 in Light).
    #[must_use]
    pub fn select(self) -> Color {
        self.pick(
            Color::WHITE.alpha(30.0 / 255.0),
            Color::BLACK.alpha(36.0 / 255.0),
        )
    }

    /// What Liquid Glass lays over its blur, for renders without the native view.
    fn glass_stand_in(self) -> Color {
        self.pick(
            // sRGB (28, 30, 38).
            oklch(0.235, 0.013, 272.0).alpha(0.42),
            Color::WHITE.alpha(0.56),
        )
    }

    /// The glass's specular rim (top, bottom), outer edge and top catchlight.
    fn rim(self) -> (Color, Color) {
        self.pick(
            (Color::WHITE.alpha(0.36), Color::WHITE.alpha(0.08)),
            (Color::WHITE.alpha(0.95), Color::WHITE.alpha(0.45)),
        )
    }

    fn edge(self) -> Color {
        self.pick(Color::BLACK.alpha(0.30), Color::BLACK.alpha(0.08))
    }

    fn catchlight(self) -> Color {
        self.pick(Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.85))
    }

    /// A miniature window straight on the glass: a calm translucent fill, brighter when
    /// selected. No border.
    #[must_use]
    pub fn sheet(self, selected: bool) -> Color {
        match (self.dark, selected) {
            (true, false) => Color::WHITE.alpha(0.09),
            (true, true) => Color::WHITE.alpha(0.20),
            (false, false) => Color::BLACK.alpha(0.055),
            (false, true) => Color::WHITE.alpha(0.84),
        }
    }

    /// The faint inner light over the desk that holds the selection: never a box border.
    #[must_use]
    pub fn desk_tint(self) -> Color {
        self.pick(Color::WHITE.alpha(0.05), Color::WHITE.alpha(0.16))
    }

    /// A corner badge's fill and numeral: solid and high-contrast on the desk holding the
    /// selection, soft frost on every other occupied desk.
    #[must_use]
    pub fn badge(self, active: bool) -> (Color, Color) {
        match (self.dark, active) {
            (true, true) => (Color::WHITE.alpha(0.92), oklch(0.20, 0.010, HUE)),
            (true, false) => (Color::BLACK.alpha(0.28), Color::WHITE.alpha(0.78)),
            (false, true) => (Color::BLACK.alpha(0.84), Color::WHITE),
            (false, false) => (Color::WHITE.alpha(0.58), Color::BLACK.alpha(0.68)),
        }
    }

    /// An empty desk's quiet centred numeral.
    #[must_use]
    pub fn empty_numeral(self) -> Color {
        self.pick(Color::WHITE.alpha(0.24), Color::BLACK.alpha(0.22))
    }

    /// The soft outline on the selected app's other windows.
    #[must_use]
    pub fn sibling(self) -> Color {
        self.pick(Color::WHITE.alpha(0.46), self.accent().alpha(0.50))
    }

    /// A lit drop target's fill and stroke.
    #[must_use]
    pub fn hot(self) -> (Color, Color) {
        (self.ink(0.08), self.ink(0.62))
    }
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
pub fn app_label_style() -> TextStyle {
    TextStyle::new(13.0, 600.0).lh(LABEL_LINE)
}

/// A corner badge's tabular numeral: bold on the active desk, semibold elsewhere.
#[must_use]
pub fn badge_style(active: bool) -> TextStyle {
    let (size, weight) = if active { (10.5, 700.0) } else { (10.0, 600.0) };
    TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(size, weight).lh(12.0)
    }
}

/// An empty desk's centred numeral.
#[must_use]
pub fn empty_numeral_style() -> TextStyle {
    TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(18.0, 500.0).lh(22.0)
    }
}

/// The `+N` on the orb that stands for floats past [`ORB_MAX_COLS`] columns.
#[must_use]
pub fn more_style() -> TextStyle {
    TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(12.0, 600.0).lh(14.0)
    }
}

#[must_use]
pub fn ghost_title_style() -> TextStyle {
    TextStyle::new(13.0, 600.0).lh(16.0)
}

#[must_use]
pub fn ghost_meta_style() -> TextStyle {
    TextStyle::new(11.5, 500.0).lh(14.0)
}

/// Liquid Glass: pure `SystemMaterial::Glass` (`NSGlassEffectView`) in the live panel, or a backdrop blur with a frosted fill over the Playground's desktop where native
/// views never draw; a specular rim, an outer hairline that holds the edge over bright pages and
/// a top catchlight; and Core Animation's contact and ambient shadow pair. Children added after
/// this draw over the glass.
pub fn glass(surface: El, radius: f32, hair: f32, pal: Palette, live: bool) -> El {
    let (rim_top, rim_bottom) = pal.rim();
    let surface = surface
        .radius(radius)
        .continuous_corners()
        .box_shadow(Shadow::core_animation(
            0.0,
            0.5,
            1.5,
            black(pal.pick(0.26, 0.10)),
        ))
        .box_shadow(Shadow::core_animation(
            0.0,
            14.0,
            32.0,
            black(pal.pick(0.32, 0.14)),
        ));
    if live {
        // Let macOS's native NSGlassEffectView draw its own refractive rim, specular edge, and
        // vibrancy without a synthetic border or tint fighting it.
        return surface.system_material(SystemMaterial::Glass);
    }
    surface
        .backdrop_blur(GLASS_BLUR)
        .fill(pal.glass_stand_in())
        .child(
            el().key("glass-rim")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .continuous_corners()
                .border_gradient(hair, rim_top, rim_bottom)
                .outline(hair, 0.0, pal.edge())
                .box_shadow(Shadow {
                    y: 1.0,
                    color: pal.catchlight(),
                    inset: true,
                    ..Shadow::default()
                })
                .a11y_hidden(),
        )
}
