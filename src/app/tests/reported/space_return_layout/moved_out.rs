//! #887: moving one tile to another desktop in Mission Control and leaving
//! before the source desktop retiles keeps the remaining tiles' order when
//! returning, as if the moved tile had closed. #932: the same holds when the
//! tile went to a desktop other than the one switched to.
//! Reported by @coygeek.

use super::*;

#[test]
fn tile_moved_to_arriving_desktop_keeps_remaining_order_on_return() {
    for trackpad in [true, false] {
        check_moved_out_round_trip(trackpad);
    }
}

fn check_moved_out_round_trip(trackpad: bool) {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);

    // `a2` (lower left) was dropped onto the other desktop in Mission
    // Control; Desktop 1 never retiled before the slide away, so the arriving
    // desktop shows `a2` still bound beside the departing tiles' layout.
    let a2_frame = rig.rt.backend.frames[&rig.a2];
    transition_to_desktop(
        &mut rig.rt,
        &[rig.a1.clone(), rig.b1.clone()],
        Some(&rig.a2),
        vec![
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a2),
                &[(&rig.a2, a2_frame)],
            ),
            app_obs("com.example.AppB", &rig.b1.app, None, &[]),
        ],
        std::slice::from_ref(&rig.a2),
        trackpad,
    );
    assert_eq!(
        rig.rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![rig.a2.clone()],
        "trackpad: {trackpad}"
    );
    for _ in 0..3 {
        rig.rt.backend.advance(Duration::from_secs(1));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    }

    let (a1_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        std::slice::from_ref(&rig.a2),
        Some(&rig.b1),
        vec![
            app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
            app_obs(
                "com.example.AppB",
                &rig.b1.app,
                Some(&rig.b1),
                &[(&rig.b1, b1_f)],
            ),
        ],
        &[rig.a1.clone(), rig.b1.clone()],
        trackpad,
    );
    for _ in 0..3 {
        rig.rt.backend.advance(Duration::from_secs(1));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    }

    assert_eq!(
        rig.rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![rig.a1.clone(), rig.b1.clone()],
        "trackpad: {trackpad}"
    );
    assert_eq!(
        rig.rt.backend.frames[&rig.a1], FULL_LEFT,
        "trackpad: {trackpad}"
    );
    assert_eq!(
        rig.rt.backend.frames[&rig.b1], FULL_RIGHT,
        "trackpad: {trackpad}"
    );
}

/// #932: the moved tile went to a desktop other than the one switched to, so
/// it left off screen with the rest; returning, directly or after visiting
/// its new desktop, still keeps the remaining tiles' order.
#[test]
fn tile_moved_to_another_desktop_keeps_remaining_order_on_return() {
    for (trackpad, visit_moved) in [(true, false), (false, false), (true, true), (false, true)] {
        check_moved_away_round_trip(trackpad, visit_moved);
    }
}

fn check_moved_away_round_trip(trackpad: bool, visit_moved: bool) {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let settle = |rig: &mut Rig826| {
        for _ in 0..3 {
            rig.rt.backend.advance(Duration::from_secs(1));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }
    };

    // `a2` (lower left) is dropped in Mission Control onto a third desktop
    // and leaves off screen together with `a1` and `b1`.
    swipe_to_c1(&mut rig, trackpad);
    settle(&mut rig);

    let mut leaving = vec![rig.c1.clone()];
    if visit_moved {
        let a2_f = rig.rt.backend.frames[&rig.a2];
        transition_to_desktop(
            &mut rig.rt,
            std::slice::from_ref(&rig.c1),
            Some(&rig.a2),
            vec![app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a2),
                &[(&rig.a2, a2_f)],
            )],
            std::slice::from_ref(&rig.a2),
            trackpad,
        );
        settle(&mut rig);
        leaving = vec![rig.a2.clone()];
    }

    // The return lists the right-hand window's app first, as in the report.
    let (a1_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        &leaving,
        Some(&rig.b1),
        vec![
            app_obs(
                "com.example.AppB",
                &rig.b1.app,
                Some(&rig.b1),
                &[(&rig.b1, b1_f)],
            ),
            app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
        ],
        &[rig.b1.clone(), rig.a1.clone()],
        trackpad,
    );
    settle(&mut rig);

    let context = format!("trackpad: {trackpad}, visit_moved: {visit_moved}");
    assert_eq!(
        rig.rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![rig.a1.clone(), rig.b1.clone()],
        "{context}"
    );
    assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT, "{context}");
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT, "{context}");
}
