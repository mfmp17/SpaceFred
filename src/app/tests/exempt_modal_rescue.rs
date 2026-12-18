//! #894 regression tests for parking-exempt (`stays_on_screen`) consistency, pre-reveal
//! departing-dialog capture across rollbacks and incoming dialogs, and `move_app` partial-failure
//! child-dialog focus handoff.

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

fn make_exempt(rt: &mut WorkspaceRuntime<FakeBackend>, window: &crate::PhysicalWindowId) {
    let now = rt.backend.now();
    assert!(!rt.parked.note_heal(window, now));
    assert!(rt.parked.note_heal(window, now));
    assert!(rt.parked.is_exempt(window));
}

#[test]
fn parking_exempt_window_matches_pinned_across_move_app_and_modal_helpers() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 400, 600);
    let main_frame_right = rect(550, 20, 400, 600);
    let dlg_over_exempt = rect(100, 200, 300, 180);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Directly focused parking-exempt window moved via `move_app` to inactive ws 2 stays
    // on screen -> must NOT steal focus onto `other_ws1`!
    let exempt_win = app_window(2, 20);
    let other_ws1 = window(10);
    let mut backend_a = FakeBackend {
        focused: Some(exempt_win.clone()),
        frontmost: Some(exempt_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Exempt",
            &exempt_win,
            &[(exempt_win.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(exempt_win.clone(), main_frame);
    backend_a.frames.insert(other_ws1.clone(), frame(40));
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &exempt_win);
    bind(&mut rt_a, WorkspaceId::ONE, &other_ws1);
    make_exempt(&mut rt_a, &exempt_win);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    rt_a.backend.focused = Some(exempt_win.clone());
    rt_a.backend.frontmost = Some(exempt_win.app.clone());
    rt_a.move_app(
        "com.example.Exempt",
        WorkspaceId::TWO,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(
        rt_a.backend.focused,
        Some(exempt_win.clone()),
        "move_app must not steal focus from directly focused parking-exempt window"
    );

    // Case B: Parking-exempt window owned by INACTIVE ws 2 remains visible on Main:
    // - `has_visible_unhidden_window_of_app_on_display` sees it on Main
    // - `clear_recently_restored_if_hidden` keeps Main alive
    // - `workspace_for_offscreen_modal` stays on active Main ws 1 instead of switching to ws 3
    // - moving a normal sibling `tile_right` on ws 1 does NOT steal `dlg_over_exempt` (nor focus)
    let tile_right = app_window(2, 21);
    let sib_ws3 = app_window(2, 22);
    let dlg = app_window(2, 23);
    let modal = app_window(2, 24);
    rt_a.backend
        .frames
        .insert(tile_right.clone(), main_frame_right);
    rt_a.backend
        .frames
        .insert(sib_ws3.clone(), main_parked_frame(main_frame));
    rt_a.parked.insert(
        sib_ws3.clone(),
        main_frame,
        rt_a.recovery_display(main_frame),
    );
    rt_a.backend.frames.insert(dlg.clone(), dlg_over_exempt);
    rt_a.backend.frames.insert(modal.clone(), offscreen);
    bind(&mut rt_a, WorkspaceId::ONE, &tile_right);
    bind(&mut rt_a, WorkspaceId::THREE, &sib_ws3);
    rt_a.note_restored_app(exempt_win.app.clone(), main_rect);

    assert!(rt_a.has_visible_unhidden_window_of_app_on_display(
        &exempt_win.app,
        Some(&tile_right),
        main_rect,
        &outputs()
    ));
    rt_a.clear_recently_restored_if_hidden(&exempt_win.app, &outputs());
    assert_eq!(
        rt_a.recently_restored_apps
            .get(&exempt_win.app)
            .map(|(r, _)| *r),
        Some(main_rect)
    );
    let visible = rt_a.visible_workspaces(&outputs());
    let snap = rt_a.backend.window_server_frames();
    assert_eq!(
        rt_a.workspace_for_offscreen_modal(&modal, offscreen, &visible, snap.as_ref(), &outputs()),
        Some(WorkspaceId::ONE),
        "parking-exempt window on inactive ws 2 is visible on Main and must keep modal on ws 1"
    );

    rt_a.backend.focused = Some(dlg.clone());
    rt_a.backend.frontmost = Some(exempt_win.app.clone());
    rt_a.move_window(tile_right, WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_a.parked_app_dialogs.get(&dlg.window_id),
        None,
        "moving farther sibling must not steal dialog centered over parking-exempt window"
    );
    assert_eq!(
        rt_a.backend.focused,
        Some(dlg),
        "moving sibling must not steal focus from parking-exempt window's on-screen child dialog"
    );

    // Case C: `move_app` on a parking-exempt window whose on-screen child dialog holds focus must
    // also keep focus on the child dialog when its home moves to inactive ws 2.
    let ex_c = app_window(3, 30);
    let dlg_c = app_window(3, 31);
    let other_c = window(11);
    let mut backend_c = FakeBackend {
        focused: Some(dlg_c.clone()),
        frontmost: Some(ex_c.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.ExemptC",
            &ex_c,
            &[(ex_c.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_c.frames.insert(ex_c.clone(), main_frame);
    backend_c.frames.insert(dlg_c.clone(), dlg_over_exempt);
    backend_c.frames.insert(other_c.clone(), frame(40));
    let mut rt_c = runtime(backend_c);
    bind(&mut rt_c, WorkspaceId::ONE, &ex_c);
    bind(&mut rt_c, WorkspaceId::ONE, &other_c);
    make_exempt(&mut rt_c, &ex_c);
    rt_c.cycle(outputs(), &cancelled).unwrap();
    rt_c.backend.focused = Some(dlg_c.clone());
    rt_c.backend.frontmost = Some(ex_c.app.clone());
    rt_c.move_app(
        "com.example.ExemptC",
        WorkspaceId::TWO,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(
        rt_c.backend.focused,
        Some(dlg_c),
        "move_app must not steal focus from parking-exempt window's visible child dialog"
    );
}

#[test]
fn switch_rollback_preserves_incoming_parked_app_dialogs_and_ignores_revealed_incoming_dialogs() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let on_screen_dlg = rect(200, 200, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A (rollback preserves incoming `parked_app_dialogs`):
    // Switching 1 -> 2 reveals `incoming_ws2` (whose `dlg_ws2` is in `parked_app_dialogs`), then
    // `blocker_ws1` refuses parking so `switch_impl` rolls back. Because
    // `capture_departing_app_dialogs` ran BEFORE `restore_incoming`, `dlg_ws2 -> incoming_ws2`
    // MUST still be intact in `parked_app_dialogs` after rollback!
    let blocker_ws1 = app_window(9, 90);
    let incoming_ws2 = app_window(2, 20);
    let dlg_ws2 = app_window(2, 21);
    let mut backend_a = FakeBackend::default();
    backend_a
        .frames
        .insert(blocker_ws1.clone(), rect(50, 20, 300, 300));
    backend_a
        .frames
        .insert(incoming_ws2.clone(), main_parked_frame(main_frame));
    backend_a.frames.insert(dlg_ws2.clone(), offscreen);
    backend_a.refuses_parking.insert(blocker_ws1.clone());
    let mut rt_a = runtime_with_parked(backend_a, [(incoming_ws2.clone(), main_frame)]);
    bind(&mut rt_a, WorkspaceId::ONE, &blocker_ws1);
    bind(&mut rt_a, WorkspaceId::TWO, &incoming_ws2);
    rt_a.parked_app_dialogs
        .insert(dlg_ws2.window_id, incoming_ws2.clone());

    assert!(
        rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
            .is_err()
    );
    assert_eq!(
        rt_a.parked_app_dialogs.get(&dlg_ws2.window_id),
        Some(&incoming_ws2),
        "rolled-back switch must not erase incoming window's parked_app_dialogs entry"
    );

    // Case B (incoming dialog carried on-screen during reveal is NOT attributed to outgoing):
    // App 3 has `out_ws1` (ws 1, no dialog) and `in_ws2` (parked on ws 2, restoring `in_ws2`
    // carries `in_dlg` onto Main at `on_screen_dlg`). Switching 1 -> 2 succeeds, and `in_dlg`
    // MUST NOT be falsely recorded under `out_ws1`!
    let out_ws1 = app_window(3, 30);
    let in_ws2 = app_window(3, 31);
    let in_dlg = app_window(3, 32);
    let mut backend_b = FakeBackend::default();
    backend_b.frames.insert(out_ws1.clone(), main_frame);
    backend_b
        .frames
        .insert(in_ws2.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(in_dlg.clone(), offscreen);
    backend_b
        .coupled_position
        .insert(in_ws2.clone(), (in_dlg.clone(), on_screen_dlg));
    let mut rt_b = runtime_with_parked(backend_b, [(in_ws2.clone(), main_frame)]);
    bind(&mut rt_b, WorkspaceId::ONE, &out_ws1);
    bind(&mut rt_b, WorkspaceId::TWO, &in_ws2);
    rt_b.parked_app_dialogs
        .insert(in_dlg.window_id, in_ws2.clone());

    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.parked_app_dialogs.get(&in_dlg.window_id),
        None,
        "incoming dialog carried on-screen during reveal must not be bound to outgoing sibling"
    );
}

#[test]
fn move_app_partial_failure_hands_off_child_dialog_for_both_moved_offscreen_and_emptied_source() {
    let main_frame = rect(50, 20, 400, 600);
    let main_frame_2 = rect(500, 20, 450, 600);
    let sec_frame = rect(1050, 20, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Branch 1 (`moved_off_screen` with `refused.is_some()` on SAME workspace):
    // `app_a1` parks onto inactive ws 2 (dragging focused `dlg_a` off-screen via coupled_position),
    // then `app_a2` on ws 1 refuses parking -> `move_app` returns `Err`, AND hands focus off
    // `dlg_a` onto remaining visible `app_a2` on ws 1 (#688)!
    let app_a1 = app_window(2, 20);
    let app_a2 = app_window(2, 21);
    let dlg_a = app_window(2, 22);
    let mut backend_a = FakeBackend {
        focused: Some(dlg_a.clone()),
        frontmost: Some(app_a1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.AppA",
            &app_a1,
            &[(app_a1.clone(), main_frame), (app_a2.clone(), main_frame_2)],
        )),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(app_a1.clone(), main_frame);
    backend_a.frames.insert(app_a2.clone(), main_frame_2);
    backend_a
        .frames
        .insert(dlg_a.clone(), rect(100, 100, 300, 160));
    backend_a
        .coupled_position
        .insert(app_a1.clone(), (dlg_a.clone(), offscreen));
    backend_a.refuses_parking.insert(app_a2.clone());
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &app_a1);
    bind(&mut rt_a, WorkspaceId::ONE, &app_a2);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    rt_a.backend.focused = Some(dlg_a.clone());
    rt_a.backend.frontmost = Some(app_a1.app.clone());
    assert!(
        rt_a.move_app("com.example.AppA", WorkspaceId::TWO, outputs(), &cancelled)
            .is_err()
    );
    assert_eq!(
        rt_a.backend.focused,
        Some(app_a2),
        "partial-failure move_app must hand focus off off-screen child dialog to remaining app_a2"
    );

    // Branch 2 (`source_emptied_of_app && !on_screen_sibling_display` with `refused.is_some()` on
    // ANOTHER display): `main_win` on ws 1 parks (while `dlg_b` lags on Main), then `sec_win` on
    // Secondary ws 6 refuses parking -> `move_app` returns `Err`, AND Main hands focus to
    // `other_ws1` because ws 1 is emptied of the app and `sec_win` is on Secondary (not Main)!
    let main_win = app_window(3, 30);
    let sec_win = app_window(3, 31);
    let dlg_b = app_window(3, 32);
    let other_ws1 = window(12);
    let mut backend_b = FakeBackend {
        focused: Some(dlg_b.clone()),
        frontmost: Some(main_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.AppB",
            &main_win,
            &[(main_win.clone(), main_frame), (sec_win.clone(), sec_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(main_win.clone(), main_frame);
    backend_b.frames.insert(sec_win.clone(), sec_frame);
    backend_b
        .frames
        .insert(dlg_b.clone(), rect(100, 100, 300, 160));
    backend_b.frames.insert(other_ws1.clone(), frame(40));
    backend_b.refuses_parking.insert(sec_win.clone());
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &main_win);
    bind(&mut rt_b, WorkspaceId::ONE, &other_ws1);
    bind(&mut rt_b, WorkspaceId::SIX, &sec_win);
    rt_b.cycle(outputs(), &cancelled).unwrap();
    rt_b.backend.focused = Some(dlg_b.clone());
    rt_b.backend.frontmost = Some(main_win.app.clone());
    assert!(
        rt_b.move_app("com.example.AppB", WorkspaceId::TWO, outputs(), &cancelled)
            .is_err()
    );
    assert_eq!(
        rt_b.backend.focused,
        Some(other_ws1),
        "partial-failure move_app must hand focus to other_ws1 when Main empties before Secondary refuses"
    );
}

#[test]
fn parking_exempt_window_never_triggers_focus_follow_or_nearest_parked_switch() {
    let main_frame = rect(50, 20, 400, 600);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    let exempt_win = app_window(5, 50);
    let other_ws1 = window(15);
    let modal = app_window(5, 51);
    let mut backend = FakeBackend {
        focused: Some(exempt_win.clone()),
        frontmost: Some(exempt_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.ExemptFollow",
            &exempt_win,
            &[(exempt_win.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(exempt_win.clone(), main_frame);
    backend.frames.insert(other_ws1.clone(), frame(40));
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &exempt_win);
    bind(&mut rt, WorkspaceId::ONE, &other_ws1);
    make_exempt(&mut rt, &exempt_win);
    rt.cycle(outputs(), &cancelled).unwrap();
    rt.backend.focused = Some(exempt_win.clone());
    rt.backend.frontmost = Some(exempt_win.app.clone());
    rt.move_app(
        "com.example.ExemptFollow",
        WorkspaceId::TWO,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(rt.backend.focused, Some(exempt_win.clone()));

    // Next cycle with direct focus on `exempt_win` (owned by inactive ws 2) must stay on ws 1.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "focusing a parking-exempt window on inactive ws 2 must not passive-switch Main to ws 2"
    );

    // Next cycle with `focused = None, frontmost = Some(exempt_win.app)` must also stay on ws 1.
    rt.backend.focused = None;
    rt.backend.frontmost = Some(exempt_win.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "frontmost app whose sole live window is parking-exempt must not passive-switch to ws 2"
    );

    // `nearest_parked_workspace_for_modal` must return `None` when the app's sole live window is
    // parking-exempt on inactive ws 2 (matching an identical pinned float).
    rt.backend.frames.insert(modal.clone(), offscreen);
    let snap = rt.backend.window_server_frames();
    assert_eq!(
        rt.nearest_parked_workspace_for_modal(&exempt_win.app, offscreen, snap.as_ref()),
        None,
        "sole parking-exempt window on inactive ws 2 must not be returned by nearest_parked_workspace_for_modal"
    );
}

#[test]
fn scratchpad_shown_on_departed_workspace_survives_prune_and_lagging_sync_does_not_steal_incoming_dialog()
 {
    let main_frame = rect(50, 20, 900, 700);
    let sp_frame = rect(250, 150, 500, 400);
    let dlg_sp_frame = rect(350, 260, 300, 180);
    let in_dlg_frame = rect(300, 220, 320, 160);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has `sp_win` shown on ws 1 with `dlg_sp`, plus `in_ws2` parked on ws 2 whose restore
    // carries `in_dlg` on-screen onto Main.
    let sp_win = app_window(2, 20);
    let dlg_sp = app_window(2, 21);
    let in_ws2 = app_window(2, 22);
    let in_dlg = app_window(2, 23);
    let mut backend = FakeBackend {
        observation: Some(observation_for_windows(
            "com.example.App",
            &in_ws2,
            &[(in_ws2.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(sp_win.clone(), sp_frame);
    backend.frames.insert(dlg_sp.clone(), dlg_sp_frame);
    backend
        .frames
        .insert(in_ws2.clone(), main_parked_frame(main_frame));
    backend.frames.insert(in_dlg.clone(), offscreen);
    backend
        .coupled_position
        .insert(in_ws2.clone(), (in_dlg.clone(), in_dlg_frame));
    let mut rt = runtime_with_parked(backend, [(in_ws2.clone(), main_frame)]);
    rt.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    rt.workspaces.stash(sp_win.clone(), Some((500, 400)));
    rt.workspaces.show_scratchpad(&sp_win, WorkspaceId::ONE);
    bind(&mut rt, WorkspaceId::TWO, &in_ws2);

    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(dlg_sp.clone(), offscreen);
    assert_eq!(
        rt.parked_app_dialogs.get(&dlg_sp.window_id),
        Some(&sp_win),
        "sp_win's departing dialog must be attributed to sp_win after switch"
    );

    // `prune_recently_restored_apps()` (calls `prune_parked_app_dialogs(None)`) MUST preserve
    // `dlg_sp -> sp_win` while `sp_win` is parked with `shown_on == Some(ONE)` before sync!
    rt.prune_recently_restored_apps();
    assert_eq!(
        rt.parked_app_dialogs.get(&dlg_sp.window_id),
        Some(&sp_win),
        "prune_parked_app_dialogs(None) must retain parked Scratchpad window's dialog attribution"
    );

    // Next `cycle()` with `shown_on == Some(ONE)` on active `TWO` also preserves `dlg_sp -> sp_win`.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.parked_app_dialogs.get(&dlg_sp.window_id),
        Some(&sp_win),
        "cycle must retain parked Scratchpad window's dialog attribution on departed workspace"
    );

    // Even when `window_server_frame(&sp_win)` lags on-screen (`already_hidden == false`),
    // `sync_scratchpad` must use `park_window_without_dialog_capture` and MUST NOT attribute the
    // newly revealed incoming `in_dlg` to `sp_win`!
    rt.backend.server_frames.insert(sp_win.clone(), sp_frame);
    rt.backend.frozen_server_frames = true;
    rt.sync_scratchpad(&outputs());
    assert_eq!(
        rt.parked_app_dialogs.get(&in_dlg.window_id),
        None,
        "lagging sync_scratchpad must not attribute newly revealed incoming dialog to departing sp_win"
    );
}

#[test]
fn move_workspace_to_display_rollback_preserves_restoring_dialogs_and_ignores_relocated_dialogs() {
    let main_frame = rect(50, 20, 900, 700);
    let sec_frame = rect(1050, 20, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A (Phase 3 rollback with `source_incoming` in `ParkPhase::Restoring` while its app
    // refuses re-parking): moving ws 1 (Main) -> Secondary reveals ws 2 (`src_in`, whose `dlg_src`
    // is in `parked_app_dialogs`, CG lagging so it stays `Restoring`). Then `displaced_blocker` on
    // Secondary ws 6 refuses parking -> `rollback_move_workspace` must issue `park_from_recovery`
    // + `park_issued` (leaving `Restoring`), preserving `dlg_src -> src_in`!
    let moved_w = app_window(1, 10);
    let src_in = app_window(2, 20);
    let dlg_src = app_window(2, 21);
    let displaced_blocker = app_window(9, 90);
    let mut backend_a = FakeBackend::default();
    backend_a.frames.insert(moved_w.clone(), main_frame);
    let parked_src_in = main_parked_frame(main_frame);
    backend_a.frames.insert(src_in.clone(), parked_src_in);
    backend_a
        .server_frames
        .insert(src_in.clone(), parked_src_in);
    backend_a.frozen_server_frames = true;
    backend_a.frames.insert(dlg_src.clone(), offscreen);
    backend_a
        .frames
        .insert(displaced_blocker.clone(), sec_frame);
    backend_a.refuses_parking.insert(src_in.clone());
    backend_a.refuses_parking.insert(displaced_blocker.clone());
    let mut rt_a = runtime_with_parked(backend_a, [(src_in.clone(), main_frame)]);
    bind(&mut rt_a, WorkspaceId::ONE, &moved_w);
    bind(&mut rt_a, WorkspaceId::TWO, &src_in);
    bind(&mut rt_a, WorkspaceId::SIX, &displaced_blocker);
    rt_a.parked_app_dialogs
        .insert(dlg_src.window_id, src_in.clone());

    rt_a.backend.focused = Some(moved_w.clone());
    rt_a.backend.frontmost = Some(moved_w.app.clone());
    assert!(
        rt_a.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
            .is_err()
    );
    assert!(
        !rt_a.parked.is_restoring(&src_in),
        "rollback_move_workspace must transition rolled-back source_incoming out of Restoring via park_issued"
    );
    rt_a.prune_parked_app_dialogs(Some(&outputs()));
    assert_eq!(
        rt_a.parked_app_dialogs.get(&dlg_src.window_id),
        Some(&src_in),
        "rollback_move_workspace must preserve source_incoming's parked_app_dialogs entry"
    );

    // Case B (relocated `moved_ws` child dialog arriving on Secondary is NOT attributed to
    // `displaced_outgoing` on Secondary): App 3 has `moved_float` (ws 1, Main, whose relocation
    // moves `moved_dlg` onto Secondary) and `displaced_sec` (ws 6, Secondary, no dialog).
    let moved_float = app_window(3, 30);
    let moved_dlg = app_window(3, 31);
    let displaced_sec = app_window(3, 32);
    let mut backend_b = FakeBackend::default();
    backend_b.frames.insert(moved_float.clone(), main_frame);
    backend_b
        .frames
        .insert(moved_dlg.clone(), rect(150, 150, 320, 160));
    backend_b.frames.insert(displaced_sec.clone(), sec_frame);
    let mut rt_b = runtime(backend_b);
    rt_b.workspaces.float(
        moved_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    bind(&mut rt_b, WorkspaceId::SIX, &displaced_sec);
    // Simulate `moved_float` carrying `moved_dlg` onto Secondary when relocated in Phase 2.
    rt_b.backend.focused = Some(moved_float.clone());
    rt_b.backend.frontmost = Some(moved_float.app.clone());
    rt_b.backend
        .coupled_position
        .insert(moved_float, (moved_dlg.clone(), rect(1150, 120, 320, 160)));

    rt_b.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.parked_app_dialogs.get(&moved_dlg.window_id),
        None,
        "moved_ws dialog relocated onto Secondary must not be attributed to displaced_outgoing"
    );
}

#[test]
fn move_workspace_phase3_rollback_preserves_displaced_recently_restored_apps() {
    let main_rect = outputs().main().frame;
    let sec_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 900, 700);
    let sec_frame = rect(1050, 20, 700, 500);
    let cancelled = AtomicBool::new(false);

    // `disp_solo` (sole window of App 2, recently restored on Secondary) AND `disp_multi` (App 3,
    // recently restored on Secondary with a visible sibling `sib_main` on Main) both park in
    // Phase 3 before `blocker` refuses parking. Rollback must leave App 2 in
    // `recently_restored_apps` on Secondary AND keep App 3 targeting Secondary (not retargeted to
    // Main!).
    let moved_w = app_window(1, 10);
    let disp_solo = app_window(2, 20);
    let disp_multi = app_window(3, 30);
    let sib_main = app_window(3, 31);
    let blocker = app_window(9, 90);
    let mut backend = FakeBackend {
        focused: Some(moved_w.clone()),
        frontmost: Some(moved_w.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(moved_w.clone(), main_frame);
    backend.frames.insert(sib_main.clone(), main_frame);
    backend.frames.insert(disp_solo.clone(), sec_frame);
    backend.frames.insert(disp_multi.clone(), sec_frame);
    backend.frames.insert(blocker.clone(), sec_frame);
    backend.refuses_parking.insert(blocker.clone());
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &moved_w);
    bind(&mut rt, WorkspaceId::ONE, &sib_main);
    bind(&mut rt, WorkspaceId::SIX, &disp_solo);
    bind(&mut rt, WorkspaceId::SIX, &disp_multi);
    bind(&mut rt, WorkspaceId::SIX, &blocker);
    rt.note_restored_app(disp_solo.app.clone(), sec_rect);
    rt.note_restored_app(disp_multi.app.clone(), sec_rect);
    let _ = main_rect;

    assert!(
        rt.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
            .is_err()
    );
    assert_eq!(
        rt.recently_restored_apps
            .get(&disp_solo.app)
            .map(|(r, _)| *r),
        Some(sec_rect),
        "Phase 3 rollback must not erase displaced app's recently_restored_apps entry"
    );
    assert_eq!(
        rt.recently_restored_apps
            .get(&disp_multi.app)
            .map(|(r, _)| *r),
        Some(sec_rect),
        "Phase 3 rollback must not retarget displaced app's recently_restored_apps to Main"
    );
}

#[test]
fn explicit_switch_rollback_and_long_transient_failure_keep_retrying_focused_modal_rescue() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Explicit `switch` to ws 2 fails to restore `incoming_ws2` (app 2 temporarily unanswering)
    // while `dlg` (focused off-screen modal of app 2) holds focus. `rescue_blocking_modals` fails
    // transiently (`unanswering`), so it MUST set `failed_follow_at = Some(...)` so later cycles
    // keep retrying — even past the 3s `FAILED_FOLLOW_RETRY_WINDOW` while app 2 stays slow!
    let incoming_ws2 = app_window(2, 20);
    let dlg = app_window(2, 21);
    let mut backend = FakeBackend {
        focused: Some(dlg.clone()),
        frontmost: Some(incoming_ws2.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(incoming_ws2.clone(), main_parked_frame(main_frame));
    backend.frames.insert(dlg.clone(), offscreen);
    backend.unanswering.insert(incoming_ws2.app.clone());
    let mut rt = runtime_with_parked(backend, [(incoming_ws2.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::TWO, &incoming_ws2);

    assert!(rt.switch(WorkspaceId::TWO, outputs(), &cancelled).is_err());
    assert!(
        rt.focus.modal_rescue_pending(),
        "transient rescue_blocking_modals failure on explicit switch rollback must arm modal_rescue_pending"
    );

    // Advance 2s twice (4s total > 3s FAILED_FOLLOW_RETRY_WINDOW) while app 2 stays unanswering;
    // `modal_rescue_pending` stays armed across cycles so focus is never stranded!
    rt.backend.advance(Duration::from_secs(2));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.focus.modal_rescue_pending());
    rt.backend.advance(Duration::from_secs(2));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.focus.modal_rescue_pending());

    // App 2 recovers: next cycle rescues `dlg` onto Main in place (without looping switch!).
    rt.backend.unanswering.remove(&incoming_ws2.app);
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        main_rect.contains_center(rt.backend.frames[&dlg]),
        "focused off-screen modal must rescue once app recovers after explicit rollback + >3s hang"
    );
}

#[test]
fn switch_for_offscreen_modal_does_not_focus_dialog_that_landed_on_other_display() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let landed_on_sec = rect(1150, 120, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has `in_ws2` on Main ws 2 plus `entry_ws2` (App 8) on Main ws 2. When
    // `switch_for_offscreen_modal` reveals `in_ws2`, `dlg` moves onto SECONDARY (`landed_on_sec`)
    // instead of Main. `rescue_single_offscreen_dialog` must return `(false, 0)` (no off-screen
    // rescue occurred), and `preserve_rescued_dialog_focus` must reject `dlg` because it is on
    // Secondary (not Main's `target_output`), focusing Main's workspace window instead!
    let in_ws2 = app_window(2, 20);
    let dlg = app_window(2, 21);
    let entry_ws2 = app_window(8, 80);
    let mut backend = FakeBackend {
        focused: Some(dlg.clone()),
        frontmost: Some(in_ws2.app.clone()),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(in_ws2.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(entry_ws2.clone(), main_parked_frame(main_frame));
    backend.frames.insert(dlg.clone(), offscreen);
    backend
        .coupled_position
        .insert(in_ws2.clone(), (dlg.clone(), landed_on_sec));
    let mut rt = runtime_with_parked(
        backend,
        [
            (in_ws2.clone(), main_frame),
            (entry_ws2.clone(), main_frame),
        ],
    );
    bind(&mut rt, WorkspaceId::TWO, &entry_ws2);
    bind(&mut rt, WorkspaceId::TWO, &in_ws2);
    rt.workspaces.remember_focus(WorkspaceId::TWO, &entry_ws2);

    rt.switch_for_offscreen_modal(WorkspaceId::TWO, outputs(), &cancelled, dlg.clone())
        .unwrap();
    assert_ne!(
        rt.backend.focused,
        Some(dlg),
        "dialog that arrived on Secondary during Main switch must not steal focus via confirmed rescue"
    );
    assert_eq!(rt.backend.focused, Some(entry_ws2));
}

#[test]
fn returning_from_empty_workspace_clears_stale_departure_guard_and_rescues_modal() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let dialog_frame = rect(150, 150, 420, 180);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Switch ws 1 -> empty ws 2 (`dialog_1` stays reported focused -> enters DepartureGuard),
    // then explicitly switch back ws 2 -> ws 1 (`focus_outcome = Some(false)` simulating modal
    // blocking parent focus on `win_1`). `dialog_1` MUST be rescued onto Main and NOT stranded in
    // DepartureGuard!
    let win_1 = app_window(2, 20);
    let dialog_1 = app_window(2, 21);
    let mut backend_a = FakeBackend {
        focused: Some(dialog_1.clone()),
        frontmost: Some(win_1.app.clone()),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(win_1.clone(), main_frame);
    backend_a.frames.insert(dialog_1.clone(), dialog_frame);
    backend_a
        .coupled_position
        .insert(win_1.clone(), (dialog_1.clone(), offscreen));
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &win_1);

    rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(rt_a.backend.frames[&dialog_1], offscreen);
    assert!(
        rt_a.focus
            .guards_departing_window(rt_a.backend.now(), &dialog_1)
    );

    rt_a.backend.focus_outcome = Some(false);
    rt_a.switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    assert!(
        main_rect.contains_center(rt_a.backend.frames[&dialog_1]),
        "switching back from empty workspace must clear stale DepartureGuard and rescue dialog_1"
    );
    assert!(
        !rt_a
            .focus
            .guards_departing_window(rt_a.backend.now(), &dialog_1),
        "returning modal must not be re-armed into DepartureGuard when parent focus fails"
    );

    // Case B: `move_window` pulling parked `win_b` onto now-active empty ws 2 rescues guarded `dlg_b`.
    let win_b = app_window(3, 30);
    let dlg_b = app_window(3, 31);
    let mut backend_b = FakeBackend {
        focused: Some(dlg_b.clone()),
        frontmost: Some(win_b.app.clone()),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(win_b.clone(), main_frame);
    backend_b.frames.insert(dlg_b.clone(), dialog_frame);
    backend_b
        .coupled_position
        .insert(win_b.clone(), (dlg_b.clone(), offscreen));
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &win_b);
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(
        rt_b.focus
            .guards_departing_window(rt_b.backend.now(), &dlg_b)
    );
    rt_b.move_window(win_b, WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(
        main_rect.contains_center(rt_b.backend.frames[&dlg_b]),
        "move_window onto active empty workspace must rescue guarded child dialog"
    );

    // Case C: `move_workspace_to_display` moving active empty ws 2 to Secondary reveals ws 1 as
    // `source_replacement` and must rescue guarded `dlg_c` onto Main.
    let win_c = app_window(4, 40);
    let dlg_c = app_window(4, 41);
    let mut backend_c = FakeBackend {
        focused: Some(dlg_c.clone()),
        frontmost: Some(win_c.app.clone()),
        ..FakeBackend::default()
    };
    backend_c.frames.insert(win_c.clone(), main_frame);
    backend_c.frames.insert(dlg_c.clone(), dialog_frame);
    backend_c
        .coupled_position
        .insert(win_c.clone(), (dlg_c.clone(), offscreen));
    let mut rt_c = runtime(backend_c);
    bind(&mut rt_c, WorkspaceId::ONE, &win_c);
    rt_c.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    rt_c.move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert!(
        main_rect.contains_center(rt_c.backend.frames[&dlg_c]),
        "move_workspace_to_display revealing source_replacement must rescue guarded child dialog"
    );
}

#[test]
fn rescue_blocking_modals_retries_own_parked_dialog_without_yanking_unrelated_sibling_dialog() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Direction 1 (false negative fixed): `win_ws1` + `dlg_ws1` (`parked_app_dialogs[dlg_ws1] == win_ws1`)
    // left in DepartureGuard after switching to empty ws 2. Explicit `switch(ONE)` fails while app 2
    // is unanswering -> `rescue_blocking_modals` MUST arm `follow_failed` even though `dlg_ws1` is
    // in `parked_app_dialogs` (mapped to `win_ws1`, which is in `eligible_windows`!), so once app 2
    // recovers the next cycle rescues `dlg_ws1`!
    let win_ws1 = app_window(2, 20);
    let dlg_ws1 = app_window(2, 21);
    let mut backend_a = FakeBackend {
        focused: Some(dlg_ws1.clone()),
        frontmost: Some(win_ws1.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_a
        .frames
        .insert(win_ws1.clone(), main_parked_frame(main_frame));
    backend_a.frames.insert(dlg_ws1.clone(), offscreen);
    backend_a.unanswering.insert(win_ws1.app.clone());
    let mut rt_a = runtime_with_parked(backend_a, [(win_ws1.clone(), main_frame)]);
    bind(&mut rt_a, WorkspaceId::ONE, &win_ws1);
    rt_a.workspaces.switch_on(
        &outputs().main().id,
        WorkspaceId::TWO,
        Some(WorkspaceId::ONE),
    );
    rt_a.parked_app_dialogs
        .insert(dlg_ws1.window_id, win_ws1.clone());
    rt_a.guard_departure(Some(dlg_ws1.clone()), Some(win_ws1.app.clone()));

    assert!(
        rt_a.switch(WorkspaceId::ONE, outputs(), &cancelled)
            .is_err()
    );
    assert!(
        rt_a.focus.modal_rescue_pending(),
        "rollback on win_ws1 must arm modal_rescue_pending for win_ws1's own parked_app_dialogs modal"
    );
    rt_a.backend.unanswering.remove(&win_ws1.app);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    assert!(
        main_rect.contains_center(rt_a.backend.frames[&dlg_ws1]),
        "win_ws1's own modal must rescue once app recovers"
    );

    // Direction 2 (false positive fixed): multi-window App 3 has `sib_ws1` (parked on ws 1, owning
    // `dlg_sib_ws1`) AND `win_ws2` (parked on ws 2, refuses restore). Switching from ws 3 -> ws 2
    // fails and rolls back -> `rescue_blocking_modals(&[win_ws2], ...)` must NOT yank ws 1's
    // `dlg_sib_ws1` onto screen!
    let sib_ws1 = app_window(3, 30);
    let dlg_sib_ws1 = app_window(3, 31);
    let win_ws2 = app_window(3, 32);
    let mut backend_b = FakeBackend::default();
    backend_b
        .frames
        .insert(sib_ws1.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(dlg_sib_ws1.clone(), offscreen);
    backend_b
        .frames
        .insert(win_ws2.clone(), main_parked_frame(main_frame));
    backend_b.refuses_position = Some(|target| target.width == 900);
    let mut rt_b = runtime_with_parked(
        backend_b,
        [(sib_ws1.clone(), main_frame), (win_ws2.clone(), main_frame)],
    );
    bind(&mut rt_b, WorkspaceId::ONE, &sib_ws1);
    bind(&mut rt_b, WorkspaceId::TWO, &win_ws2);
    rt_b.workspaces.switch_on(
        &outputs().main().id,
        WorkspaceId::THREE,
        Some(WorkspaceId::ONE),
    );
    rt_b.parked_app_dialogs
        .insert(dlg_sib_ws1.window_id, sib_ws1);

    assert!(
        rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
            .is_err()
    );
    assert_eq!(
        rt_b.backend.frames[&dlg_sib_ws1], offscreen,
        "failed switch to ws 2 must NOT yank unrelated ws 1 sibling's parked_app_dialogs modal"
    );
}

#[test]
fn unresolved_title_ignore_rule_promotes_to_modal_rescue_pending_without_refreshing_failed_follow()
{
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);
    let parent = app_window(4, 40);
    let dlg = app_window(4, 41);
    let mut backend = FakeBackend {
        focused: Some(dlg.clone()),
        frontmost: Some(dlg.app.clone()),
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
    backend.frames.insert(dlg.clone(), offscreen);
    backend
        .rule_probes
        .insert(dlg.window_id, ("com.example.App", None, false));
    let mut rt = runtime_with_parked(backend, [(parent.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::TWO, &parent);
    rt.config = Config::parse(
        "version = 1\n[[rules]]\nbundle_id = \"com.example.App\"\ntitle = \"Find\"\naction = \"ignore\"\n",
    )
    .unwrap();
    let t0 = rt.backend.now();
    rt.guard_departure(Some(dlg.clone()), Some(dlg.app.clone()));
    rt.focus.follow_failed(t0);
    rt.backend.advance(Duration::from_secs(1));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.focus.failed_follow_at(), Some(t0));
    assert!(rt.focus.modal_rescue_pending());
    rt.backend.advance(Duration::from_secs(4));
    rt.backend
        .rule_probes
        .insert(dlg.window_id, ("com.example.App", Some("Save"), true));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.focus.failed_follow_at().is_none());
    assert!(main_rect.contains_center(rt.backend.frames[&dlg]));
}
