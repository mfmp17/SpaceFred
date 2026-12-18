//! Pre-settle, transient-unavailable, Columns, and aborted-swipe Space-return
//! regressions when a newly opened window arrives on the returning desktop (#878).

use super::*;

#[test]
fn transient_unavailable_first_pass_on_return_with_added_window_restores_saved_layout() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let d1 = app_win(4, 401);
    let d1_spawn = crate::Rect {
        x: 300,
        y: 200,
        width: 700,
        height: 500,
    };

    // 1. Nested Dwindle `(a1 / a2) | b1`: first settled cycle on return sees `a1`,
    //    `a2`, and newly arrived `d1`, while `AppB` (`b1`) is transiently `Unavailable`.
    //    `d1` enters `currently_bound` on Cycle 1 before `b1` is observed; Cycle 2
    //    (100 ms later, `AppB` Complete) must still restore `(a1 / a2) | b1` and
    //    place `d1` beside `a1` instead of treating `d1` as a departing tile.
    let mut rig = setup_826();
    swipe_to_c1(&mut rig, true);

    rig.rt.backend.space_changed_at = Some(rig.rt.backend.now());
    rig.rt.backend.ordered_out.insert(rig.c1.window_id);
    for win in [&rig.a1, &rig.a2, &rig.b1, &d1] {
        rig.rt.backend.ordered_out.remove(&win.window_id);
    }
    rig.rt.backend.frames.insert(d1.clone(), d1_spawn);
    rig.rt.backend.focused = Some(d1.clone());
    rig.rt.backend.frontmost = Some(d1.app.clone());
    rig.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppD", &d1.app, Some(&d1), &[(&d1, d1_spawn)]),
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            None,
            &[(&rig.a1, UPPER_LEFT), (&rig.a2, LOWER_LEFT)],
        ),
        crate::AppObservation::Unavailable {
            app: rig.b1.app.clone(),
            error: "AXWindows timed out".into(),
        },
    ]));
    rig.rt
        .backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(20));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();

    // 100 ms later `AppB` answers Complete; `S_A` restores and `d1` splits `a1`.
    rig.rt.backend.advance(Duration::from_millis(100));
    let (a1_f, a2_f, d1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.a2],
        rig.rt.backend.frames[&d1],
    );
    rig.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppD", &d1.app, Some(&d1), &[(&d1, d1_f)]),
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            None,
            &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
        ),
        app_obs(
            "com.example.AppB",
            &rig.b1.app,
            None,
            &[(&rig.b1, FULL_RIGHT)],
        ),
    ]));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();

    assert_eq!(
        rig.rt.backend.frames[&rig.a1],
        crate::Rect {
            x: 0,
            y: 39,
            width: 514,
            height: 645,
        }
    );
    assert_eq!(
        rig.rt.backend.frames[&d1],
        crate::Rect {
            x: 514,
            y: 39,
            width: 514,
            height: 645,
        }
    );
    assert_eq!(rig.rt.backend.frames[&rig.a2], LOWER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);

    // Closing `d1` brings back `(a1 = UPPER_LEFT, a2 = LOWER_LEFT, b1 = FULL_RIGHT)`.
    rig.rt.backend.frames.remove(&d1);
    let (a1_f, a2_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.a2],
        rig.rt.backend.frames[&rig.b1],
    );
    rig.rt.backend.focused = Some(rig.a1.clone());
    rig.rt.backend.frontmost = Some(rig.a1.app.clone());
    rig.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            Some(&rig.a1),
            &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
        ),
        app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
    ]));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rig.rt.backend.frames[&rig.a1], UPPER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.a2], LOWER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);

    // 2. Custom-weighted 2-tile `[a1 (1300), b1 (756)]` with `AppB` transiently
    //    `Unavailable` on Cycle 1 and newly arrived `d1` observed ahead of `AppA`:
    //    Cycle 2 restores `[a1 (1300), b1 (756)]` and splits `b1` on the right.
    let mut pair = setup_pair(true, Some(756));
    let expected_a1 = pair.rt.backend.frames[&pair.a1];
    let expected_b1 = pair.rt.backend.frames[&pair.b1];
    assert_eq!((expected_a1.width, expected_b1.width), (1300, 756));
    swipe_pair_to_c1(&mut pair, true);

    pair.rt.backend.space_changed_at = Some(pair.rt.backend.now());
    pair.rt.backend.ordered_out.insert(pair.c1.window_id);
    for win in [&pair.a1, &pair.b1, &d1] {
        pair.rt.backend.ordered_out.remove(&win.window_id);
    }
    pair.rt.backend.frames.insert(d1.clone(), d1_spawn);
    pair.rt.backend.focused = Some(d1.clone());
    pair.rt.backend.frontmost = Some(d1.app.clone());
    pair.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppD", &d1.app, Some(&d1), &[(&d1, d1_spawn)]),
        app_obs(
            "com.example.AppA",
            &pair.a1.app,
            None,
            &[(&pair.a1, expected_a1)],
        ),
        crate::AppObservation::Unavailable {
            app: pair.b1.app.clone(),
            error: "AXWindows timed out".into(),
        },
    ]));
    pair.rt
        .backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(20));
    pair.rt.cycle(displays.clone(), &cancelled).unwrap();

    pair.rt.backend.advance(Duration::from_millis(100));
    let (a1_f, d1_f) = (
        pair.rt.backend.frames[&pair.a1],
        pair.rt.backend.frames[&d1],
    );
    pair.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppD", &d1.app, Some(&d1), &[(&d1, d1_f)]),
        app_obs("com.example.AppA", &pair.a1.app, None, &[(&pair.a1, a1_f)]),
        app_obs(
            "com.example.AppB",
            &pair.b1.app,
            None,
            &[(&pair.b1, expected_b1)],
        ),
    ]));
    pair.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(pair.rt.backend.frames[&pair.a1], expected_a1);
    assert_eq!(pair.rt.backend.frames[&pair.b1].width, 756);
    assert_eq!(pair.rt.backend.frames[&d1].width, 756);

    pair.rt.backend.frames.remove(&d1);
    let (a1_f, b1_f) = (
        pair.rt.backend.frames[&pair.a1],
        pair.rt.backend.frames[&pair.b1],
    );
    pair.rt.backend.focused = Some(pair.b1.clone());
    pair.rt.backend.frontmost = Some(pair.b1.app.clone());
    pair.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &pair.b1.app,
            Some(&pair.b1),
            &[(&pair.b1, b1_f)],
        ),
        app_obs("com.example.AppA", &pair.a1.app, None, &[(&pair.a1, a1_f)]),
    ]));
    pair.rt.cycle(displays, &cancelled).unwrap();
    assert_eq!(pair.rt.backend.frames[&pair.a1], expected_a1);
    assert_eq!(pair.rt.backend.frames[&pair.b1], expected_b1);
}

#[test]
fn mid_swipe_and_pre_report_cycles_with_added_window_keep_both_desktops_layouts() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let spawn = crate::Rect {
        x: 320,
        y: 180,
        width: 760,
        height: 540,
    };

    // 1. #842 / #845 / #848 mid-swipe cycle(s) with added browser window `b2`
    //    preserve both Desktop 1's `[a1, b1]` order and Desktop 2's `(1400, 656)` split.
    for mixed_cycles in [1, 2] {
        let mut rig = setup_pair(true, None);
        let b2 = app_win(rig.b1.app.pid, 202);
        let c2 = app_win(4, 302);
        rig.rt.backend.frames.insert(c2.clone(), FULL_RIGHT);
        rig.rt.backend.ordered_out.insert(c2.window_id);

        let (c1_f, c2_f) = (rig.rt.backend.frames[&rig.c1], rig.rt.backend.frames[&c2]);
        transition_to_desktop(
            &mut rig.rt,
            &[rig.a1.clone(), rig.b1.clone()],
            Some(&rig.c1),
            vec![
                app_obs(
                    "com.example.AppC",
                    &rig.c1.app,
                    Some(&rig.c1),
                    &[(&rig.c1, c1_f)],
                ),
                app_obs("com.example.AppD", &c2.app, None, &[(&c2, c2_f)]),
            ],
            &[rig.c1.clone(), c2.clone()],
            true,
        );
        assert_eq!(
            run_action(
                &mut rig.rt,
                WorkerAction::ResizeTo(crate::Axis::Horizontal, 1400)
            )
            .failed,
            0
        );
        let desktop2_split = (rig.rt.backend.frames[&rig.c1], rig.rt.backend.frames[&c2]);
        assert_eq!(
            (desktop2_split.0.width, desktop2_split.1.width),
            (1400, 656)
        );

        rig.rt.backend.advance(Duration::from_secs(1));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();

        rig.rt.backend.frames.insert(b2.clone(), spawn);
        for cycle in 0..mixed_cycles {
            if cycle > 0 {
                rig.rt.backend.advance(Duration::from_millis(100));
            }
            for win in [&rig.a1, &rig.b1, &b2] {
                rig.rt.backend.ordered_out.remove(&win.window_id);
            }
            let (a1_f, b1_f, b2_f) = (
                rig.rt.backend.frames[&rig.a1],
                rig.rt.backend.frames[&rig.b1],
                rig.rt.backend.frames[&b2],
            );
            rig.rt.backend.observation = Some(observe(vec![
                app_obs(
                    "com.example.AppB",
                    &rig.b1.app,
                    None,
                    &[(&rig.b1, b1_f), (&b2, b2_f)],
                ),
                app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
                app_obs(
                    "com.example.AppC",
                    &rig.c1.app,
                    Some(&rig.c1),
                    &[(&rig.c1, desktop2_split.0)],
                ),
                app_obs(
                    "com.example.AppD",
                    &c2.app,
                    None,
                    &[(&c2, desktop2_split.1)],
                ),
            ]));
            let mid = rig.rt.cycle(displays.clone(), &cancelled).unwrap();
            assert!(mid.space_hold_until.is_none());
        }

        let (a1_f, b1_f, b2_f) = (
            rig.rt.backend.frames[&rig.a1],
            rig.rt.backend.frames[&rig.b1],
            rig.rt.backend.frames[&b2],
        );
        transition_to_desktop(
            &mut rig.rt,
            &[rig.c1.clone(), c2.clone()],
            Some(&b2),
            vec![
                app_obs(
                    "com.example.AppB",
                    &rig.b1.app,
                    Some(&b2),
                    &[(&rig.b1, b1_f), (&b2, b2_f)],
                ),
                app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
            ],
            &[rig.a1.clone(), rig.b1.clone(), b2.clone()],
            true,
        );
        assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT);

        rig.rt.backend.frames.remove(&b2);
        let (a1_f, b1_f) = (
            rig.rt.backend.frames[&rig.a1],
            rig.rt.backend.frames[&rig.b1],
        );
        rig.rt.backend.focused = Some(rig.b1.clone());
        rig.rt.backend.frontmost = Some(rig.b1.app.clone());
        rig.rt.backend.observation = Some(observe(vec![
            app_obs(
                "com.example.AppB",
                &rig.b1.app,
                Some(&rig.b1),
                &[(&rig.b1, b1_f)],
            ),
            app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
        ]));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT);
        assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);

        for _ in 0..3 {
            rig.rt.backend.advance(Duration::from_secs(1));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }
        transition_to_desktop(
            &mut rig.rt,
            &[rig.a1.clone(), rig.b1.clone()],
            Some(&rig.c1),
            vec![
                app_obs(
                    "com.example.AppC",
                    &rig.c1.app,
                    Some(&rig.c1),
                    &[(&rig.c1, desktop2_split.0)],
                ),
                app_obs(
                    "com.example.AppD",
                    &c2.app,
                    None,
                    &[(&c2, desktop2_split.1)],
                ),
            ],
            &[rig.c1.clone(), c2.clone()],
            true,
        );
        assert_eq!(
            (rig.rt.backend.frames[&rig.c1], rig.rt.backend.frames[&c2]),
            desktop2_split
        );
    }

    // 2. #862 Control+arrow pre-report return with added browser window `b2`
    //    keeps BOTH Desktop 1's `[a1, b1]` order AND Desktop 2's `(c1, c2)` `(1400, 656)`
    //    custom split (even across 1 or 2 pre-report cycles before `space_changed_at`).
    for pre_report_cycles in [1, 2] {
        let mut rig = setup_pair(true, None);
        let b2 = app_win(rig.b1.app.pid, 202);
        let c2 = app_win(4, 302);
        rig.rt.backend.frames.insert(c2.clone(), FULL_RIGHT);
        rig.rt.backend.ordered_out.insert(c2.window_id);

        let (c1_f, c2_f) = (rig.rt.backend.frames[&rig.c1], rig.rt.backend.frames[&c2]);
        transition_to_desktop(
            &mut rig.rt,
            &[rig.a1.clone(), rig.b1.clone()],
            Some(&rig.c1),
            vec![
                app_obs(
                    "com.example.AppC",
                    &rig.c1.app,
                    Some(&rig.c1),
                    &[(&rig.c1, c1_f)],
                ),
                app_obs("com.example.AppD", &c2.app, None, &[(&c2, c2_f)]),
            ],
            &[rig.c1.clone(), c2.clone()],
            false,
        );
        assert_eq!(
            run_action(
                &mut rig.rt,
                WorkerAction::ResizeTo(crate::Axis::Horizontal, 1400)
            )
            .failed,
            0
        );
        let desktop2_split = (rig.rt.backend.frames[&rig.c1], rig.rt.backend.frames[&c2]);
        assert_eq!(
            (desktop2_split.0.width, desktop2_split.1.width),
            (1400, 656)
        );

        for _ in 0..3 {
            rig.rt.backend.advance(Duration::from_secs(1));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }
        assert!(!rig.rt.space_slide_just_settled());

        rig.rt.backend.frames.insert(b2.clone(), spawn);
        rig.rt.backend.ordered_out.insert(rig.c1.window_id);
        rig.rt.backend.ordered_out.insert(c2.window_id);
        for win in [&rig.a1, &rig.b1, &b2] {
            rig.rt.backend.ordered_out.remove(&win.window_id);
        }
        for pass in 0..pre_report_cycles {
            if pass > 0 {
                rig.rt.backend.advance(Duration::from_millis(40));
            }
            let (a1_f, b1_f, b2_f) = (
                rig.rt.backend.frames[&rig.a1],
                rig.rt.backend.frames[&rig.b1],
                rig.rt.backend.frames[&b2],
            );
            rig.rt.backend.observation = Some(observe(vec![
                app_obs(
                    "com.example.AppB",
                    &rig.b1.app,
                    None,
                    &[(&rig.b1, b1_f), (&b2, b2_f)],
                ),
                app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
                app_obs("com.example.AppC", &rig.c1.app, None, &[]),
                app_obs("com.example.AppD", &c2.app, None, &[]),
            ]));
            let early = rig.rt.cycle(displays.clone(), &cancelled).unwrap();
            assert!(early.space_hold_until.is_none());
        }

        rig.rt.backend.advance(Duration::from_millis(44));
        let (a1_f, b1_f, b2_f) = (
            rig.rt.backend.frames[&rig.a1],
            rig.rt.backend.frames[&rig.b1],
            rig.rt.backend.frames[&b2],
        );
        transition_to_desktop(
            &mut rig.rt,
            &[rig.c1.clone(), c2.clone()],
            Some(&b2),
            vec![
                app_obs(
                    "com.example.AppB",
                    &rig.b1.app,
                    Some(&b2),
                    &[(&rig.b1, b1_f), (&b2, b2_f)],
                ),
                app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
            ],
            &[rig.a1.clone(), rig.b1.clone(), b2.clone()],
            false,
        );
        assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT);

        rig.rt.backend.frames.remove(&b2);
        let (a1_f, b1_f) = (
            rig.rt.backend.frames[&rig.a1],
            rig.rt.backend.frames[&rig.b1],
        );
        rig.rt.backend.focused = Some(rig.b1.clone());
        rig.rt.backend.frontmost = Some(rig.b1.app.clone());
        rig.rt.backend.observation = Some(observe(vec![
            app_obs(
                "com.example.AppB",
                &rig.b1.app,
                Some(&rig.b1),
                &[(&rig.b1, b1_f)],
            ),
            app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
        ]));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT);
        assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);

        // Returning to Desktop 2 restores `(c1, c2)` `(1400, 656)` intact!
        for _ in 0..3 {
            rig.rt.backend.advance(Duration::from_secs(1));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }
        transition_to_desktop(
            &mut rig.rt,
            &[rig.a1.clone(), rig.b1.clone()],
            Some(&rig.c1),
            vec![
                app_obs(
                    "com.example.AppC",
                    &rig.c1.app,
                    Some(&rig.c1),
                    &[(&rig.c1, desktop2_split.0)],
                ),
                app_obs(
                    "com.example.AppD",
                    &c2.app,
                    None,
                    &[(&c2, desktop2_split.1)],
                ),
            ],
            &[rig.c1.clone(), c2.clone()],
            false,
        );
        assert_eq!(
            (rig.rt.backend.frames[&rig.c1], rig.rt.backend.frames[&c2]),
            desktop2_split,
            "pre_report_cycles={pre_report_cycles}"
        );
    }
}

#[test]
fn columns_layout_and_aborted_mid_swipe_peek_preserve_order_with_added_window() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let spawn = crate::Rect {
        x: 320,
        y: 180,
        width: 760,
        height: 540,
    };

    // 1. Columns layout mode appends `b2` as a third column without swapping `[a1, b1]`.
    let columns_cfg = Config::parse("version = 1\n[settings]\nlayout = 'columns'\n").unwrap();
    let mut rig = setup_pair_with_config(true, None, columns_cfg);
    let b2 = app_win(rig.b1.app.pid, 202);
    swipe_pair_to_c1(&mut rig, true);
    rig.rt.backend.frames.insert(b2.clone(), spawn);
    let (a1_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        std::slice::from_ref(&rig.c1),
        Some(&b2),
        vec![
            app_obs(
                "com.example.AppB",
                &rig.b1.app,
                Some(&b2),
                &[(&rig.b1, b1_f), (&b2, spawn)],
            ),
            app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
        ],
        &[rig.a1.clone(), rig.b1.clone(), b2.clone()],
        true,
    );
    assert_eq!(
        rig.rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![rig.a1.clone(), rig.b1.clone(), b2.clone()]
    );
    assert!(rig.rt.backend.frames[&rig.a1].x < rig.rt.backend.frames[&rig.b1].x);
    assert!(rig.rt.backend.frames[&rig.b1].x < rig.rt.backend.frames[&b2].x);

    rig.rt.backend.frames.remove(&b2);
    let (a1_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.b1],
    );
    rig.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
        app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
    ]));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);

    // 2. Aborted mid-swipe peek with `b2` clears `pre_settled_extras` once reversed
    //    back to Desktop 2, and a later settled return still restores `[a1, b1]`.
    let mut rig = setup_pair(false, None);
    let b2 = app_win(rig.b1.app.pid, 202);
    swipe_pair_to_c1(&mut rig, true);
    rig.rt.backend.frames.insert(b2.clone(), spawn);
    for win in [&rig.a1, &rig.b1, &b2] {
        rig.rt.backend.ordered_out.remove(&win.window_id);
    }
    let (a1_f, b1_f, c1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.b1],
        rig.rt.backend.frames[&rig.c1],
    );
    rig.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &rig.b1.app,
            None,
            &[(&rig.b1, b1_f), (&b2, spawn)],
        ),
        app_obs("com.example.AppA", &rig.a1.app, None, &[(&rig.a1, a1_f)]),
        app_obs(
            "com.example.AppC",
            &rig.c1.app,
            Some(&rig.c1),
            &[(&rig.c1, c1_f)],
        ),
    ]));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();

    // Reverse swipe back to Desktop 2 (`a1, b1, b2` go ordered out, `b2` closes).
    for win in [&rig.a1, &rig.b1, &b2] {
        rig.rt.backend.ordered_out.insert(win.window_id);
    }
    rig.rt.backend.frames.remove(&b2);
    rig.rt.backend.space_gesture_at = Some(rig.rt.backend.now());
    rig.rt
        .backend
        .advance(SPACE_GESTURE_SETTLE + Duration::from_millis(20));
    rig.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppC",
            &rig.c1.app,
            Some(&rig.c1),
            &[(&rig.c1, c1_f)],
        ),
        app_obs("com.example.AppA", &rig.a1.app, None, &[]),
        app_obs("com.example.AppB", &rig.b1.app, None, &[]),
    ]));
    rig.rt.cycle(displays, &cancelled).unwrap();
    assert_eq!(
        rig.rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![rig.c1.clone()]
    );

    let (a1_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        std::slice::from_ref(&rig.c1),
        Some(&rig.a1),
        vec![
            app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a1),
                &[(&rig.a1, a1_f)],
            ),
        ],
        &[rig.a1.clone(), rig.b1.clone()],
        true,
    );
    assert_eq!(rig.rt.backend.frames[&rig.a1], FULL_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);
}
