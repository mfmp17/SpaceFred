//! #857: leaving a desktop for one Spaceman has no saved layout for keeps the
//! departing custom split when an early cycle sees the arriving window beside
//! the departing tiles before macOS reports the Space change.
//! Reported by @coygeek.

use super::*;

#[test]
fn departing_split_survives_first_visit_with_arrival_seen_early() {
    check_first_visit_round_trip(false);
    check_first_visit_round_trip(true);
}

fn check_first_visit_round_trip(arrival_seen_early: bool) {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let resized = run_action(
        &mut rig.rt,
        WorkerAction::ResizeTo(crate::Axis::Vertical, 430),
    );
    assert_eq!(resized.failed, 0);
    let layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();
    let tiles = |rig: &Rig826| {
        let frames = &rig.rt.backend.frames;
        [frames[&rig.a1], frames[&rig.a2], frames[&rig.b1]]
    };
    let before = tiles(&rig);
    assert_eq!((before[0].height, before[1].height), (430, 860));

    if arrival_seen_early {
        // The arriving desktop's window is already on screen beside the
        // departing tiles, and no Space change has been reported yet.
        rig.rt.backend.ordered_out.remove(&rig.c1.window_id);
        let c1_frame = rig.rt.backend.frames[&rig.c1];
        rig.rt.backend.observation = Some(observe(vec![
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a1),
                &[(&rig.a1, before[0]), (&rig.a2, before[1])],
            ),
            app_obs(
                "com.example.AppB",
                &rig.b1.app,
                None,
                &[(&rig.b1, before[2])],
            ),
            app_obs(
                "com.example.AppC",
                &rig.c1.app,
                None,
                &[(&rig.c1, c1_frame)],
            ),
        ]));
        let early = rig.rt.cycle(displays, &cancelled).unwrap();
        assert!(early.space_hold_until.is_none());
    }

    swipe_to_c1(&mut rig, false);
    rig.rt.backend.advance(Duration::from_secs(3));
    swipe_back_all(&mut rig, false);

    assert_eq!(
        tiles(&rig),
        before,
        "arrival seen early: {arrival_seen_early}"
    );
    assert_eq!(rig.rt.workspaces.engine(WorkspaceId::ONE).layout(), &layout);
}
