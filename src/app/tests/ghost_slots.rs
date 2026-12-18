use super::super::switching::{LAUNCH_DEBOUNCE, LAUNCH_ROUTE_TIMEOUT};
use super::*;

fn press(runtime: &mut WorkspaceRuntime<FakeBackend>, action: WorkerAction) -> CycleStatus {
    let cancelled = AtomicBool::new(false);
    let Some(WorkerResult::Status { result, .. }) =
        runtime.execute(WorkerCommand::Action(action, outputs()), &cancelled)
    else {
        panic!("expected WorkerResult::Status");
    };
    result.unwrap()
}

fn observe_cycle(runtime: &mut WorkspaceRuntime<FakeBackend>) -> CycleStatus {
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap()
}

fn app_window(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: pid as u64,
        },
        window_id,
    }
}

fn multi_app_observation(
    apps: &[(&str, &crate::PhysicalWindowId, crate::Rect)],
) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: apps
            .iter()
            .map(|(bundle_id, win, rect)| crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: win.app.clone(),
                    bundle_id: (*bundle_id).to_owned(),
                },
                focused: Some((*win).clone()),
                windows: vec![crate::ObservedWindow {
                    id: (*win).clone(),
                    frame: *rect,
                    resizable: true,
                    title: None,
                    document: None,
                }],
            })
            .collect(),
    }
}

fn assert_clean_persisted_state(rt: &WorkspaceRuntime<FakeBackend>) {
    let state = rt.workspaces.state();
    state
        .validate()
        .expect("WorkspaceState::validate must pass with zero ghost slots");
    let json = serde_json::to_string(&state).unwrap();
    let round_tripped: crate::workspace::WorkspaceState = serde_json::from_str(&json).unwrap();
    round_tripped
        .validate()
        .expect("serialized workspace-state.json must validate cleanly");
    assert!(
        !json.contains(&crate::runtime::ghost::GHOST_SLOT_BIT.to_string()),
        "workspace-state.json must never contain ghost slot IDs: {json}"
    );
    for ws in WorkspaceId::all_slots() {
        let engine = rt.workspaces.engine(ws);
        engine
            .layout()
            .validate(&engine.model().workspace.slots)
            .expect("persisted engine layout must match real slots");
        for slot in &engine.model().workspace.slots {
            assert!(
                !crate::runtime::ghost::is_ghost_slot(slot.id),
                "ghost SlotId leaked into Engine::model"
            );
        }
        for slot_id in engine.layout().slots() {
            assert!(
                !crate::runtime::ghost::is_ghost_slot(slot_id),
                "ghost SlotId leaked into Engine::layout"
            );
        }
    }
    for window in rt.backend.persisted.keys() {
        assert!(
            window.window_id > 0,
            "parked-windows.json must only contain real windows"
        );
    }
}

fn rects_disjoint(a: crate::Rect, b: crate::Rect) -> bool {
    a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y
}

#[test]
fn single_app_launch_on_empty_workspace_emits_full_desk_ghost_slot_and_clears_when_bound() {
    let config = Config::parse(
        r#"
version = 1
[settings.gaps]
outer = 12
inner = 10
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let main_frame = outputs().main().frame;
    let expected_full = rt.layout_settings(main_frame).single();

    let switched = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert_eq!(switched.ghost_displays.len(), 1);
    let gd = &switched.ghost_displays[0];
    assert_eq!(gd.display_id, "main-id");
    assert_eq!(gd.workspace, Some(WorkspaceId::TWO));
    assert_eq!(gd.slots.len(), 1);
    assert_eq!(gd.slots[0].bundle_id, "com.tinyspeck.slackmacgap");
    assert_eq!(gd.slots[0].frame, expected_full);
    assert!(gd.slots[0].single);
    assert!(switched.close_recheck.is_some());
    assert_clean_persisted_state(&rt);

    // Periodic Retile while still launching keeps the ghost slot alive.
    rt.backend.advance(Duration::from_secs(2));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    let retiled = press(&mut rt, WorkerAction::Retile);
    assert_eq!(retiled.ghost_displays.len(), 1);
    assert_eq!(retiled.ghost_displays[0].slots[0].frame, expected_full);

    // Window arrives -> binds to that exact full-desk frame and ghost slots clear immediately.
    let slack = app_window(42, 200);
    let initial = frame(80);
    rt.backend.frames.insert(slack.clone(), initial);
    rt.backend.server_frames.insert(slack.clone(), initial);
    rt.backend.observation = Some(observation_for(
        "com.tinyspeck.slackmacgap",
        &slack,
        initial,
    ));
    let settled = observe_cycle(&mut rt);
    assert!(settled.ghost_displays.is_empty());
    assert_eq!(rt.backend.frames[&slack], expected_full);
    assert_clean_persisted_state(&rt);
}

#[test]
fn multi_app_launch_places_arriving_windows_into_final_frames_with_zero_churn() {
    for layout_mode in ["dwindle", "columns"] {
        let config = Config::parse(&format!(
            r#"
version = 1
[settings]
layout = "{layout_mode}"
[settings.gaps]
outer = 10
inner = 8
[[workspaces]]
workspace = 3
launch = ["com.mitchellh.ghostty", "com.apple.Notes", "com.brave.Browser"]
"#
        ))
        .unwrap();
        let mut rt = runtime_with_config(FakeBackend::default(), config);
        let switched = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::THREE));
        assert_eq!(switched.ghost_displays.len(), 1, "{layout_mode}");
        let initial_slots = &switched.ghost_displays[0].slots;
        assert_eq!(initial_slots.len(), 3, "{layout_mode}");
        assert!(initial_slots.iter().all(|s| !s.single));
        let (reserved_a, reserved_b, reserved_c) = (
            initial_slots[0].frame,
            initial_slots[1].frame,
            initial_slots[2].frame,
        );
        assert!(rects_disjoint(reserved_a, reserved_b), "{layout_mode}");
        assert!(rects_disjoint(reserved_a, reserved_c), "{layout_mode}");
        assert!(rects_disjoint(reserved_b, reserved_c), "{layout_mode}");
        assert_clean_persisted_state(&rt);

        // 1. App A arrives first: placed directly into its final frame `reserved_a`.
        let win_a = app_window(101, 1001);
        rt.backend.frames.insert(win_a.clone(), frame(40));
        rt.backend.server_frames.insert(win_a.clone(), frame(40));
        rt.backend.observation = Some(multi_app_observation(&[(
            "com.mitchellh.ghostty",
            &win_a,
            frame(40),
        )]));
        let after_a = observe_cycle(&mut rt);
        let frame_a_initial = rt.backend.frames[&win_a];
        assert_eq!(frame_a_initial, reserved_a, "{layout_mode}");
        assert_eq!(after_a.ghost_displays.len(), 1);
        assert_eq!(
            after_a.ghost_displays[0]
                .slots
                .iter()
                .map(|s| (s.bundle_id.as_str(), s.frame))
                .collect::<Vec<_>>(),
            vec![
                ("com.apple.Notes", reserved_b),
                ("com.brave.Browser", reserved_c),
            ],
            "{layout_mode}"
        );
        assert_clean_persisted_state(&rt);

        // 2. App B arrives second: A's frame does NOT move or resize by a single point.
        let win_b = app_window(102, 1002);
        rt.backend.frames.insert(win_b.clone(), frame(120));
        rt.backend.server_frames.insert(win_b.clone(), frame(120));
        rt.backend.calls.clear();
        rt.backend.observation = Some(multi_app_observation(&[
            ("com.mitchellh.ghostty", &win_a, frame_a_initial),
            ("com.apple.Notes", &win_b, frame(120)),
        ]));
        let after_b = observe_cycle(&mut rt);
        let frame_b_initial = rt.backend.frames[&win_b];
        assert_eq!(rt.backend.frames[&win_a], frame_a_initial, "{layout_mode}");
        assert_eq!(frame_b_initial, reserved_b, "{layout_mode}");
        assert!(
            !rt.backend
                .calls
                .iter()
                .any(|call| matches!(call, BackendCall::Apply(w, _) if w == &win_a)),
            "{layout_mode}: A must not receive any resize/move write when B arrives"
        );
        assert_eq!(
            after_b.ghost_displays[0]
                .slots
                .iter()
                .map(|s| (s.bundle_id.as_str(), s.frame))
                .collect::<Vec<_>>(),
            vec![("com.brave.Browser", reserved_c)],
            "{layout_mode}"
        );
        assert_clean_persisted_state(&rt);

        // 3. App C arrives third: neither A nor B moves or resizes, and ghost slots clear.
        let win_c = app_window(103, 1003);
        rt.backend.frames.insert(win_c.clone(), frame(200));
        rt.backend.server_frames.insert(win_c.clone(), frame(200));
        rt.backend.calls.clear();
        rt.backend.observation = Some(multi_app_observation(&[
            ("com.mitchellh.ghostty", &win_a, frame_a_initial),
            ("com.apple.Notes", &win_b, frame_b_initial),
            ("com.brave.Browser", &win_c, frame(200)),
        ]));
        let after_c = observe_cycle(&mut rt);
        assert!(after_c.ghost_displays.is_empty(), "{layout_mode}");
        assert_eq!(rt.backend.frames[&win_a], frame_a_initial, "{layout_mode}");
        assert_eq!(rt.backend.frames[&win_b], frame_b_initial, "{layout_mode}");
        assert_eq!(rt.backend.frames[&win_c], reserved_c, "{layout_mode}");
        assert!(
            !rt.backend
                .calls
                .iter()
                .any(|call| matches!(call, BackendCall::Apply(w, _) if w == &win_a || w == &win_b)),
            "{layout_mode}: neither A nor B may receive writes when C arrives"
        );
        assert_clean_persisted_state(&rt);
    }
}

#[test]
fn out_of_order_arrival_claims_each_apps_exact_reserved_slot_without_swapping_or_resizing() {
    let config = Config::parse(
        r#"
version = 1
[settings]
layout = "dwindle"
[settings.gaps]
outer = 12
inner = 10
[[workspaces]]
workspace = 3
launch = ["com.mitchellh.ghostty", "com.apple.Notes", "com.brave.Browser"]
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let switched = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::THREE));
    let slots = &switched.ghost_displays[0].slots;
    let (reserved_a, reserved_b, reserved_c) = (slots[0].frame, slots[1].frame, slots[2].frame);
    let (key_a, key_b) = (slots[0].key, slots[1].key);

    // C arrives FIRST (before A and B!).
    let win_c = app_window(203, 2003);
    rt.backend.frames.insert(win_c.clone(), frame(50));
    rt.backend.server_frames.insert(win_c.clone(), frame(50));
    rt.backend.observation = Some(multi_app_observation(&[(
        "com.brave.Browser",
        &win_c,
        frame(50),
    )]));
    let after_c = observe_cycle(&mut rt);
    assert_eq!(
        rt.backend.frames[&win_c], reserved_c,
        "C must claim its bottom-right reserved slot immediately"
    );
    assert_eq!(
        after_c.ghost_displays[0]
            .slots
            .iter()
            .map(|s| (s.key, s.bundle_id.as_str(), s.frame))
            .collect::<Vec<_>>(),
        vec![
            (key_a, "com.mitchellh.ghostty", reserved_a),
            (key_b, "com.apple.Notes", reserved_b),
        ]
    );
    assert_clean_persisted_state(&rt);

    // A arrives SECOND -> claims `reserved_a`; C does not move.
    let win_a = app_window(201, 2001);
    rt.backend.frames.insert(win_a.clone(), frame(90));
    rt.backend.server_frames.insert(win_a.clone(), frame(90));
    rt.backend.calls.clear();
    rt.backend.observation = Some(multi_app_observation(&[
        ("com.brave.Browser", &win_c, reserved_c),
        ("com.mitchellh.ghostty", &win_a, frame(90)),
    ]));
    let after_a = observe_cycle(&mut rt);
    assert_eq!(rt.backend.frames[&win_a], reserved_a);
    assert_eq!(rt.backend.frames[&win_c], reserved_c);
    assert!(
        !rt.backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Apply(w, _) if w == &win_c))
    );
    assert_eq!(after_a.ghost_displays[0].slots.len(), 1);
    assert_eq!(after_a.ghost_displays[0].slots[0].frame, reserved_b);
    assert_clean_persisted_state(&rt);

    // B arrives LAST -> claims `reserved_b`; A and C do not move.
    let win_b = app_window(202, 2002);
    rt.backend.frames.insert(win_b.clone(), frame(130));
    rt.backend.server_frames.insert(win_b.clone(), frame(130));
    rt.backend.calls.clear();
    rt.backend.observation = Some(multi_app_observation(&[
        ("com.brave.Browser", &win_c, reserved_c),
        ("com.mitchellh.ghostty", &win_a, reserved_a),
        ("com.apple.Notes", &win_b, frame(130)),
    ]));
    let after_b = observe_cycle(&mut rt);
    assert!(after_b.ghost_displays.is_empty());
    assert_eq!(rt.backend.frames[&win_a], reserved_a);
    assert_eq!(rt.backend.frames[&win_b], reserved_b);
    assert_eq!(rt.backend.frames[&win_c], reserved_c);
    assert!(
        !rt.backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Apply(w, _) if w == &win_a || w == &win_c))
    );
    assert_clean_persisted_state(&rt);
}

#[test]
fn launch_timeout_expires_unlaunched_ghost_slot_and_reclaims_space_for_live_siblings() {
    let config = Config::parse(
        r#"
version = 1
[settings]
layout = "dwindle"
[[workspaces]]
workspace = 3
launch = ["com.mitchellh.ghostty", "com.apple.Notes", "com.brave.Browser"]
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let t0 = rt.backend.now();
    let switched = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::THREE));
    assert_eq!(switched.close_recheck, Some(t0 + LAUNCH_ROUTE_TIMEOUT));
    let reserved_b = switched.ghost_displays[0].slots[1].frame;

    // A and B arrive at t = 2s; C never launches.
    rt.backend.advance(Duration::from_secs(2));
    let win_a = app_window(301, 3001);
    let win_b = app_window(302, 3002);
    for w in [&win_a, &win_b] {
        rt.backend.frames.insert(w.clone(), frame(60));
        rt.backend.server_frames.insert(w.clone(), frame(60));
    }
    rt.backend.observation = Some(multi_app_observation(&[
        ("com.mitchellh.ghostty", &win_a, frame(60)),
        ("com.apple.Notes", &win_b, frame(80)),
    ]));
    let mid = observe_cycle(&mut rt);
    assert_eq!(mid.ghost_displays.len(), 1);
    assert_eq!(mid.ghost_displays[0].slots.len(), 1);
    assert_eq!(
        mid.ghost_displays[0].slots[0].bundle_id,
        "com.brave.Browser"
    );
    assert_eq!(rt.backend.frames[&win_b], reserved_b);
    assert_eq!(mid.close_recheck, Some(t0 + LAUNCH_ROUTE_TIMEOUT));

    // Advance past LAUNCH_ROUTE_TIMEOUT (15s total): C's ghost slot vanishes and B expands to
    // fill the full right half on that exact cycle.
    let frame_a = rt.backend.frames[&win_a];
    let frame_b = rt.backend.frames[&win_b];
    rt.backend
        .advance(LAUNCH_ROUTE_TIMEOUT - Duration::from_secs(2));
    rt.backend.observation = Some(multi_app_observation(&[
        ("com.mitchellh.ghostty", &win_a, frame_a),
        ("com.apple.Notes", &win_b, frame_b),
    ]));
    let expired = observe_cycle(&mut rt);
    assert!(expired.ghost_displays.is_empty());
    assert_eq!(expired.close_recheck, None);
    assert_eq!(rt.backend.frames[&win_a].width, 500);
    assert_eq!(rt.backend.frames[&win_b].width, 500);
    assert_eq!(
        rt.backend.frames[&win_b].height, 800,
        "Notes expands from top-right quarter (400) to full right half (800)"
    );
    assert_clean_persisted_state(&rt);
}

#[test]
fn floating_bundles_never_leave_tile_holes_in_single_or_multi_app_launches() {
    // Built-in float (`anomaly.hex`) + rule-floated app alongside a tiled app (`com.apple.Notes`).
    let config = Config::parse(
        r#"
version = 1
[[rules]]
bundle_id = "com.example.FloatTool"
action = "float"
[[workspaces]]
workspace = 2
launch = ["anomaly.hex", "com.apple.Notes", "com.example.FloatTool"]
[[workspaces]]
workspace = 4
launch = "anomaly.hex"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let main_frame = outputs().main().frame;

    // Lone floating app on empty workspace 4 emits zero tile ghost slots.
    let ws4 = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::FOUR));
    assert!(ws4.ghost_displays.is_empty());

    // Workspace 2 launches all 3 apps, but reserves only 1 full-desk tile slot for Notes.
    rt.backend.advance(LAUNCH_DEBOUNCE);
    let ws2 = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert_eq!(ws2.ghost_displays.len(), 1);
    assert_eq!(ws2.ghost_displays[0].slots.len(), 1);
    assert_eq!(ws2.ghost_displays[0].slots[0].bundle_id, "com.apple.Notes");
    assert_eq!(ws2.ghost_displays[0].slots[0].frame, main_frame);
    assert!(ws2.ghost_displays[0].slots[0].single);

    // Notes arrives -> fills the whole display with no hole left for Hex or FloatTool.
    let notes = app_window(401, 4001);
    rt.backend.frames.insert(notes.clone(), frame(50));
    rt.backend.server_frames.insert(notes.clone(), frame(50));
    rt.backend.observation = Some(observation_for("com.apple.Notes", &notes, frame(50)));
    let after_notes = observe_cycle(&mut rt);
    assert!(after_notes.ghost_displays.is_empty());
    assert_eq!(rt.backend.frames[&notes], main_frame);
    assert_clean_persisted_state(&rt);
}

#[test]
fn switching_away_hides_ghost_overlay_while_preserving_background_out_of_order_routing_and_pause_clears()
 {
    let config = Config::parse(
        r#"
version = 1
[settings]
layout = "columns"
[[workspaces]]
workspace = 2
launch = ["com.mitchellh.ghostty", "com.apple.Notes"]
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);

    let on_two = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert_eq!(on_two.ghost_displays.len(), 1);
    assert_eq!(on_two.ghost_displays[0].slots.len(), 2);

    // Switching away to workspace 1 hides workspace 2's ghost overlay immediately.
    let on_one = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::ONE));
    assert!(on_one.ghost_displays.is_empty());
    assert_eq!(
        rt.pending_launch_workspace("com.mitchellh.ghostty"),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        rt.pending_launch_workspace("com.apple.Notes"),
        Some(WorkspaceId::TWO)
    );

    // While hidden on workspace 1, Notes (2nd) arrives BEFORE Ghostty (1st)!
    let notes = app_window(502, 5002);
    rt.backend.frames.insert(notes.clone(), frame(100));
    rt.backend.server_frames.insert(notes.clone(), frame(100));
    rt.backend.observation = Some(observation_for("com.apple.Notes", &notes, frame(100)));
    let bg1 = observe_cycle(&mut rt);
    assert!(bg1.ghost_displays.is_empty());
    assert_eq!(rt.workspaces.workspace_of(&notes), Some(WorkspaceId::TWO));
    assert!(rt.parked.contains_key(&notes));
    assert_clean_persisted_state(&rt);

    // Ghostty (1st) arrives next while still on workspace 1.
    let ghostty = app_window(501, 5001);
    rt.backend.frames.insert(ghostty.clone(), frame(140));
    rt.backend.server_frames.insert(ghostty.clone(), frame(140));
    rt.backend.observation = Some(observation_for(
        "com.mitchellh.ghostty",
        &ghostty,
        frame(140),
    ));
    let bg2 = observe_cycle(&mut rt);
    assert!(bg2.ghost_displays.is_empty());
    assert_eq!(rt.workspaces.workspace_of(&ghostty), Some(WorkspaceId::TWO));

    // Switching back to workspace 2 reveals Ghostty on the left (x = 0) and Notes on the right (x = 500)!
    let back_on_two = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(back_on_two.ghost_displays.is_empty());
    assert_eq!(rt.backend.frames[&ghostty].x, 0);
    assert_eq!(rt.backend.frames[&notes].x, 500);
    assert_clean_persisted_state(&rt);

    // Display sleep and RestoreAll (pause/quit) clear active ghost overlays immediately.
    let cfg2 = Config::parse(
        "version = 1\n[[workspaces]]\nworkspace = 4\nlaunch = \"com.brave.Browser\"\n",
    )
    .unwrap();
    rt.replace_config(cfg2);
    let on_four = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::FOUR));
    assert_eq!(on_four.ghost_displays.len(), 1);

    rt.backend.displays_asleep = true;
    assert!(
        rt.status(0, &outputs()).ghost_displays.is_empty(),
        "sleeping displays must suppress UiGhostDisplay output"
    );
    rt.backend.displays_asleep = false;
    assert_eq!(rt.status(0, &outputs()).ghost_displays.len(), 1);

    let cancelled = AtomicBool::new(false);
    let _ = rt.execute(WorkerCommand::RestoreAll(Some(outputs())), &cancelled);
    assert!(rt.pending_launches.is_empty());
    assert!(rt.status(0, &outputs()).ghost_displays.is_empty());
    assert_clean_persisted_state(&rt);
}

#[test]
fn fullscreen_layout_with_live_tile_does_not_overlay_ghost_slots_on_top() {
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = ["com.mitchellh.ghostty", "com.apple.Notes"]
"#,
    )
    .unwrap();
    let ghostty = app_window(601, 6001);
    let main_frame = outputs().main().frame;
    let mut backend = FakeBackend {
        focused: Some(ghostty.clone()),
        frontmost: Some(ghostty.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(ghostty.clone(), main_frame);
    backend.server_frames.insert(ghostty.clone(), main_frame);
    let mut rt = runtime_with_config(backend, config);
    rt.memory
        .bundles
        .insert(ghostty.app.clone(), "com.mitchellh.ghostty".into());
    bind(&mut rt, WorkspaceId::TWO, &ghostty);
    rt.workspaces
        .set_deck(WorkspaceId::TWO, crate::workspace::DeckMode::Monocle);

    // Switching to workspace 2 sees Ghostty already live in Fullscreen Layout and launches Notes,
    // without covering Ghostty's fullscreen tile with a ghost overlay.
    let status = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(rt.workspaces.deck(WorkspaceId::TWO).is_monocle());
    assert_eq!(
        rt.pending_launch_workspace("com.apple.Notes"),
        Some(WorkspaceId::TWO)
    );
    assert!(
        status.ghost_displays.is_empty(),
        "Fullscreen Layout with a live tile must not draw ghost slots over the live tile"
    );
    assert_eq!(rt.backend.frames[&ghostty], main_frame);
    assert_clean_persisted_state(&rt);
}

#[test]
fn displacing_pending_launch_to_another_workspace_clears_old_ghost_stage() {
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = ["com.mitchellh.ghostty", "com.apple.Notes"]
[[workspaces]]
workspace = 3
launch = "com.apple.Notes"
"#,
    )
    .unwrap();
    let ghostty = app_window(701, 7001);
    let main_frame = outputs().main().frame;
    let mut backend = FakeBackend {
        focused: Some(ghostty.clone()),
        frontmost: Some(ghostty.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(ghostty.clone(), main_frame);
    backend.server_frames.insert(ghostty.clone(), main_frame);
    let mut rt = runtime_with_config(backend, config);
    rt.memory
        .bundles
        .insert(ghostty.app.clone(), "com.mitchellh.ghostty".into());
    bind(&mut rt, WorkspaceId::TWO, &ghostty);

    let on_two = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert_eq!(on_two.ghost_displays.len(), 1);
    assert!(rt.workspaces.engine(WorkspaceId::TWO).has_ghost_stage());

    let on_three = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::THREE));
    assert_eq!(on_three.ghost_displays.len(), 1);
    assert_eq!(
        on_three.ghost_displays[0].workspace,
        Some(WorkspaceId::THREE)
    );
    assert!(
        !rt.workspaces.engine(WorkspaceId::TWO).has_ghost_stage(),
        "overwriting a pending launch onto workspace 3 must clear workspace 2's ghost stage"
    );
    assert_clean_persisted_state(&rt);
}

#[test]
fn toggle_axis_while_ghost_staged_keeps_persisted_layout_consistent_with_projection() {
    let config = Config::parse(
        r#"
version = 1
[settings]
layout = "dwindle"
[[workspaces]]
workspace = 2
launch = ["com.mitchellh.ghostty", "com.apple.Notes", "com.brave.Browser"]
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let _ = press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));

    // Notes (slot 2) and Brave (slot 3) land into the inner vertical split while Ghostty's
    // root-left ghost slot is still launching: Horizontal(ghost, Vertical(Notes, Brave)).
    let notes = app_window(801, 8001);
    let brave = app_window(802, 8002);
    let main_frame = outputs().main().frame;
    for win in [&notes, &brave] {
        rt.backend.frames.insert(win.clone(), main_frame);
        rt.backend.server_frames.insert(win.clone(), main_frame);
    }
    rt.backend.observation = Some(multi_app_observation(&[
        ("com.apple.Notes", &notes, main_frame),
        ("com.brave.Browser", &brave, main_frame),
    ]));
    let _ = observe_cycle(&mut rt);

    let staged_root_before = rt.workspaces.engine(WorkspaceId::TWO).root_axis();
    let real_before = rt.workspaces.engine(WorkspaceId::TWO).layout().clone();

    // Toggling root axis flips the staged root without independently flipping the unwrapped
    // inner split in persisted `layout`.
    rt.workspaces.engine_mut(WorkspaceId::TWO).toggle_axis();
    assert_ne!(
        rt.workspaces.engine(WorkspaceId::TWO).root_axis(),
        staged_root_before,
        "staged root axis must toggle"
    );
    let after_toggle = rt.workspaces.engine(WorkspaceId::TWO).layout().clone();
    assert_eq!(
        after_toggle.root_axis(),
        real_before.root_axis(),
        "inner real split axis must stay aligned with the staged projection"
    );

    // Expiring Ghostty's ghost slot preserves the exact persisted layout computed at toggle time.
    rt.backend.advance(LAUNCH_ROUTE_TIMEOUT);
    let _ = observe_cycle(&mut rt);
    assert_eq!(
        rt.workspaces.engine(WorkspaceId::TWO).layout(),
        &after_toggle
    );
    assert_clean_persisted_state(&rt);
}
