//! #894 rollback, display-disconnect, and dedup regression tests.

use super::*;

fn app_window(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: 1,
        },
        window_id,
    }
}

#[test]
fn switch_layout_blocked_and_parks_stopped_rollbacks_rescue_blocking_modals() {
    let other = window(10);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: layout.blocked rollback on direct switch rescues blocking unfocused modal.
    let parent = app_window(2, 20);
    let modal = app_window(2, 21);
    let mut backend = FakeBackend::default();
    backend.frames.insert(other.clone(), frame(50));
    backend.frames.insert(parent.clone(), main_frame);
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &parent);
    bind(&mut rt, WorkspaceId::TWO, &other);
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(modal.clone(), offscreen);
    // Restore succeeds (width 900), but layout_workspace apply_managed fails (Unavailable).
    rt.backend.managed_outcome = Some(macos::ApplyOutcome::Unavailable);
    assert!(rt.switch(WorkspaceId::ONE, outputs(), &cancelled).is_err());
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&modal]),
        "layout.blocked rollback must rescue blocking modal"
    );

    // Case B: parks.stopped rollback during switch_for_offscreen_modal rescues focused modal.
    let parent_b = app_window(3, 30);
    let modal_b = app_window(3, 31);
    let stuck_out = app_window(4, 40);
    let mut backend_b = FakeBackend {
        focused: Some(stuck_out.clone()),
        frontmost: Some(stuck_out.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &stuck_out,
            &[(stuck_out.clone(), rect(20, 20, 500, 500))],
        )),
        ..FakeBackend::default()
    };
    backend_b
        .frames
        .insert(stuck_out.clone(), rect(20, 20, 500, 500));
    backend_b.frames.insert(parent_b.clone(), main_frame);
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &parent_b);
    bind(&mut rt_b, WorkspaceId::TWO, &stuck_out);
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    rt_b.backend.frames.insert(modal_b.clone(), offscreen);
    rt_b.backend.focused = Some(modal_b.clone());
    rt_b.backend.frontmost = Some(parent_b.app.clone());
    // Outgoing window refuses off-screen park while on-screen restore/rescue succeed.
    rt_b.backend.refuses_position = Some(|target| !outputs().main().frame.contains_center(target));
    let Err(err) = rt_b.cycle(outputs(), &cancelled) else {
        panic!("expected parks.stopped rollback");
    };
    assert!(
        err.contains("could not be parked"),
        "expected parks.stopped error, got {err}"
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt_b.backend.frames[&modal_b]),
        "parks.stopped rollback during offscreen modal follow must still rescue modal"
    );
}

#[test]
fn move_workspace_phase1_rollback_and_restored_moved_floating_rescue_modals() {
    let main_rect = outputs().main().frame;
    let secondary_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Phase 1 restore_window Unavailable on source_replacement rescues blocking modal
    // onto source_output (Main) even though move_workspace_to_display rolls back.
    let ws1_win = app_window(2, 20);
    let repl_parent = app_window(3, 30);
    let repl_modal = app_window(3, 31);
    let mut backend = FakeBackend::default();
    backend.frames.insert(ws1_win.clone(), frame(50));
    backend
        .frames
        .insert(repl_parent.clone(), main_parked_frame(main_frame));
    backend.frames.insert(repl_modal.clone(), offscreen);
    backend.refuses_position = Some(|target| target.width == 900);
    let mut rt = runtime_with_parked(backend, [(repl_parent.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &ws1_win);
    bind(&mut rt, WorkspaceId::TWO, &repl_parent);
    assert!(
        rt.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
            .is_err()
    );
    assert!(
        main_rect.contains_center(rt.backend.frames[&repl_modal]),
        "Phase 1 rollback in move_workspace_to_display must rescue blocking modal onto Main"
    );

    // Case B: Parked float on moved_ws gets unparked in Phase 4 -> rescues its off-screen modal
    // onto target_output (Secondary).
    let moved_tile = app_window(4, 40);
    let parked_float = app_window(5, 50);
    let float_modal = app_window(5, 51);
    let float_frame = rect(80, 40, 500, 400);
    let mut backend_b = FakeBackend::default();
    backend_b.frames.insert(moved_tile.clone(), frame(50));
    backend_b
        .frames
        .insert(parked_float.clone(), main_parked_frame(float_frame));
    backend_b.frames.insert(float_modal.clone(), offscreen);
    let mut rt_b = runtime_with_parked(backend_b, [(parked_float.clone(), float_frame)]);
    bind(&mut rt_b, WorkspaceId::ONE, &moved_tile);
    rt_b.workspaces.float(
        parked_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_b.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert!(
        secondary_rect.contains_center(rt_b.backend.frames[&float_modal]),
        "restored_moved_floating must rescue off-screen modal onto target display"
    );
}

#[test]
fn failed_park_rollback_and_gone_or_set_aside_incoming_do_not_pollute_or_yank_modals() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: failed park_inactive rollback must NOT add app to recently_restored_apps.
    let app_inact = app_window(2, 20);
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
    backend.frames.insert(app_inact.clone(), main_frame);
    backend.refuses_position = Some(|target| !outputs().main().frame.contains_center(target));
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &app_inact);
    bind(&mut rt, WorkspaceId::TWO, &other);
    rt.workspaces
        .switch_on("main-id", WorkspaceId::TWO, Some(WorkspaceId::ONE));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        status.failed > 0,
        "park_inactive must have failed and rolled back"
    );
    assert!(!rt.parked.contains_key(&app_inact));
    assert!(
        !rt.recently_restored_apps.contains_key(&app_inact.app),
        "failed park_inactive rollback must not pollute recently_restored_apps"
    );

    // Case B: Gone incoming window on switch must NOT yank modal of sibling parked on ws 3.
    let gone_ws1 = app_window(3, 30);
    let parked_ws3 = app_window(3, 31);
    let modal_ws3 = app_window(3, 32);
    let other_ws2 = window(11);
    let mut backend_b = FakeBackend::default();
    backend_b.frames.insert(other_ws2.clone(), frame(50));
    backend_b.frames.insert(gone_ws1.clone(), main_frame);
    backend_b.frames.insert(parked_ws3.clone(), main_frame);
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &gone_ws1);
    bind(&mut rt_b, WorkspaceId::THREE, &parked_ws3);
    bind(&mut rt_b, WorkspaceId::TWO, &other_ws2);
    rt_b.switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    // gone_ws1 closed before switching back to ws 1; app 3's modal belongs to parked_ws3 on ws 3.
    rt_b.backend.frames.remove(&gone_ws1);
    rt_b.backend.frames.insert(modal_ws3.clone(), offscreen);
    rt_b.switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    assert!(!rt_b.recently_restored_apps.contains_key(&gone_ws1.app));
    assert_eq!(rt_b.backend.frames[&modal_ws3], offscreen);
}

#[test]
fn disconnected_display_retargets_recently_restored_and_recover_unowned_dedups_cycle_rescue() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);
    let main_only = macos::DisplayOutputs::new(vec![outputs().main().clone()]).unwrap();

    // Case A: Secondary unplugged after app restored on Secondary -> run_cycle & restore_all
    // retarget modal rescue onto connected Main display instead of disconnected Secondary.
    let app_main = app_window(2, 20);
    let modal = app_window(2, 21);
    let mut backend = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend.frames.insert(app_main.clone(), main_frame);
    backend.frames.insert(modal.clone(), offscreen);
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &app_main);
    let disconnected_secondary = outputs().secondary().unwrap().frame;
    rt.note_restored_app(app_main.app.clone(), disconnected_secondary);
    rt.cycle(main_only.clone(), &cancelled).unwrap();
    assert!(
        main_only
            .main()
            .frame
            .contains_center(rt.backend.frames[&modal]),
        "disconnected Secondary must retarget rescue onto connected Main display"
    );

    // Same for restore_all() after display disconnect.
    let modal2 = app_window(2, 22);
    rt.backend.frames.insert(modal2.clone(), offscreen);
    rt.note_restored_app(app_main.app.clone(), disconnected_secondary);
    rt.note_outputs(&main_only);
    assert_eq!(rt.restore_all(), 0);
    assert!(
        main_only
            .main()
            .frame
            .contains_center(rt.backend.frames[&modal2])
    );

    // Case B: recover_unowned_parked shares already_rescued with run_cycle so a lagging/failing
    // modal gets at most ONE SetPosition attempt in the cycle.
    let orphan = app_window(3, 30);
    let orphan_modal = app_window(3, 31);
    let mut backend_b = FakeBackend {
        focused: Some(orphan_modal.clone()),
        frontmost: Some(orphan.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_b
        .frames
        .insert(orphan.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(orphan_modal.clone(), offscreen);
    backend_b.refuses_position = Some(|target| target.width == 420);
    let mut rt_b = runtime_with_parked(backend_b, [(orphan.clone(), main_frame)]);
    let status = rt_b.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(status.failed, 1);
    let moves = rt_b
        .backend
        .calls
        .iter()
        .filter(|call| matches!(call, BackendCall::SetPosition(w, _) if w == &orphan_modal))
        .count();
    assert_eq!(
        moves, 1,
        "recover_unowned_parked + run_cycle must not double-attempt modal"
    );
}

#[test]
fn unrescued_focused_modal_falls_through_focus_to_visible_parent() {
    let other = window(10);
    let parent = app_window(2, 20);
    let dialog = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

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
    backend.frames.insert(parent.clone(), main_frame);
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &parent);
    bind(&mut rt, WorkspaceId::TWO, &other);
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();

    // Parent restores cleanly (width 900), while dialog's rescue set_position fails (width 420).
    // Even though focus_window(&dialog) would succeed on the still-off-screen dialog, focus MUST
    // fall through to the visible parent window on Workspace 1 instead of staying off-screen.
    rt.backend.frames.insert(dialog.clone(), offscreen);
    rt.backend.focused = Some(dialog.clone());
    rt.backend.frontmost = Some(parent.app.clone());
    rt.backend.refuses_position = Some(|target| target.width == 420);

    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(status.failed, 1);
    assert_eq!(rt.backend.frames[&dialog], offscreen);
    assert_eq!(
        rt.backend.focused,
        Some(parent.clone()),
        "failed modal rescue must not keep focus trapped off-screen"
    );
}

#[test]
fn throttled_cross_space_scratchpad_summon_and_gone_orphan_do_not_pollute_or_yank() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Throttled cross-Space Scratchpad summon must NOT pollute recently_restored_apps
    // or rescue a hidden sibling's modal on throttled background cycles.
    let scratch = app_window(2, 20);
    let hidden_sibling = app_window(2, 21);
    let sibling_modal = app_window(2, 22);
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
        .insert(scratch.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(hidden_sibling.clone(), main_parked_frame(main_frame));
    backend.frames.insert(sibling_modal.clone(), offscreen);
    let mut rt = runtime_with_parked(
        backend,
        [
            (scratch.clone(), main_frame),
            (hidden_sibling.clone(), main_frame),
        ],
    );
    bind(&mut rt, WorkspaceId::TWO, &hidden_sibling);
    rt.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    let now = rt.backend.now();
    rt.workspaces.stash(scratch.clone(), Some((900, 700)));
    rt.workspaces.show_scratchpad(&scratch, WorkspaceId::ONE);
    rt.parked.summon_written(&scratch, main_frame, now);
    rt.inaccessible_since.insert(scratch.clone(), now);

    // 25ms later (retry_throttled == true): finish_scratchpad_summon is a throttled no-op.
    rt.backend.advance(Duration::from_millis(25));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        !rt.recently_restored_apps.contains_key(&scratch.app),
        "throttled cross-Space Scratchpad summon must not pollute recently_restored_apps"
    );
    assert_eq!(rt.backend.frames[&sibling_modal], offscreen);

    // Case B: Closed (Gone) unowned parked orphan must NOT pollute recently_restored_apps or
    // yank a hidden live sibling's off-screen modal.
    let gone_orphan = app_window(3, 30);
    let parked_sibling = app_window(3, 31);
    let hidden_modal = app_window(3, 32);
    let mut backend_b = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    // gone_orphan is absent from backend_b.frames -> restore_window returns Gone.
    backend_b
        .frames
        .insert(parked_sibling.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(hidden_modal.clone(), offscreen);
    let mut rt_b = runtime_with_parked(
        backend_b,
        [
            (gone_orphan.clone(), main_frame),
            (parked_sibling.clone(), main_frame),
        ],
    );
    bind(&mut rt_b, WorkspaceId::TWO, &parked_sibling);
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert!(!rt_b.parked.contains_key(&gone_orphan));
    assert!(
        !rt_b.recently_restored_apps.contains_key(&gone_orphan.app),
        "closed Gone unowned orphan must not pollute recently_restored_apps"
    );
    assert_eq!(rt_b.backend.frames[&hidden_modal], offscreen);
}

#[test]
fn visible_monocle_workspace_does_not_steal_focus_from_just_rescued_modal() {
    let parent = app_window(2, 20);
    let dialog = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend {
        focused: Some(dialog.clone()),
        frontmost: Some(parent.app.clone()),
        observation: Some(observation_for_windows(
            "com.jetbrains.intellij",
            &parent,
            &[(parent.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(parent.clone(), main_parked_frame(main_frame));
    backend.frames.insert(dialog.clone(), offscreen);
    let mut rt = runtime_with_parked(backend, [(parent.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &parent);
    rt.workspaces.remember_focus(WorkspaceId::ONE, &parent);
    rt.focus.restore_fullscreen_on(WorkspaceId::ONE);

    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&dialog]),
        "focused off-screen modal on visible workspace must be rescued"
    );
    assert!(
        !rt.focus.restores_fullscreen(WorkspaceId::ONE),
        "rescued focused modal must settle fullscreen_restore so parent does not steal focus"
    );
    assert_eq!(
        rt.backend.focused,
        Some(dialog),
        "Monocle fullscreen_restore must not steal focus away from just-rescued modal"
    );
}

#[test]
fn blocked_layout_with_gone_or_healthy_sibling_does_not_yank_unrelated_modal() {
    let other = window(10);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has a tile on ws 1 that closes (Gone) during layout_workspace, plus a parked sibling
    // + off-screen modal on hidden ws 3. App 3 has a tile on ws 1 that succeeds (Applied) while
    // App 2 triggers layout.blocked, plus a parked sibling + modal on ws 3. Neither modal on ws 3
    // may be yanked when ws 1 rolls back.
    let app2_ws1 = app_window(2, 20);
    let app2_ws3 = app_window(2, 21);
    let app2_modal = app_window(2, 22);
    let mut backend = FakeBackend::default();
    backend.frames.insert(other.clone(), frame(50));
    backend.frames.insert(app2_ws1.clone(), main_frame);
    backend.frames.insert(app2_ws3.clone(), main_frame);
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &app2_ws1);
    bind(&mut rt, WorkspaceId::THREE, &app2_ws3);
    bind(&mut rt, WorkspaceId::TWO, &other);
    rt.switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(app2_modal.clone(), offscreen);
    // Restore succeeds, then layout_workspace reports Gone (triggers layout.blocked without Unavailable).
    rt.backend.managed_outcome = Some(macos::ApplyOutcome::Gone);
    assert!(rt.switch(WorkspaceId::ONE, outputs(), &cancelled).is_err());
    assert_eq!(
        rt.backend.frames[&app2_modal], offscreen,
        "Gone tile during layout.blocked must not yank sibling's off-screen modal"
    );
}

#[test]
fn set_aside_window_in_restore_visible_and_blocking_rollback_does_not_yank_hidden_modal() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Minimized (set_aside) parked window on active ws 1 returning Unavailable in restore_visible
    // must NOT add app to recently_restored_apps or yank hidden sibling's modal on ws 2.
    let min_ws1 = app_window(2, 20);
    let parked_ws2 = app_window(2, 21);
    let modal_ws2 = app_window(2, 22);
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
        .insert(min_ws1.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(parked_ws2.clone(), main_parked_frame(main_frame));
    backend.frames.insert(modal_ws2.clone(), offscreen);
    backend.set_aside.insert(min_ws1.clone());
    backend.refuses_position = Some(|target| target.width == 900);
    let mut rt = runtime_with_parked(
        backend,
        [
            (min_ws1.clone(), main_frame),
            (parked_ws2.clone(), main_frame),
        ],
    );
    bind(&mut rt, WorkspaceId::ONE, &min_ws1);
    bind(&mut rt, WorkspaceId::TWO, &parked_ws2);

    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(!rt.recently_restored_apps.contains_key(&min_ws1.app));
    assert_eq!(
        rt.backend.frames[&modal_ws2], offscreen,
        "minimized set_aside window in restore_visible must not yank hidden sibling's modal"
    );

    // Same window passed to rescue_blocking_modals must also be skipped.
    rt.rescue_blocking_modals(
        std::slice::from_ref(&min_ws1),
        None,
        &[],
        None,
        outputs().main().frame,
        &outputs(),
    );
    assert_eq!(rt.backend.frames[&modal_ws2], offscreen);
}

#[test]
fn stale_parked_recovery_runs_after_modal_rescue_and_centers_on_parent_display_once() {
    let main_rect = outputs().main().frame;
    let secondary_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 900, 700);
    let cancelled = AtomicBool::new(false);

    // Modal is clamped at Secondary's bottom-right parking spot (x = 1999, y = 799) while its
    // parent restores onto Main. Modal rescue must run BEFORE recover_stale_parked_windows and
    // center the modal on Main in a single SetPosition call (not move to Secondary top-left).
    let parent = app_window(2, 20);
    let modal = app_window(2, 21);
    let modal_at_secondary_park = crate::geometry::parked_frame(
        secondary_rect,
        &outputs().frames().collect::<Vec<_>>(),
        rect(0, 0, 420, 180),
    );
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
        .insert(parent.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(modal.clone(), modal_at_secondary_park);
    let mut rt = runtime_with_parked(backend, [(parent.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &parent);

    rt.backend.calls.clear();
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        main_rect.contains_center(rt.backend.frames[&modal]),
        "modal at Secondary parking spot must be centered on parent's Main display, got {:?}",
        rt.backend.frames[&modal]
    );
    let modal_moves = rt
        .backend
        .calls
        .iter()
        .filter(|call| matches!(call, BackendCall::SetPosition(w, _) if w == &modal))
        .count();
    assert_eq!(
        modal_moves, 1,
        "modal at parking spot must not be moved twice by both stale-parked and modal rescue"
    );
}

#[test]
fn cancelled_restore_visible_skips_stale_parked_recovery_for_modal_at_parking_spot() {
    let secondary_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 900, 700);
    let parent = app_window(2, 20);
    let modal = app_window(2, 21);
    let modal_at_secondary_park = crate::geometry::parked_frame(
        secondary_rect,
        &outputs().frames().collect::<Vec<_>>(),
        rect(0, 0, 420, 180),
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut backend = FakeBackend {
        cancel_on_position: Some(cancelled.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(parent.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(modal.clone(), modal_at_secondary_park);
    let mut rt = runtime_with_parked(backend, [(parent.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &parent);

    // Restoring `parent` triggers cancellation inside `restore_visible`, so `cycle` must abort
    // with `Cancelled` BEFORE `recover_stale_parked_windows` can move `modal` onto Secondary.
    assert!(matches!(
        rt.cycle(outputs(), &cancelled),
        Err(WorkerError::Cancelled)
    ));
    assert_eq!(
        rt.backend.frames[&modal], modal_at_secondary_park,
        "cancelled restore_visible must not fall through to recover_stale_parked_windows"
    );
}

#[test]
fn modal_blocked_scratchpad_summon_rescues_dialog_and_set_aside_summon_skips_modal() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Hidden Scratchpad window blocked by unfocused off-screen modal -> Toggle returns Err
    // AND rescues the blocking modal onto Main.
    let scratch = app_window(2, 20);
    let modal = app_window(2, 21);
    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(scratch.clone(), main_parked_frame(main_frame));
    backend.frames.insert(modal.clone(), offscreen);
    backend.refuses_position = Some(|target| target.width == 900);
    let mut rt = runtime_with_parked(backend, [(scratch.clone(), main_frame)]);
    rt.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    rt.workspaces.stash(scratch.clone(), Some((900, 700)));
    assert!(
        rt.scratchpad_command(
            crate::scratchpad::ScratchpadCommand::Toggle,
            outputs(),
            &cancelled
        )
        .is_err()
    );
    assert!(
        main_rect.contains_center(rt.backend.frames[&modal]),
        "modal-blocked summon_scratchpad must rescue blocking off-screen modal"
    );

    // Case B: Minimized (set_aside) hidden Scratchpad window does NOT yank a hidden sibling's modal.
    let scratch_min = app_window(3, 30);
    let hidden_sib = app_window(3, 31);
    let sib_modal = app_window(3, 32);
    let mut backend_b = FakeBackend::default();
    backend_b
        .frames
        .insert(scratch_min.clone(), main_parked_frame(main_frame));
    backend_b
        .frames
        .insert(hidden_sib.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(sib_modal.clone(), offscreen);
    backend_b.set_aside.insert(scratch_min.clone());
    let mut rt_b = runtime_with_parked(
        backend_b,
        [
            (scratch_min.clone(), main_frame),
            (hidden_sib.clone(), main_frame),
        ],
    );
    rt_b.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt_b, WorkspaceId::TWO, &hidden_sib);
    rt_b.workspaces.stash(scratch_min.clone(), Some((900, 700)));
    rt_b.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert!(!rt_b.recently_restored_apps.contains_key(&scratch_min.app));
    assert_eq!(rt_b.backend.frames[&sib_modal], offscreen);
}

#[test]
fn switch_for_offscreen_modal_keeps_focus_and_prunes_recent_when_parent_closed() {
    let other_ws1 = window(10);
    let other_ws2 = window(11);
    let parent = app_window(2, 20);
    let dialog = app_window(2, 21);
    let hidden_ws3 = app_window(2, 22);
    let ws3_modal = app_window(2, 23);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend {
        focused: Some(other_ws2.clone()),
        frontmost: Some(other_ws2.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other_ws2,
            &[(other_ws2.clone(), frame(50))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other_ws1.clone(), frame(40));
    backend.frames.insert(other_ws2.clone(), frame(50));
    backend.frames.insert(parent.clone(), main_frame);
    backend
        .frames
        .insert(hidden_ws3.clone(), main_parked_frame(main_frame));
    let mut rt = runtime_with_parked(backend, [(hidden_ws3.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &other_ws1);
    bind(&mut rt, WorkspaceId::ONE, &parent);
    bind(&mut rt, WorkspaceId::TWO, &other_ws2);
    bind(&mut rt, WorkspaceId::THREE, &hidden_ws3);
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();

    // Parent is confirmed Gone (absent from both frames and server_frames) before restore_incoming,
    // while `dialog` stays focused off-screen and `hidden_ws3` has an unfocused modal on ws 3.
    // Switch must rescue ONLY `dialog`, keep focus on `dialog`, leave `ws3_modal` off-screen, and
    // not leave `dialog.app` in `recently_restored_apps`.
    let parked_parent = rt.backend.frames.remove(&parent).unwrap();
    rt.backend
        .server_frames
        .insert(parent.clone(), parked_parent);
    // Keep server_frames for nearest_parked_workspace_for_modal, then confirm Gone via absence in
    // frames during restore_incoming (also exercise a true Gone parent by removing after switch
    // target selection via switch_for_offscreen_modal directly).
    rt.backend.server_frames.remove(&parent);
    rt.backend.frames.insert(dialog.clone(), offscreen);
    rt.backend.frames.insert(ws3_modal.clone(), offscreen);
    rt.backend.focused = Some(dialog.clone());
    rt.backend.frontmost = Some(parent.app.clone());

    rt.switch_for_offscreen_modal(WorkspaceId::ONE, outputs(), &cancelled, dialog.clone())
        .unwrap();
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&dialog]),
        "focused modal must still be rescued even if parent closed (confirmed Gone) during restore"
    );
    assert_eq!(
        rt.backend.focused,
        Some(dialog.clone()),
        "other tile on workspace must not steal focus from just-rescued modal"
    );
    assert_eq!(
        rt.backend.frames[&ws3_modal], offscreen,
        "hidden sibling modal on ws 3 must not be yanked when parent on ws 1 closed"
    );
    assert!(
        !rt.recently_restored_apps.contains_key(&dialog.app),
        "closed-parent modal rescue must not leave app lingering in recently_restored_apps"
    );

    // If a focused dialog becomes non-rescuable (e.g. hidden/minimized via Cmd+H/Cmd+M) during
    // switch_for_offscreen_modal, it must neither be rescued nor focused.
    let dialog_hidden = app_window(2, 24);
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(dialog_hidden.clone(), offscreen);
    rt.backend.set_aside.insert(dialog_hidden.clone());
    rt.backend.focused = Some(dialog_hidden.clone());
    rt.switch_for_offscreen_modal(
        WorkspaceId::ONE,
        outputs(),
        &cancelled,
        dialog_hidden.clone(),
    )
    .unwrap();
    assert_eq!(
        rt.backend.frames[&dialog_hidden], offscreen,
        "non-rescuable/hidden dialog must not be rescued on parent-less switch"
    );
    assert_eq!(
        rt.backend.focused,
        Some(other_ws1),
        "non-rescuable/hidden dialog must not steal focus from workspace entry"
    );
}

#[test]
fn departing_focused_child_dialog_is_not_yanked_on_switch_scratchpad_hide_or_move_to_inactive() {
    let parent = app_window(2, 20);
    let dialog = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Switching from ws 1 -> empty ws 2 while an owned child dialog is focused (and moves
    // off-screen with its parked parent) must NOT yank the dialog onto ws 2 on the next cycle.
    let mut backend_a = FakeBackend {
        focused: Some(dialog.clone()),
        frontmost: Some(parent.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(parent.clone(), main_frame);
    backend_a
        .frames
        .insert(dialog.clone(), rect(100, 100, 420, 180));
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &parent);
    rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    // Simulate macOS moving owned child dialog off-screen alongside its parked parent.
    rt_a.backend.frames.insert(dialog.clone(), offscreen);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_a.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        rt_a.backend.frames[&dialog], offscreen,
        "departing child dialog must not be yanked onto the newly switched-to workspace"
    );

    // Case B: Hiding a Scratchpad window onto an empty workspace while its child dialog holds
    // focus must guard departure so the next cycle does NOT yank the hidden dialog back.
    let sp_win = app_window(3, 30);
    let sp_dialog = app_window(3, 31);
    let mut backend_b = FakeBackend {
        focused: Some(sp_dialog.clone()),
        frontmost: Some(sp_win.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(sp_win.clone(), main_frame);
    backend_b
        .frames
        .insert(sp_dialog.clone(), rect(100, 100, 420, 180));
    let mut rt_b = runtime(backend_b);
    rt_b.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    rt_b.workspaces.stash(sp_win.clone(), Some((900, 700)));
    rt_b.workspaces.show_scratchpad(&sp_win, WorkspaceId::ONE);
    rt_b.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    rt_b.backend.frames.insert(sp_dialog.clone(), offscreen);
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_b.backend.frames[&sp_dialog], offscreen,
        "hiding Scratchpad with focused child dialog must not yank dialog back on next cycle"
    );

    // Case C: Moving a window to an inactive workspace while its unmanaged child dialog holds
    // focus must guard the child dialog so the next cycle does NOT bounce to the target workspace.
    let mv_win = app_window(4, 40);
    let mv_dialog = app_window(4, 41);
    let mut backend_c = FakeBackend {
        focused: Some(mv_dialog.clone()),
        frontmost: Some(mv_win.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_c.frames.insert(mv_win.clone(), main_frame);
    backend_c
        .frames
        .insert(mv_dialog.clone(), rect(100, 100, 420, 180));
    let mut rt_c = runtime(backend_c);
    bind(&mut rt_c, WorkspaceId::ONE, &mv_win);
    rt_c.move_window(mv_win.clone(), WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    rt_c.backend.frames.insert(mv_dialog.clone(), offscreen);
    rt_c.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_c.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "moving parent to inactive ws while child dialog is focused must not bounce back"
    );
    assert_eq!(rt_c.backend.frames[&mv_dialog], offscreen);
}
