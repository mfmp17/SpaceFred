//! #894 edge-case tests: re-park pruning across `park_inactive` / Scratchpad, retry TTL refresh
//! on focused modals, pinned/unmanaged-scope filtering, and Monocle fullscreen settle.

use super::*;

fn main_workspace(runtime: &WorkspaceRuntime<FakeBackend>) -> Option<WorkspaceId> {
    runtime.workspaces.active_for(&DisplaySelector::Main)
}

fn app_window(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: 1,
        },
        window_id,
    }
}

fn act(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    outputs: macos::DisplayOutputs,
    action: WorkerAction,
) {
    let cancelled = AtomicBool::new(false);
    let WorkerResult::Status { result, .. } = runtime
        .execute(WorkerCommand::Action(action, outputs), &cancelled)
        .unwrap()
    else {
        panic!("expected status result");
    };
    result.unwrap();
}

#[test]
fn park_inactive_hide_scratchpad_and_sync_scratchpad_prune_recently_restored_apps() {
    let main_frame = rect(50, 20, 900, 700);
    let cancelled = AtomicBool::new(false);

    // 1. park_inactive: parked app window restored on ws 1, then ws 2 becomes active while
    //    app_win sits on inactive ws 1 and gets parked by park_inactive.
    let app_win = app_window(2, 20);
    let other = window(10);
    let mut backend = FakeBackend {
        focused: Some(other.clone()),
        frontmost: Some(other.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other,
            &[(other.clone(), frame(50))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other.clone(), frame(50));
    backend.frames.insert(app_win.clone(), main_frame);
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_win);
    bind(&mut runtime, WorkspaceId::TWO, &other);
    runtime
        .workspaces
        .switch_on("main-id", WorkspaceId::TWO, Some(WorkspaceId::ONE));
    runtime.note_restored_app(app_win.app.clone(), outputs().main().frame);
    assert!(runtime.recently_restored_apps.contains_key(&app_win.app));

    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(runtime.parked.contains_key(&app_win));
    assert!(
        !runtime.recently_restored_apps.contains_key(&app_win.app),
        "park_inactive must prune recently_restored_apps once app has no visible unparked windows"
    );

    // 2. hide_scratchpad (Toggle on shown Scratchpad window) prunes recently_restored_apps.
    let sp_win = app_window(3, 30);
    let sp_frame = rect(100, 100, 700, 500);
    let config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    let mut backend2 = FakeBackend {
        focused: Some(sp_win.clone()),
        frontmost: Some(sp_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &sp_win,
            &[(sp_win.clone(), sp_frame)],
        )),
        ..FakeBackend::default()
    };
    backend2.frames.insert(sp_win.clone(), sp_frame);
    let mut runtime2 = runtime_with_config(backend2, config);
    bind(&mut runtime2, WorkspaceId::ONE, &sp_win);
    act(
        &mut runtime2,
        outputs(),
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Mark),
    );
    act(
        &mut runtime2,
        outputs(),
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Toggle),
    );
    assert!(runtime2.recently_restored_apps.contains_key(&sp_win.app));
    act(
        &mut runtime2,
        outputs(),
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Toggle),
    );
    assert!(
        !runtime2.recently_restored_apps.contains_key(&sp_win.app),
        "hide_scratchpad must prune recently_restored_apps"
    );

    // 3. sync_scratchpad (switching away from workspace with shown Scratchpad window) prunes it.
    act(
        &mut runtime2,
        outputs(),
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Toggle),
    );
    assert!(runtime2.recently_restored_apps.contains_key(&sp_win.app));
    act(
        &mut runtime2,
        outputs(),
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO),
    );
    assert!(
        !runtime2.recently_restored_apps.contains_key(&sp_win.app),
        "sync_scratchpad must prune recently_restored_apps when hiding a shown scratchpad window"
    );
}

#[test]
fn rescue_focused_modal_attempts_once_per_cycle_and_refreshes_ttl_past_five_seconds() {
    let app_main = app_window(2, 20);
    let modal = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend {
        focused: Some(modal.clone()),
        frontmost: Some(app_main.app.clone()),
        observation: Some(observation_for_windows(
            "com.jetbrains.intellij",
            &app_main,
            &[(app_main.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(app_main.clone(), main_frame);
    backend.frames.insert(modal.clone(), offscreen);
    backend.refuses_position = Some(|target| target.width == 420);
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_main);
    runtime.note_restored_app(app_main.app.clone(), outputs().main().frame);
    let cancelled = AtomicBool::new(false);

    // Run 3 failing cycles spaced 2s apart (6s total > 5s RECENT_RESTORE_WINDOW).
    for _ in 0..3 {
        runtime.backend.calls.clear();
        let status = runtime.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(
            status.failed, 1,
            "must not double-count failure in one cycle"
        );
        let moves = runtime
            .backend
            .calls
            .iter()
            .filter(|call| matches!(call, BackendCall::SetPosition(w, _) if w == &modal))
            .count();
        assert_eq!(moves, 1, "must attempt SetPosition only once per cycle");
        runtime.backend.advance(Duration::from_secs(2));
    }

    // At t=6s, modal becomes responsive -> TTL was refreshed so it rescues cleanly.
    runtime.backend.refuses_position = None;
    let status = runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(status.failed, 0);
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&modal])
    );
}

#[test]
fn nearest_parked_workspace_skips_pinned_and_unmanaged_scope_windows_including_fallback() {
    let pinned_win = app_window(2, 20);
    let secondary_win = app_window(2, 21);
    let modal = app_window(2, 22);
    let offscreen = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(pinned_win.clone(), main_parked_frame(frame(50)));
    backend
        .frames
        .insert(secondary_win.clone(), rect(2999, 2039, 800, 600));
    backend.frames.insert(modal.clone(), offscreen);
    let mut runtime = runtime_with_parked(
        backend,
        [
            (pinned_win.clone(), frame(50)),
            (secondary_win.clone(), rect(1100, 50, 800, 600)),
        ],
    );
    // Scope manages Main ONLY (Secondary / Workspace 6 is outside scope).
    runtime.scope = ManagementScope::Main;
    runtime.workspaces.float(
        pinned_win.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Automatic,
    );
    runtime.workspaces.set_rule_pinned(&pinned_win, true);
    bind(&mut runtime, WorkspaceId::SIX, &secondary_win);

    // Pinned parked window on ws 1 AND unmanaged-scope parked window on ws 6 must both be skipped.
    let snapshot = runtime.backend.window_server_frames();
    assert_eq!(
        runtime.nearest_parked_workspace_for_modal(&pinned_win.app, offscreen, snapshot.as_ref()),
        None
    );

    // Even when secondary_win is unparked (fallback path via workspace_for_live_app), unmanaged
    // scope must still return None rather than trying to switch an unmanaged workspace.
    runtime.parked.remove(&secondary_win);
    runtime.parked.remove(&pinned_win);
    assert_eq!(
        runtime.nearest_parked_workspace_for_modal(&pinned_win.app, offscreen, snapshot.as_ref()),
        None
    );
}

#[test]
fn preserved_rescued_dialog_settles_fullscreen_so_monocle_cycle_does_not_steal_focus() {
    let other = window(10);
    let intellij_main = app_window(2, 20);
    let intellij_modal = app_window(2, 21);
    let two = WorkspaceId::TWO;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_modal_frame = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend {
        focused: Some(intellij_main.clone()),
        frontmost: Some(intellij_main.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other,
            &[(other.clone(), frame(50))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other.clone(), frame(50));
    backend.frames.insert(intellij_main.clone(), main_frame);
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &intellij_main);
    bind(&mut runtime, two, &other);
    let cancelled = AtomicBool::new(false);
    // Put Workspace 1 in Fullscreen Layout (Monocle), switch away, and arm fullscreen_restore
    // (as startup from saved workspace-state.json does).
    runtime
        .toggle_fullscreen_layout(outputs(), &cancelled)
        .unwrap();
    runtime.switch(two, outputs(), &cancelled).unwrap();
    runtime.focus.restore_fullscreen_on(WorkspaceId::ONE);
    assert!(runtime.focus.restores_fullscreen(WorkspaceId::ONE));

    runtime
        .backend
        .frames
        .insert(intellij_modal.clone(), offscreen_modal_frame);
    runtime.backend.focused = Some(intellij_modal.clone());
    runtime.backend.frontmost = Some(intellij_main.app.clone());
    runtime.backend.calls.clear();

    // Cycle 1: follows to Monocle Workspace 1, rescues modal, preserves focus, and settles fullscreen.
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(main_workspace(&runtime), Some(WorkspaceId::ONE));
    assert_eq!(runtime.backend.focused, Some(intellij_modal.clone()));
    assert!(
        !runtime.focus.restores_fullscreen(WorkspaceId::ONE),
        "preserved rescued dialog must settle fullscreen_restore"
    );

    // Cycle 2: Monocle fullscreen_restore must NOT raise or focus intellij_main over the modal.
    runtime.backend.calls.clear();
    runtime.backend.observation = Some(observation_for_windows(
        "com.jetbrains.intellij",
        &intellij_main,
        &[(intellij_main.clone(), main_frame)],
    ));
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(
        !runtime.backend.calls.iter().any(|call| matches!(
            call,
            BackendCall::Focus(win) | BackendCall::Raise(win) if win == &intellij_main
        )),
        "Monocle fullscreen_restore must not raise or focus parent over rescued modal: {:?}",
        runtime.backend.calls
    );
}

#[test]
fn partial_repark_retargets_display_and_inactive_minimized_float_does_not_block_pruning() {
    let app_ws1 = app_window(2, 20);
    let app_ws6 = app_window(2, 21);
    let app_hidden_min = app_window(2, 22);
    let other_ws7 = window(30);
    let other_ws2 = window(31);
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend::default();
    backend.frames.insert(app_ws1.clone(), frame(50));
    backend
        .frames
        .insert(app_ws6.clone(), rect(1050, 20, 400, 300));
    backend.frames.insert(app_hidden_min.clone(), frame(80));
    backend.set_aside.insert(app_hidden_min.clone());
    backend
        .frames
        .insert(other_ws7.clone(), rect(1100, 40, 400, 300));
    backend.frames.insert(other_ws2.clone(), frame(90));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_ws1);
    bind(&mut runtime, WorkspaceId::SIX, &app_ws6);
    // Minimized unparked float sitting on inactive Workspace 3.
    runtime.workspaces.float(
        app_hidden_min.clone(),
        WorkspaceId::THREE,
        crate::workspace::FloatCause::Manual,
    );
    let seven = WorkspaceId::new(7).unwrap();
    bind(&mut runtime, seven, &other_ws7);
    bind(&mut runtime, WorkspaceId::TWO, &other_ws2);

    // Pretend app was recently restored onto Secondary (ws 6), while app_ws1 stays visible on Main.
    let secondary_rect = outputs().secondary().unwrap().frame;
    let main_rect = outputs().main().frame;
    runtime.note_restored_app(app_ws1.app.clone(), secondary_rect);

    // Switch Secondary to ws 7 (parks app_ws6): app_ws1 is still visible on Main, so
    // recently_restored_apps must retarget from Secondary to Main.
    runtime.switch(seven, outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime
            .recently_restored_apps
            .get(&app_ws1.app)
            .map(|(r, _)| *r),
        Some(main_rect)
    );

    // Switch Main to ws 2 (parks app_ws1): only minimized float on inactive ws 3 remains
    // unparked, so recently_restored_apps MUST be pruned completely.
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(
        !runtime.recently_restored_apps.contains_key(&app_ws1.app),
        "unparked float on inactive workspace must not keep recently_restored_apps alive"
    );
}

#[test]
fn recover_unowned_parked_and_modal_blocked_visible_parent_still_rescue_offscreen_modal() {
    let orphan = app_window(2, 20);
    let orphan_modal = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: recover_unowned_parked unparks orphan at top of run_cycle -> modal rescued in same cycle.
    let mut backend = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(orphan.clone(), main_parked_frame(main_frame));
    backend.frames.insert(orphan_modal.clone(), offscreen);
    let mut runtime = runtime_with_parked(backend, [(orphan.clone(), main_frame)]);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(!runtime.parked.contains_key(&orphan));
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&orphan_modal]),
        "recover_unowned_parked must trigger off-screen modal rescue"
    );

    // Case B: visible parked parent fails restore with Unavailable (blocked by unfocused modal) ->
    // restore_visible must still rescue the modal in the same cycle.
    let parent = app_window(3, 30);
    let blocking_modal = app_window(3, 31);
    let mut backend2 = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend2
        .frames
        .insert(parent.clone(), main_parked_frame(main_frame));
    backend2.frames.insert(blocking_modal.clone(), offscreen);
    // Parent (width 900) refuses position while modal (width 420) accepts it.
    backend2.refuses_position = Some(|target| target.width == 900);
    let mut runtime2 = runtime_with_parked(backend2, [(parent.clone(), main_frame)]);
    bind(&mut runtime2, WorkspaceId::ONE, &parent);
    runtime2.cycle(outputs(), &cancelled).unwrap();
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime2.backend.frames[&blocking_modal]),
        "modal-blocked parent returning Unavailable must still rescue its off-screen modal"
    );
}

#[test]
fn modal_blocked_hidden_parent_and_unowned_orphan_still_rescue_blocking_modal() {
    let other = window(10);
    let intellij_main = app_window(2, 20);
    let intellij_modal = app_window(2, 21);
    let two = WorkspaceId::TWO;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_modal = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: intellij_main parked on hidden ws 1 refuses set_restore_frame (modal-blocked) ->
    // switch_for_offscreen_modal rolls back, but intellij_modal MUST still be rescued onto screen.
    let mut backend = FakeBackend {
        focused: Some(other.clone()),
        frontmost: Some(other.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other,
            &[(other.clone(), frame(50))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other.clone(), frame(50));
    backend.frames.insert(intellij_main.clone(), main_frame);
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &intellij_main);
    bind(&mut runtime, two, &other);
    runtime.switch(two, outputs(), &cancelled).unwrap();
    assert!(runtime.parked.contains_key(&intellij_main));

    runtime
        .backend
        .frames
        .insert(intellij_modal.clone(), offscreen_modal);
    runtime.backend.focused = Some(intellij_modal.clone());
    runtime.backend.frontmost = Some(intellij_main.app.clone());
    // Parent (width 900) refuses restore while modal (width 420) accepts rescue.
    runtime.backend.refuses_position = Some(|target| target.width == 900);

    runtime.backend.calls.clear();
    assert!(runtime.cycle(outputs(), &cancelled).is_err());
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&intellij_modal]),
        "modal-blocked hidden parent must still rescue focused off-screen modal"
    );
    let modal_moves = runtime
        .backend
        .calls
        .iter()
        .filter(|call| matches!(call, BackendCall::SetPosition(w, _) if w == &intellij_modal))
        .count();
    assert_eq!(
        modal_moves, 1,
        "switch_for_offscreen_modal rollback must rescue modal at most once per cycle"
    );

    // Case B: unowned parked orphan refuses restore (modal-blocked) -> recover_unowned_parked
    // must rescue its blocking off-screen modal before returning Recovery pending.
    let orphan = app_window(3, 30);
    let orphan_modal = app_window(3, 31);
    let mut backend2 = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend2
        .frames
        .insert(orphan.clone(), main_parked_frame(main_frame));
    backend2
        .frames
        .insert(orphan_modal.clone(), offscreen_modal);
    backend2.refuses_position = Some(|target| target.width == 900);
    let mut runtime2 = runtime_with_parked(backend2, [(orphan.clone(), main_frame)]);
    assert!(runtime2.cycle(outputs(), &cancelled).is_err());
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime2.backend.frames[&orphan_modal]),
        "modal-blocked unowned orphan must rescue its off-screen modal before returning error"
    );
}

#[test]
fn async_restoring_window_keeps_recently_restored_alive_when_inactive_sibling_parks() {
    let win_vis = app_window(2, 20);
    let win_inact = app_window(2, 21);
    let delayed_modal = app_window(2, 22);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(win_vis.clone(), main_parked_frame(main_frame));
    backend.frames.insert(win_inact.clone(), frame(60));
    let mut runtime = runtime_with_parked(backend, [(win_vis.clone(), main_frame)]);
    bind(&mut runtime, WorkspaceId::ONE, &win_vis);
    bind(&mut runtime, WorkspaceId::TWO, &win_inact);
    // Simulate win_vis in ParkPhase::Restoring (async restore not yet confirmed by CG).
    let now = runtime.backend.now();
    runtime.note_restored_app(win_vis.app.clone(), outputs().main().frame);
    runtime.parked.restore_written(&win_vis, now);
    assert!(runtime.parked.is_restoring(&win_vis));

    // Cycle 1: park_inactive parks win_inact on inactive ws 2 -> must NOT prune win_vis.app
    // because win_vis is actively Restoring on visible ws 1!
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(runtime.parked.contains_key(&win_inact));
    assert!(
        runtime.recently_restored_apps.contains_key(&win_vis.app),
        "ParkPhase::Restoring window on visible workspace must keep recently_restored_apps alive"
    );

    // 50ms later, delayed unfocused modal spawns off-screen -> Cycle 2 rescues it cleanly.
    runtime.backend.advance(Duration::from_millis(50));
    runtime
        .backend
        .frames
        .insert(delayed_modal.clone(), offscreen);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&delayed_modal]),
        "delayed unfocused modal must be rescued after sibling parked while win_vis was restoring"
    );
}

#[test]
fn move_workspace_to_display_and_move_window_to_active_workspace_rescue_and_retarget_modals() {
    let app_ws1 = app_window(2, 20);
    let app_ws2 = app_window(2, 21);
    let app_modal = app_window(2, 22);
    let main_frame = rect(50, 20, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: move_window_outcome unparks a parked window onto active ws 1 -> rescues modal.
    let mut backend = FakeBackend {
        focused: Some(app_ws1.clone()),
        frontmost: Some(app_ws1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &app_ws1,
            &[(app_ws1.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(app_ws1.clone(), main_frame);
    backend
        .frames
        .insert(app_ws2.clone(), main_parked_frame(main_frame));
    backend.frames.insert(app_modal.clone(), offscreen);
    let mut runtime = runtime_with_parked(backend, [(app_ws2.clone(), main_frame)]);
    bind(&mut runtime, WorkspaceId::ONE, &app_ws1);
    bind(&mut runtime, WorkspaceId::TWO, &app_ws2);

    // Move parked app_ws2 onto active Workspace 1 (same mechanism as move-app / SwitcherPlace).
    let outcome = runtime.move_window(app_ws2.clone(), WorkspaceId::ONE, outputs(), &cancelled);
    assert!(outcome.is_ok());
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&app_modal]),
        "unparking window onto active workspace via move_window must rescue off-screen modal"
    );

    // Case B: move_workspace_to_display moves ws 1 (with recently_restored app) from Main to
    // Secondary -> retargets recently_restored_apps from Main to Secondary.
    let main_rect = outputs().main().frame;
    let secondary_rect = outputs().secondary().unwrap().frame;
    runtime.note_restored_app(app_ws1.app.clone(), main_rect);
    let moved_res = runtime.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled);
    assert!(moved_res.is_ok());
    assert_eq!(
        runtime
            .recently_restored_apps
            .get(&app_ws1.app)
            .map(|(r, _)| *r),
        Some(secondary_rect),
        "move_workspace_to_display must retarget moved workspace apps to target_output"
    );
}

#[test]
fn direct_switch_rollback_wait_for_reveal_and_observed_orphan_rescue_blocking_modals() {
    let other = window(10);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_modal = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Direct switch (offscreen_modal == None) hits BatchStop::Window(Unavailable) ->
    // rescues unfocused blocking modal onto Main display.
    let parent_a = app_window(2, 20);
    let modal_a = app_window(2, 21);
    let mut backend_a = FakeBackend::default();
    backend_a.frames.insert(other.clone(), frame(50));
    backend_a.frames.insert(parent_a.clone(), main_frame);
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &parent_a);
    bind(&mut rt_a, WorkspaceId::TWO, &other);
    rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    rt_a.backend.frames.insert(modal_a.clone(), offscreen_modal);
    rt_a.backend.refuses_position = Some(|target| target.width == 900);
    assert!(
        rt_a.switch(WorkspaceId::ONE, outputs(), &cancelled)
            .is_err()
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt_a.backend.frames[&modal_a]),
        "direct switch reveal rollback must rescue unfocused blocking modal"
    );

    // Case B: wait_for_reveal timeout rollback (parent accepts AX write but CG frame stays
    // off-screen) -> rescues unfocused blocking modal onto Main display.
    let parent_b = app_window(3, 30);
    let modal_b = app_window(3, 31);
    let mut backend_b = FakeBackend::default();
    backend_b.frames.insert(other.clone(), frame(50));
    backend_b.frames.insert(parent_b.clone(), main_frame);
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &parent_b);
    bind(&mut rt_b, WorkspaceId::TWO, &other);
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    let parked_b = rt_b.backend.frames[&parent_b];
    // Freeze parent_b's window_server_frame at its parked location so wait_for_reveal times out.
    rt_b.backend
        .server_frames
        .insert(parent_b.clone(), parked_b);
    rt_b.backend.frozen_server_frames = true;
    rt_b.backend.frames.insert(modal_b.clone(), offscreen_modal);
    let Err(err) = rt_b.switch(WorkspaceId::ONE, outputs(), &cancelled) else {
        panic!("expected wait_for_reveal timeout rollback");
    };
    assert!(
        err.contains("did not finish restoring"),
        "expected wait_for_reveal timeout error, got {err}"
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt_b.backend.frames[&modal_b]),
        "wait_for_reveal timeout rollback must rescue blocking modal"
    );

    // Case C: recover_observed_unowned_parked rescues blocking modal before returning error.
    let orphan = app_window(4, 40);
    let orphan_modal = app_window(4, 41);
    let mut backend_c = FakeBackend::default();
    backend_c
        .frames
        .insert(orphan.clone(), main_parked_frame(main_frame));
    backend_c
        .frames
        .insert(orphan_modal.clone(), offscreen_modal);
    backend_c.refuses_position = Some(|target| target.width == 900);
    let mut rt_c = runtime_with_parked(backend_c, [(orphan.clone(), main_frame)]);
    rt_c.note_outputs(&outputs());
    let obs = observation_for_windows(
        "com.jetbrains.intellij",
        &orphan,
        &[(orphan.clone(), main_frame)],
    );
    let mut rescued_c = HashSet::new();
    let mut failed_c = 0;
    assert!(
        rt_c.recover_observed_unowned_parked(&obs, &mut rescued_c, &mut failed_c)
            .is_err()
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt_c.backend.frames[&orphan_modal]),
        "recover_observed_unowned_parked must rescue blocking modal before returning error"
    );
}

#[test]
fn move_workspace_to_display_reconciles_restored_moved_and_displaced_apps_without_clobbering() {
    let main_rect = outputs().main().frame;
    let secondary_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has a visible tile on ws 1 (moved_ws) AND a parked tile on ws 2 (source_replacement)
    // plus an off-screen modal. App 3 has a never-parked float on ws 1 + an off-screen window
    // (must NOT be touched). App 4 has a tile on displaced ws 6 that gets parked (must be pruned).
    let app2_moved = app_window(2, 20);
    let app2_repl = app_window(2, 21);
    let app2_modal = app_window(2, 22);
    let app3_unparked_float = app_window(3, 30);
    let app3_offscreen = app_window(3, 31);
    let app4_displaced = app_window(4, 40);

    let mut backend = FakeBackend {
        focused: Some(app2_moved.clone()),
        frontmost: Some(app2_moved.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(app2_moved.clone(), main_frame);
    backend
        .frames
        .insert(app2_repl.clone(), main_parked_frame(main_frame));
    backend.frames.insert(app2_modal.clone(), offscreen);
    backend
        .frames
        .insert(app3_unparked_float.clone(), frame(70));
    backend.frames.insert(app3_offscreen.clone(), offscreen);
    backend
        .frames
        .insert(app4_displaced.clone(), rect(1050, 20, 600, 400));

    let mut runtime = runtime_with_parked(backend, [(app2_repl.clone(), main_frame)]);
    bind(&mut runtime, WorkspaceId::ONE, &app2_moved);
    runtime.workspaces.float(
        app3_unparked_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    bind(&mut runtime, WorkspaceId::TWO, &app2_repl);
    bind(&mut runtime, WorkspaceId::SIX, &app4_displaced);
    runtime.note_restored_app(app4_displaced.app.clone(), secondary_rect);

    // Move ws 1 from Main -> Secondary: ws 2 becomes source_replacement on Main, ws 6 displaced.
    runtime
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();

    // 1. App 2's restored source_replacement window rescued app2_modal onto Main AND kept
    //    recently_restored_apps[app2] on Main (not clobbered to Secondary by app2_moved).
    assert!(
        main_rect.contains_center(runtime.backend.frames[&app2_modal]),
        "source_replacement restore must rescue modal onto Main"
    );
    assert_eq!(
        runtime
            .recently_restored_apps
            .get(&app2_moved.app)
            .map(|(r, _)| *r),
        Some(main_rect)
    );
    // 2. App 3's never-parked float on moved_ws must NOT be added to recently_restored_apps or
    //    have its off-screen window yanked.
    assert!(
        !runtime
            .recently_restored_apps
            .contains_key(&app3_unparked_float.app)
    );
    assert_eq!(runtime.backend.frames[&app3_offscreen], offscreen);
    // 3. App 4 on displaced ws 6 was parked, so its recently_restored_apps entry must be pruned.
    assert!(
        !runtime
            .recently_restored_apps
            .contains_key(&app4_displaced.app)
    );

    // 4. Cross-display move_window of an unparked window (source_output != target_output)
    //    retargets recently_restored_apps to the new display.
    let unparked = app_window(5, 50);
    runtime.backend.frames.insert(unparked.clone(), main_frame);
    bind(&mut runtime, WorkspaceId::TWO, &unparked);
    runtime.note_restored_app(unparked.app.clone(), main_rect);
    runtime
        .move_window(unparked.clone(), WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime
            .recently_restored_apps
            .get(&unparked.app)
            .map(|(r, _)| *r),
        Some(secondary_rect),
        "cross-display move_window must retarget recently_restored_apps"
    );
}

#[test]
fn cross_space_inaccessible_restoring_window_does_not_keep_recently_restored_alive() {
    let win_main = app_window(2, 20);
    let win_cross_space = app_window(2, 21);
    let other = window(10);
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend::default();
    backend.frames.insert(win_main.clone(), frame(50));
    backend.frames.insert(
        win_cross_space.clone(),
        main_parked_frame(rect(1050, 20, 600, 400)),
    );
    backend.frames.insert(other.clone(), frame(90));
    let mut runtime = runtime_with_parked(
        backend,
        [(win_cross_space.clone(), rect(1050, 20, 600, 400))],
    );
    bind(&mut runtime, WorkspaceId::ONE, &win_main);
    bind(&mut runtime, WorkspaceId::SIX, &win_cross_space);
    bind(&mut runtime, WorkspaceId::TWO, &other);
    let now = runtime.backend.now();
    runtime.parked.restore_written(&win_cross_space, now);
    runtime
        .inaccessible_since
        .insert(win_cross_space.clone(), now);
    runtime.note_restored_app(win_main.app.clone(), outputs().main().frame);

    // Switching ws 1 -> ws 2 parks win_main; win_cross_space on ws 6 is Restoring BUT in
    // inaccessible_since (another Space), so recently_restored_apps must be pruned.
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(!runtime.recently_restored_apps.contains_key(&win_main.app));
}

#[test]
fn returning_app_prunes_inflight_stale_and_clears_guard_in_restore_visible_and_sync_scratchpad() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let dialog_frame = rect(150, 150, 420, 180);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // 1. Non-empty workspace round-trip within FOCUS_SETTLE (250 ms): `dialog_1` is in
    //    `FocusPhase::InFlight.request.stale` AND `departure`. Returning immediately to ws 1 must
    //    prune `dialog_1` from `request.stale` so `rescue_switch_modals` rescues it instead of
    //    skipping it under `guards_departing_window`!
    let win_1 = app_window(2, 20);
    let dialog_1 = app_window(2, 21);
    let win_2 = app_window(5, 50);
    let mut backend_a = FakeBackend {
        focused: Some(dialog_1.clone()),
        frontmost: Some(win_1.app.clone()),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(win_1.clone(), main_frame);
    backend_a.frames.insert(dialog_1.clone(), dialog_frame);
    backend_a
        .frames
        .insert(win_2.clone(), main_parked_frame(main_frame));
    backend_a
        .coupled_position
        .insert(win_1.clone(), (dialog_1.clone(), offscreen));
    let mut rt_a = runtime_with_parked(backend_a, [(win_2.clone(), main_frame)]);
    bind(&mut rt_a, WorkspaceId::ONE, &win_1);
    bind(&mut rt_a, WorkspaceId::TWO, &win_2);
    rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    // Simulate AX lagging on `dialog_1` within 250 ms (`InFlight.request.stale` contains `dialog_1`).
    rt_a.backend.focused = Some(dialog_1.clone());
    rt_a.backend.frontmost = Some(win_1.app.clone());
    assert!(
        rt_a.focus
            .guards_departing_window(rt_a.backend.now(), &dialog_1)
    );
    rt_a.switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    assert!(
        main_rect.contains_center(rt_a.backend.frames[&dialog_1]),
        "returning within FOCUS_SETTLE must prune InFlight.request.stale and rescue dialog_1"
    );

    // 2. `summon_scratchpad` when `sp_win` refuses focus must NOT wipe an unrelated DepartureGuard
    //    holding `win_ws1` on departed ws 1.
    let win_ws1 = app_window(6, 60);
    let sp_win = app_window(7, 70);
    let mut backend_b = FakeBackend {
        focused: Some(win_ws1.clone()),
        frontmost: Some(win_ws1.app.clone()),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(win_ws1.clone(), main_frame);
    backend_b
        .frames
        .insert(sp_win.clone(), main_parked_frame(main_frame));
    let mut rt_b = runtime_with_parked(backend_b, [(sp_win.clone(), main_frame)]);
    rt_b.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt_b, WorkspaceId::ONE, &win_ws1);
    rt_b.workspaces.stash(sp_win.clone(), Some((500, 400)));
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(rt_b.focus.guarded_window(), Some(&win_ws1));
    rt_b.backend.focus_outcome = Some(false);
    rt_b.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(
        rt_b.focus.guarded_window(),
        Some(&win_ws1),
        "summon_scratchpad must preserve unrelated DepartureGuard when focus fails"
    );

    // 3. `sync_scratchpad` (Lab turned off) & `restore_visible` (pinned parked window) clear stale
    //    DepartureGuard for the newly restored app's child dialog and rescue it.
    let sp_c = app_window(8, 80);
    let dlg_c = app_window(8, 81);
    let mut backend_c = FakeBackend {
        focused: Some(dlg_c.clone()),
        frontmost: Some(sp_c.app.clone()),
        ..FakeBackend::default()
    };
    backend_c
        .frames
        .insert(sp_c.clone(), main_parked_frame(main_frame));
    backend_c.frames.insert(dlg_c.clone(), offscreen);
    let mut rt_c = runtime_with_parked(backend_c, [(sp_c.clone(), main_frame)]);
    rt_c.workspaces.stash(sp_c.clone(), Some((500, 400)));
    rt_c.parked_app_dialogs.insert(dlg_c.window_id, sp_c);
    rt_c.guard_departure(Some(dlg_c.clone()), Some(dlg_c.app.clone()));
    rt_c.config = Config::parse("version = 1\n[labs]\nscratchpad = false\n").unwrap();
    rt_c.sync_scratchpad(&outputs());
    assert!(
        main_rect.contains_center(rt_c.backend.frames[&dlg_c]),
        "sync_scratchpad disabling Lab must clear stale DepartureGuard and rescue child modal"
    );

    // 4. `restore_visible` restoring a newly pinned parked window clears stale DepartureGuard.
    let pin_d = app_window(9, 90);
    let dlg_d = app_window(9, 91);
    let mut backend_d = FakeBackend {
        focused: Some(dlg_d.clone()),
        frontmost: Some(pin_d.app.clone()),
        ..FakeBackend::default()
    };
    backend_d
        .frames
        .insert(pin_d.clone(), main_parked_frame(main_frame));
    backend_d.frames.insert(dlg_d.clone(), offscreen);
    let mut rt_d = runtime_with_parked(backend_d, [(pin_d.clone(), main_frame)]);
    rt_d.workspaces.float(
        pin_d.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    rt_d.workspaces.set_rule_pinned(&pin_d, true);
    rt_d.parked_app_dialogs.insert(dlg_d.window_id, pin_d);
    rt_d.guard_departure(Some(dlg_d.clone()), Some(dlg_d.app.clone()));
    let vis = rt_d.visible_workspaces(&outputs());
    let mut already = HashSet::new();
    let mut failed = 0;
    rt_d.restore_visible(&vis, &outputs(), &mut already, &cancelled, &mut failed);
    assert!(
        main_rect.contains_center(rt_d.backend.frames[&dlg_d]),
        "restore_visible restoring a newly pinned window must rescue its guarded child modal"
    );
}
