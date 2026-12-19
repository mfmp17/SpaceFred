//! #860: a cycle that starts inside the arrival window after a desktop swipe
//! but whose Accessibility snapshot takes longer than that window still saves
//! the departing layout and restores it on return, so tiles never swap sides.
//! Reported by @coygeek.

use super::*;

const SLOW_SNAPSHOT: Duration = Duration::from_millis(2500);

#[test]
fn slow_observation_on_departure_or_return_keeps_tile_order() {
    for slow_departure in [true, false] {
        for trackpad in [true, false] {
            check_slow_round_trip(slow_departure, trackpad);
        }
    }
}

fn check_slow_round_trip(slow_departure: bool, trackpad: bool) {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();
    let case = format!("slow departure: {slow_departure}, trackpad: {trackpad}");

    if slow_departure {
        rig.rt.backend.snapshot_delay = SLOW_SNAPSHOT;
    }
    swipe_to_c1(&mut rig, trackpad);
    rig.rt.backend.snapshot_delay = Duration::ZERO;
    assert_eq!(
        rig.rt.workspaces.workspace_of(&rig.c1),
        Some(WorkspaceId::ONE),
        "{case}"
    );
    assert_eq!(rig.rt.backend.frames[&rig.c1], BUILTIN, "{case}");
    rig.rt.backend.advance(Duration::from_secs(3));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();

    if !slow_departure {
        rig.rt.backend.snapshot_delay = SLOW_SNAPSHOT;
    }
    swipe_back_all(&mut rig, trackpad);
    rig.rt.backend.snapshot_delay = Duration::ZERO;
    for _ in 0..3 {
        rig.rt.backend.advance(Duration::from_secs(1));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    }

    assert_eq!(rig.rt.backend.frames[&rig.a1], UPPER_LEFT, "{case}");
    assert_eq!(rig.rt.backend.frames[&rig.a2], LOWER_LEFT, "{case}");
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT, "{case}");
    assert_eq!(
        rig.rt.workspaces.engine(WorkspaceId::ONE).layout(),
        &layout,
        "{case}"
    );
}

#[test]
fn deferred_space_return_with_unavailable_app_restores_after_arrival_window() {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();

    swipe_to_c1(&mut rig, false);
    assert_eq!(rig.rt.backend.frames[&rig.c1], BUILTIN);
    rig.rt.backend.advance(Duration::from_secs(3));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(!rig.rt.space_slide_just_settled());

    // Return to Desktop 1 inside SLIDE_ARRIVAL_WINDOW while AppB is still Unavailable.
    let (a1_f, a2_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.a2],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        std::slice::from_ref(&rig.c1),
        Some(&rig.a1),
        vec![
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a1),
                &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
            ),
            crate::AppObservation::Unavailable {
                app: rig.b1.app.clone(),
                error: "slow app".into(),
            },
        ],
        &[rig.a1.clone(), rig.a2.clone(), rig.b1.clone()],
        false,
    );
    assert!(rig.rt.space_slide_just_settled());

    // AppB recovers >2 s later, after SLIDE_ARRIVAL_WINDOW has elapsed, listed first so
    // ordinary tiling would have placed b1 on the left instead of restoring the layout.
    rig.rt.backend.advance(Duration::from_secs(3));
    assert!(!rig.rt.space_slide_just_settled());
    rig.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            Some(&rig.a1),
            &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
        ),
    ]));
    rig.rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rig.rt.backend.frames[&rig.a1], UPPER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.a2], LOWER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);
    assert_eq!(rig.rt.workspaces.engine(WorkspaceId::ONE).layout(), &layout);
    assert!(
        rig.rt
            .space_transition
            .departed_layouts
            .contains_window(&rig.c1),
        "provisional departing layout must commit when deferred return settles"
    );
}

#[test]
fn deferred_space_return_recovers_in_1990ms_window_before_omission_settle() {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();

    swipe_to_c1(&mut rig, false);
    assert_eq!(rig.rt.backend.frames[&rig.c1], BUILTIN);
    rig.rt.backend.advance(Duration::from_secs(3));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(!rig.rt.space_slide_just_settled());

    // Return cycle runs at settled + 20ms (inside 2000ms SLIDE_ARRIVAL_WINDOW).
    // AppB is Unavailable, so c1 stays bound and begins OMISSION_SETTLE at settled + 20ms.
    let (a1_f, a2_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.a2],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        std::slice::from_ref(&rig.c1),
        Some(&rig.a1),
        vec![
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a1),
                &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
            ),
            crate::AppObservation::Unavailable {
                app: rig.b1.app.clone(),
                error: "slow app".into(),
            },
        ],
        &[rig.a1.clone(), rig.a2.clone(), rig.b1.clone()],
        false,
    );
    assert!(rig.rt.space_slide_just_settled());
    assert!(rig.rt.omitted_windows.contains_key(&rig.c1));

    // Advance 1990ms: settled + 2010ms >= SLIDE_ARRIVAL_WINDOW (2000ms),
    // while c1's omission age is 1990ms < OMISSION_SETTLE (2000ms).
    rig.rt.backend.advance(Duration::from_millis(1990));
    assert!(!rig.rt.space_slide_just_settled());
    rig.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            Some(&rig.a1),
            &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
        ),
    ]));
    rig.rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rig.rt.workspaces.workspace_of(&rig.c1), None);
    assert_eq!(rig.rt.backend.frames[&rig.a1], UPPER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.a2], LOWER_LEFT);
    assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);
    assert_eq!(rig.rt.workspaces.engine(WorkspaceId::ONE).layout(), &layout);
    assert!(
        rig.rt
            .space_transition
            .departed_layouts
            .contains_window(&rig.c1),
        "departing c1 provisional layout must commit in the 1990ms window"
    );
}

#[test]
fn deferred_space_return_single_app_unavailable_latches_and_restores() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let a1 = app_win(1, 101);
    let a2 = app_win(1, 102);
    let c1 = app_win(3, 301);
    let spawn = crate::Rect {
        x: 200,
        y: 120,
        width: 800,
        height: 600,
    };
    let backend = FakeBackend {
        frames: [
            (a1.clone(), spawn),
            (a2.clone(), spawn),
            (c1.clone(), BUILTIN),
        ]
        .into(),
        ordered_out: [c1.window_id].into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![app_obs(
            "com.example.AppA",
            &a1.app,
            Some(&a1),
            &[(&a1, spawn), (&a2, spawn)],
        )])),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.cycle(displays.clone(), &cancelled).unwrap();
    let resized = run_action(
        &mut rt,
        WorkerAction::ResizeTo(crate::Axis::Horizontal, 1400),
    );
    assert_eq!(resized.failed, 0);
    let a1_saved = rt.backend.frames[&a1];
    let a2_saved = rt.backend.frames[&a2];
    let saved_layout = rt.workspaces.engine(WorkspaceId::ONE).layout().clone();

    // Swipe to Desktop 2 (c1), then let SLIDE_ARRIVAL_WINDOW expire.
    transition_to_desktop(
        &mut rt,
        &[a1.clone(), a2.clone()],
        Some(&c1),
        vec![app_obs(
            "com.example.AppC",
            &c1.app,
            Some(&c1),
            &[(&c1, BUILTIN)],
        )],
        std::slice::from_ref(&c1),
        false,
    );
    rt.backend.advance(Duration::from_secs(3));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(!rt.space_slide_just_settled());

    // Return to Desktop 1: its ONLY app (AppA) is Unavailable, so observed_here is empty,
    // while a1 and a2 are already on screen centered on the display.
    transition_to_desktop(
        &mut rt,
        std::slice::from_ref(&c1),
        Some(&a1),
        vec![crate::AppObservation::Unavailable {
            app: a1.app.clone(),
            error: "slow sole app".into(),
        }],
        &[a1.clone(), a2.clone()],
        false,
    );
    assert!(rt.space_slide_just_settled());

    // AppA recovers after SLIDE_ARRIVAL_WINDOW (2500ms) with windows reversed.
    rt.backend.advance(Duration::from_millis(2500));
    assert!(!rt.space_slide_just_settled());
    rt.backend.observation = Some(observe(vec![app_obs(
        "com.example.AppA",
        &a1.app,
        Some(&a1),
        &[(&a2, a2_saved), (&a1, a1_saved)],
    )]));
    rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rt.workspaces.workspace_of(&c1), None);
    assert_eq!(rt.backend.frames[&a1], a1_saved);
    assert_eq!(rt.backend.frames[&a2], a2_saved);
    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).layout(),
        &saved_layout
    );
    assert!(rt.space_transition.departed_layouts.contains_window(&c1));
}

#[test]
fn deferred_space_return_expires_after_hold_and_drops_on_explicit_layout_edit() {
    // Part A: expired return_seen_at (> PRE_REPORT_HOLD = 4s) does not restore.
    let mut expired = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let saved_layout = expired
        .rt
        .workspaces
        .engine(WorkspaceId::ONE)
        .layout()
        .clone();
    swipe_to_c1(&mut expired, false);
    expired.rt.backend.advance(Duration::from_secs(3));
    expired.rt.cycle(displays.clone(), &cancelled).unwrap();
    let (a1_f, a2_f, b1_f) = (
        expired.rt.backend.frames[&expired.a1],
        expired.rt.backend.frames[&expired.a2],
        expired.rt.backend.frames[&expired.b1],
    );
    transition_to_desktop(
        &mut expired.rt,
        std::slice::from_ref(&expired.c1),
        Some(&expired.a1),
        vec![
            app_obs(
                "com.example.AppA",
                &expired.a1.app,
                Some(&expired.a1),
                &[(&expired.a1, a1_f), (&expired.a2, a2_f)],
            ),
            crate::AppObservation::Unavailable {
                app: expired.b1.app.clone(),
                error: "hung app".into(),
            },
        ],
        &[expired.a1.clone(), expired.a2.clone(), expired.b1.clone()],
        false,
    );
    expired.rt.backend.advance(Duration::from_secs(5));
    expired.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &expired.b1.app,
            None,
            &[(&expired.b1, b1_f)],
        ),
        app_obs(
            "com.example.AppA",
            &expired.a1.app,
            Some(&expired.a1),
            &[(&expired.a1, a1_f), (&expired.a2, a2_f)],
        ),
    ]));
    expired.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_ne!(
        expired.rt.workspaces.engine(WorkspaceId::ONE).layout(),
        &saved_layout,
        "return_seen_at must expire after PRE_REPORT_HOLD"
    );
    assert!(
        !expired
            .rt
            .space_transition
            .departed_layouts
            .contains_window(&expired.a1),
        "expired on-screen return snapshot must be discarded immediately instead of re-latching"
    );

    // Part B: explicit layout edit while AppB is Unavailable invalidates the snapshot.
    let mut edited = setup_826();
    swipe_to_c1(&mut edited, false);
    edited.rt.backend.advance(Duration::from_secs(3));
    edited.rt.cycle(displays.clone(), &cancelled).unwrap();
    let (a1_f, a2_f, b1_f) = (
        edited.rt.backend.frames[&edited.a1],
        edited.rt.backend.frames[&edited.a2],
        edited.rt.backend.frames[&edited.b1],
    );
    transition_to_desktop(
        &mut edited.rt,
        std::slice::from_ref(&edited.c1),
        Some(&edited.a1),
        vec![
            app_obs(
                "com.example.AppA",
                &edited.a1.app,
                Some(&edited.a1),
                &[(&edited.a1, a1_f), (&edited.a2, a2_f)],
            ),
            crate::AppObservation::Unavailable {
                app: edited.b1.app.clone(),
                error: "slow app".into(),
            },
        ],
        &[edited.a1.clone(), edited.a2.clone(), edited.b1.clone()],
        false,
    );
    assert_eq!(
        run_action(&mut edited.rt, WorkerAction::ToggleFullscreenLayout).failed,
        0
    );
    assert!(edited.rt.workspaces.deck(WorkspaceId::ONE).is_monocle());

    edited.rt.backend.advance(Duration::from_secs(3));
    edited.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &edited.b1.app,
            None,
            &[(&edited.b1, b1_f)],
        ),
        app_obs(
            "com.example.AppA",
            &edited.a1.app,
            Some(&edited.a1),
            &[(&edited.a1, a1_f), (&edited.a2, a2_f)],
        ),
    ]));
    edited.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(
        edited.rt.workspaces.deck(WorkspaceId::ONE).is_monocle(),
        "explicit layout mutation must invalidate pending deferred Space return"
    );

    // Part C: engine structural edit (ToggleLayout, changing revision without deck) also invalidates.
    let mut toggled = setup_826();
    let saved_toggled_layout = toggled
        .rt
        .workspaces
        .engine(WorkspaceId::ONE)
        .layout()
        .clone();
    swipe_to_c1(&mut toggled, false);
    toggled.rt.backend.advance(Duration::from_secs(3));
    toggled.rt.cycle(displays.clone(), &cancelled).unwrap();
    let (a1_f, a2_f, b1_f) = (
        toggled.rt.backend.frames[&toggled.a1],
        toggled.rt.backend.frames[&toggled.a2],
        toggled.rt.backend.frames[&toggled.b1],
    );
    transition_to_desktop(
        &mut toggled.rt,
        std::slice::from_ref(&toggled.c1),
        Some(&toggled.a1),
        vec![
            app_obs(
                "com.example.AppA",
                &toggled.a1.app,
                Some(&toggled.a1),
                &[(&toggled.a1, a1_f), (&toggled.a2, a2_f)],
            ),
            crate::AppObservation::Unavailable {
                app: toggled.b1.app.clone(),
                error: "slow app".into(),
            },
        ],
        &[toggled.a1.clone(), toggled.a2.clone(), toggled.b1.clone()],
        false,
    );
    assert_eq!(
        run_action(&mut toggled.rt, WorkerAction::ToggleLayout).failed,
        0
    );
    // Even within SLIDE_ARRIVAL_WINDOW, once the user explicitly mutated the layout,
    // the pending snapshot is discarded rather than restoring the old layout.
    toggled.rt.backend.advance(Duration::from_secs(3));
    toggled.rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &toggled.b1.app,
            None,
            &[(&toggled.b1, b1_f)],
        ),
        app_obs(
            "com.example.AppA",
            &toggled.a1.app,
            Some(&toggled.a1),
            &[(&toggled.a1, a1_f), (&toggled.a2, a2_f)],
        ),
    ]));
    toggled.rt.cycle(displays, &cancelled).unwrap();
    assert_ne!(
        toggled.rt.workspaces.engine(WorkspaceId::ONE).layout(),
        &saved_toggled_layout,
        "explicit ToggleLayout must invalidate pending deferred Space return"
    );
    assert!(
        !toggled
            .rt
            .space_transition
            .departed_layouts
            .contains_window(&toggled.a1),
        "explicit ToggleLayout while returning windows are bound must discard the snapshot"
    );
}

#[test]
fn all_unavailable_return_with_complete_new_sibling_retains_pre_settled_extras() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let a1 = app_win(1, 101);
    let a2 = app_win(1, 102);
    let c1 = app_win(3, 301);
    let d1 = app_win(4, 401);
    let spawn = crate::Rect {
        x: 200,
        y: 120,
        width: 800,
        height: 600,
    };
    let backend = FakeBackend {
        frames: [
            (a1.clone(), spawn),
            (a2.clone(), spawn),
            (c1.clone(), BUILTIN),
            (d1.clone(), spawn),
        ]
        .into(),
        ordered_out: [c1.window_id, d1.window_id].into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![app_obs(
            "com.example.AppA",
            &a1.app,
            Some(&a1),
            &[(&a1, spawn), (&a2, spawn)],
        )])),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.cycle(displays.clone(), &cancelled).unwrap();
    let resized = run_action(
        &mut rt,
        WorkerAction::ResizeTo(crate::Axis::Horizontal, 1400),
    );
    assert_eq!(resized.failed, 0);
    let a1_saved = rt.backend.frames[&a1];
    let a2_saved = rt.backend.frames[&a2];

    transition_to_desktop(
        &mut rt,
        &[a1.clone(), a2.clone()],
        Some(&c1),
        vec![app_obs(
            "com.example.AppC",
            &c1.app,
            Some(&c1),
            &[(&c1, BUILTIN)],
        )],
        std::slice::from_ref(&c1),
        false,
    );
    rt.backend.advance(Duration::from_secs(3));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // Return to Desktop 1: sole saved app (AppA) is Unavailable while a newly arrived
    // sibling (AppD, d1) is Complete on screen. d1 becomes bound while a1/a2 are not yet bound.
    transition_to_desktop(
        &mut rt,
        std::slice::from_ref(&c1),
        Some(&d1),
        vec![
            crate::AppObservation::Unavailable {
                app: a1.app.clone(),
                error: "slow sole app".into(),
            },
            app_obs("com.example.AppD", &d1.app, Some(&d1), &[(&d1, spawn)]),
        ],
        &[a1.clone(), a2.clone(), d1.clone()],
        false,
    );
    assert_eq!(rt.workspaces.workspace_of(&d1), Some(WorkspaceId::ONE));
    assert_eq!(rt.workspaces.workspace_of(&a1), None);
    assert_eq!(rt.workspaces.workspace_of(&a2), None);

    // AppA recovers after SLIDE_ARRIVAL_WINDOW (2500ms) with windows reversed alongside d1.
    rt.backend.advance(Duration::from_millis(2500));
    assert!(!rt.space_slide_just_settled());
    rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppA",
            &a1.app,
            Some(&a1),
            &[(&a2, a2_saved), (&a1, a1_saved)],
        ),
        app_obs("com.example.AppD", &d1.app, None, &[(&d1, spawn)]),
    ]));
    rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rt.workspaces.workspace_of(&c1), None);
    assert_eq!(rt.workspaces.workspace_of(&d1), Some(WorkspaceId::ONE));
    assert!(
        rt.backend.frames[&a1].x < rt.backend.frames[&a2].x,
        "a1/a2 must restore their saved left-to-right order instead of misclassifying d1 as departing_on_screen (a1={:?}, a2={:?})",
        rt.backend.frames[&a1],
        rt.backend.frames[&a2]
    );
    assert!(
        rt.backend.frames[&a1].width > rt.backend.frames[&a2].width,
        "saved horizontal resize weight must survive with new sibling d1 (a1={:?}, a2={:?})",
        rt.backend.frames[&a1],
        rt.backend.frames[&a2]
    );
    assert!(rt.space_transition.departed_layouts.contains_window(&c1));
}

#[test]
fn deferred_space_return_keeps_provisional_across_75ms_intermediate_cycle() {
    let mut rig = setup_826();
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();

    swipe_to_c1(&mut rig, false);
    rig.rt.backend.advance(Duration::from_secs(3));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();

    let (a1_f, a2_f, b1_f) = (
        rig.rt.backend.frames[&rig.a1],
        rig.rt.backend.frames[&rig.a2],
        rig.rt.backend.frames[&rig.b1],
    );
    transition_to_desktop(
        &mut rig.rt,
        std::slice::from_ref(&rig.c1),
        Some(&rig.a1),
        vec![
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a1),
                &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
            ),
            crate::AppObservation::Unavailable {
                app: rig.b1.app.clone(),
                error: "slow app".into(),
            },
        ],
        &[rig.a1.clone(), rig.a2.clone(), rig.b1.clone()],
        false,
    );
    assert!(
        rig.rt
            .space_transition
            .departed_layouts
            .contains_window(&rig.c1)
    );

    // Intermediate 75 ms close_recheck cycle while AppB is still Unavailable:
    // even when capture_departing_space pops provisional and c1 stays bound in
    // commit_departing_space, the fresh provisional snapshot must be re-inserted.
    rig.rt.backend.advance(Duration::from_millis(75));
    let saved_known = rig.rt.known_apps[WorkspaceId::ONE.index()].remove(&rig.c1.app);
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    if let Some(bundle) = saved_known {
        rig.rt.known_apps[WorkspaceId::ONE.index()].insert(rig.c1.app.clone(), bundle);
    }
    assert_eq!(
        rig.rt.workspaces.workspace_of(&rig.c1),
        Some(WorkspaceId::ONE)
    );
    assert!(
        rig.rt
            .space_transition
            .departed_layouts
            .contains_window(&rig.c1),
        "rejected fresh provisional snapshot must be re-inserted when c1 is still bound"
    );

    // Another normal 75 ms cycle with known_apps intact while AppB is still Unavailable.
    rig.rt.backend.advance(Duration::from_millis(75));
    rig.rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(
        rig.rt
            .space_transition
            .departed_layouts
            .contains_window(&rig.c1)
    );

    // AppB recovers past SLIDE_ARRIVAL_WINDOW; Desktop 1 restores and c1 commits.
    rig.rt.backend.advance(Duration::from_millis(2400));
    rig.rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppB", &rig.b1.app, None, &[(&rig.b1, b1_f)]),
        app_obs(
            "com.example.AppA",
            &rig.a1.app,
            Some(&rig.a1),
            &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
        ),
    ]));
    rig.rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rig.rt.workspaces.workspace_of(&rig.c1), None);
    assert_eq!(rig.rt.workspaces.engine(WorkspaceId::ONE).layout(), &layout);
    assert!(
        rig.rt
            .space_transition
            .departed_layouts
            .contains_window(&rig.c1),
        "departing c1 provisional layout must survive intermediate 75ms cycles and commit"
    );
}

#[test]
fn swiping_away_mid_return_clears_transient_state_and_preserves_saved_layout() {
    for pre_report in [false, true] {
        let mut rig = setup_826();
        let displays = builtin_display();
        let cancelled = AtomicBool::new(false);
        let saved_layout = rig.rt.workspaces.engine(WorkspaceId::ONE).layout().clone();

        swipe_to_c1(&mut rig, false);
        rig.rt.backend.advance(Duration::from_secs(3));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();

        let (a1_f, a2_f, b1_f) = (
            rig.rt.backend.frames[&rig.a1],
            rig.rt.backend.frames[&rig.a2],
            rig.rt.backend.frames[&rig.b1],
        );
        // Start returning to Desktop 1 with AppB Unavailable (latches return_seen_at).
        transition_to_desktop(
            &mut rig.rt,
            std::slice::from_ref(&rig.c1),
            Some(&rig.a1),
            vec![
                app_obs(
                    "com.example.AppA",
                    &rig.a1.app,
                    Some(&rig.a1),
                    &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
                ),
                crate::AppObservation::Unavailable {
                    app: rig.b1.app.clone(),
                    error: "slow app".into(),
                },
            ],
            &[rig.a1.clone(), rig.a2.clone(), rig.b1.clone()],
            false,
        );
        // Let AppC report [] past OMISSION_SETTLE (still within 4s PRE_REPORT_HOLD)
        // so c1 retires and the engine holds only Desktop 1's partial {a1, a2}.
        rig.rt.backend.advance(Duration::from_millis(2100));
        rig.rt.backend.observation = Some(observe(vec![
            app_obs(
                "com.example.AppA",
                &rig.a1.app,
                Some(&rig.a1),
                &[(&rig.a1, a1_f), (&rig.a2, a2_f)],
            ),
            app_obs("com.example.AppC", &rig.c1.app, None, &[]),
            crate::AppObservation::Unavailable {
                app: rig.b1.app.clone(),
                error: "slow app".into(),
            },
        ]));
        rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        assert_eq!(rig.rt.workspaces.workspace_of(&rig.c1), None);
        assert!(
            rig.rt
                .has_active_space_return(WorkspaceId::ONE, Some("builtin"))
        );

        if pre_report {
            // Pre-report swipe back to Desktop 2 before macOS reports the Space change:
            // save_provisional_departure must see Desktop 1's active deferred snapshot
            // before its off-screen transient state is cleared.
            for win in [&rig.a1, &rig.a2, &rig.b1] {
                rig.rt.backend.ordered_out.insert(win.window_id);
            }
            rig.rt.backend.ordered_out.remove(&rig.c1.window_id);
            rig.rt.backend.observation = Some(observe(vec![app_obs(
                "com.example.AppC",
                &rig.c1.app,
                None,
                &[(&rig.c1, BUILTIN)],
            )]));
            rig.rt.cycle(displays.clone(), &cancelled).unwrap();
        }

        // Swipe back away to Desktop 2 before AppB recovers: neither settled nor
        // provisional departure may overwrite Desktop 1's full {a1, a2, b1} snapshot,
        // and transient return state must clear so Desktop 2 edits and a >4s stay
        // keep Desktop 1 intact.
        transition_to_desktop(
            &mut rig.rt,
            &[rig.a1.clone(), rig.a2.clone(), rig.b1.clone()],
            Some(&rig.c1),
            vec![app_obs(
                "com.example.AppC",
                &rig.c1.app,
                Some(&rig.c1),
                &[(&rig.c1, BUILTIN)],
            )],
            std::slice::from_ref(&rig.c1),
            false,
        );
        assert!(
            !rig.rt
                .has_active_space_return(WorkspaceId::ONE, Some("builtin")),
            "off-screen snapshot must not report an active space return (pre_report={pre_report})"
        );
        assert_eq!(
            run_action(&mut rig.rt, WorkerAction::ToggleFullscreenLayout).failed,
            0
        );
        assert!(
            rig.rt
                .space_transition
                .departed_layouts
                .contains_window(&rig.b1),
            "full {{a1, a2, b1}} snapshot must not be overwritten by partial {{a1, a2}} (pre_report={pre_report})"
        );

        // Stay on Desktop 2 longer than PRE_REPORT_HOLD (5s), then return to Desktop 1.
        rig.rt.backend.advance(Duration::from_secs(5));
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
                    &[(&rig.a2, a2_f), (&rig.a1, a1_f)],
                ),
            ],
            &[rig.a1.clone(), rig.a2.clone(), rig.b1.clone()],
            false,
        );
        assert_eq!(rig.rt.backend.frames[&rig.a1], UPPER_LEFT);
        assert_eq!(rig.rt.backend.frames[&rig.a2], LOWER_LEFT);
        assert_eq!(rig.rt.backend.frames[&rig.b1], FULL_RIGHT);
        assert_eq!(
            rig.rt.workspaces.engine(WorkspaceId::ONE).layout(),
            &saved_layout,
            "Desktop 1 saved layout must restore after swiping away mid-return (pre_report={pre_report})"
        );
        assert!(!rig.rt.workspaces.deck(WorkspaceId::ONE).is_monocle());
    }
}

#[test]
fn pre_report_all_unavailable_return_with_complete_sibling_keeps_extras_across_75ms() {
    let displays = builtin_display();
    let cancelled = AtomicBool::new(false);
    let a1 = app_win(1, 101);
    let a2 = app_win(1, 102);
    let c1 = app_win(3, 301);
    let d1 = app_win(4, 401);
    let spawn = crate::Rect {
        x: 200,
        y: 120,
        width: 800,
        height: 600,
    };
    let backend = FakeBackend {
        frames: [
            (a1.clone(), spawn),
            (a2.clone(), spawn),
            (c1.clone(), BUILTIN),
            (d1.clone(), spawn),
        ]
        .into(),
        ordered_out: [c1.window_id, d1.window_id].into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![app_obs(
            "com.example.AppA",
            &a1.app,
            Some(&a1),
            &[(&a1, spawn), (&a2, spawn)],
        )])),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(
        run_action(
            &mut rt,
            WorkerAction::ResizeTo(crate::Axis::Horizontal, 1400),
        )
        .failed,
        0
    );
    let a1_saved = rt.backend.frames[&a1];
    let a2_saved = rt.backend.frames[&a2];

    transition_to_desktop(
        &mut rt,
        &[a1.clone(), a2.clone()],
        Some(&c1),
        vec![app_obs(
            "com.example.AppC",
            &c1.app,
            Some(&c1),
            &[(&c1, BUILTIN)],
        )],
        std::slice::from_ref(&c1),
        false,
    );
    rt.backend.advance(Duration::from_secs(3));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(!rt.space_slide_just_settled());

    // Pre-report cycle (!slide_settled, frontmost still on AppC before macOS reports
    // the Space change): saved sole app AppA is on screen but Unavailable, while new
    // sibling AppD (d1) is Complete.
    rt.backend.ordered_out.insert(c1.window_id);
    rt.backend.ordered_out.remove(&a1.window_id);
    rt.backend.ordered_out.remove(&a2.window_id);
    rt.backend.ordered_out.remove(&d1.window_id);
    rt.backend.observation = Some(observe(vec![
        crate::AppObservation::Unavailable {
            app: a1.app.clone(),
            error: "slow sole app".into(),
        },
        app_obs("com.example.AppD", &d1.app, None, &[(&d1, spawn)]),
        app_obs("com.example.AppC", &c1.app, None, &[]),
    ]));
    let early = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(early.space_hold_until.is_none());
    assert_eq!(rt.workspaces.workspace_of(&d1), Some(WorkspaceId::ONE));
    assert_eq!(rt.workspaces.workspace_of(&a1), None);

    // 75 ms mid-swipe cycle still before macOS reports the Space change:
    // awaiting_report_since must keep d1 in pre_settled_extras.
    rt.backend.advance(Duration::from_millis(75));
    assert!(!rt.space_slide_just_settled());
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // Space report arrives and AppA recovers Complete with windows reversed alongside d1.
    rt.backend.advance(Duration::from_millis(75));
    transition_to_desktop(
        &mut rt,
        std::slice::from_ref(&c1),
        Some(&a1),
        vec![
            app_obs(
                "com.example.AppA",
                &a1.app,
                Some(&a1),
                &[(&a2, a2_saved), (&a1, a1_saved)],
            ),
            app_obs("com.example.AppD", &d1.app, None, &[(&d1, spawn)]),
        ],
        &[a1.clone(), a2.clone(), d1.clone()],
        false,
    );
    assert_eq!(rt.workspaces.workspace_of(&d1), Some(WorkspaceId::ONE));
    assert!(
        rt.backend.frames[&a1].x < rt.backend.frames[&a2].x,
        "a1/a2 order must restore after pre-report 75ms cycle with new sibling d1 (a1={:?}, a2={:?})",
        rt.backend.frames[&a1],
        rt.backend.frames[&a2]
    );
    assert!(
        rt.backend.frames[&a1].width > rt.backend.frames[&a2].width,
        "saved resize weight must survive pre-report 75ms cycle with new sibling d1 (a1={:?}, a2={:?})",
        rt.backend.frames[&a1],
        rt.backend.frames[&a2]
    );
}
