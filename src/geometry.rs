use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    #[must_use]
    pub const fn approximately_equals(self, other: Self, tolerance: i32) -> bool {
        self.position_approximately_equals(other, tolerance)
            && self.size_approximately_equals(other, tolerance)
    }

    /// Position-only tolerance comparison; sizes may legitimately differ when
    /// an application constrains its own dimensions.
    #[must_use]
    pub const fn position_approximately_equals(self, other: Self, tolerance: i32) -> bool {
        tolerance >= 0
            && self.x.abs_diff(other.x) <= tolerance.unsigned_abs()
            && self.y.abs_diff(other.y) <= tolerance.unsigned_abs()
    }

    /// Size-only tolerance comparison.
    #[must_use]
    pub const fn size_approximately_equals(self, other: Self, tolerance: i32) -> bool {
        tolerance >= 0
            && self.width.abs_diff(other.width) <= tolerance.unsigned_abs()
            && self.height.abs_diff(other.height) <= tolerance.unsigned_abs()
    }

    #[must_use]
    pub const fn contains(self, x: i32, y: i32) -> bool {
        self.contains_i64(x as i64, y as i64, 0)
    }

    /// Like [`Self::contains`], expanded outward by `margin` points on every
    /// edge in `i64` so extreme coordinates never wrap or saturate.
    #[must_use]
    pub const fn contains_within(self, x: i32, y: i32, margin: i32) -> bool {
        self.contains_i64(x as i64, y as i64, margin as i64)
    }

    #[must_use]
    pub const fn contains_center(self, other: Self) -> bool {
        self.contains_i64(
            other.x as i64 + (other.width as i64) / 2,
            other.y as i64 + (other.height as i64) / 2,
            0,
        )
    }

    const fn contains_i64(self, x: i64, y: i64, margin: i64) -> bool {
        let left = self.x as i64;
        let top = self.y as i64;
        x >= left - margin
            && x < left + self.width as i64 + margin
            && y >= top - margin
            && y < top + self.height as i64 + margin
    }
}

/// How much of a display's usable area a first floating window takes, per axis.
const FLOAT_LIFT_PERCENT: (i64, i64) = (72, 78);
/// The largest first float, so an ultrawide or 5K display still shows a card.
pub const FLOAT_LIFT_MAX: (i32, i32) = (1280, 860);

/// A first float's frame in `area`: 72% × 78% of it, capped at
/// [`FLOAT_LIFT_MAX`] and never wider or taller than the `tiled` frame it
/// leaves (a narrow column stays narrow), centered.
#[must_use]
pub fn centered_float(area: Rect, tiled: Rect) -> Rect {
    let size = Rect {
        width: percent(area.width, FLOAT_LIFT_PERCENT.0)
            .min(FLOAT_LIFT_MAX.0)
            .min(tiled.width)
            .max(1),
        height: percent(area.height, FLOAT_LIFT_PERCENT.1)
            .min(FLOAT_LIFT_MAX.1)
            .min(tiled.height)
            .max(1),
        ..area
    };
    centered(size, area)
}

/// `frame` moved and shrunk just enough to sit inside `area`: a remembered
/// float frame restored onto a display that changed.
#[must_use]
pub fn clamp_to(frame: Rect, area: Rect) -> Rect {
    let width = frame.width.min(area.width).max(1);
    let height = frame.height.min(area.height).max(1);
    Rect {
        x: frame.x.clamp(area.x, area.x + (area.width - width).max(0)),
        y: frame
            .y
            .clamp(area.y, area.y + (area.height - height).max(0)),
        width,
        height,
    }
}

/// `size` centered on `area`, rounded to whole points and kept inside it.
fn centered(size: Rect, area: Rect) -> Rect {
    let width = size.width.min(area.width);
    let height = size.height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// `value` × `percent`/100, rounded to the nearest point.
const fn percent(value: i32, percent: i64) -> i32 {
    ((value as i64 * percent + 50) / 100) as i32
}

/// Width and height of the intersection of two rectangles; not positive when disjoint.
#[must_use]
pub fn overlap(a: Rect, b: Rect) -> (i64, i64) {
    let width = (i64::from(a.x) + i64::from(a.width)).min(i64::from(b.x) + i64::from(b.width))
        - i64::from(a.x.max(b.x));
    let height = (i64::from(a.y) + i64::from(a.height)).min(i64::from(b.y) + i64::from(b.height))
        - i64::from(a.y.max(b.y));
    (width, height)
}

/// Smallest bounding rectangle containing both `left` and `right`.
#[must_use]
pub fn union_rect(left: Rect, right: Rect) -> Rect {
    let x = left.x.min(right.x);
    let y = left.y.min(right.y);
    let right_edge = (i64::from(left.x) + i64::from(left.width))
        .max(i64::from(right.x) + i64::from(right.width));
    let bottom_edge = (i64::from(left.y) + i64::from(left.height))
        .max(i64::from(right.y) + i64::from(right.height));
    Rect {
        x,
        y,
        width: (right_edge - i64::from(x)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        height: (bottom_edge - i64::from(y)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    }
}

/// Finds the display owning `frame`: the one containing its center first, else the display
/// with the largest overlapping area whose overlap width strictly exceeds `min_overlap_width`
/// (pass `1` to ignore a 1-pixel off-screen parking strip, or `0` for any overlap).
#[must_use]
pub fn display_for_frame(frame: Rect, displays: &[Rect], min_overlap_width: i64) -> Option<Rect> {
    displays
        .iter()
        .copied()
        .find(|display| display.contains_center(frame))
        .or_else(|| {
            displays
                .iter()
                .copied()
                .filter_map(|display| {
                    let (width, height) = overlap(frame, display);
                    (width > min_overlap_width && height > 0).then_some((display, width * height))
                })
                .max_by_key(|(_, area)| *area)
                .map(|(display, _)| display)
        })
}

/// Whether `covers` together hide every pixel of `frame`. An empty frame is hidden.
#[must_use]
pub fn covered(frame: Rect, covers: &[Rect]) -> bool {
    let right = |rect: Rect| i64::from(rect.x) + i64::from(rect.width);
    let bottom = |rect: Rect| i64::from(rect.y) + i64::from(rect.height);
    let reaching: Vec<Rect> = covers
        .iter()
        .copied()
        .filter(|cover| {
            let (width, height) = overlap(frame, *cover);
            width > 0 && height > 0
        })
        .collect();
    // The grid the covers' edges rule over the frame: hidden whole when every cell is.
    let cuts = |start: i64, end: i64, edges: &dyn Fn(Rect) -> [i64; 2]| {
        let mut at: Vec<i64> = reaching
            .iter()
            .flat_map(|cover| edges(*cover))
            .map(|edge| edge.clamp(start, end))
            .chain([start, end])
            .collect();
        at.sort_unstable();
        at.dedup();
        at
    };
    let columns = cuts(i64::from(frame.x), right(frame), &|cover| {
        [i64::from(cover.x), right(cover)]
    });
    let rows = cuts(i64::from(frame.y), bottom(frame), &|cover| {
        [i64::from(cover.y), bottom(cover)]
    });
    columns.windows(2).all(|column| {
        rows.windows(2).all(|row| {
            reaching.iter().any(|cover| {
                i64::from(cover.x) <= column[0]
                    && right(*cover) >= column[1]
                    && i64::from(cover.y) <= row[0]
                    && bottom(*cover) >= row[1]
            })
        })
    })
}

/// Whether more of `frame` than the one-pixel parking strip shows on any display.
/// Center containment is not enough: a window wider than its tile overflows the
/// display edge with its center outside while most of it stays visible.
#[must_use]
pub fn shows_on(frame: Rect, displays: &[Rect]) -> bool {
    shows_wider_than(frame, displays, 1)
}

/// Whether a column of `frame` wider than `strip` pixels shows on any display.
#[must_use]
pub fn shows_wider_than(frame: Rect, displays: &[Rect], strip: i64) -> bool {
    displays.iter().any(|display| {
        let (width, height) = overlap(frame, *display);
        width > strip && height > 0
    })
}

/// `frame` itself while its center sits on a connected display, otherwise moved
/// (size kept) inside `fallback`: the display it was recorded on has been
/// disconnected or rearranged.
#[must_use]
pub fn onto_displays(frame: Rect, displays: &[Rect], fallback: Rect) -> Rect {
    if displays
        .iter()
        .any(|display| display.contains_center(frame))
    {
        return frame;
    }
    Rect {
        x: frame.x.clamp(
            fallback.x,
            fallback.x + (fallback.width - frame.width).max(0),
        ),
        y: frame.y.clamp(
            fallback.y,
            fallback.y + (fallback.height - frame.height).max(0),
        ),
        ..frame
    }
}

/// Places `frame` centered inside `output`, keeping its top-left on screen when `frame` is
/// larger than `output`.
#[must_use]
pub fn center_on(frame: Rect, output: Rect) -> Rect {
    let x = output.x + ((output.width - frame.width) / 2).max(0);
    let y = output.y + ((output.height - frame.height) / 2).max(0);
    onto_displays(Rect { x, y, ..frame }, &[], output)
}

/// Whether a window at `actual` sits where parking it at `target` leaves it.
/// macOS keeps a window's title bar on screen, so it may hold the window above
/// the requested bottom corner; the horizontal position is what hides it.
#[must_use]
pub fn parked_at(actual: Rect, target: Rect, tolerance: i32) -> bool {
    tolerance >= 0
        && actual.x.abs_diff(target.x) <= tolerance.unsigned_abs()
        && i64::from(actual.y) <= i64::from(target.y) + i64::from(tolerance)
}

/// [`parked_frame_clear_of`] when the displays' full bounds are their visible frames.
#[must_use]
pub fn parked_frame(output: Rect, displays: &[Rect], window: Rect) -> Rect {
    parked_frame_clear_of(output, displays, displays, window)
}

/// Where to park `window` beyond an edge of one of `displays` (visible frames),
/// nearest `output`, clear of every display's full bounds in `screens`
/// (menu bar and Dock included).
#[must_use]
pub fn parked_frame_clear_of(
    output: Rect,
    displays: &[Rect],
    screens: &[Rect],
    window: Rect,
) -> Rect {
    // Keep one pixel of a top corner at a display's bottom corner so macOS
    // does not clamp the window back on-screen; a strip along the whole edge
    // would show a sliver of every hidden window. macOS may hold a titled
    // window up, as far as bottom-aligned, to keep its title bar on screen, so
    // every position in between must stay off the other displays. Score whole
    // rectangles, not corners: the nearest output may have a neighbor on both
    // sides. When a display below blocks both corners, the bottom-aligned edge
    // strip still beats another display's corner, which macOS clamps back
    // onto the display the window is on.
    std::iter::once(&output)
        .chain(displays)
        .flat_map(|display| {
            [(true, false), (false, false), (true, true), (false, true)].map(|(right, strip)| {
                let inset = window.width.clamp(0, 2) / 2;
                let held = Rect {
                    x: if right {
                        display.x + display.width - inset
                    } else {
                        display.x - window.width + inset
                    },
                    y: display.y + (display.height - window.height).max(0),
                    ..window
                };
                let frame = if strip {
                    held
                } else {
                    Rect {
                        y: display.y + display.height - window.height.clamp(0, 2) / 2,
                        ..held
                    }
                };
                let distance = (i64::from(display.x) - i64::from(output.x)).abs()
                    + (i64::from(display.y) - i64::from(output.y)).abs();
                (frame, held, (distance, strip))
            })
        })
        .filter(|(frame, held, _)| {
            let swept = Rect {
                height: frame.y + frame.height - held.y,
                ..*held
            };
            !shows_on(swept, screens)
                && !screens
                    .iter()
                    .any(|screen| screen.contains_center(*frame) || screen.contains_center(*held))
        })
        .min_by_key(|(_, _, rank)| *rank)
        .map_or_else(
            || {
                let outer_right = std::iter::once(&output)
                    .chain(displays)
                    .chain(screens)
                    .map(|screen| screen.x + screen.width)
                    .max()
                    .unwrap_or(output.x + output.width);
                Rect {
                    x: outer_right,
                    y: output.y,
                    ..window
                }
            },
            |(frame, _, _)| frame,
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_covered_only_when_every_pixel_is_hidden() {
        let rect = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        let frame = rect(100, 100, 400, 300);
        assert!(!covered(frame, &[]));
        assert!(covered(frame, &[rect(0, 0, 1000, 1000)]));
        assert!(covered(frame, &[frame]));
        // Two halves meeting edge to edge hide it whole; leave a one-point gap and it shows.
        assert!(covered(
            frame,
            &[rect(100, 100, 200, 300), rect(300, 100, 200, 300)]
        ));
        assert!(!covered(
            frame,
            &[rect(100, 100, 200, 300), rect(301, 100, 199, 300)]
        ));
        // Overlapping covers, and ones that only touch or miss it.
        assert!(covered(
            frame,
            &[rect(50, 50, 300, 400), rect(250, 90, 300, 320)]
        ));
        assert!(!covered(
            frame,
            &[rect(500, 100, 300, 300), rect(0, 0, 450, 399)]
        ));
        assert!(covered(rect(0, 0, 0, 300), &[]));
    }

    #[test]
    fn a_window_overflowing_the_display_edge_still_shows() {
        let display = Rect {
            width: 1000,
            height: 800,
            ..Rect::default()
        };
        let overflowing = Rect {
            x: 700,
            y: 20,
            width: 700,
            height: 300,
        };
        let parked = Rect {
            x: 999,
            ..overflowing
        };

        assert!(!display.contains_center(overflowing));
        assert!(shows_on(overflowing, &[display]));
        assert!(!shows_on(parked, &[display]));
    }

    #[test]
    fn frames_on_a_disconnected_display_move_onto_the_fallback() {
        let main = Rect {
            width: 1000,
            height: 800,
            ..Rect::default()
        };
        let on_main = Rect {
            x: 50,
            y: 20,
            width: 400,
            height: 300,
        };
        let on_unplugged = Rect { x: 1050, ..on_main };

        assert_eq!(onto_displays(on_main, &[main], main), on_main);
        assert_eq!(onto_displays(on_unplugged, &[main], main).x, 600);
        assert_eq!(onto_displays(on_unplugged, &[main], main).y, 20);

        // A 2-px sliver overlaps `main` (`shows_on` is true), but its center
        // sits off every display: `onto_displays` must clamp it squarely onto
        // `fallback` instead of confirming a 99%-off-screen restore.
        let two_px_sliver = Rect { x: 998, ..on_main };
        assert!(shows_on(two_px_sliver, &[main]));
        assert!(!main.contains_center(two_px_sliver));
        let clamped = onto_displays(two_px_sliver, &[main], main);
        assert_eq!(clamped.x, 600);
        assert_eq!(clamped.y, 20);
        assert!(main.contains_center(clamped));
    }

    #[test]
    fn parks_beyond_outer_edges_without_requesting_a_clamped_position() {
        let left = Rect {
            width: 1000,
            height: 800,
            ..Rect::default()
        };
        let right = Rect {
            x: 1000,
            width: 1000,
            height: 800,
            ..Rect::default()
        };
        let window = Rect {
            width: 400,
            height: 300,
            ..Rect::default()
        };

        assert_eq!(parked_frame(left, &[left, right], window).x, -399);
        assert_eq!(parked_frame(right, &[left, right], window).x, 1999);
        assert_eq!(parked_frame(left, &[left, right], window).y, 799);
    }

    #[test]
    fn parking_leaves_a_single_corner_pixel_on_screen() {
        let display = Rect {
            y: 40,
            width: 1920,
            height: 1000,
            ..Rect::default()
        };
        for (width, height) in [(400, 300), (1920, 1000), (3000, 1500)] {
            let window = Rect {
                width,
                height,
                ..Rect::default()
            };
            let parked = parked_frame(display, &[display], window);

            assert_eq!(overlap(parked, display), (1, 1), "{parked:?}");
        }
    }

    #[test]
    fn a_window_held_up_by_its_title_bar_stays_off_a_shorter_neighbor() {
        let rect = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        // A shorter neighbor, and a neighbor whose Dock shortens its visible frame.
        for [left, right] in [
            [rect(0, 0, 1920, 1080), rect(1920, 0, 1920, 1050)],
            [rect(0, 25, 1920, 1055), rect(1920, 25, 1920, 985)],
        ] {
            let window = rect(0, 0, 600, 400);
            let parked = parked_frame(left, &[left, right], window);

            assert_eq!(parked.x, -599);
            for held in [0, 65, 399] {
                let held = Rect {
                    y: parked.y - held,
                    ..parked
                };
                assert!(!shows_on(held, &[left, right]), "{held:?}");
            }
        }
    }

    #[test]
    fn a_window_held_up_stays_off_a_neighbors_menu_bar() {
        let rect = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        let screens = [
            rect(0, 0, 1920, 1080),
            rect(0, 1080, 1920, 1080),
            rect(1920, 1443, 1920, 1080),
        ];
        let displays = [
            rect(0, 25, 1920, 1055),
            rect(0, 1105, 1920, 1055),
            rect(1920, 1480, 1920, 1043),
        ];
        let window = rect(0, 0, 600, 400);
        let parked = parked_frame_clear_of(displays[0], &displays, &screens, window);

        for held in [0, 31, 65, 399] {
            let held = Rect {
                y: parked.y - held,
                ..parked
            };
            assert!(!shows_on(held, &screens), "{held:?}");
        }
    }

    #[test]
    fn a_side_dock_moves_parking_to_the_other_corner() {
        let screen = Rect {
            width: 1920,
            height: 1080,
            ..Rect::default()
        };
        // The Dock on the right ends above the bottom: a window parked under it
        // would show a Dock-wide block below its end.
        let display = Rect {
            y: 25,
            width: 1850,
            height: 1055,
            ..Rect::default()
        };
        let window = Rect {
            width: 600,
            height: 400,
            ..Rect::default()
        };

        let parked = parked_frame_clear_of(display, &[display], &[screen], window);

        assert_eq!(parked.x, -599);
        assert!(!shows_on(parked, &[screen]));
    }

    #[test]
    fn a_display_below_falls_back_to_the_edge_strip_not_its_corner() {
        // Both bottom corners of the narrower top display run into the wider
        // display below; parking there would be a cross-display park.
        let top = Rect {
            x: 200,
            width: 1000,
            height: 800,
            ..Rect::default()
        };
        let bottom = Rect {
            x: 0,
            y: 800,
            width: 1600,
            height: 900,
        };
        let window = Rect {
            width: 400,
            height: 300,
            ..Rect::default()
        };

        let parked = parked_frame(top, &[top, bottom], window);

        assert_eq!((parked.x, parked.y), (1199, 500));
        assert!(!shows_on(parked, &[top, bottom]));
        assert_eq!(parked_frame(bottom, &[top, bottom], window).y, 1699);
    }

    #[test]
    fn a_window_held_above_its_parking_corner_is_still_parked() {
        let target = Rect {
            x: 1919,
            y: 1079,
            width: 600,
            height: 400,
        };

        assert!(parked_at(target, target, 1));
        assert!(parked_at(Rect { y: 1014, ..target }, target, 1));
        assert!(!parked_at(Rect { y: 1081, ..target }, target, 1));
        assert!(!parked_at(Rect { x: 1900, ..target }, target, 1));
    }

    #[test]
    fn parking_avoids_neighbors_in_middle_and_staggered_display_topologies() {
        for offsets in [[0, 0, 0], [-400, 0, 300], [0, 900, 0]] {
            let displays = offsets
                .into_iter()
                .enumerate()
                .map(|(index, y)| Rect {
                    x: (index as i32 - 1) * 1000,
                    y,
                    width: 1000,
                    height: 800,
                })
                .collect::<Vec<_>>();
            for output in &displays {
                for width in [100, 400, 1200, 3000] {
                    for height in [100, 800, 1500] {
                        let window = Rect {
                            width,
                            height,
                            ..Rect::default()
                        };
                        let parked = parked_frame(*output, &displays, window);
                        for display in &displays {
                            let overlap_width = (parked.x + parked.width)
                                .min(display.x + display.width)
                                - parked.x.max(display.x);
                            let overlap_height = (parked.y + parked.height)
                                .min(display.y + display.height)
                                - parked.y.max(display.y);
                            assert!(
                                overlap_width <= 1 || overlap_height <= 0,
                                "parked {parked:?} overlaps {display:?}"
                            );
                            assert!(!display.contains_center(parked));
                        }
                        // macOS may hold it up to keep its title bar on screen.
                        for held in [65, (height - 1).min(799)] {
                            let held = Rect {
                                y: parked.y - held,
                                ..parked
                            };
                            assert!(!shows_on(held, &displays), "held {held:?} shows");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn union_rect_bounds_both_rectangles_including_negative_coordinates() {
        let left = Rect {
            x: -1440,
            y: 100,
            width: 1440,
            height: 900,
        };
        let right = Rect {
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
        };
        assert_eq!(
            union_rect(left, right),
            Rect {
                x: -1440,
                y: 0,
                width: 4000,
                height: 1440,
            }
        );
    }

    #[test]
    fn display_for_frame_prefers_center_and_honors_min_overlap_width() {
        let left = Rect {
            x: 0,
            y: 0,
            width: 1000,
            height: 800,
        };
        let right = Rect {
            x: 1000,
            y: 0,
            width: 1000,
            height: 800,
        };
        let displays = [left, right];

        // Center lies in `left`, even if a large portion spans into `right`.
        let centered_left = Rect {
            x: 200,
            y: 100,
            width: 1400,
            height: 600,
        };
        assert_eq!(display_for_frame(centered_left, &displays, 1), Some(left));

        // 1-pixel off-screen parking sliver on `right`'s right edge: ignored when min_overlap_width = 1,
        // matched when min_overlap_width = 0.
        let parked_sliver = Rect {
            x: 1999,
            y: 700,
            width: 600,
            height: 400,
        };
        assert_eq!(display_for_frame(parked_sliver, &displays, 1), None);
        assert_eq!(display_for_frame(parked_sliver, &displays, 0), Some(right));

        // Off-center frame spanning vertically above both displays picks the larger overlap area.
        let mostly_right = Rect {
            x: 900,
            y: -500,
            width: 500,
            height: 700,
        };
        assert_eq!(display_for_frame(mostly_right, &displays, 1), Some(right));
    }

    #[test]
    fn center_on_centers_normally_on_offset_displays_and_clamps_oversized_frames() {
        let main = Rect {
            x: 0,
            y: 25,
            width: 1440,
            height: 875,
        };
        let dialog = Rect {
            x: 2999,
            y: 2039,
            width: 400,
            height: 200,
        };
        assert_eq!(
            center_on(dialog, main),
            Rect {
                x: 520,
                y: 362,
                width: 400,
                height: 200,
            }
        );

        let left_display = Rect {
            x: -1440,
            y: 0,
            width: 1440,
            height: 900,
        };
        assert_eq!(
            center_on(dialog, left_display),
            Rect {
                x: -920,
                y: 350,
                width: 400,
                height: 200,
            }
        );

        let oversized = Rect {
            x: 4000,
            y: 3000,
            width: 3000,
            height: 2000,
        };
        assert_eq!(
            center_on(oversized, main),
            Rect {
                x: 0,
                y: 25,
                width: 3000,
                height: 2000,
            }
        );
    }

    #[test]
    fn rect_predicates_and_parked_at_handle_extreme_i32_bounds_and_negative_tolerance() {
        let min = Rect {
            x: i32::MIN,
            y: i32::MIN,
            width: i32::MIN,
            height: i32::MIN,
        };
        let max = Rect {
            x: i32::MAX,
            y: i32::MAX,
            width: i32::MAX,
            height: i32::MAX,
        };
        assert!(!min.approximately_equals(max, 4));
        assert!(!min.position_approximately_equals(max, 4));
        assert!(!min.size_approximately_equals(max, 4));
        assert!(!max.approximately_equals(max, -1));
        assert!(!max.size_approximately_equals(max, -1));
        assert!(max.approximately_equals(
            Rect {
                x: i32::MAX - 2,
                y: i32::MAX - 2,
                width: i32::MAX - 2,
                height: i32::MAX - 2,
            },
            2
        ));
        assert!(max.contains(i32::MAX, i32::MAX));
        assert!(!min.contains(i32::MIN, i32::MIN));
        assert!(max.contains_within(i32::MAX - 10, i32::MAX - 10, 10));
        assert!(!min.contains_within(i32::MIN, i32::MIN, 10));
        assert!(max.contains_center(max));
        assert!(!min.contains_center(min));
        assert!(
            Rect {
                x: i32::MAX - 5,
                y: i32::MAX - 5,
                width: 10,
                height: 10,
            }
            .contains_center(Rect {
                x: i32::MAX - 2,
                y: i32::MAX - 2,
                width: 4,
                height: 4,
            })
        );
        assert!(parked_at(max, max, 2));
        assert!(!parked_at(min, max, 2));
        assert!(!parked_at(max, max, -1));

        let near_max = Rect {
            x: i32::MAX - 10,
            y: i32::MAX - 10,
            width: 100,
            height: 50,
        };
        let beside_max = Rect {
            x: i32::MAX - 20,
            y: i32::MAX - 20,
            width: 20,
            height: 20,
        };
        assert_eq!(
            union_rect(near_max, beside_max),
            Rect {
                x: i32::MAX - 20,
                y: i32::MAX - 20,
                width: 110,
                height: 60,
            }
        );
        let span = union_rect(
            Rect {
                x: i32::MIN,
                y: i32::MIN,
                width: 10,
                height: 10,
            },
            Rect {
                x: i32::MAX - 10,
                y: i32::MAX - 10,
                width: 10,
                height: 10,
            },
        );
        assert_eq!(span.x, i32::MIN);
        assert_eq!(span.y, i32::MIN);
        assert_eq!(span.width, i32::MAX);
        assert_eq!(span.height, i32::MAX);
    }
}
