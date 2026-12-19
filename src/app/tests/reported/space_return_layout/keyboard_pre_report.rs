//! #862 / #864: a Control+arrow return brings the exact same windows on screen
//! moments before macOS reports the Space change, more than the arrival window
//! after the previous slide. While the departing desktop's app is still
//! frontmost (or shares its app with the arriving window), no #745 activation
//! hold runs; the cycle that sees the returning windows keeps the saved layout
//! for the pass after the report so the tiles never stay swapped.
//! Reported by @coygeek.

use super::*;

#[test]
fn keyboard_return_seen_before_report_keeps_tile_order() {
    for b_first in [true, false] {
        let mut rig = setup_826();
        let displays = builtin_display();
        let cancelled = AtomicBool::new(false);
        let layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();
        let initial_slots: Vec<_> = rig
            .rt
            .workspaces
            .engine(WorkspaceId::ONE)
            .model()
            .workspace
            .slots
            .iter()
            .map(|slot| (slot.id, slot.bound_window().cloned().unwrap()))
            .collect();

        swipe_to_c1(&mut rig, false);
        assert_eq!(rig.rt.backend.frames[&rig.c1], BUILTIN);
        for _ in 0..3 {
            rig.rt.backend.advance(Duration::from_secs(1));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }
        assert!(!rig.rt.space_slide_just_settled());

        // The returning desktop is already on screen; macOS has neither
        // reported the Space change nor switched the frontmost app yet
        // (making an off-screen desktop's app frontmost before the report is a
        // #745 cross-Space activation, covered below).
        rig.rt.backend.ordered_out.insert(rig.c1.window_id);
        for win in [&rig.a1, &rig.a2, &rig.b1] {
            rig.rt.backend.ordered_out.remove(&win.window_id);
        }
        let frames = &rig.rt.backend.frames;
        let app_a = app_obs(
            "com.example.AppA",
            &rig.a1.app,
            None,
            &[(&rig.a1, frames[&rig.a1]), (&rig.a2, frames[&rig.a2])],
        );
        let app_b = app_obs(
            "com.example.AppB",
            &rig.b1.app,
            None,
            &[(&rig.b1, frames[&rig.b1])],
        );
        let apps = if b_first {
            vec![
                app_b,
                app_a,
                app_obs("com.example.AppC", &rig.c1.app, None, &[]),
            ]
        } else {
            vec![
                app_a,
                app_b,
                app_obs("com.example.AppC", &rig.c1.app, None, &[]),
            ]
        };
        rig.rt.backend.observation = Some(observe(apps));
        let early = rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        assert!(early.space_hold_until.is_none(), "b_first={b_first}");
        let temporary_left = if b_first { &rig.b1 } else { &rig.a1 };
        assert_eq!(
            rig.rt.backend.frames[temporary_left], FULL_LEFT,
            "b_first={b_first}"
        );
        rig.rt.backend.advance(Duration::from_millis(84));

        swipe_back_all(&mut rig, false);
        for _ in 0..3 {
            rig.rt.backend.advance(Duration::from_secs(1));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }

        assert_eq!(
            rig.rt.backend.frames[&rig.a1], UPPER_LEFT,
            "b_first={b_first}"
        );
        assert_eq!(
            rig.rt.backend.frames[&rig.a2], LOWER_LEFT,
            "b_first={b_first}"
        );
        assert_eq!(
            rig.rt.backend.frames[&rig.b1], FULL_RIGHT,
            "b_first={b_first}"
        );
        assert_eq!(
            rig.rt.workspaces.engine(WorkspaceId::ONE).layout(),
            &layout,
            "b_first={b_first}"
        );
        let restored_slots: Vec<_> = rig
            .rt
            .workspaces
            .engine(WorkspaceId::ONE)
            .model()
            .workspace
            .slots
            .iter()
            .map(|slot| (slot.id, slot.bound_window().cloned().unwrap()))
            .collect();
        assert_eq!(restored_slots, initial_slots, "b_first={b_first}");
    }
}

#[test]
fn same_app_pre_report_focus_and_cross_space_activation_keep_saved_layout() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);

    // 1. Same app on both desktops (e.g. Ghostty): focusing the arriving
    // window before macOS reports the Space change skips #745's hold (an
    // ordered-out tile + on-screen sibling of the same app is treated as a
    // possible native-tab switch), and #862/#863 still retains and restores
    // the saved layout once the report settles.
    let mut same_app = setup_with_app("com.mitchellh.ghostty", 1);
    let layout = same_app
        .rt
        .workspaces
        .engine(WorkspaceId::ONE)
        .layout()
        .clone();
    let c1_frame = same_app.rt.backend.frames[&same_app.c1];
    transition_to_desktop(
        &mut same_app.rt,
        &[
            same_app.a1.clone(),
            same_app.a2.clone(),
            same_app.b1.clone(),
        ],
        Some(&same_app.c1),
        vec![app_obs(
            "com.mitchellh.ghostty",
            &same_app.c1.app,
            Some(&same_app.c1),
            &[(&same_app.c1, c1_frame)],
        )],
        std::slice::from_ref(&same_app.c1),
        false,
    );
    for _ in 0..3 {
        same_app.rt.backend.advance(Duration::from_secs(1));
        same_app.rt.cycle(displays.clone(), &cancelled).unwrap();
    }
    assert!(!same_app.rt.space_slide_just_settled());

    same_app
        .rt
        .backend
        .ordered_out
        .insert(same_app.c1.window_id);
    for win in [&same_app.a1, &same_app.a2, &same_app.b1] {
        same_app.rt.backend.ordered_out.remove(&win.window_id);
    }
    same_app.rt.backend.focused = Some(same_app.a1.clone());
    same_app.rt.backend.frontmost = Some(same_app.a1.app.clone());
    let frames = &same_app.rt.backend.frames;
    same_app.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &same_app.b1.app,
            None,
            &[(&same_app.b1, frames[&same_app.b1])],
        ),
        app_obs(
            "com.mitchellh.ghostty",
            &same_app.a1.app,
            Some(&same_app.a1),
            &[
                (&same_app.a1, frames[&same_app.a1]),
                (&same_app.a2, frames[&same_app.a2]),
            ],
        ),
    ]));
    let early = same_app.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(early.space_hold_until.is_none());
    same_app.rt.backend.advance(Duration::from_millis(84));

    let (a1_f, a2_f, b1_f) = (
        same_app.rt.backend.frames[&same_app.a1],
        same_app.rt.backend.frames[&same_app.a2],
        same_app.rt.backend.frames[&same_app.b1],
    );
    transition_to_desktop(
        &mut same_app.rt,
        std::slice::from_ref(&same_app.c1),
        Some(&same_app.a1),
        vec![
            app_obs(
                "com.mitchellh.ghostty",
                &same_app.a1.app,
                Some(&same_app.a1),
                &[(&same_app.a1, a1_f), (&same_app.a2, a2_f)],
            ),
            app_obs(
                "com.example.AppB",
                &same_app.b1.app,
                None,
                &[(&same_app.b1, b1_f)],
            ),
        ],
        &[
            same_app.a1.clone(),
            same_app.a2.clone(),
            same_app.b1.clone(),
        ],
        false,
    );
    assert_eq!(same_app.rt.backend.frames[&same_app.a1], UPPER_LEFT);
    assert_eq!(same_app.rt.backend.frames[&same_app.a2], LOWER_LEFT);
    assert_eq!(same_app.rt.backend.frames[&same_app.b1], FULL_RIGHT);
    assert_eq!(
        same_app.rt.workspaces.engine(WorkspaceId::ONE).layout(),
        &layout
    );

    // 2. Different app activated across Spaces (#745): making AppA frontmost
    // before `space_changed_at` arms the 700 ms activation hold so nothing
    // jumps pre-report, and the saved layout still restores once settled.
    let mut activated = setup_826();
    let layout = activated
        .rt
        .workspaces
        .engine(WorkspaceId::ONE)
        .layout()
        .clone();
    swipe_to_c1(&mut activated, false);
    for _ in 0..3 {
        activated.rt.backend.advance(Duration::from_secs(1));
        activated.rt.cycle(displays.clone(), &cancelled).unwrap();
    }
    activated
        .rt
        .backend
        .ordered_out
        .insert(activated.c1.window_id);
    for win in [&activated.a1, &activated.a2, &activated.b1] {
        activated.rt.backend.ordered_out.remove(&win.window_id);
    }
    activated.rt.backend.focused = Some(activated.a1.clone());
    activated.rt.backend.frontmost = Some(activated.a1.app.clone());
    activated.rt.backend.calls.clear();
    let held = activated.rt.cycle(displays, &cancelled).unwrap();
    assert!(held.space_hold_until.is_some());
    assert!(applied_writes(&activated.rt, &activated.b1).is_empty());

    activated.rt.backend.advance(Duration::from_millis(84));
    swipe_back_all(&mut activated, false);
    assert_eq!(activated.rt.backend.frames[&activated.a1], UPPER_LEFT);
    assert_eq!(activated.rt.backend.frames[&activated.a2], LOWER_LEFT);
    assert_eq!(activated.rt.backend.frames[&activated.b1], FULL_RIGHT);
    assert_eq!(
        activated.rt.workspaces.engine(WorkspaceId::ONE).layout(),
        &layout
    );
}

#[test]
fn pre_report_saved_layout_expires_when_no_space_change_is_reported() {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);

    swipe_to_c1(&mut rig, false);
    for _ in 0..3 {
        rig.rt.backend.advance(Duration::from_secs(1));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    }
    assert!(!rig.rt.space_slide_just_settled());

    rig.rt.backend.ordered_out.insert(rig.c1.window_id);
    for win in [&rig.a1, &rig.a2, &rig.b1] {
        rig.rt.backend.ordered_out.remove(&win.window_id);
    }
    let frames = &rig.rt.backend.frames;
    rig.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &rig.b1.app,
            None,
            &[(&rig.b1, frames[&rig.b1])],
        ),
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            None,
            &[(&rig.a1, frames[&rig.a1]), (&rig.a2, frames[&rig.a2])],
        ),
        app_obs("com.example.AppC", &rig.c1.app, None, &[]),
    ]));
    let early = rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(early.space_hold_until.is_none());
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_LEFT);
    assert!(
        rig.rt
            .has_active_space_return(WorkspaceId::ONE, Some("builtin")),
        "pre-report hold must report an active space return"
    );

    // Advance past PRE_REPORT_HOLD (4 s) without any Space-change report.
    for _ in 0..4 {
        rig.rt.backend.advance(Duration::from_secs(1));
        let (a1_f, a2_f, b1_f) = (
            rig.rt.backend.frames[&rig.a1],
            rig.rt.backend.frames[&rig.a2],
            rig.rt.backend.frames[&rig.b1],
        );
        rig.rt.backend.observation = Some(observe(vec![
            app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                None,
                &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
            ),
            app_obs("com.example.AppC", &rig.c1.app, None, &[]),
        ]));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    }

    assert!(
        !rig.rt
            .has_active_space_return(WorkspaceId::ONE, Some("builtin")),
        "pre-report hold must expire at PRE_REPORT_HOLD"
    );

    // A later Space-change report keeps the post-expiry layout rather than
    // reviving a stale snapshot.
    rig.rt.backend.space_changed_at = Some(rig.rt.backend.now());
    rig.rt
        .backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(20));
    rig.rt.cycle(displays, &cancelled).unwrap();
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_LEFT);
}
