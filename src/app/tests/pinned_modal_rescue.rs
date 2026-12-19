//! #894 regression tests for active-home cross-display pinned floats, `stays_on_screen` /
//! departing Scratchpad sibling attribution, settled on-screen pruning, and pinned `live_incoming`
//! filtering.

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
fn active_home_cross_display_dragged_pinned_float_resolves_actual_display_across_all_helpers() {
    let main_rect = outputs().main().frame;
    let sec_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 600, 500);
    let dragged_on_sec = rect(1150, 80, 500, 400);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Pinned float whose home workspace is ACTIVE WorkspaceId::ONE (Main), dragged onto Secondary.
    // App 2 also has an unpinned tile `tile_main` on ws 1 (Main) and a parked sibling on ws 3.
    let pinned_dragged = app_window(2, 20);
    let tile_main = app_window(2, 21);
    let dlg_main = app_window(2, 22);
    let sib_ws3 = app_window(2, 23);
    let mut backend = FakeBackend {
        focused: Some(dlg_main.clone()),
        frontmost: Some(pinned_dragged.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(pinned_dragged.clone(), dragged_on_sec);
    backend.frames.insert(tile_main.clone(), main_frame);
    backend
        .frames
        .insert(dlg_main.clone(), rect(200, 150, 300, 160));
    backend
        .frames
        .insert(sib_ws3.clone(), main_parked_frame(main_frame));
    let mut rt = runtime_with_parked(backend, [(sib_ws3.clone(), main_frame)]);
    rt.workspaces.float(
        pinned_dragged.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt.workspaces.pin(pinned_dragged.clone());
    bind(&mut rt, WorkspaceId::ONE, &tile_main);
    bind(&mut rt, WorkspaceId::THREE, &sib_ws3);

    // 1. Moving `tile_main` off Main to inactive ws 2: `pinned_dragged` is on Secondary (NOT Main),
    //    so `nearest_staying_sibling_dist` must NOT treat it as a staying sibling on Main, and
    //    `dlg_main` MUST be attributed to `tile_main`.
    rt.move_window(tile_main.clone(), WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt.parked_app_dialogs.get(&dlg_main.window_id),
        Some(&tile_main),
        "Secondary-resident pinned float with active home ws 1 must not block Main dialog attribution"
    );

    // 2. `has_visible_unhidden_window_of_app_on_display` sees app 2 on Secondary, NOT on Main.
    assert!(rt.has_visible_unhidden_window_of_app_on_display(
        &pinned_dragged.app,
        None,
        sec_rect,
        &outputs()
    ));
    assert!(!rt.has_visible_unhidden_window_of_app_on_display(
        &pinned_dragged.app,
        None,
        main_rect,
        &outputs()
    ));

    // 3. `clear_recently_restored_if_hidden` retargets Main -> Secondary (does not keep Main!).
    rt.note_restored_app(pinned_dragged.app.clone(), main_rect);
    rt.clear_recently_restored_if_hidden(&pinned_dragged.app, &outputs());
    assert_eq!(
        rt.recently_restored_apps
            .get(&pinned_dragged.app)
            .map(|(r, _)| *r),
        Some(sec_rect),
        "retarget must move Main -> Secondary even though pinned float's home is active ws 1"
    );

    // 4. `workspace_for_offscreen_modal` must NOT match Main's active ws 1 even if
    //    `recently_restored_apps` still points at Main; instead it resolves to parked sibling ws 2.
    let fresh_modal = app_window(2, 24);
    rt.backend.frames.insert(fresh_modal.clone(), offscreen);
    rt.note_restored_app(pinned_dragged.app.clone(), main_rect);
    let visible = rt.visible_workspaces(&outputs());
    let snap = rt.backend.window_server_frames();
    assert_eq!(
        rt.workspace_for_offscreen_modal(
            &fresh_modal,
            offscreen,
            &visible,
            snap.as_ref(),
            &outputs()
        ),
        Some(WorkspaceId::TWO),
        "active-home pinned float dragged to Secondary must not match Main's active ws 1 in workspace_for_offscreen_modal"
    );
}

#[test]
fn stays_on_screen_outgoing_departing_scratchpad_and_settled_dialog_pruning() {
    let main_frame_left = rect(50, 20, 400, 600);
    let main_frame_right = rect(550, 20, 400, 600);
    let centered_dialog = rect(350, 260, 300, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Pinned float (stays_on_screen) on ws 1 right under `dlg_pinned` + tile on ws 1
    // farther away. Switching 1 -> 2 must NOT steal `dlg_pinned` onto the parking tile!
    let pinned = app_window(2, 20);
    let tile_far = app_window(2, 21);
    let dlg_pinned = app_window(2, 22);
    let mut backend_a = FakeBackend::default();
    backend_a.frames.insert(pinned.clone(), main_frame_left);
    backend_a.frames.insert(tile_far.clone(), main_frame_right);
    backend_a
        .frames
        .insert(dlg_pinned.clone(), rect(100, 200, 300, 180));
    let mut rt_a = runtime(backend_a);
    rt_a.workspaces.float(
        pinned.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_a.workspaces.pin(pinned.clone());
    bind(&mut rt_a, WorkspaceId::ONE, &tile_far);
    rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_a.parked_app_dialogs.get(&dlg_pinned.window_id),
        None,
        "stays_on_screen pinned float in outgoing must remain a staying sibling and keep its dialog"
    );

    // Case B: Summoned Scratchpad window centered on ws 1 alongside `tile_left` on ws 1.
    // Switching 1 -> 2 departs ws 1: `dlg_over_left` binds to closer `tile_left`, and
    // `dlg_center` binds to `sp_win` (neither is blocked by the other as a staying sibling).
    let sp_win = app_window(3, 30);
    let tile_left = app_window(3, 31);
    let dlg_over_left = app_window(3, 32);
    let dlg_center = app_window(3, 33);
    let mut backend_b = FakeBackend::default();
    backend_b
        .frames
        .insert(sp_win.clone(), rect(250, 150, 500, 400));
    backend_b.frames.insert(tile_left.clone(), main_frame_left);
    backend_b
        .frames
        .insert(dlg_over_left.clone(), rect(100, 200, 300, 180));
    backend_b.frames.insert(dlg_center.clone(), centered_dialog);
    let mut rt_b = runtime(backend_b);
    rt_b.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    rt_b.workspaces.stash(sp_win.clone(), Some((500, 400)));
    rt_b.workspaces.show_scratchpad(&sp_win, WorkspaceId::ONE);
    bind(&mut rt_b, WorkspaceId::ONE, &tile_left);
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.parked_app_dialogs.get(&dlg_over_left.window_id),
        Some(&tile_left),
        "departing Scratchpad window on previous workspace must not block tile_left dialog attribution"
    );
    assert_eq!(
        rt_b.parked_app_dialogs.get(&dlg_center.window_id),
        Some(&sp_win),
        "centered dialog over departing Scratchpad window attributes to sp_win"
    );

    // Case C: Settled on-screen dialog is pruned past PARK_SETTLE_GRACE in normal cycle AND never
    // blocks re-attribution when a later window parks and actually takes the dialog off-screen.
    let win_1 = app_window(4, 40);
    let win_2 = app_window(4, 41);
    let dlg = app_window(4, 42);
    let mut backend_c = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_c
        .frames
        .insert(win_1.clone(), rect(50, 20, 900, 700));
    backend_c.frames.insert(win_2.clone(), main_frame_right);
    backend_c.frames.insert(dlg.clone(), centered_dialog);
    let mut rt_c = runtime(backend_c);
    bind(&mut rt_c, WorkspaceId::ONE, &win_1);
    bind(&mut rt_c, WorkspaceId::TWO, &win_2);
    rt_c.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(rt_c.parked_app_dialogs.get(&dlg.window_id), Some(&win_1));

    // > PARK_SETTLE_GRACE passes while `dlg` stayed centered on screen -> cycle prunes stale entry
    // and switching ws 2 -> ws 3 attributes `dlg` to `win_2`.
    rt_c.backend.advance(Duration::from_secs(3));
    rt_c.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_c.parked_app_dialogs.get(&dlg.window_id),
        None,
        "settled on-screen dialog must be pruned on cycle once parent settles"
    );
    rt_c.switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_c.parked_app_dialogs.get(&dlg.window_id),
        Some(&win_2),
        "later parking win_2 must be able to claim dlg after stale win_1 settled"
    );
}

#[test]
fn switch_for_offscreen_modal_ignores_pinned_float_in_live_incoming() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let dragged_on_sec = rect(1150, 80, 500, 400);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has:
    // - `pinned_ws2`: pinned float with home ws 2, dragged to Secondary (not revealed on Main)
    // - `gone_parent_ws2`: parked on ws 2 (closed/Gone during reveal)
    // - `focused_modal`: focused off-screen modal triggering switch to ws 2
    // - `unrelated_ws3_modal`: unfocused off-screen modal belonging to parked sibling on ws 3
    // When `gone_parent_ws2` is Gone during switch 1 -> 2, `pinned_ws2` must NOT make
    // `dialog_has_live_parent` true (which would yank `unrelated_ws3_modal` onto Main).
    let pinned_ws2 = app_window(2, 20);
    let gone_parent_ws2 = app_window(2, 21);
    let focused_modal = app_window(2, 22);
    let sib_ws3 = app_window(2, 23);
    let unrelated_ws3_modal = app_window(2, 24);
    let mut backend = FakeBackend {
        focused: Some(focused_modal.clone()),
        frontmost: Some(pinned_ws2.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend.frames.insert(pinned_ws2.clone(), dragged_on_sec);
    // `gone_parent_ws2` intentionally absent from `backend.frames` -> Gone on reveal!
    backend.frames.insert(focused_modal.clone(), offscreen);
    backend
        .frames
        .insert(sib_ws3.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(unrelated_ws3_modal.clone(), offscreen);
    let mut rt = runtime_with_parked(
        backend,
        [
            (gone_parent_ws2.clone(), main_frame),
            (sib_ws3.clone(), main_frame),
        ],
    );
    rt.workspaces.float(
        pinned_ws2.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    rt.workspaces.pin(pinned_ws2.clone());
    bind(&mut rt, WorkspaceId::TWO, &gone_parent_ws2);
    bind(&mut rt, WorkspaceId::THREE, &sib_ws3);
    rt.parked_app_dialogs
        .insert(focused_modal.window_id, gone_parent_ws2.clone());
    rt.parked_app_dialogs
        .insert(unrelated_ws3_modal.window_id, sib_ws3.clone());

    rt.switch_for_offscreen_modal(
        WorkspaceId::TWO,
        outputs(),
        &cancelled,
        focused_modal.clone(),
    )
    .unwrap();
    assert!(
        main_rect.contains_center(rt.backend.frames[&focused_modal]),
        "explicit follow target focused_modal must still be rescued via rescue_single_offscreen_dialog"
    );
    assert_eq!(
        rt.backend.frames[&unrelated_ws3_modal], offscreen,
        "pinned float on Secondary in live_incoming must not cause unrelated ws 3 modal to be yanked"
    );
    assert!(
        !rt.recently_restored_apps.contains_key(&pinned_ws2.app),
        "pinned float in live_incoming must not add app to recently_restored_apps"
    );
}

#[test]
fn closed_unretired_recently_restored_window_does_not_strand_parked_shutdown_sibling() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Multi-window Shut Down / Cmd+Q (#894):
    // App 2 has clean `project_b` recently restored onto active ws 2 (Main) and dirty `project_a`
    // parked on ws 1 (Main). On Cmd+Q, `project_b` closes immediately (absent from frames /
    // server_snapshot before reconciliation retires it), and `project_a` opens a focused
    // off-screen "Confirm Exit" modal. `run_cycle` must switch to ws 1 (bringing back `project_a`
    // + rescuing its modal there) rather than staying on ws 2 and stranding `project_a`.
    let project_a = app_window(2, 20);
    let project_b = app_window(2, 21);
    let confirm_modal = app_window(2, 22);
    let mut backend = FakeBackend {
        focused: Some(confirm_modal.clone()),
        frontmost: Some(project_a.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(project_a.clone(), main_parked_frame(main_frame));
    // `project_b` is intentionally absent from `backend.frames` (just closed on Cmd+Q!).
    backend.frames.insert(confirm_modal.clone(), offscreen);
    let mut rt = runtime_with_parked(backend, [(project_a.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &project_a);
    bind(&mut rt, WorkspaceId::TWO, &project_b);
    rt.workspaces.switch_on(
        &outputs().main().id,
        WorkspaceId::TWO,
        Some(WorkspaceId::ONE),
    );
    rt.note_restored_app(project_a.app.clone(), main_rect);

    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "closed unretired project_b must not keep Main on ws 2 when parked project_a spawns a modal"
    );
    assert!(
        !rt.parked.contains_key(&project_a),
        "project_a must be restored on ws 1"
    );
    assert!(
        main_rect.contains_center(rt.backend.frames[&confirm_modal]),
        "confirm_modal must be rescued onto Main on ws 1"
    );
}

#[test]
fn hung_app_with_many_offscreen_candidates_is_probed_at_most_once_per_rescue_pass() {
    let main_rect = outputs().main().frame;
    let offscreen = rect(2999, 2039, 420, 180);

    // Hung app 2 has 5 off-screen OptionAll windows (e.g. ordered-out native tabs).
    let mut backend = FakeBackend::default();
    let app = app_window(2, 20).app;
    backend.unanswering.insert(app.clone());
    for wid in 20..25 {
        backend.frames.insert(app_window(2, wid), offscreen);
    }
    let mut rt = runtime(backend);
    let mut rescue_apps = HashMap::new();
    rescue_apps.insert(app, main_rect);
    let mut already_rescued = HashSet::new();

    let failed = rt.rescue_offscreen_app_windows(&rescue_apps, &outputs(), &mut already_rescued);
    assert_eq!(
        rt.backend.rescuable_probes, 1,
        "hung app with 5 off-screen candidates must be probed at most once per rescue pass"
    );
    assert_eq!(
        failed, 1,
        "hung app must report a single failure per pass rather than once per ordered-out tab"
    );
    for wid in 20..25 {
        assert!(
            already_rescued.contains(&wid),
            "remaining candidates of hung app must be marked already_rescued for this pass"
        );
    }
}

#[test]
fn preserve_rescued_dialog_focus_non_confirmed_checks_pinned_display_and_liveness() {
    let dragged_on_sec = rect(1150, 80, 500, 400);
    let on_main = rect(100, 100, 500, 400);
    let on_screen_dialog = rect(200, 200, 420, 180);

    // Case A: Pinned float with home ws 2 dragged to Secondary -> `!confirmed_rescued` on Main
    // ws 2 must return None (pinned float is not on Main).
    let pinned_sec = app_window(2, 20);
    let dialog = app_window(2, 21);
    let mut backend = FakeBackend::default();
    backend.frames.insert(pinned_sec.clone(), dragged_on_sec);
    backend.frames.insert(dialog.clone(), on_screen_dialog);
    let mut rt = runtime(backend);
    rt.workspaces.float(
        pinned_sec.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    rt.workspaces.pin(pinned_sec.clone());
    let empty_confirmed = HashSet::new();
    assert!(
        rt.preserve_rescued_dialog_focus(
            Some(dialog.clone()),
            &empty_confirmed,
            std::slice::from_ref(&pinned_sec),
            WorkspaceId::TWO,
            &outputs(),
        )
        .is_none(),
        "cross-display-dragged pinned float must not satisfy !confirmed_rescued on Main"
    );

    // Case B: Move pinned float onto Main -> live same-display pinned float returns Some(Focused).
    rt.backend.frames.insert(pinned_sec.clone(), on_main);
    assert!(
        rt.preserve_rescued_dialog_focus(
            Some(dialog.clone()),
            &empty_confirmed,
            std::slice::from_ref(&pinned_sec),
            WorkspaceId::TWO,
            &outputs(),
        )
        .is_some(),
        "live same-display pinned float must satisfy !confirmed_rescued on Main"
    );

    // Case C: Remove pinned float from backend.frames (closed/Gone) -> returns None even though
    // its home workspace is Main ws 2.
    rt.backend.frames.remove(&pinned_sec);
    assert!(
        rt.preserve_rescued_dialog_focus(
            Some(dialog),
            &empty_confirmed,
            std::slice::from_ref(&pinned_sec),
            WorkspaceId::TWO,
            &outputs(),
        )
        .is_none(),
        "closed unretired pinned float must not satisfy !confirmed_rescued"
    );
}

#[test]
fn rollback_switch_does_not_attribute_active_workspace_dialog_to_rolled_back_window() {
    let main_frame_right = rect(550, 20, 400, 600);
    let centered_frame = rect(250, 150, 500, 400);
    let centered_dialog = rect(350, 260, 300, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has active `active_right` on ws 1 (with `dlg_center` on screen) and parked
    // `rolled_back_ws2` on ws 2 whose recovery frame is closer to `dlg_center`. Also ws 1 has an
    // unrelated `blocker_ws1` that refuses parking so switching 1 -> 2 reveals `rolled_back_ws2`
    // and then rolls back via `rollback_switch`. Rolling back `rolled_back_ws2` must NOT record
    // `dlg_center -> rolled_back_ws2` in `parked_app_dialogs`!
    let active_right = app_window(2, 20);
    let dlg_center = app_window(2, 21);
    let rolled_back_ws2 = app_window(2, 22);
    let blocker_ws1 = app_window(9, 90);
    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(active_right.clone(), main_frame_right);
    backend.frames.insert(dlg_center.clone(), centered_dialog);
    backend
        .frames
        .insert(rolled_back_ws2.clone(), main_parked_frame(centered_frame));
    backend
        .frames
        .insert(blocker_ws1.clone(), rect(50, 20, 300, 300));
    backend.refuses_position = Some(|target| target.width == 300);
    let mut rt = runtime_with_parked(backend, [(rolled_back_ws2.clone(), centered_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &active_right);
    bind(&mut rt, WorkspaceId::ONE, &blocker_ws1);
    bind(&mut rt, WorkspaceId::TWO, &rolled_back_ws2);

    assert!(rt.switch(WorkspaceId::TWO, outputs(), &cancelled).is_err());
    assert_eq!(
        rt.parked_app_dialogs.get(&dlg_center.window_id),
        None,
        "rollback_switch re-parking an uncommitted window must not capture active sibling's dialog"
    );
}

#[test]
fn recently_restored_sole_unretired_window_closing_still_rescues_focused_and_unfocused_modals() {
    let sec_rect = outputs().secondary().unwrap().frame;
    let sec_frame = rect(1050, 20, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A (unfocused modal on Secondary): App 2 recently restored its sole window `sole_sec`
    // onto active Secondary ws 6. Before reconciliation retires `sole_sec`, `sole_sec` closes on
    // Cmd+Q / Shut Down and spawns an unfocused off-screen confirmation modal.
    // `reconcile_recently_restored_for_outputs` must KEEP `recently_restored_apps[app] = Secondary`
    // (matching post-retirement behavior) so `restore_visible` rescues the modal onto Secondary!
    let sole_sec = app_window(2, 20);
    let unfocused_modal = app_window(2, 21);
    let mut backend_a = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    // `sole_sec` intentionally absent from `backend_a.frames` (closed before reconciliation!).
    backend_a.frames.insert(unfocused_modal.clone(), offscreen);
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::SIX, &sole_sec);
    rt_a.note_restored_app(sole_sec.app.clone(), sec_rect);

    rt_a.cycle(outputs(), &cancelled).unwrap();
    assert!(
        rt_a.recently_restored_apps.contains_key(&sole_sec.app),
        "recently_restored_apps must survive when sole unretired window closes"
    );
    assert!(
        sec_rect.contains_center(rt_a.backend.frames[&unfocused_modal]),
        "unfocused exit modal must be rescued onto Secondary even before sole_sec is retired"
    );

    // Case B (focused modal on Secondary): Same setup with focused off-screen modal -> stays on
    // Secondary and rescues `focused_modal` in place onto Secondary!
    let sole_sec_b = app_window(3, 30);
    let focused_modal = app_window(3, 31);
    let mut backend_b = FakeBackend {
        focused: Some(focused_modal.clone()),
        frontmost: Some(sole_sec_b.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(focused_modal.clone(), offscreen);
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::SIX, &sole_sec_b);
    rt_b.note_restored_app(sole_sec_b.app.clone(), sec_rect);

    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert!(
        sec_rect.contains_center(rt_b.backend.frames[&focused_modal]),
        "focused exit modal must be rescued onto Secondary when sole unretired window closes"
    );

    // Case C (direct Step 2 `server_snapshot` guard while `recently_restored_apps` is still
    // populated): `project_b` on active ws 2 is absent from `server_snapshot` while `project_a`
    // is parked on ws 1 -> `workspace_for_offscreen_modal` must skip closed `project_b` and pick ws 1.
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let project_a = app_window(4, 40);
    let project_b = app_window(4, 41);
    let modal_c = app_window(4, 42);
    let mut backend_c = FakeBackend::default();
    backend_c
        .frames
        .insert(project_a.clone(), main_parked_frame(main_frame));
    // Give `project_b` a frame in AX (`frames`) but omit it from `server_snapshot` passed to
    // `workspace_for_offscreen_modal` so we exercise the Step 2 `server_snapshot` guard directly!
    backend_c.frames.insert(project_b.clone(), main_frame);
    backend_c.frames.insert(modal_c.clone(), offscreen);
    let mut rt_c = runtime_with_parked(backend_c, [(project_a.clone(), main_frame)]);
    bind(&mut rt_c, WorkspaceId::ONE, &project_a);
    bind(&mut rt_c, WorkspaceId::TWO, &project_b);
    rt_c.workspaces.switch_on(
        &outputs().main().id,
        WorkspaceId::TWO,
        Some(WorkspaceId::ONE),
    );
    rt_c.note_restored_app(project_a.app.clone(), main_rect);

    let visible = rt_c.visible_workspaces(&outputs());
    let mut snap = HashMap::new();
    snap.insert(project_a.window_id, main_parked_frame(main_frame));
    snap.insert(modal_c.window_id, offscreen);
    assert_eq!(
        rt_c.workspace_for_offscreen_modal(&modal_c, offscreen, &visible, Some(&snap), &outputs()),
        Some(WorkspaceId::ONE),
        "Step 2 server_snapshot guard must skip closed project_b while recently_restored_apps is populated"
    );
    let _ = sec_frame;
}

#[test]
fn closed_unretired_window_of_unanswering_app_uses_window_server_liveness_without_ax_misclassification()
 {
    let main_rect = outputs().main().frame;
    let sec_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A (sole window closed while app is momentarily unanswering):
    // App 2's sole window `sole` was on ws 6 (Secondary, now hidden/set-aside during shutdown)
    // and closed in WindowServer (absent from `frames`), while `unanswering` contains App 2.
    // `reconcile_recently_restored_for_outputs` must see `sole` is dead via WindowServer (NOT
    // treat `Err(Unavailable)` from AX as live!) and therefore KEEP `recently_restored_apps[app]`!
    let sole = app_window(2, 20);
    let exit_modal = app_window(2, 21);
    let mut backend_a = FakeBackend::default();
    backend_a.unanswering.insert(sole.app.clone());
    // `sole` absent from `backend_a.frames` -> WindowServer confirms closed!
    backend_a.frames.insert(exit_modal.clone(), offscreen);
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::TWO, &sole); // inactive ws 2 -> visible_displays is empty
    rt_a.note_restored_app(sole.app.clone(), main_rect);
    rt_a.reconcile_recently_restored_for_outputs(&outputs());
    assert!(
        rt_a.recently_restored_apps.contains_key(&sole.app),
        "closed unretired sole window of unanswering app must not falsely prune recently_restored_apps"
    );

    // Case B (multi-window app: clean window on Secondary closed in WindowServer while dirty
    // sibling remains parked on Main, and app is momentarily unanswering):
    // `reconcile_recently_restored_for_outputs` must see `clean_sec` is dead via WindowServer
    // (NOT keep `recently_restored_apps[app] = Secondary` due to AX Unavailable) and prune it!
    let clean_sec = app_window(3, 30);
    let dirty_main = app_window(3, 31);
    let mut backend_b = FakeBackend::default();
    backend_b.unanswering.insert(clean_sec.app.clone());
    // `clean_sec` absent from `backend_b.frames` (closed in WindowServer); `dirty_main` still live!
    backend_b
        .frames
        .insert(dirty_main.clone(), main_parked_frame(main_frame));
    let mut rt_b = runtime_with_parked(backend_b, [(dirty_main.clone(), main_frame)]);
    bind(&mut rt_b, WorkspaceId::SIX, &clean_sec);
    bind(&mut rt_b, WorkspaceId::TWO, &dirty_main);
    rt_b.note_restored_app(clean_sec.app.clone(), sec_rect);
    rt_b.reconcile_recently_restored_for_outputs(&outputs());
    assert!(
        !rt_b.recently_restored_apps.contains_key(&clean_sec.app),
        "closed unretired active window of unanswering app must not keep recently_restored_apps alive when parked sibling remains"
    );
    let _ = cancelled;
}

#[test]
fn stale_parked_recovery_skips_departing_layer0_child_dialogs_at_parking_corner() {
    let main_frame = rect(50, 20, 900, 700);
    let dialog_size = rect(100, 100, 420, 180);
    let parked_dialog_at_corner = main_parked_frame(dialog_size);
    let cancelled = AtomicBool::new(false);

    // Case A (`parked_app_dialogs`): parent on ws 1 owns layer-0 child dialog `dlg` which lands
    // right at `main_parked_frame(dialog_size)` when switching 1 -> 2. Running `cycle` must NOT
    // let `recover_stale_parked_windows` yank `dlg` back onto active ws 2!
    let parent = app_window(2, 20);
    let dlg = app_window(2, 21);
    let other_ws2 = window(10);
    let mut backend_a = FakeBackend {
        focused: Some(other_ws2.clone()),
        frontmost: Some(other_ws2.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other_ws2,
            &[(other_ws2.clone(), frame(40))],
        )),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(parent.clone(), main_frame);
    backend_a.frames.insert(dlg.clone(), dialog_size);
    backend_a.frames.insert(other_ws2.clone(), frame(40));
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &parent);
    bind(&mut rt_a, WorkspaceId::TWO, &other_ws2);
    rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(rt_a.parked_app_dialogs.get(&dlg.window_id), Some(&parent));
    rt_a.backend
        .frames
        .insert(dlg.clone(), parked_dialog_at_corner);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_a.backend.frames[&dlg], parked_dialog_at_corner,
        "recover_stale_parked_windows must not yank parked_app_dialogs child at parking corner"
    );

    // Case B (`DepartureGuard`): focused departing child dialog at parking corner (even without
    // `parked_app_dialogs`) must be skipped by `recover_stale_parked_windows` without poisoning
    // `unmovable_stale.ignored`.
    let guarded_dlg = app_window(3, 31);
    let mut backend_b = FakeBackend {
        focused: Some(guarded_dlg.clone()),
        frontmost: Some(guarded_dlg.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_b
        .frames
        .insert(guarded_dlg.clone(), parked_dialog_at_corner);
    let mut rt_b = runtime(backend_b);
    rt_b.guard_departure(Some(guarded_dlg.clone()), Some(guarded_dlg.app.clone()));
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_b.backend.frames[&guarded_dlg], parked_dialog_at_corner,
        "recover_stale_parked_windows must skip DepartureGuard-protected dialog at parking corner"
    );
    // Once focus moves away (clearing DepartureGuard), the next cycle recovers it onto Main,
    // proving the skipped dialog was NOT poisoned in `unmovable_stale.ignored`.
    let other_b = window(99);
    rt_b.backend.frames.insert(other_b.clone(), frame(40));
    rt_b.backend.focused = Some(other_b.clone());
    rt_b.backend.frontmost = Some(other_b.app.clone());
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt_b.backend.frames[&guarded_dlg]),
        "skipped DepartureGuard dialog must recover once guard clears (not poisoned as ignored)"
    );
}

#[test]
fn closed_unretired_pinned_float_of_unanswering_app_uses_snapshot_without_ax_and_respects_server_snapshot()
 {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);

    // Case A: Closed unretired pinned float of an unanswering app (home ws 1 on Main, absent
    // from `backend.frames` / WindowServer) must NOT cause `has_visible_unhidden_window_of_app_on_display`
    // or `workspace_for_offscreen_modal` to treat it as live on Main or touch AX `frame()`!
    let closed_pinned = app_window(2, 20);
    let parked_sib = app_window(2, 21);
    let modal = app_window(2, 22);
    let mut backend = FakeBackend::default();
    backend.unanswering.insert(closed_pinned.app.clone());
    // `closed_pinned` absent from `backend.frames` (closed in WindowServer).
    backend
        .frames
        .insert(parked_sib.clone(), main_parked_frame(main_frame));
    backend.frames.insert(modal.clone(), offscreen);
    let mut rt = runtime_with_parked(backend, [(parked_sib.clone(), main_frame)]);
    rt.workspaces.float(
        closed_pinned.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt.workspaces.pin(closed_pinned.clone());
    bind(&mut rt, WorkspaceId::THREE, &parked_sib);
    rt.note_restored_app(closed_pinned.app.clone(), main_rect);

    assert!(
        !rt.has_visible_unhidden_window_of_app_on_display(
            &closed_pinned.app,
            None,
            main_rect,
            &outputs()
        ),
        "closed unretired pinned float of unanswering app must not count as visible on Main"
    );

    // Case B: Explicit `server_snapshot` authority on pinned floats in `workspace_for_offscreen_modal`:
    // Even if `backend.frames` still holds an entry on Main, an explicit `server_snapshot` that
    // omits `closed_pinned` (or places it on Secondary) is authoritative over `backend.frames`!
    rt.backend.frames.insert(closed_pinned.clone(), main_frame);
    let visible = rt.visible_workspaces(&outputs());
    let mut snap_closed = HashMap::new();
    snap_closed.insert(parked_sib.window_id, main_parked_frame(main_frame));
    snap_closed.insert(modal.window_id, offscreen);
    assert_eq!(
        rt.workspace_for_offscreen_modal(
            &modal,
            offscreen,
            &visible,
            Some(&snap_closed),
            &outputs()
        ),
        Some(WorkspaceId::THREE),
        "explicit server_snapshot omitting pinned float must skip ws 1 and resolve to parked ws 3"
    );
    let mut snap_on_sec = snap_closed;
    snap_on_sec.insert(closed_pinned.window_id, rect(1150, 80, 500, 400));
    assert_eq!(
        rt.workspace_for_offscreen_modal(
            &modal,
            offscreen,
            &visible,
            Some(&snap_on_sec),
            &outputs()
        ),
        Some(WorkspaceId::THREE),
        "explicit server_snapshot placing pinned float on Secondary must not match Main ws 1"
    );
}

#[test]
fn unowned_orphan_in_parked_table_preserves_recently_restored_apps_across_cycle() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Unowned orphan `orphan` from `parked-windows.json` is still in `self.parked` in
    // `ParkPhase::Restoring` (CG arrival lagging) while `recently_restored_apps` records Main,
    // and its off-screen modal is waiting to be rescued. `reconcile_recently_restored_for_outputs`
    // must NOT treat the unowned `self.parked` entry as a managed window that prunes
    // `recently_restored_apps`!
    let orphan = app_window(2, 20);
    let modal = app_window(2, 21);
    let parked_orphan = main_parked_frame(main_frame);
    let mut backend = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend.frames.insert(orphan.clone(), parked_orphan);
    backend.server_frames.insert(orphan.clone(), parked_orphan);
    backend.frozen_server_frames = true;
    backend.frames.insert(modal.clone(), offscreen);
    let mut rt = runtime_with_parked(backend, [(orphan.clone(), main_frame)]);
    let now = rt.backend.now();
    rt.parked.restore_written(&orphan, now);
    rt.note_restored_app(orphan.app.clone(), main_rect);

    rt.reconcile_recently_restored_for_outputs(&outputs());
    assert!(
        rt.recently_restored_apps.contains_key(&orphan.app),
        "unowned Restoring orphan in self.parked must not evict recently_restored_apps"
    );

    // Same for an unowned cross-Space `inaccessible_since` entry still present in WindowServer:
    rt.inaccessible_since.insert(orphan.clone(), now);
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        rt.recently_restored_apps.contains_key(&orphan.app),
        "unowned cross-Space orphan in self.parked must not evict recently_restored_apps"
    );
    assert!(
        main_rect.contains_center(rt.backend.frames[&modal]),
        "off-screen modal for recovering unowned app must still be rescued onto Main"
    );
}

#[test]
fn move_app_cross_display_pinned_and_stays_on_screen_child_dialog_handoff() {
    let main_frame = rect(50, 20, 400, 600);
    let dragged_on_sec = rect(1150, 80, 500, 400);
    let cancelled = AtomicBool::new(false);

    // Case A: `tile_main` (ws 1, Main) + `pinned_sec` (home ws 1, dragged to Secondary) +
    // `other_ws1` (ws 1, Main) + focused `dlg` lagging on Main. Moving `com.example.App` to
    // inactive ws 2 parks `tile_main`, leaves `pinned_sec` on Secondary (`stays_on_screen`),
    // and MUST hand focus on Main to `other_ws1` (neither blocked by `pinned_sec` in
    // `source_emptied_of_app`, nor blocked by `pinned_sec` on Secondary in `on_screen_sibling_display`)!
    let tile_main = app_window(3, 30);
    let pinned_sec = app_window(3, 31);
    let dlg_b = app_window(3, 32);
    let other_ws1 = window(10);
    let mut backend_b = FakeBackend {
        focused: Some(dlg_b.clone()),
        frontmost: Some(tile_main.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &tile_main,
            &[
                (tile_main.clone(), main_frame),
                (pinned_sec.clone(), dragged_on_sec),
            ],
        )),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(tile_main.clone(), main_frame);
    backend_b.frames.insert(pinned_sec.clone(), dragged_on_sec);
    backend_b
        .frames
        .insert(dlg_b.clone(), rect(100, 100, 300, 160));
    backend_b.frames.insert(other_ws1.clone(), frame(40));
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &tile_main);
    rt_b.workspaces.float(
        pinned_sec.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_b.workspaces.pin(pinned_sec.clone());
    bind(&mut rt_b, WorkspaceId::ONE, &other_ws1);
    rt_b.cycle(outputs(), &cancelled).unwrap();
    rt_b.backend.focused = Some(dlg_b.clone());
    rt_b.backend.frontmost = Some(tile_main.app.clone());
    rt_b.move_app("com.example.App", WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.backend.focused,
        Some(other_ws1),
        "cross-display-dragged pinned float with home ws 1 must not block Main focus handoff in move_app"
    );

    // Case C (`stays_on_screen` in `move_window_outcome`): Moving a pinned float on Main ws 1 to
    // inactive ws 2 while its on-screen child dialog `dlg_c` holds focus must NOT steal focus to
    // `other_c` and must NOT put `dlg_c` into DepartureGuard!
    let pinned_main = app_window(4, 40);
    let dlg_c = app_window(4, 41);
    let other_c = window(11);
    let mut backend_c = FakeBackend {
        focused: Some(dlg_c.clone()),
        frontmost: Some(pinned_main.app.clone()),
        ..FakeBackend::default()
    };
    backend_c.frames.insert(pinned_main.clone(), main_frame);
    backend_c
        .frames
        .insert(dlg_c.clone(), rect(100, 100, 300, 160));
    backend_c.frames.insert(other_c.clone(), frame(40));
    let mut rt_c = runtime(backend_c);
    rt_c.workspaces.float(
        pinned_main.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_c.workspaces.pin(pinned_main.clone());
    bind(&mut rt_c, WorkspaceId::ONE, &other_c);
    rt_c.move_window(pinned_main, WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_c.backend.focused,
        Some(dlg_c.clone()),
        "moving stays_on_screen pinned float to inactive ws must not steal focus from its visible child dialog"
    );
    assert!(
        !rt_c
            .focus
            .guards_departing_window(rt_c.backend.now(), &dlg_c),
        "moving stays_on_screen pinned float must not place its visible child dialog in DepartureGuard"
    );
}
