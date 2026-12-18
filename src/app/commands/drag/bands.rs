//! Display edge and row drop bands and tile quarter-edge hit-testing.

use crate::app::input::PointerBounds;
use crate::{Direction, macos};

/// Depth inside the tiled area (in addition to any outer gap) of the display's
/// left and right full-height column drop bands, and of the top and bottom
/// full-width row bands on portrait displays.
pub(in crate::app) const DISPLAY_EDGE_DROP_BAND: i32 = 64;

/// Left and right full-height edge bands on `output`. Each band runs the full
/// height of `output`, includes the outer gap on that edge, and lies strictly
/// inside `output`.
pub(in crate::app) fn display_edge_bands(
    output: crate::Rect,
    usable: crate::Rect,
) -> (crate::Rect, crate::Rect) {
    let inset = DISPLAY_EDGE_DROP_BAND.min(usable.width / 6).max(0);
    let left_end = (usable.x + inset).clamp(output.x, output.x + output.width);
    let right_start = (usable.x + usable.width - inset).clamp(output.x, output.x + output.width);
    let left = crate::Rect {
        x: output.x,
        y: output.y,
        width: left_end - output.x,
        height: output.height,
    };
    let right = crate::Rect {
        x: right_start,
        y: output.y,
        width: output.x + output.width - right_start,
        height: output.height,
    };
    (left, right)
}

/// The full bounds of the display whose tiled area is `output`, or `output` itself.
pub(super) fn display_screen(output: crate::Rect, outputs: &macos::DisplayOutputs) -> crate::Rect {
    outputs
        .displays()
        .iter()
        .zip(outputs.screens())
        .find(|(display, _)| display.frame == output)
        .map_or(output, |(_, screen)| screen)
}

/// `strips`, when given, is the display's full bounds: a side band then arms only once
/// the pointer has left it together with the menu bar and Dock strips at its ends.
pub(super) fn display_edge_drop(
    point: (i32, i32),
    output: crate::Rect,
    usable: crate::Rect,
    bounds: Option<PointerBounds>,
    strips: Option<crate::Rect>,
) -> Option<Direction> {
    if !output.contains(point.0, point.1) {
        return None;
    }
    let (left, right) = display_edge_bands(output, usable);
    let arming = |side: crate::Rect| {
        strips.map_or(side, |screen| {
            let y = screen.y.min(side.y);
            let end = (screen.y + screen.height).max(side.y + side.height);
            crate::Rect {
                y,
                height: end - y,
                ..side
            }
        })
    };
    for (side, direction) in [(left, Direction::Left), (right, Direction::Right)] {
        if side.contains(point.0, point.1) {
            let armed = bounds.is_none_or(|bounds| !bounds.entirely_inside(arming(side)));
            return armed.then_some(direction);
        }
    }
    None
}

/// Top and bottom full-width edge bands on a portrait `output`, `None` when the
/// tiled area is not taller than it is wide. Each band reaches `DISPLAY_EDGE_DROP_BAND`
/// into the tiled area, includes the outer gap on that edge, and extends over the
/// menu bar or Dock strip between `output` and the edge of `screen` (the display's
/// full bounds). A corner belongs to the side band, armed or not, in the strips too.
pub(in crate::app) fn display_row_bands(
    output: crate::Rect,
    usable: crate::Rect,
    screen: crate::Rect,
) -> Option<(crate::Rect, crate::Rect)> {
    if usable.height <= usable.width {
        return None;
    }
    let inset = DISPLAY_EDGE_DROP_BAND.min(usable.height / 6).max(0);
    let output_bottom = output.y + output.height;
    let top_end = (usable.y + inset).clamp(output.y, output_bottom);
    let bottom_start = (usable.y + usable.height - inset).clamp(output.y, output_bottom);
    let top_start = screen.y.min(output.y);
    let bottom_end = (screen.y + screen.height).max(output_bottom);
    let left = screen.x.min(output.x);
    let width = (screen.x + screen.width).max(output.x + output.width) - left;
    let top = crate::Rect {
        x: left,
        y: top_start,
        width,
        height: top_end - top_start,
    };
    let bottom = crate::Rect {
        x: left,
        y: bottom_start,
        width,
        height: bottom_end - bottom_start,
    };
    Some((top, bottom))
}

pub(super) fn display_row_drop(
    point: (i32, i32),
    output: crate::Rect,
    usable: crate::Rect,
    bounds: Option<PointerBounds>,
    outputs: &macos::DisplayOutputs,
) -> Option<Direction> {
    // A corner belongs to the side band even before that band is armed.
    let (left, right) = display_edge_bands(output, usable);
    if left.contains(point.0, point.1) || right.contains(point.0, point.1) {
        return None;
    }
    let screen = display_screen(output, outputs);
    let (top, bottom) = display_row_bands(output, usable, screen)?;
    let (band, row) = [(top, Direction::Up), (bottom, Direction::Down)]
        .into_iter()
        .find(|(band, _)| band.contains(point.0, point.1))?;
    // Past `output`, a row band's ends over the menu bar or Dock strip are corners
    // too, and belong to the side band (#504). A side Dock strip outside the row
    // bands stays no band at all.
    let corner = |from: i32, to: i32| crate::Rect {
        x: from,
        y: band.y,
        width: to - from,
        height: band.height,
    };
    // A corner arms with its side band: a pointer that has only been in the two
    // has not left the side.
    let with_side = |corner: crate::Rect, side: crate::Rect| {
        let y = corner.y.min(side.y);
        let end = (corner.y + corner.height).max(side.y + side.height);
        crate::Rect {
            height: end - y,
            y,
            ..corner
        }
    };
    let (arming, direction) = [
        (corner(band.x, left.x + left.width), left, Direction::Left),
        (
            corner(right.x, band.x + band.width),
            right,
            Direction::Right,
        ),
    ]
    .into_iter()
    .find(|(end, _, _)| end.contains(point.0, point.1))
    .map_or((band, row), |(end, side, direction)| {
        (with_side(end, side), direction)
    });
    let armed = bounds.is_none_or(|bounds| !bounds.entirely_inside(arming));
    armed.then_some(direction)
}

/// Checks `output`'s left/right column bands and (on portrait displays) top/bottom row bands.
pub(super) fn display_edge_or_row_drop(
    point: (i32, i32),
    output: crate::Rect,
    usable: crate::Rect,
    bounds: Option<PointerBounds>,
    outputs: &macos::DisplayOutputs,
) -> Option<Direction> {
    // On a portrait display, a side band also covers the menu bar and Dock strips at its
    // ends, so a pointer that only crossed into them has not left the side (#612).
    let strips = (usable.height > usable.width).then(|| display_screen(output, outputs));
    display_edge_drop(point, output, usable, bounds, strips)
        .or_else(|| display_row_drop(point, output, usable, bounds, outputs))
}

pub(super) fn drop_direction(point: (i32, i32), frame: crate::Rect) -> Option<Direction> {
    let distances = [
        (point.0 - frame.x, Direction::Left, frame.width),
        (
            frame.x + frame.width - point.0,
            Direction::Right,
            frame.width,
        ),
        (point.1 - frame.y, Direction::Up, frame.height),
        (
            frame.y + frame.height - point.1,
            Direction::Down,
            frame.height,
        ),
    ];
    distances
        .into_iter()
        .filter(|(distance, _, extent)| *distance <= *extent / 4)
        .min_by_key(|(distance, _, _)| *distance)
        .map(|(_, direction, _)| direction)
}
