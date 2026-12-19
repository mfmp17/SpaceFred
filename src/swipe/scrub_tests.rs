use super::*;

fn fingers_at(x: f64, y: f64, count: usize) -> Vec<(f64, f64)> {
    (0..count)
        .map(|i| (x + (i as f64 - (count as f64 - 1.0) / 2.0) * 0.02, y))
        .collect()
}

#[test]
fn half_step_threshold_matches_short_normal_and_long_presets() {
    for threshold in [
        SwipeThreshold::SHORT,
        SwipeThreshold::NORMAL,
        SwipeThreshold::LONG,
    ] {
        let half = threshold.fraction();
        let mut tracker = ScrubTracker::new(Fingers::Three, threshold);
        assert_eq!(tracker.frame(0.0, &fingers_at(0.70, 0.5, 3)), None);

        // Just shy of half a step: engages HUD, target remains 0, lifting cancels.
        let before = tracker.frame(0.02, &fingers_at(0.70 - half * 0.90, 0.5, 3));
        assert!(matches!(
            before,
            Some(ScrubEvent::Update {
                target_offset: 0,
                ..
            })
        ));
        assert_eq!(tracker.frame(0.04, &[]), Some(ScrubEvent::Cancel));

        // Crossing the exact half-step threshold selects +1 and commits +1 on lift.
        assert_eq!(tracker.frame(0.10, &fingers_at(0.70, 0.5, 3)), None);
        let at_half = tracker.frame(0.12, &fingers_at(0.70 - half, 0.5, 3));
        match at_half {
            Some(ScrubEvent::Update {
                progress,
                target_offset,
            }) => {
                assert!((progress - 0.5).abs() < 1e-4, "progress={progress}");
                assert_eq!(target_offset, 1);
            }
            other => panic!("expected Update at half step for {threshold:?}, got {other:?}"),
        }
        assert_eq!(
            tracker.frame(0.14, &[]),
            Some(ScrubEvent::Commit { steps: 1 })
        );
    }
}

#[test]
fn multi_workspace_forward_glide_and_mid_gesture_reversal_snap_without_overshoot() {
    let mut tracker = ScrubTracker::new(Fingers::Three, SwipeThreshold::SHORT);
    // Short = 6%, so one full workspace step = 12% (0.12).
    assert_eq!(tracker.frame(0.0, &fingers_at(0.90, 0.5, 3)), None);

    // Glide forward 3 steps (1 -> 4): 0.36 travel = 3.0 steps.
    let mut last = None;
    for step in 1..=12 {
        let x = 0.90 - step as f64 * 0.03;
        last = tracker.frame(step as f64 * 0.01, &fingers_at(x, 0.5, 3));
    }
    match last {
        Some(ScrubEvent::Update {
            progress,
            target_offset,
        }) => {
            assert!((progress - 3.0).abs() < 1e-4, "progress={progress}");
            assert_eq!(target_offset, 3);
        }
        other => panic!("expected +3 progress, got {other:?}"),
    }

    // Reverse back toward +1 (1 -> 4 -> 2): travel 0.144 = 1.2 steps -> highlights +1.
    let reversed = tracker.frame(0.20, &fingers_at(0.90 - 0.144, 0.5, 3));
    match reversed {
        Some(ScrubEvent::Update {
            progress,
            target_offset,
        }) => {
            assert!((progress - 1.2).abs() < 1e-4, "progress={progress}");
            assert_eq!(target_offset, 1);
        }
        other => panic!("expected +1.2 progress, got {other:?}"),
    }

    // Lift commits strictly +1 (what was highlighted at lift, zero overshoot).
    assert_eq!(
        tracker.frame(0.22, &[]),
        Some(ScrubEvent::Commit { steps: 1 })
    );
}

#[test]
fn returning_to_origin_cancels_cleanly_even_with_slight_vertical_drift() {
    let mut tracker = ScrubTracker::new(Fingers::Three, SwipeThreshold::NORMAL);
    assert_eq!(tracker.frame(0.0, &fingers_at(0.60, 0.50, 3)), None);
    // Move to +1 (0.18 left -> 0.6 step).
    assert!(matches!(
        tracker.frame(0.05, &fingers_at(0.42, 0.50, 3)),
        Some(ScrubEvent::Update {
            target_offset: 1,
            ..
        })
    ));
    // Slide back to origin while drifting vertically by 0.05: must stay scrubbing and track 0.
    let back = tracker.frame(0.10, &fingers_at(0.58, 0.55, 3));
    assert!(matches!(
        back,
        Some(ScrubEvent::Update {
            target_offset: 0,
            ..
        })
    ));
    // Lift cancels instead of committing.
    assert_eq!(tracker.frame(0.12, &[]), Some(ScrubEvent::Cancel));
    assert!(!tracker.is_scrubbing());
}

#[test]
fn natural_scrolling_off_inverts_progress_target_and_commit_direction() {
    let mut tracker = ScrubTracker::new(Fingers::Three, SwipeThreshold::NORMAL);
    assert_eq!(tracker.frame(0.0, &fingers_at(0.60, 0.5, 3)), None);
    // Moving fingers left is +1 with natural=true, -1 with natural=false.
    let raw = tracker.frame(0.05, &fingers_at(0.30, 0.5, 3)).unwrap();
    assert_eq!(
        raw.for_scroll_direction(true),
        ScrubEvent::Update {
            progress: 1.0,
            target_offset: 1,
        }
    );
    assert_eq!(
        raw.for_scroll_direction(false),
        ScrubEvent::Update {
            progress: -1.0,
            target_offset: -1,
        }
    );
    let commit = tracker.frame(0.08, &[]).unwrap();
    assert_eq!(
        commit.for_scroll_direction(true),
        ScrubEvent::Commit { steps: 1 }
    );
    assert_eq!(
        commit.for_scroll_direction(false),
        ScrubEvent::Commit { steps: -1 }
    );
}

#[test]
fn vertical_mission_control_and_two_finger_scroll_never_engage_scrub() {
    let mut tracker = ScrubTracker::new(Fingers::Three, SwipeThreshold::NORMAL);
    // Two-finger horizontal scroll never engages.
    assert_eq!(tracker.frame(0.0, &fingers_at(0.60, 0.50, 2)), None);
    assert_eq!(tracker.frame(0.02, &fingers_at(0.20, 0.50, 2)), None);
    assert!(!tracker.is_scrubbing());

    // Three-finger vertical swipe (Mission Control) disqualifies the gesture even if
    // the fingers later drift horizontally before lifting.
    assert_eq!(tracker.frame(0.10, &fingers_at(0.50, 0.30, 3)), None);
    assert_eq!(tracker.frame(0.12, &fingers_at(0.51, 0.40, 3)), None);
    assert_eq!(tracker.frame(0.14, &fingers_at(0.20, 0.42, 3)), None);
    assert!(!tracker.is_scrubbing());
    assert_eq!(tracker.frame(0.16, &[]), None);
}

#[test]
fn three_and_four_finger_modes_ignore_other_counts_and_four_to_three_drops() {
    // 3-finger mode ignores 4-finger swipes and 4 -> 3 peel-off.
    let mut three = ScrubTracker::new(Fingers::Three, SwipeThreshold::NORMAL);
    assert_eq!(three.frame(0.0, &fingers_at(0.70, 0.5, 4)), None);
    assert_eq!(three.frame(0.02, &fingers_at(0.40, 0.5, 4)), None);
    assert_eq!(three.frame(0.04, &fingers_at(0.20, 0.5, 3)), None);
    assert!(!three.is_scrubbing());
    assert_eq!(three.frame(0.06, &[]), None);

    // 4-finger mode allows 3 fingers landing before the 4th joins, then tracks 4 fingers.
    let mut four = ScrubTracker::new(Fingers::Four, SwipeThreshold::NORMAL);
    assert_eq!(four.frame(0.0, &fingers_at(0.70, 0.5, 3)), None);
    assert_eq!(four.frame(0.01, &fingers_at(0.70, 0.5, 4)), None);
    assert!(matches!(
        four.frame(0.04, &fingers_at(0.40, 0.5, 4)),
        Some(ScrubEvent::Update {
            target_offset: 1,
            ..
        })
    ));
    // Dropping 4 -> 3 on lift commits immediately without jumping to the 3-finger centroid.
    assert_eq!(
        four.frame(0.06, &fingers_at(0.95, 0.5, 3)),
        Some(ScrubEvent::Commit { steps: 1 })
    );
    // Subsequent peel-off frames while Spent emit nothing.
    assert_eq!(four.frame(0.07, &fingers_at(0.95, 0.5, 2)), None);
    assert_eq!(four.frame(0.08, &[]), None);
}

#[test]
fn peel_off_commits_last_full_count_selection_and_motionless_pause_still_commits() {
    let mut tracker = ScrubTracker::new(Fingers::Three, SwipeThreshold::NORMAL);
    assert_eq!(tracker.frame(0.0, &fingers_at(0.80, 0.5, 3)), None);
    assert!(matches!(
        tracker.frame(0.05, &fingers_at(0.50, 0.5, 3)),
        Some(ScrubEvent::Update {
            target_offset: 1,
            ..
        })
    ));
    // User holds 3 fingers completely still for 1.5s while reading the HUD, then lifts!
    assert_eq!(
        tracker.frame(1.55, &[]),
        Some(ScrubEvent::Commit { steps: 1 })
    );

    // Peel-off 3 -> 2 -> 1 -> 0 commits immediately on 3 -> 2 with the 3-finger target.
    assert_eq!(tracker.frame(2.0, &fingers_at(0.80, 0.5, 3)), None);
    assert!(matches!(
        tracker.frame(2.05, &fingers_at(0.20, 0.5, 3)),
        Some(ScrubEvent::Update {
            target_offset: 2,
            ..
        })
    ));
    assert_eq!(
        tracker.frame(2.07, &fingers_at(0.90, 0.5, 2)),
        Some(ScrubEvent::Commit { steps: 2 })
    );
    assert_eq!(tracker.frame(2.09, &fingers_at(0.90, 0.5, 1)), None);
    assert_eq!(tracker.frame(2.11, &[]), None);
}

#[test]
fn stale_timeout_and_cancel_fail_open_without_committing() {
    let mut tracker = ScrubTracker::new(Fingers::Three, SwipeThreshold::NORMAL);
    assert_eq!(tracker.frame(0.0, &fingers_at(0.80, 0.5, 3)), None);
    assert!(matches!(
        tracker.frame(0.05, &fingers_at(0.50, 0.5, 3)),
        Some(ScrubEvent::Update {
            target_offset: 1,
            ..
        })
    ));
    // Missed lift: 2-finger scroll arrives 0.8s later (> STALE_SECONDS) -> fails safe with Cancel.
    assert_eq!(
        tracker.frame(0.85, &fingers_at(0.50, 0.5, 2)),
        Some(ScrubEvent::Cancel)
    );
    assert!(!tracker.is_scrubbing());

    // Long gap past SCRUB_HOLD_STALE_SECONDS also cancels safely.
    assert_eq!(tracker.frame(2.0, &fingers_at(0.80, 0.5, 3)), None);
    assert!(tracker.frame(2.05, &fingers_at(0.50, 0.5, 3)).is_some());
    assert_eq!(
        tracker.frame(2.05 + SCRUB_HOLD_STALE_SECONDS + 0.5, &[]),
        Some(ScrubEvent::Cancel)
    );

    // Explicit cancel (e.g. pointer press / Three Finger Drag) cancels and spends gesture.
    assert_eq!(tracker.frame(10.0, &fingers_at(0.80, 0.5, 3)), None);
    assert!(tracker.frame(10.05, &fingers_at(0.50, 0.5, 3)).is_some());
    assert_eq!(tracker.cancel(), Some(ScrubEvent::Cancel));
    assert_eq!(tracker.frame(10.08, &fingers_at(0.20, 0.5, 3)), None);
    assert_eq!(tracker.frame(10.10, &[]), None);
}
