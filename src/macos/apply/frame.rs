//! Writing a tile frame to one window and reading back how it landed.

use objc2_application_services::{AXError, AXUIElement};

use crate::{
    PhysicalWindowId, Rect, Settings,
    macos::ax::{set_position, set_size, window_frame},
};

use super::{ApplyOutcome, ApplyResult};

pub(super) fn apply_element(
    id: &PhysicalWindowId,
    window: &AXUIElement,
    target: Rect,
    settings: &Settings,
) -> ApplyResult {
    let before = window_frame(window);
    if before.is_some_and(|frame| frame.approximately_equals(target, settings.frame_tolerance)) {
        return ApplyResult {
            window: id.clone(),
            target,
            actual: before,
            outcome: ApplyOutcome::Applied,
        };
    }
    let (write, actual) = apply_frame_with(
        before,
        target,
        settings,
        || set_size(window, target),
        || set_position(window, target),
        || window_frame(window),
    );
    ApplyResult {
        window: id.clone(),
        target,
        actual,
        outcome: frame_outcome(write, target, actual, settings.frame_tolerance),
    }
}

pub(super) fn apply_frame_with(
    before: Option<Rect>,
    target: Rect,
    settings: &Settings,
    mut set_size: impl FnMut() -> AXError,
    mut set_position: impl FnMut() -> AXError,
    mut read_frame: impl FnMut() -> Option<Rect>,
) -> (FrameWrite, Option<Rect>) {
    let plan = write_plan(before, target, settings);
    let mut write = write_frame(plan, &mut set_size, &mut set_position);
    let mut actual = read_frame();
    if plan != WritePlan::SizeMoveSize && drifted(actual, target, settings.frame_tolerance) {
        // The app answered the single resize by moving the window off its
        // spot (an anchor it keeps, a frame it re-asserts); write the frame
        // the long way, as every window was written before #797.
        write = write_frame(WritePlan::SizeMoveSize, &mut set_size, &mut set_position);
        actual = read_frame();
    }
    if write.written() && arrived_short(before, target, actual, settings) {
        // By the readback the app has seen its new screen; size it again.
        let _: AXError = set_size();
        actual = read_frame();
    }
    if write.moved && drifted(actual, target, settings.frame_tolerance) {
        // The trailing resize still pulled the window back to an app anchor
        // (such as Little Arc's bottom-right corner); place it at the tile's
        // origin without resizing again, as `set_restore_frame` does (#705).
        write.moved = set_position() == AXError::Success;
        actual = read_frame();
    }
    (write, actual)
}

/// Which parts of a tile frame write the window accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FrameWrite {
    pub(super) moved: bool,
    pub(super) sized: bool,
}

impl FrameWrite {
    pub(super) const fn written(self) -> bool {
        self.moved && self.sized
    }
}

/// The order a tile frame is written in. Each size write makes the app lay
/// its window out again, so a window that stays on its display gets one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WritePlan {
    /// Move at the old size, then grow into place: the window only grows.
    PositionThenSize,
    /// Shrink where it is, then move: the window only shrinks.
    SizeThenPosition,
    /// Size, move, then size again: a window arriving from another display
    /// (or one whose frame is unknown, or that grows one way and shrinks the
    /// other) fits where it lands (#428).
    SizeMoveSize,
}

/// How to write `target` to a window now at `before` on `settings.output`.
/// A single size write is safe only when the frame between the two writes
/// stays inside the display, so macOS has nothing to clamp.
pub(super) fn write_plan(before: Option<Rect>, target: Rect, settings: &Settings) -> WritePlan {
    let Some(before) = before else {
        return WritePlan::SizeMoveSize;
    };
    let output = settings.output;
    let tolerance = settings.frame_tolerance;
    if !output.contains_center(before) {
        return WritePlan::SizeMoveSize;
    }
    let grows = target.width >= before.width && target.height >= before.height;
    let shrinks = target.width <= before.width && target.height <= before.height;
    if grows
        && fits(
            output,
            Rect {
                width: before.width,
                height: before.height,
                ..target
            },
            tolerance,
        )
    {
        WritePlan::PositionThenSize
    } else if shrinks
        && fits(
            output,
            Rect {
                width: target.width,
                height: target.height,
                ..before
            },
            tolerance,
        )
    {
        WritePlan::SizeThenPosition
    } else {
        WritePlan::SizeMoveSize
    }
}

fn fits(outer: Rect, inner: Rect, tolerance: i32) -> bool {
    let (outer_right, outer_bottom) = (
        i64::from(outer.x) + i64::from(outer.width),
        i64::from(outer.y) + i64::from(outer.height),
    );
    let tolerance = i64::from(tolerance);
    i64::from(inner.x) + tolerance >= i64::from(outer.x)
        && i64::from(inner.y) + tolerance >= i64::from(outer.y)
        && i64::from(inner.x) + i64::from(inner.width) <= outer_right + tolerance
        && i64::from(inner.y) + i64::from(inner.height) <= outer_bottom + tolerance
}

/// Whether a single-resize write left the window away from its target
/// position, which the long write order may still fix. A window at its spot
/// but short of its size is the app's own answer (a minimum size, #726).
pub(super) fn drifted(actual: Option<Rect>, target: Rect, tolerance: i32) -> bool {
    actual.is_some_and(|actual| !actual.position_approximately_equals(target, tolerance))
}

/// Write a tile frame in `plan`'s order. In [`WritePlan::SizeMoveSize`] the
/// first size write only helps a window that is leaving a smaller display fit
/// where it lands, so it is best effort: a window that refuses it on its old
/// display (a clamped or slow app) must still move. Whether the frame was
/// written rests on the move and the final size alone.
pub(super) fn write_frame(
    plan: WritePlan,
    mut set_size: impl FnMut() -> AXError,
    set_position: impl FnOnce() -> AXError,
) -> FrameWrite {
    match plan {
        WritePlan::PositionThenSize => {
            let moved = set_position() == AXError::Success;
            let sized = set_size() == AXError::Success;
            FrameWrite { moved, sized }
        }
        WritePlan::SizeThenPosition => {
            let sized = set_size() == AXError::Success;
            let moved = set_position() == AXError::Success;
            FrameWrite { moved, sized }
        }
        WritePlan::SizeMoveSize => {
            let _: AXError = set_size();
            let moved = set_position() == AXError::Success;
            let sized = set_size() == AXError::Success;
            FrameWrite { moved, sized }
        }
    }
}

/// The outcome of a tile frame write read back as `actual`. A window whose
/// size cannot be set (a fixed-size window under a `tile` rule) refuses every
/// size write, yet one that moved to its tile's corner keeps its own size
/// inside the tile: constrained like a clamped window, not unavailable, which
/// would roll back every switch to its workspace (#726).
pub(super) fn frame_outcome(
    write: FrameWrite,
    target: Rect,
    actual: Option<Rect>,
    tolerance: i32,
) -> ApplyOutcome {
    match actual {
        Some(actual) if actual.approximately_equals(target, tolerance) => ApplyOutcome::Applied,
        Some(_) if write.written() => ApplyOutcome::Constrained,
        Some(actual) if write.moved && actual.position_approximately_equals(target, tolerance) => {
            ApplyOutcome::Constrained
        }
        _ => ApplyOutcome::Unavailable,
    }
}

/// Whether a window that came from another display landed at its target but
/// short of its size. macOS fits the final size write to the display the
/// window is leaving until the app sees its new screen, so a window moved onto
/// a taller display stops at the old display's bottom edge (#428).
pub(super) fn arrived_short(
    before: Option<Rect>,
    target: Rect,
    actual: Option<Rect>,
    settings: &Settings,
) -> bool {
    let (Some(before), Some(actual)) = (before, actual) else {
        return false;
    };
    let tolerance = settings.frame_tolerance;
    !settings.output.contains_center(before)
        && actual.position_approximately_equals(target, tolerance)
        && (actual.height + tolerance < target.height || actual.width + tolerance < target.width)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use objc2_application_services::AXError;

    use super::{FrameWrite, WritePlan, drifted, write_frame, write_plan};
    use crate::{Rect, Settings};

    const DISPLAY: Rect = Rect {
        x: 0,
        y: 30,
        width: 2560,
        height: 1410,
    };

    fn settings() -> Settings {
        Settings {
            output: DISPLAY,
            frame_tolerance: crate::reconcile::DEFAULT_FRAME_TOLERANCE,
            spacing: crate::spacing::Spacing::default(),
            layout: crate::config::LayoutMode::default(),
        }
    }

    fn right_half() -> Rect {
        Rect {
            x: 1280,
            width: 1280,
            ..DISPLAY
        }
    }

    /// #797: entering Fullscreen Layout grows a right-hand tile to the whole
    /// display. Moving first keeps the old size inside the display, so the
    /// one size write is not clamped at the right edge.
    #[test]
    fn a_tile_growing_on_its_display_moves_then_sizes_once() {
        assert_eq!(
            write_plan(Some(right_half()), DISPLAY, &settings()),
            WritePlan::PositionThenSize
        );
    }

    /// Leaving Fullscreen Layout shrinks it back: shrink in place, then move.
    #[test]
    fn a_tile_shrinking_on_its_display_sizes_once_then_moves() {
        assert_eq!(
            write_plan(Some(DISPLAY), right_half(), &settings()),
            WritePlan::SizeThenPosition
        );
    }

    #[test]
    fn a_tile_moving_on_its_display_at_its_size_is_written_once() {
        let left = Rect {
            x: 0,
            ..right_half()
        };
        assert_eq!(
            write_plan(Some(right_half()), left, &settings()),
            WritePlan::PositionThenSize
        );
    }

    /// #428: a window coming from another display, or one whose frame is
    /// unknown, keeps the size, move, size order.
    #[test]
    fn a_window_from_another_display_or_of_unknown_frame_is_sized_twice() {
        let portrait = Rect {
            x: -1440,
            y: -583,
            width: 1440,
            height: 2530,
        };
        assert_eq!(
            write_plan(Some(portrait), DISPLAY, &settings()),
            WritePlan::SizeMoveSize
        );
        assert_eq!(
            write_plan(None, DISPLAY, &settings()),
            WritePlan::SizeMoveSize
        );
    }

    /// Wider but shorter: neither single order keeps the frame between the
    /// writes inside the display for every shape, so it takes the long way.
    #[test]
    fn a_tile_growing_one_way_and_shrinking_the_other_is_sized_twice() {
        let tall = Rect {
            x: 1280,
            width: 1280,
            ..DISPLAY
        };
        let wide = Rect {
            height: 705,
            ..DISPLAY
        };
        assert_eq!(
            write_plan(Some(tall), wide, &settings()),
            WritePlan::SizeMoveSize
        );
    }

    /// A window hanging off its display's bottom edge would be clamped if
    /// it shrank in place first, so the long order fits it instead.
    #[test]
    fn a_shrink_whose_in_place_frame_leaves_the_display_is_sized_twice() {
        let hanging = Rect {
            x: 100,
            y: 900,
            width: 1200,
            height: 1000,
        };
        let target = Rect {
            x: 0,
            y: 30,
            width: 1000,
            height: 1000,
        };
        assert!(settings().output.contains_center(hanging));
        assert_eq!(
            write_plan(Some(hanging), target, &settings()),
            WritePlan::SizeMoveSize
        );
    }

    #[test]
    fn each_plan_writes_in_its_own_order() {
        for (plan, expected) in [
            (WritePlan::PositionThenSize, &["position", "size"][..]),
            (WritePlan::SizeThenPosition, &["size", "position"][..]),
            (WritePlan::SizeMoveSize, &["size", "position", "size"][..]),
        ] {
            let calls = RefCell::new(Vec::new());
            let write = write_frame(
                plan,
                || {
                    calls.borrow_mut().push("size");
                    AXError::Success
                },
                || {
                    calls.borrow_mut().push("position");
                    AXError::Success
                },
            );
            assert!(write.written(), "{plan:?}");
            assert_eq!(*calls.borrow(), expected, "{plan:?}");
        }
    }

    /// #726: a fixed-size window refuses its one size write and still moves.
    #[test]
    fn a_refused_single_size_write_still_moves_the_window() {
        for plan in [WritePlan::PositionThenSize, WritePlan::SizeThenPosition] {
            assert_eq!(
                write_frame(plan, || AXError::CannotComplete, || AXError::Success),
                FrameWrite {
                    moved: true,
                    sized: false,
                },
                "{plan:?}"
            );
        }
    }

    /// A single resize that left the window off its spot is written again
    /// the long way; one only short of its size (a minimum) is not.
    #[test]
    fn only_a_window_off_its_spot_is_written_again() {
        let target = right_half();
        let tolerance = settings().frame_tolerance;
        let short = Rect {
            width: 900,
            ..target
        };
        assert!(!drifted(Some(short), target, tolerance));
        assert!(!drifted(Some(target), target, tolerance));
        assert!(!drifted(None, target, tolerance));
        let anchored = Rect { x: 1660, ..short };
        assert!(drifted(Some(anchored), target, tolerance));
    }

    /// #705: Arc's Little Arc under a `tile` rule keeps its own size and
    /// re-asserts its bottom-right anchor whenever resized; a final
    /// `set_position` without another resize places it at its tile's origin.
    #[test]
    fn a_window_whose_resize_reanchors_it_is_moved_into_its_tile_last() {
        use super::{ApplyOutcome, apply_frame_with, frame_outcome};

        let target = right_half();
        let corner = Rect {
            x: 1660,
            y: 800,
            width: 900,
            height: 640,
        };
        let current = RefCell::new(corner);
        let calls = RefCell::new(Vec::new());
        let (write, actual) = apply_frame_with(
            Some(corner),
            target,
            &settings(),
            || {
                calls.borrow_mut().push("size");
                // The app keeps its size and snaps back to its corner on resize.
                *current.borrow_mut() = corner;
                AXError::Success
            },
            || {
                calls.borrow_mut().push("position");
                let mut frame = current.borrow_mut();
                frame.x = target.x;
                frame.y = target.y;
                AXError::Success
            },
            || Some(*current.borrow()),
        );

        assert_eq!(
            *calls.borrow(),
            ["position", "size", "size", "position", "size", "position"]
        );
        assert_eq!(
            actual,
            Some(Rect {
                x: target.x,
                y: target.y,
                ..corner
            })
        );
        assert_eq!(
            frame_outcome(write, target, actual, settings().frame_tolerance),
            ApplyOutcome::Constrained
        );
    }
}
