use super::*;

#[test]
fn move_workspace_to_occupied_display_promotes_source_previous_and_parks_displaced() {
    let w1 = window(10);
    let w3 = window(20);
    let w6 = window(30);
    let w3_normal = frame(100);
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), frame(50));
    backend
        .frames
        .insert(w3.clone(), main_parked_frame(w3_normal));
    backend.frames.insert(w6.clone(), frame(1050));
    let mut runtime = runtime_with_parked(backend, [(w3.clone(), w3_normal)]);
    bind(&mut runtime, WorkspaceId::ONE, &w1);
    bind(&mut runtime, WorkspaceId::THREE, &w3);
    bind(&mut runtime, WorkspaceId::SIX, &w6);
    // Record workspace 3 as Main's previous workspace while workspace 1 stays active.
    runtime.workspaces.switch(WorkspaceId::THREE);
    runtime.workspaces.switch(WorkspaceId::ONE);
    let cancelled = AtomicBool::new(false);

    let status = runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();

    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Secondary
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.previous_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::SIX)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::THREE)
    );
    assert_eq!(runtime.backend.focused, Some(w1.clone()));
    assert_eq!(
        runtime.backend.frames[&w1],
        outputs().secondary().unwrap().frame
    );
    assert_eq!(runtime.backend.frames[&w3], outputs().main().frame);
    assert!(runtime.parked.contains_key(&w6));
    assert!(!runtime.parked.contains_key(&w3));
    assert_eq!(
        runtime.backend.persisted_monitors,
        vec![(WorkspaceId::ONE, DisplaySelector::Secondary)]
    );

    // Reveal-before-park ordering across both displays.
    let calls = &runtime.backend.calls;
    let pos = |p: &dyn Fn(&BackendCall) -> bool| calls.iter().position(p).unwrap();
    let reveal_source =
        pos(&|c| matches!(c, BackendCall::SetPosition(w, f) if w == &w3 && f == &w3_normal));
    let layout_source = pos(&|c| matches!(c, BackendCall::Apply(w, _) if w == &w3));
    let layout_moved = pos(&|c| matches!(c, BackendCall::Apply(w, _) if w == &w1));
    let park_displaced = pos(&|c| matches!(c, BackendCall::SetPosition(w, _) if w == &w6));
    assert!(
        reveal_source < layout_source
            && layout_source < layout_moved
            && layout_moved < park_displaced
    );

    // HUD reflects both displays, with Secondary sliding from displaced workspace 6.
    let hud = status.hud.unwrap();
    assert_eq!(hud.workspace, WorkspaceId::ONE);
    assert_eq!(hud.displays.len(), 2);
    assert_eq!(hud.displays[0].visible, Some(WorkspaceId::THREE));
    assert_eq!(hud.displays[1].visible, Some(WorkspaceId::ONE));
    assert_eq!(hud.displays[1].from, Some(WorkspaceId::SIX));

    // Option+Tab focuses the workspace focused before workspace 1 (workspace 3
    // on Main) instead of hiding the moved workspace behind displaced 6.
    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(w3.clone()));
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::THREE)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.parked.contains_key(&w6));
    assert!(!runtime.parked.contains_key(&w1));

    // A second press bounces back to the moved workspace on Secondary.
    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(w1.clone()));
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::ONE)
    );
    assert!(!runtime.parked.contains_key(&w1));
}

/// Issue #76: Option+Tab right after Option+Shift+Tab must focus the workspace
/// focused before the one that moved, not the empty workspace the move
/// displaced (which would hide the workspace just moved).
#[test]
fn option_tab_after_moving_the_focused_workspace_never_reveals_the_displaced_one() {
    let b = window(10);
    let c = window(20);
    let c_normal = frame(100);
    let mut backend = FakeBackend {
        focused: Some(b.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(b.clone(), frame(50));
    backend
        .frames
        .insert(c.clone(), main_parked_frame(c_normal));
    let mut runtime = runtime_with_parked(backend, [(c.clone(), c_normal)]);
    bind(&mut runtime, WorkspaceId::TWO, &b);
    bind(&mut runtime, WorkspaceId::THREE, &c);
    let nine = WorkspaceId::new(9).unwrap();
    let cancelled = AtomicBool::new(false);

    // Main shows workspace 2 (B); Secondary shows empty workspace 9.
    runtime.switch(nine, outputs(), &cancelled).unwrap();
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(b.clone()));

    // Main moves B -> C.
    runtime
        .switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(c.clone()));

    // Option+Shift+Tab moves C to Secondary. C keeps focus, so the focus
    // history still says B came before it.
    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::THREE)
    );
    assert_eq!(runtime.backend.focused, Some(c.clone()));
    assert_eq!(runtime.focus.history().previous, Some(WorkspaceId::TWO));

    // Option+Tab focuses B on Main and leaves C on screen: empty workspace 9
    // never appears and nothing is parked.
    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(b.clone()));
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::THREE)
    );
    assert!(!runtime.parked.contains_key(&c));
    assert!(
        outputs()
            .secondary()
            .unwrap()
            .frame
            .contains_center(runtime.backend.frames[&c]),
        "moved workspace stayed visible on Secondary"
    );
    assert_eq!(
        runtime.workspaces.previous_for(&DisplaySelector::Secondary),
        Some(nine),
        "the displaced workspace is only the lane's previous, not Option+Tab's"
    );

    // A second Option+Tab bounces straight back to C.
    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(c.clone()));
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::THREE)
    );
    assert!(!runtime.parked.contains_key(&b));
}

#[test]
fn move_workspace_to_empty_display_and_three_display_wrap_around() {
    let w1 = window(10);
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), frame(50));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &w1);
    let cancelled = AtomicBool::new(false);
    let three = three_outputs();

    // Main -> Secondary (empty workspace 6 displaced).
    runtime
        .move_workspace_to_display(DisplayTarget::Next, three.clone(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Secondary
    );
    assert_eq!(runtime.backend.frames[&w1], three.displays()[1].frame);

    // Secondary -> Third (no workspace homed there yet; UUID selector).
    runtime
        .move_workspace_to_display(DisplayTarget::Next, three.clone(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Preferred("third-id".into())
    );
    assert_eq!(runtime.backend.frames[&w1], three.displays()[2].frame);

    // Third -> wraps around to Main.
    runtime
        .move_workspace_to_display(DisplayTarget::Next, three.clone(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Main
    );
    assert_eq!(runtime.backend.frames[&w1], three.displays()[0].frame);

    // Prev wraps Main -> Third; explicit selector moves Third -> Secondary; same display is no-op.
    runtime
        .move_workspace_to_display(DisplayTarget::Prev, three.clone(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Preferred("third-id".into())
    );
    runtime
        .move_workspace_to_display(
            DisplayTarget::Selector(DisplaySelector::Secondary),
            three.clone(),
            &cancelled,
        )
        .unwrap();
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Secondary
    );
    let count_before = runtime.backend.persisted_monitors.len();
    runtime
        .move_workspace_to_display(
            DisplayTarget::Selector(DisplaySelector::Secondary),
            three,
            &cancelled,
        )
        .unwrap();
    assert_eq!(runtime.backend.persisted_monitors.len(), count_before);
}

#[test]
fn move_workspace_single_display_is_a_noop() {
    let w1 = window(10);
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), frame(50));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &w1);
    let single = macos::DisplayOutputs::new(vec![outputs().main().clone()]).unwrap();

    let error = runtime
        .move_workspace_to_display(DisplayTarget::Next, single, &AtomicBool::new(false))
        .err()
        .unwrap();

    assert_eq!(error, "Only one display is connected");
    assert!(runtime.backend.persisted_monitors.is_empty());
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Main
    );
}

#[test]
fn move_workspace_preserves_fullscreen_layout_and_focused_tile() {
    let first = window(10);
    let second = window(20);
    let mut backend = FakeBackend {
        focused: Some(second.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(first.clone(), frame(50));
    backend.frames.insert(second.clone(), frame(50));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &first);
    bind(&mut runtime, WorkspaceId::ONE, &second);
    runtime
        .workspaces
        .set_deck(WorkspaceId::ONE, crate::workspace::DeckMode::Monocle);

    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &AtomicBool::new(false))
        .unwrap();

    let secondary_frame = outputs().secondary().unwrap().frame;
    assert!(runtime.workspaces.deck(WorkspaceId::ONE).is_monocle());
    assert_eq!(runtime.backend.frames[&first], secondary_frame);
    assert_eq!(runtime.backend.frames[&second], secondary_frame);
    assert_eq!(runtime.backend.focused, Some(second));
}

#[test]
fn move_workspace_persisted_assignment_survives_config_reload() {
    let dir = std::env::temp_dir().join(format!(
        "spaceman-move-ws-test-{}-{}",
        std::process::id(),
        crate::config::now().as_nanos()
    ));
    let config_path = dir.join("config.toml");
    let w1 = window(10);
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        config_path: Some(config_path.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), frame(50));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &w1);
    let cancelled = AtomicBool::new(false);

    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    runtime.replace_config(crate::config::load_path(&config_path).unwrap());
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Secondary
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::ONE)
    );

    // Moving back to Main clears the override and survives reload cleanly.
    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    runtime.replace_config(crate::config::load_path(&config_path).unwrap());
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Main
    );
    assert!(
        !std::fs::read_to_string(&config_path)
            .unwrap()
            .contains("[[workspaces]]")
    );
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn move_workspace_replaces_unplugged_assignment_and_rolls_back_on_error() {
    // Part 1: unplugged preferred display showing on main moves to secondary cleanly.
    let w1 = window(10);
    let w9 = window(20);
    let w1_normal = frame(50);
    let config =
        Config::parse("version = 1\n[[workspaces]]\nworkspace = 9\nmonitor = \"unplugged-id\"\n")
            .unwrap();
    let mut backend = FakeBackend {
        focused: Some(w9.clone()),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(w1.clone(), main_parked_frame(w1_normal));
    backend.frames.insert(w9.clone(), frame(100));
    let mut parked = HashMap::new();
    parked.insert(w1.clone(), w1_normal);
    let mut runtime =
        WorkspaceRuntime::with_backend_and_config(ManagementScope::Both, backend, parked, config);
    let nine = WorkspaceId::new(9).unwrap();
    bind(&mut runtime, WorkspaceId::ONE, &w1);
    bind(&mut runtime, nine, &w9);
    runtime
        .workspaces
        .bring_forward("main-id", DisplaySelector::Preferred("unplugged-id".into()));
    let cancelled = AtomicBool::new(false);

    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.assignment(nine),
        &DisplaySelector::Secondary
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(nine)
    );
    assert_eq!(runtime.backend.frames[&w1], outputs().main().frame);

    // Part 2: config save failure rolls back both displays completely.
    let w6 = window(30);
    let w2 = window(40);
    let w2_normal = frame(80);
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        fail_persist_config: true,
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), outputs().main().frame);
    backend
        .frames
        .insert(w2.clone(), main_parked_frame(w2_normal));
    backend
        .frames
        .insert(w6.clone(), outputs().secondary().unwrap().frame);
    let mut runtime = runtime_with_parked(backend, [(w2.clone(), w2_normal)]);
    bind(&mut runtime, WorkspaceId::ONE, &w1);
    bind(&mut runtime, WorkspaceId::TWO, &w2);
    bind(&mut runtime, WorkspaceId::SIX, &w6);

    assert!(
        runtime
            .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
            .is_err()
    );
    assert_eq!(
        runtime.workspaces.assignment(WorkspaceId::ONE),
        &DisplaySelector::Main
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::SIX)
    );
    assert_eq!(runtime.backend.frames[&w1], outputs().main().frame);
    assert_eq!(
        runtime.backend.frames[&w6],
        outputs().secondary().unwrap().frame
    );
    assert!(!runtime.parked.contains_key(&w6));
    assert_eq!(runtime.parked.get(&w2), Some(&w2_normal));
}

#[test]
fn cycle_records_a_click_on_another_display_for_option_tab() {
    let first = window(10);
    let clicked = window(11);
    let secondary = window(20);
    let mut backend = FakeBackend {
        focused: Some(first.clone()),
        observation: Some(observation_for_windows(
            "com.example.Test",
            &first,
            &[
                (first.clone(), frame(50)),
                (clicked.clone(), frame(500)),
                (secondary.clone(), frame(1050)),
            ],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(first.clone(), frame(50));
    backend.frames.insert(clicked.clone(), frame(500));
    backend.frames.insert(secondary.clone(), frame(1050));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &first);
    bind(&mut runtime, WorkspaceId::ONE, &clicked);
    bind(&mut runtime, WorkspaceId::SIX, &secondary);
    let cancelled = AtomicBool::new(false);

    runtime
        .switch(WorkspaceId::SIX, outputs(), &cancelled)
        .unwrap();
    // Click workspace 1's other window on Main, after the switch's focus request has settled:
    // while one is in flight a sibling taking focus is the app's doing and is reclaimed (#591).
    runtime.backend.advance(Duration::from_millis(300));
    runtime.backend.focused = Some(clicked.clone());
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.focus.history().current, Some(WorkspaceId::ONE));
    assert_eq!(runtime.focus.history().previous, Some(WorkspaceId::SIX));

    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(secondary.clone()));
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::SIX)
    );

    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(clicked));
}

#[test]
fn workspace_back_and_forth_switches_a_hidden_workspace_on_another_display() {
    let main = window(10);
    let six = window(20);
    let mut backend = FakeBackend {
        focused: Some(main.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main.clone(), frame(50));
    backend.frames.insert(six.clone(), frame(1050));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &main);
    bind(&mut runtime, WorkspaceId::SIX, &six);
    let cancelled = AtomicBool::new(false);

    runtime
        .switch(WorkspaceId::SIX, outputs(), &cancelled)
        .unwrap();
    runtime
        .switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    // Secondary leaves workspace 6 without focus moving (a display change or a
    // lane change recorded elsewhere); workspace 6 is now hidden.
    runtime
        .workspaces
        .move_to_display(WorkspaceId::THREE, DisplaySelector::Secondary, None);
    assert_eq!(runtime.focus.history().previous, Some(WorkspaceId::SIX));

    runtime
        .workspace_back_and_forth(outputs(), &cancelled)
        .unwrap();

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Secondary),
        Some(WorkspaceId::SIX)
    );
    assert_eq!(runtime.backend.focused, Some(six));
}

#[test]
fn move_workspace_leaves_a_replacement_tile_minimized_while_away_alone() {
    let moved = window(10);
    let minimized = window(20);
    let kept = window(21);
    let (minimized_normal, kept_normal) = (frame(100), frame(600));
    let mut backend = FakeBackend {
        focused: Some(moved.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(moved.clone(), frame(50));
    backend
        .frames
        .insert(minimized.clone(), main_parked_frame(minimized_normal));
    backend
        .frames
        .insert(kept.clone(), main_parked_frame(kept_normal));
    let mut runtime = runtime_with_parked(
        backend,
        [
            (minimized.clone(), minimized_normal),
            (kept.clone(), kept_normal),
        ],
    );
    bind(&mut runtime, WorkspaceId::ONE, &moved);
    bind(&mut runtime, WorkspaceId::THREE, &minimized);
    bind(&mut runtime, WorkspaceId::THREE, &kept);
    runtime
        .workspaces
        .set_deck(WorkspaceId::THREE, crate::workspace::DeckMode::Monocle);
    runtime
        .workspaces
        .remember_focus(WorkspaceId::THREE, &minimized);
    runtime.workspaces.switch(WorkspaceId::THREE);
    runtime.workspaces.switch(WorkspaceId::ONE);

    // Minimized from the Dock while workspace 3 is away.
    runtime.backend.set_aside.insert(minimized.clone());
    runtime.backend.ordered_out.insert(minimized.window_id);
    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &AtomicBool::new(false))
        .unwrap();

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::THREE)
    );
    assert!(!runtime.parked.contains_key(&minimized));
    assert_eq!(runtime.workspaces.workspace_of(&minimized), None);
    assert_eq!(
        runtime.workspaces.workspace_of(&kept),
        Some(WorkspaceId::THREE)
    );
    assert_eq!(runtime.backend.frames[&kept], outputs().main().frame);
    assert!(runtime.backend.calls.iter().all(|call| !matches!(
        call,
        BackendCall::Focus(window) | BackendCall::Raise(window) | BackendCall::Apply(window, _)
            if window == &minimized
    )));
}

#[test]
fn minimized_window_is_not_refocused_or_raised_by_reclaim_fullscreen_restore_or_move_workspace() {
    let app = AppInstanceId {
        pid: 42,
        launched_at: 1,
    };
    let target = crate::PhysicalWindowId {
        app: app.clone(),
        window_id: 401,
    };
    let sibling_ws2 = crate::PhysicalWindowId {
        app: app.clone(),
        window_id: 402,
    };
    let cancelled = AtomicBool::new(false);

    // Case 1: `reclaim_from_sibling` must NOT refocus a just-minimized/set-aside target when
    // macOS hands focus to a sibling window on another workspace within `FOCUS_SETTLE`.
    let mut backend = FakeBackend {
        focused: Some(sibling_ws2.clone()),
        frontmost: Some(app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend.frames.insert(target.clone(), frame(1));
    backend.frames.insert(sibling_ws2.clone(), frame(2));
    backend.set_aside.insert(target.clone());
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &target);
    bind(&mut rt, WorkspaceId::TWO, &sibling_ws2);
    let now = rt.backend.now();
    rt.focus.request(now, target.clone(), std::iter::empty());
    let visible = rt.visible_workspaces(&outputs());
    rt.reclaim_from_sibling(&sibling_ws2, &visible);
    assert!(
        !rt.backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Focus(w) if w == &target)),
        "reclaim_from_sibling must not focus/deminiaturize a set-aside target"
    );

    // Case 2: `restores_fullscreen` in `run_cycle` must NOT focus or raise a minimized/set-aside
    // `preferred_focus` tile on a Fullscreen Layout workspace, and must still settle the restore.
    let mut backend_fs = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![crate::AppObservation::Unavailable {
                app: app.clone(),
                error: "busy".into(),
            }],
        }),
        ..FakeBackend::default()
    };
    backend_fs.frames.insert(target.clone(), frame(1));
    backend_fs.set_aside.insert(target.clone());
    let mut rt_fs = runtime(backend_fs);
    bind(&mut rt_fs, WorkspaceId::ONE, &target);
    rt_fs
        .workspaces
        .set_deck(WorkspaceId::ONE, crate::workspace::DeckMode::Monocle);
    rt_fs.workspaces.remember_focus(WorkspaceId::ONE, &target);
    rt_fs.focus.restore_fullscreen_on(WorkspaceId::ONE);
    rt_fs.cycle(outputs(), &cancelled).unwrap();
    assert!(
        !rt_fs.backend.calls.iter().any(|call| matches!(
            call,
            BackendCall::Focus(w) | BackendCall::Raise(w) if w == &target
        )),
        "restores_fullscreen must not focus or raise a set-aside tile"
    );
    assert!(
        rt_fs.workspaces.windows(WorkspaceId::ONE).contains(&target)
            && rt_fs.workspaces.deck(WorkspaceId::ONE).is_monocle(),
        "slot must stay bound in Monocle across reconcile so cycle.rs restores_fullscreen guard runs"
    );
    assert!(
        !rt_fs.focus.restores_fullscreen(WorkspaceId::ONE),
        "restores_fullscreen flag must be settled even when preferred_focus is set aside"
    );

    // Case 3: `move_workspace_to_display` revealing a replacement Fullscreen Layout workspace must
    // NOT raise a minimized/set-aside `preferred_focus` tile.
    let moved = window(50);
    let mut backend_mw = FakeBackend {
        focused: Some(moved.clone()),
        frontmost: Some(moved.app.clone()),
        ..FakeBackend::default()
    };
    backend_mw.frames.insert(moved.clone(), frame(10));
    backend_mw.frames.insert(target.clone(), frame(1));
    backend_mw.set_aside.insert(target.clone());
    let mut rt_mw = runtime(backend_mw);
    bind(&mut rt_mw, WorkspaceId::ONE, &moved);
    bind(&mut rt_mw, WorkspaceId::TWO, &target);
    rt_mw
        .workspaces
        .set_deck(WorkspaceId::TWO, crate::workspace::DeckMode::Monocle);
    rt_mw.workspaces.remember_focus(WorkspaceId::TWO, &target);
    rt_mw
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert!(
        !rt_mw.backend.calls.iter().any(|call| matches!(
            call,
            BackendCall::Focus(w) | BackendCall::Raise(w) if w == &target
        )),
        "move_workspace_to_display must not raise a set-aside replacement monocle tile"
    );
}

#[test]
fn minimized_float_is_skipped_by_move_workspace_entry_move_window_active_and_cycle_focus() {
    let app = AppInstanceId {
        pid: 43,
        launched_at: 1,
    };
    let visible_tile = window(60);
    let min_float = crate::PhysicalWindowId {
        app: app.clone(),
        window_id: 431,
    };
    let cancelled = AtomicBool::new(false);

    // 1. `move_workspace_to_display`: minimized float is sole window on `moved_ws` -> must NOT
    //    be focused when moved to Secondary.
    let mut backend_mw = FakeBackend::default();
    backend_mw.frames.insert(min_float.clone(), frame(1));
    backend_mw.set_aside.insert(min_float.clone());
    backend_mw.ordered_out.insert(min_float.window_id);
    let mut rt_mw = runtime(backend_mw);
    rt_mw.workspaces.float(
        min_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_mw
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert!(
        !rt_mw
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Focus(w) if w == &min_float)),
        "move_workspace_to_display must not focus a minimized float on moved_ws"
    );

    // 2. `move_window` to an active workspace: minimized float must NOT be focused.
    let mut backend_mv = FakeBackend::default();
    backend_mv.frames.insert(min_float.clone(), frame(1));
    backend_mv.set_aside.insert(min_float.clone());
    let mut rt_mv = runtime(backend_mv);
    rt_mv.workspaces.float(
        min_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_mv
        .move_window(min_float.clone(), WorkspaceId::SIX, outputs(), &cancelled)
        .unwrap();
    assert!(
        !rt_mv
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Focus(w) if w == &min_float)),
        "move_window onto an active workspace must not focus a minimized float"
    );

    // 3. `cycle_focus` (Option+Backtick): skips minimized float on the same workspace.
    let mut backend_cy = FakeBackend {
        focused: Some(visible_tile.clone()),
        frontmost: Some(visible_tile.app.clone()),
        ..FakeBackend::default()
    };
    backend_cy.frames.insert(visible_tile.clone(), frame(10));
    backend_cy.frames.insert(min_float.clone(), frame(1));
    backend_cy.set_aside.insert(min_float.clone());
    backend_cy.ordered_out.insert(min_float.window_id);
    let mut rt_cy = runtime(backend_cy);
    bind(&mut rt_cy, WorkspaceId::ONE, &visible_tile);
    rt_cy.workspaces.float(
        min_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_cy.cycle_focus(outputs(), &cancelled).unwrap();
    assert!(
        !rt_cy
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Focus(w) if w == &min_float)),
        "cycle_focus must not step onto a minimized/set-aside float"
    );
}

#[test]
fn rollback_move_workspace_preserves_original_display_across_same_coords_replacement() {
    let all = three_outputs();
    let displays = all.displays();
    let main = displays[0].clone();
    let old_secondary = displays[1].clone();
    let mut replacement = displays[2].clone();
    replacement.frame = old_secondary.frame;
    let connected = macos::DisplayOutputs::new(vec![main.clone(), replacement.clone()]).unwrap();

    let original = crate::Rect {
        x: old_secondary.frame.x + 120,
        y: 120,
        width: 400,
        height: 300,
    };
    let moved = window(70);
    let floated = window(71);
    let displaced = window(72);
    let displaced_frame = crate::Rect {
        x: replacement.frame.x + 40,
        y: 40,
        width: 500,
        height: 400,
    };
    let mut backend = FakeBackend {
        frames: HashMap::from([
            (moved.clone(), frame(40)),
            (floated.clone(), main_parked_frame(original)),
            (displaced.clone(), displaced_frame),
        ]),
        focused: Some(moved.clone()),
        frontmost: Some(moved.app.clone()),
        ..FakeBackend::default()
    };
    backend.refuses_parking.insert(displaced.clone());

    let mut rt = runtime(backend);
    rt.note_outputs(&all);
    bind(&mut rt, WorkspaceId::ONE, &moved);
    rt.workspaces
        .own_floating(floated.clone(), WorkspaceId::TWO);
    bind(&mut rt, WorkspaceId::SIX, &displaced);
    rt.parked
        .insert(floated.clone(), original, Some(old_secondary.id.clone()));
    rt.persist_parked().unwrap();

    // Unplug old_secondary and plug in replacement at identical coordinates.
    rt.note_outputs(&connected);
    rt.backend.calls.clear();

    let cancelled = AtomicBool::new(false);
    let Err(error) =
        rt.move_workspace_to_display(DisplayTarget::Next, connected.clone(), &cancelled)
    else {
        panic!("move_workspace_to_display should roll back when displaced parking fails");
    };
    assert!(error.contains("could not be parked"), "{error}");

    let record = rt.parked.record(&floated).unwrap();
    assert_eq!(record.original, original);
    assert_eq!(
        record.original_display.as_deref(),
        Some(old_secondary.id.as_str())
    );
    assert!(!rt.parked.is_restoring(&floated));
    assert_eq!(rt.parked.reparks(&floated), 0);
    assert_eq!(rt.backend.persisted.get(&floated), Some(&original));

    // Pause/quit (#406) and retry both target main, not the replacement display.
    assert!(
        main.frame
            .contains_center(rt.recovery_target(&floated).unwrap())
    );
    assert!(
        main.frame
            .contains_center(rt.incoming_recovery_target(&floated, &connected).unwrap())
    );

    rt.backend.refuses_parking.remove(&displaced);
    rt.move_workspace_to_display(DisplayTarget::Next, connected, &cancelled)
        .unwrap();
    assert!(!rt.parked.contains_key(&floated));
    let restored = rt.backend.frames[&floated];
    assert!(
        main.frame.contains_center(restored),
        "expected retried move-workspace to restore float onto main {:?}, got {restored:?}",
        main.frame
    );
}
