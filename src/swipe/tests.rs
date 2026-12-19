use super::*;

fn fingers(x: f64, y: f64, count: usize) -> Vec<(f64, f64)> {
    (0..count)
        .map(|finger| (x + finger as f64 * 0.05, y))
        .collect()
}

/// Feeds a swipe from `from` to `to` in small steps, 10 ms apart.
fn drag(
    tracker: &mut SwipeTracker,
    start: f64,
    from: (f64, f64),
    to: (f64, f64),
    count: usize,
) -> Vec<(Swipe, Fingers)> {
    (0..=20)
        .filter_map(|step| {
            let t = f64::from(step) / 20.0;
            let x = from.0 + (to.0 - from.0) * t;
            let y = from.1 + (to.1 - from.1) * t;
            tracker.frame(start + f64::from(step) * 0.01, &fingers(x, y, count))
        })
        .collect()
}

#[test]
fn three_fingers_left_and_right_fire_once_each() {
    let mut tracker = SwipeTracker::default();
    assert_eq!(
        drag(&mut tracker, 0.0, (0.6, 0.5), (0.2, 0.5), 3),
        [(Swipe::Left, Fingers::Three)]
    );
    assert_eq!(tracker.frame(0.3, &[]), None);
    assert_eq!(
        drag(&mut tracker, 0.4, (0.2, 0.5), (0.6, 0.5), 3),
        [(Swipe::Right, Fingers::Three)]
    );
}

#[test]
fn four_finger_swipes_report_four_fingers() {
    let mut tracker = SwipeTracker::default();
    assert_eq!(
        drag(&mut tracker, 0.0, (0.6, 0.5), (0.1, 0.5), 4),
        [(Swipe::Left, Fingers::Four)]
    );
    tracker.frame(0.3, &[]);
    // Three fingers land first, then the fourth: one four-finger swipe.
    tracker.frame(0.4, &fingers(0.2, 0.5, 3));
    assert_eq!(
        drag(&mut tracker, 0.41, (0.2, 0.5), (0.6, 0.5), 4),
        [(Swipe::Right, Fingers::Four)]
    );
}

#[test]
fn short_vertical_and_five_finger_swipes_do_nothing() {
    let mut tracker = SwipeTracker::default();
    assert!(drag(&mut tracker, 0.0, (0.5, 0.5), (0.4, 0.5), 3).is_empty());
    tracker.frame(0.3, &[]);
    assert!(drag(&mut tracker, 0.4, (0.5, 0.2), (0.3, 0.8), 3).is_empty());
    tracker.frame(0.7, &[]);
    assert!(drag(&mut tracker, 0.8, (0.5, 0.2), (0.3, 0.8), 4).is_empty());
    tracker.frame(1.1, &[]);
    assert!(drag(&mut tracker, 1.2, (0.6, 0.5), (0.1, 0.5), 5).is_empty());
}

#[test]
fn lifting_from_four_fingers_to_three_does_not_fire() {
    let mut tracker = SwipeTracker::default();
    tracker.frame(0.0, &fingers(0.5, 0.5, 4));
    assert!(drag(&mut tracker, 0.01, (0.6, 0.5), (0.1, 0.5), 3).is_empty());
}

#[test]
fn a_missed_lift_does_not_block_the_next_swipe() {
    let mut tracker = SwipeTracker::default();
    assert_eq!(drag(&mut tracker, 0.0, (0.6, 0.5), (0.2, 0.5), 3).len(), 1);
    assert_eq!(
        drag(&mut tracker, 2.0, (0.6, 0.5), (0.2, 0.5), 3),
        [(Swipe::Left, Fingers::Three)]
    );
}

#[test]
fn swipes_follow_the_natural_scrolling_setting() {
    assert_eq!(Swipe::Left.for_scroll_direction(true), Swipe::Left);
    assert_eq!(Swipe::Right.for_scroll_direction(true), Swipe::Right);
    assert_eq!(Swipe::Left.for_scroll_direction(false), Swipe::Right);
    assert_eq!(Swipe::Right.for_scroll_direction(false), Swipe::Left);
}

#[test]
fn horizontal_space_slide_requires_horizontal_travel_above_threshold() {
    let mut slide = SpaceSlide::default();
    assert!(!slide.frame(&fingers(0.5, 0.5, 3)));

    // Sub-threshold horizontal jitter (stationary tap / resting palm).
    assert!(!slide.frame(&fingers(0.51, 0.5, 3)));

    // Upward vertical motion (Mission Control) does not count as horizontal.
    assert!(!slide.frame(&fingers(0.52, 0.55, 3)));

    // Horizontal motion >= 0.015 exceeding vertical motion arms the slide.
    assert!(slide.frame(&fingers(0.52, 0.505, 3)));
}

/// #677: a resting thumb lifting (four to three) or a palm brushing the
/// trackpad (five contacts) spends the workspace swipe, but macOS keeps
/// sliding between desktops, so the slide still arms from where the new
/// finger set landed.
#[test]
fn space_slide_survives_finger_count_changes_that_spend_a_swipe() {
    let mut tracker = SwipeTracker::default();
    let mut slide = SpaceSlide::default();
    for (at, count) in [(0.0, 4), (0.01, 3), (0.02, 5), (0.03, 3)] {
        let touches = fingers(0.5, 0.5, count);
        assert_eq!(tracker.frame(at, &touches), None);
        assert!(!slide.frame(&touches));
    }
    let moved = fingers(0.45, 0.5, 3);
    assert_eq!(tracker.frame(0.05, &moved), None);
    assert!(slide.frame(&moved));
}

/// Feeds one gesture event through the filter to the tracker, ending the
/// old gesture first when the filter says the fingers were replaced.
fn feed(
    filter: &mut TouchFilter,
    tracker: &mut SwipeTracker,
    at: f64,
    touching: &[(f64, f64)],
    began: usize,
    lifted: bool,
) -> Option<(Swipe, Fingers)> {
    let accepted = filter.report(
        at,
        TouchReport {
            touching,
            began,
            lifted,
            identities: &[],
        },
    )?;
    if accepted.restart {
        assert_eq!(tracker.frame(at, &[]), None);
    }
    tracker.frame(at, &accepted.touches)
}

/// Three fingers land at `from_x` and slide to `to_x` in 0.02 steps,
/// 10 ms apart, with complete reports.
fn filtered_sweep(
    filter: &mut TouchFilter,
    tracker: &mut SwipeTracker,
    start: f64,
    from_x: f64,
    to_x: f64,
    landing: bool,
) -> Vec<(Swipe, Fingers)> {
    (0..=10)
        .filter_map(|step| {
            let x = from_x + (to_x - from_x) * f64::from(step) / 10.0;
            let began = if step == 0 && landing { 3 } else { 0 };
            feed(
                filter,
                tracker,
                start + f64::from(step) * 0.01,
                &fingers(x, 0.5, 3),
                began,
                false,
            )
        })
        .collect()
}

fn lift(filter: &mut TouchFilter, tracker: &mut SwipeTracker, at: f64) {
    assert_eq!(feed(filter, tracker, at, &[], 0, true), None);
}

/// #781: macOS reports no touching contacts, or only some, between complete
/// reports while the fingers stay down. Those must not restart the swipe.
#[test]
fn empty_and_partial_reports_mid_swipe_keep_its_origin() {
    let reports: Vec<_> = (1..=20)
        .map(|step| {
            let x = 0.6 - f64::from(step) * 0.01;
            match step % 3 {
                0 => Vec::new(),
                1 => fingers(x, 0.5, 2),
                _ => fingers(x, 0.5, 3),
            }
        })
        .collect();

    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    let mut swipes: Vec<_> = feed(
        &mut filter,
        &mut tracker,
        0.0,
        &fingers(0.6, 0.5, 3),
        3,
        false,
    )
    .into_iter()
    .collect();
    for (step, touches) in (1..).zip(&reports) {
        let at = f64::from(step) * 0.01;
        swipes.extend(feed(&mut filter, &mut tracker, at, touches, 0, false));
    }
    assert_eq!(swipes, [(Swipe::Left, Fingers::Three)]);

    // Read as lifts, the same reports restart the swipe on every complete
    // one and it never travels far enough.
    let mut raw = SwipeTracker::default();
    assert_eq!(raw.frame(0.0, &fingers(0.6, 0.5, 3)), None);
    for (step, touches) in (1..).zip(&reports) {
        assert_eq!(raw.frame(f64::from(step) * 0.01, touches), None);
    }
}

#[test]
fn fresh_fingers_after_a_missed_lift_start_a_new_swipe() {
    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    assert_eq!(
        filtered_sweep(&mut filter, &mut tracker, 0.0, 0.6, 0.4, true),
        [(Swipe::Left, Fingers::Three)]
    );
    // The lift was never reported; three fingers land again 50 ms later.
    assert_eq!(
        filtered_sweep(&mut filter, &mut tracker, 0.15, 0.4, 0.6, true),
        [(Swipe::Right, Fingers::Three)]
    );
}

#[test]
fn the_same_fingers_resuming_after_a_pause_switch_once_until_they_lift() {
    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    assert_eq!(
        filtered_sweep(&mut filter, &mut tracker, 0.0, 0.6, 0.4, true),
        [(Swipe::Left, Fingers::Three)]
    );
    // A short pause, then the same fingers slide on: still one switch.
    assert!(filtered_sweep(&mut filter, &mut tracker, 0.4, 0.4, 0.2, false).is_empty());
    lift(&mut filter, &mut tracker, 0.55);
    assert_eq!(
        filtered_sweep(&mut filter, &mut tracker, 0.65, 0.6, 0.4, true),
        [(Swipe::Left, Fingers::Three)]
    );
}

#[test]
fn fewer_contacts_are_believed_once_they_persist() {
    let mut filter = TouchFilter::default();
    fn report(touching: &[(f64, f64)]) -> TouchReport<'_> {
        TouchReport {
            touching,
            began: 0,
            lifted: false,
            identities: &[],
        }
    }
    let three = fingers(0.5, 0.5, 3);
    let two = fingers(0.5, 0.5, 2);
    assert!(filter.report(0.0, report(&three)).is_some());
    assert_eq!(filter.report(0.01, report(&two)), None);
    assert_eq!(filter.report(0.1, report(&two)), None);
    assert_eq!(
        filter.report(0.17, report(&two)),
        Some(AcceptedTouches {
            restart: false,
            touches: two.clone(),
        })
    );
    // A brief empty report does not lift; a reported end does.
    assert_eq!(filter.report(0.2, report(&[])), None);
    assert!(
        filter
            .report(
                0.21,
                TouchReport {
                    touching: &[],
                    began: 0,
                    lifted: true,
                    identities: &[],
                },
            )
            .is_some_and(|accepted| accepted.touches.is_empty())
    );
}

/// A lift whose end was lost, followed by a landing whose start was lost
/// too, must not swallow the next quick swipe: empty reports that persist
/// count as the lift.
#[test]
fn persistent_empty_reports_count_as_the_missed_lift() {
    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    assert_eq!(
        filtered_sweep(&mut filter, &mut tracker, 0.0, 0.6, 0.4, true),
        [(Swipe::Left, Fingers::Three)]
    );
    for step in 1..=20 {
        let at = 0.1 + f64::from(step) * 0.01;
        assert_eq!(feed(&mut filter, &mut tracker, at, &[], 0, false), None);
    }
    assert_eq!(
        filtered_sweep(&mut filter, &mut tracker, 0.32, 0.4, 0.6, false),
        [(Swipe::Right, Fingers::Three)]
    );
}

/// Feeds one report with known contact identities.
fn feed_identified(
    filter: &mut TouchFilter,
    tracker: &mut SwipeTracker,
    at: f64,
    touching: &[(f64, f64)],
    identities: &[usize],
    began: usize,
    lifted: bool,
) -> Option<(Swipe, Fingers)> {
    let accepted = filter.report(
        at,
        TouchReport {
            touching,
            began,
            lifted,
            identities,
        },
    )?;
    if accepted.restart {
        assert_eq!(tracker.frame(at, &[]), None);
    }
    tracker.frame(at, &accepted.touches)
}

/// #820: a partial report of only a newly landed fourth finger is not a
/// fresh set of fingers, so it must not rearm a swipe that already fired.
#[test]
fn a_stray_finger_landing_does_not_rearm_a_fired_swipe() {
    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    let (f, t) = (&mut filter, &mut tracker);
    let three = [1, 2, 3];
    assert_eq!(
        feed_identified(f, t, 0.0, &fingers(0.2, 0.3, 3), &three, 3, false),
        None
    );
    assert_eq!(
        feed_identified(f, t, 0.02, &fingers(0.4, 0.3, 3), &three, 0, false),
        Some((Swipe::Right, Fingers::Three))
    );
    assert_eq!(
        feed_identified(f, t, 0.04, &[(0.5, 0.3)], &[4], 1, false),
        None
    );
    assert_eq!(
        feed_identified(f, t, 0.06, &fingers(0.45, 0.3, 3), &three, 0, true),
        None
    );
    assert_eq!(
        feed_identified(f, t, 0.08, &fingers(0.65, 0.3, 3), &three, 0, false),
        None
    );
}

/// The same, without contact identities: phases alone must not rearm it.
#[test]
fn a_stray_finger_landing_does_not_rearm_without_identities() {
    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    let (f, t) = (&mut filter, &mut tracker);
    assert_eq!(feed(f, t, 0.0, &fingers(0.2, 0.3, 3), 3, false), None);
    assert!(feed(f, t, 0.02, &fingers(0.4, 0.3, 3), 0, false).is_some());
    assert_eq!(feed(f, t, 0.04, &[(0.5, 0.3)], 1, false), None);
    assert_eq!(feed(f, t, 0.06, &fingers(0.45, 0.3, 3), 0, true), None);
    assert_eq!(feed(f, t, 0.08, &fingers(0.65, 0.3, 3), 0, false), None);
}

/// #820: a quick second swipe whose lift and landing phases were both
/// lost still switches, because its contacts are all new.
#[test]
fn new_contacts_after_a_lost_lift_and_landing_start_a_new_swipe() {
    let mut filter = TouchFilter::default();
    let mut tracker = SwipeTracker::default();
    let (f, t) = (&mut filter, &mut tracker);
    let (first, second) = ([1, 2, 3], [4, 5, 6]);
    assert_eq!(
        feed_identified(f, t, 0.0, &fingers(0.2, 0.3, 3), &first, 3, false),
        None
    );
    assert_eq!(
        feed_identified(f, t, 0.02, &fingers(0.4, 0.3, 3), &first, 0, false),
        Some((Swipe::Right, Fingers::Three))
    );
    assert_eq!(feed_identified(f, t, 0.04, &[], &[], 0, false), None);
    assert_eq!(
        feed_identified(f, t, 0.08, &fingers(0.6, 0.3, 3), &second, 0, false),
        None
    );
    assert_eq!(
        feed_identified(f, t, 0.11, &fingers(0.4, 0.3, 3), &second, 0, false),
        Some((Swipe::Left, Fingers::Three))
    );
}

#[test]
fn threshold_validates_bounds_and_scales_three_and_four_finger_travel() {
    for invalid in [-5, 0, 2, 41, 100] {
        let err = SwipeThreshold::check(invalid).unwrap_err();
        assert_eq!(
            err,
            format!("settings.trackpad_swipe_threshold must be between 3 and 40%, got {invalid}")
        );
    }
    assert_eq!(SwipeThreshold::default(), SwipeThreshold::NORMAL);
    assert_eq!(SwipeThreshold::default().percent(), 15);

    for (percent, expected_fingers) in [
        (3, Fingers::Three),
        (6, Fingers::Three),
        (15, Fingers::Three),
        (25, Fingers::Four),
        (40, Fingers::Four),
    ] {
        let threshold = SwipeThreshold::check(percent).unwrap();
        let count = match expected_fingers {
            Fingers::Three => 3,
            Fingers::Four => 4,
        };
        let mut tracker = SwipeTracker::new(threshold);
        assert_eq!(tracker.threshold(), threshold);

        // Travel just shy of the threshold never fires.
        let below = threshold.fraction() - 0.005;
        assert!(
            drag(&mut tracker, 0.0, (0.5, 0.5), (0.5 - below, 0.5), count).is_empty(),
            "percent={percent} below threshold fired"
        );
        tracker.frame(0.3, &[]);

        // Travel past the threshold fires exactly once.
        let above = threshold.fraction() + 0.005;
        assert_eq!(
            drag(&mut tracker, 0.4, (0.5, 0.5), (0.5 - above, 0.5), count),
            [(Swipe::Left, expected_fingers)],
            "percent={percent} above threshold did not fire"
        );
    }
}

#[test]
fn direction_dominance_and_live_threshold_updates_hold_at_three_percent() {
    let mut tracker = SwipeTracker::new(SwipeThreshold::MIN);
    // At 3%, stationary taps and diagonal/vertical drifts still do nothing:
    // dx = 0.04 crosses 3%, but dy = 0.03 means dx < 2 * dy.
    assert!(drag(&mut tracker, 0.0, (0.5, 0.5), (0.5, 0.5), 3).is_empty());
    tracker.frame(0.3, &[]);
    assert!(drag(&mut tracker, 0.4, (0.5, 0.5), (0.54, 0.53), 3).is_empty());
    tracker.frame(0.7, &[]);
    // Purely horizontal 3.7% travel fires at 3%.
    assert_eq!(
        drag(&mut tracker, 0.8, (0.5, 0.5), (0.537, 0.5), 3),
        [(Swipe::Right, Fingers::Three)]
    );

    // Live reload to Long (25%) takes effect without recreating the tracker,
    // and reset() keeps the updated threshold.
    tracker.set_threshold(SwipeThreshold::LONG);
    tracker.reset();
    assert_eq!(tracker.threshold(), SwipeThreshold::LONG);
    assert!(drag(&mut tracker, 1.2, (0.5, 0.5), (0.3, 0.5), 3).is_empty());
    tracker.frame(1.5, &[]);
    assert_eq!(
        drag(&mut tracker, 1.6, (0.6, 0.5), (0.3, 0.5), 3),
        [(Swipe::Left, Fingers::Three)]
    );
}
