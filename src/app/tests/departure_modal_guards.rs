//! #894 departing child-dialog guard and multi-workspace modal focus tests.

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
fn scratchpad_hide_non_empty_and_sibling_onscreen_dialog_respect_departure_guards() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Hiding a Scratchpad window onto a non-empty workspace (that also holds a visible
    // sibling of the same app) must keep DepartureGuard alive even after FOCUS_SETTLE expires
    // when the target app lags, so the hidden Scratchpad child dialog is NOT yanked back.
    let sp_win = app_window(2, 20);
    let sp_dialog = app_window(2, 21);
    let visible_sibling = app_window(2, 22);
    let mut backend_a = FakeBackend {
        focused: Some(sp_dialog.clone()),
        frontmost: Some(sp_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &visible_sibling,
            &[(visible_sibling.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(sp_win.clone(), main_frame);
    backend_a
        .frames
        .insert(sp_dialog.clone(), rect(100, 100, 420, 180));
    backend_a.frames.insert(visible_sibling.clone(), main_frame);
    let mut rt_a = runtime(backend_a);
    rt_a.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt_a, WorkspaceId::ONE, &visible_sibling);
    rt_a.workspaces.stash(sp_win.clone(), Some((900, 700)));
    rt_a.workspaces.show_scratchpad(&sp_win, WorkspaceId::ONE);
    rt_a.note_restored_app(sp_win.app.clone(), outputs().main().frame);
    rt_a.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    // Target focus lags past FOCUS_SETTLE (250ms) and macOS moved sp_dialog off-screen with sp_win.
    rt_a.backend.focused = Some(sp_dialog.clone());
    rt_a.backend.frontmost = Some(sp_win.app.clone());
    rt_a.backend.frames.insert(sp_dialog.clone(), offscreen);
    rt_a.backend.advance(Duration::from_millis(400));
    rt_a.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_a.backend.frames[&sp_dialog], offscreen,
        "non-empty Scratchpad hide with lagging target must keep DepartureGuard and not yank dialog"
    );

    // Case B: Moving unfocused w1 of App 3 to inactive ws 2 while App 3's visible sibling w2 on
    // Secondary has an ON-SCREEN focused dialog must NOT steal focus or guard dialog_2.
    let w1 = app_window(3, 30);
    let w2 = app_window(3, 31);
    let dialog_2 = app_window(3, 32);
    let other_ws1 = window(10);
    let mut backend_b = FakeBackend {
        focused: Some(dialog_2.clone()),
        frontmost: Some(w1.app.clone()),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(w1.clone(), main_frame);
    backend_b.frames.insert(other_ws1.clone(), frame(40));
    backend_b
        .frames
        .insert(w2.clone(), rect(1050, 20, 700, 500));
    backend_b
        .frames
        .insert(dialog_2.clone(), rect(1200, 200, 420, 180));
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &other_ws1);
    bind(&mut rt_b, WorkspaceId::ONE, &w1);
    bind(&mut rt_b, WorkspaceId::SIX, &w2);
    rt_b.move_window(w1.clone(), WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.backend.focused,
        Some(dialog_2.clone()),
        "moving unrelated unfocused window must not steal focus from sibling's on-screen dialog"
    );
    assert!(
        !rt_b
            .focus
            .guards_departing_window(rt_b.backend.now(), &dialog_2),
        "sibling's on-screen dialog must not be placed in DepartureGuard"
    );
}

#[test]
fn preserve_rescued_dialog_focus_handles_already_onscreen_valid_ignored_and_set_aside_dialogs() {
    let parent = app_window(2, 20);
    let dialog = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let onscreen_dialog = rect(200, 200, 420, 180);
    let empty_rescued = HashSet::new();

    // Case 1: Owned child dialog already carried onto screen by macOS during restore_incoming
    // (!confirmed_rescued) -> keeps focus on dialog.
    let mut backend = FakeBackend::default();
    backend.frames.insert(parent.clone(), main_frame);
    backend.frames.insert(dialog.clone(), onscreen_dialog);
    let mut rt = runtime(backend);
    let outcome = rt.preserve_rescued_dialog_focus(
        Some(dialog.clone()),
        &empty_rescued,
        std::slice::from_ref(&parent),
        WorkspaceId::ONE,
        &outputs(),
    );
    assert!(matches!(
        outcome,
        Some(super::super::commands::WorkspaceFocusOutcome::Focused(ref w)) if w == &dialog
    ));

    // Case 2: Same on-screen dialog passes is_rescuable_offscreen_window but matches a title
    // ignore rule via rule_probes -> stale_window_ignored rejects it (returns None).
    rt.config = Config::parse(
        "version = 1\n[[rules]]\nbundle_id = \"com.example.App\"\ntitle = \"Find\"\naction = \"ignore\"\n",
    )
    .unwrap();
    rt.backend
        .rule_probes
        .insert(dialog.window_id, ("com.example.App", Some("Find"), true));
    assert!(
        rt.preserve_rescued_dialog_focus(
            Some(dialog.clone()),
            &empty_rescued,
            std::slice::from_ref(&parent),
            WorkspaceId::ONE,
            &outputs(),
        )
        .is_none(),
        "ignore-ruled on-screen dialog must be rejected by stale_window_ignored"
    );
    assert!(
        rt.backend.rule_probe_calls.contains(&dialog.window_id),
        "must actually execute stale_window_ignored rather than short-circuiting earlier"
    );

    // Case 3a: Minimized / set-aside on-screen dialog -> rejected (returns None).
    rt.backend.rule_probes.clear();
    rt.config = Config::default();
    rt.backend.set_aside.insert(dialog.clone());
    assert!(
        rt.preserve_rescued_dialog_focus(
            Some(dialog.clone()),
            &empty_rescued,
            std::slice::from_ref(&parent),
            WorkspaceId::ONE,
            &outputs(),
        )
        .is_none(),
        "set-aside on-screen dialog must not keep focus in !confirmed_rescued fallback"
    );

    // Case 3b: Minimized / set-aside parent -> has_live_parent is false -> rejected.
    rt.backend.set_aside.clear();
    rt.backend.set_aside.insert(parent.clone());
    assert!(
        rt.preserve_rescued_dialog_focus(
            Some(dialog),
            &empty_rescued,
            std::slice::from_ref(&parent),
            WorkspaceId::ONE,
            &outputs(),
        )
        .is_none(),
        "set-aside parent must not satisfy has_live_parent in !confirmed_rescued fallback"
    );
}

#[test]
fn switch_with_same_app_on_both_workspaces_does_not_yank_departing_child_dialog() {
    let win_1 = app_window(2, 20);
    let dialog_1 = app_window(2, 21);
    let win_2 = app_window(2, 22);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has win_1 + owned child dialog_1 on ws 1, and parked sibling win_2 on ws 2.
    let mut backend = FakeBackend {
        focused: Some(win_1.clone()),
        frontmost: Some(win_1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &win_2,
            &[(win_2.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(win_1.clone(), main_frame);
    backend
        .frames
        .insert(dialog_1.clone(), rect(100, 100, 420, 180));
    backend
        .frames
        .insert(win_2.clone(), main_parked_frame(main_frame));
    let mut rt = runtime_with_parked(backend, [(win_2.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &win_1);
    bind(&mut rt, WorkspaceId::TWO, &win_2);

    // Switch ws 1 -> ws 2: win_2 restores and win_1 parks (dialog_1 moves off-screen with win_1).
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(dialog_1.clone(), offscreen);
    // Focus immediately settles onto win_2 (0ms) and even after FOCUS_SETTLE (400ms),
    // restore_visible must NOT yank win_1's departing dialog_1 onto ws 2.
    rt.backend.focused = Some(win_2.clone());
    rt.backend.advance(Duration::from_millis(400));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.backend.frames[&dialog_1], offscreen,
        "departing child dialog of parked win_1 must stay off-screen while win_1 is parked"
    );

    // Switching back to ws 1 unparks win_1, clearing parked_app_dialogs and rescuing dialog_1.
    rt.switch(WorkspaceId::ONE, outputs(), &cancelled).unwrap();
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&dialog_1]),
        "returning to ws 1 must unpark win_1 and rescue dialog_1 back onto Main"
    );
}

#[test]
fn multi_workspace_transient_modal_rescue_failure_does_not_ping_pong_between_workspaces() {
    let other = window(10);
    let proj_1 = app_window(2, 20);
    let proj_3 = app_window(2, 21);
    let dialog = app_window(2, 22);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_near_ws1 = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend {
        focused: Some(other.clone()),
        frontmost: Some(other.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &proj_1,
            &[(proj_1.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other.clone(), frame(40));
    backend.frames.insert(proj_1.clone(), main_frame);
    backend.frames.insert(proj_3.clone(), main_frame);
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &proj_1);
    bind(&mut rt, WorkspaceId::THREE, &proj_3);
    bind(&mut rt, WorkspaceId::TWO, &other);
    rt.switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();

    // Place proj_1 closer to dialog than proj_3; dialog rescue transiently fails on Cycle 1.
    rt.backend.frames.insert(dialog.clone(), offscreen_near_ws1);
    rt.backend.focused = Some(dialog.clone());
    rt.backend.frontmost = Some(proj_1.app.clone());
    rt.backend.refuses_position = Some(|target| target.width == 420);

    // Cycle 1: switches ws 2 -> ws 1, unparks proj_1, dialog rescue fails transiently.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert!(!rt.parked.contains_key(&proj_1));
    assert!(rt.parked.contains_key(&proj_3));

    // Cycle 2: dialog becomes responsive while still focused off-screen -> MUST stay on ws 1
    // and rescue dialog (NOT ping-pong to ws 3!).
    rt.backend.focused = Some(dialog.clone());
    rt.backend.refuses_position = None;
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "retry cycle must stay on restored ws 1 instead of ping-ponging to ws 3"
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&dialog])
    );
}

#[test]
fn scratchpad_hide_preserves_visible_float_focus_and_move_app_hands_off_child_dialog_focus() {
    let main_frame = rect(50, 20, 900, 700);
    let cancelled = AtomicBool::new(false);

    // Case A: Hiding a shown Scratchpad window on a workspace with NO tiles while a visible
    // floating window holds focus must NOT put that visible float into DepartureGuard.
    let sp_win = app_window(2, 20);
    let vis_float = app_window(3, 30);
    let mut backend_a = FakeBackend {
        focused: Some(vis_float.clone()),
        frontmost: Some(vis_float.app.clone()),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(sp_win.clone(), main_frame);
    backend_a.frames.insert(vis_float.clone(), frame(80));
    let mut rt_a = runtime(backend_a);
    rt_a.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    rt_a.workspaces.float(
        vis_float.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt_a.workspaces.stash(sp_win.clone(), Some((900, 700)));
    rt_a.workspaces.show_scratchpad(&sp_win, WorkspaceId::ONE);
    rt_a.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert!(
        !rt_a
            .focus
            .guards_departing_window(rt_a.backend.now(), &vis_float),
        "visible focused float on active workspace must never be placed in DepartureGuard"
    );

    // Case B: move_app moving an app to an inactive workspace while its unmanaged child dialog
    // holds focus hands focus to the remaining window on the source workspace.
    let app_win = app_window(4, 40);
    let app_dialog = app_window(4, 41);
    let remaining = window(10);
    let mut backend_b = FakeBackend {
        focused: Some(app_dialog.clone()),
        frontmost: Some(app_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &app_win,
            &[(app_win.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(app_win.clone(), main_frame);
    backend_b
        .frames
        .insert(app_dialog.clone(), rect(100, 100, 420, 180));
    backend_b.frames.insert(remaining.clone(), frame(40));
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &remaining);
    bind(&mut rt_b, WorkspaceId::ONE, &app_win);
    rt_b.cycle(outputs(), &cancelled).unwrap();
    rt_b.backend.focused = Some(app_dialog.clone());
    rt_b.backend.frontmost = Some(app_win.app.clone());
    rt_b.move_app("com.example.App", WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.backend.focused,
        Some(remaining),
        "move_app must hand focus to remaining tile when departing child dialog held focus"
    );
}

#[test]
fn multi_hop_switch_scratchpad_mark_and_focusing_parked_child_dialog_respect_parent_attribution() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Two-hop switch ws 1 (win_1 + dialog_1) -> ws 2 (other) -> ws 3 (sibling win_3)
    // WITHOUT pre-populated recently_restored_apps must NOT yank win_1's dialog_1 onto ws 3,
    // AND focusing dialog_1 later while win_3 is recently restored must switch back to ws 1!
    let win_1 = app_window(2, 20);
    let dialog_1 = app_window(2, 21);
    let other_ws2 = window(10);
    let win_3 = app_window(2, 22);
    let mut backend = FakeBackend {
        focused: Some(win_1.clone()),
        frontmost: Some(win_1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &win_3,
            &[(win_3.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(win_1.clone(), main_frame);
    backend
        .frames
        .insert(dialog_1.clone(), rect(100, 100, 420, 180));
    backend.frames.insert(other_ws2.clone(), frame(40));
    backend
        .frames
        .insert(win_3.clone(), main_parked_frame(main_frame));
    let mut rt = runtime_with_parked(backend, [(win_3.clone(), main_frame)]);
    bind(&mut rt, WorkspaceId::ONE, &win_1);
    bind(&mut rt, WorkspaceId::TWO, &other_ws2);
    bind(&mut rt, WorkspaceId::THREE, &win_3);

    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(dialog_1.clone(), offscreen);
    rt.switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt.backend.frames[&dialog_1], offscreen,
        "two-hop switch restoring sibling win_3 must NOT yank parked win_1's dialog_1"
    );

    // Now user focuses dialog_1 off-screen while win_3 is visible & recently restored on ws 3 ->
    // workspace_for_offscreen_modal must follow dialog_1's known parked parent back to ws 1!
    rt.backend.focused = Some(dialog_1.clone());
    rt.backend.frontmost = Some(win_1.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "focusing parked_app_dialogs entry must switch to its parked parent's ws 1"
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&dialog_1])
    );

    // Case B: ScratchpadCommand::Mark with a visible recently-restored sibling must record the
    // marked window's child dialog so the next cycle does NOT yank it back onto ws 1.
    let sib = app_window(3, 30);
    let marked = app_window(3, 31);
    let marked_dialog = app_window(3, 32);
    let mut backend_b = FakeBackend {
        focused: Some(marked.clone()),
        frontmost: Some(marked.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &sib,
            &[(sib.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(sib.clone(), main_frame);
    backend_b.frames.insert(marked.clone(), main_frame);
    backend_b
        .frames
        .insert(marked_dialog.clone(), rect(100, 100, 420, 180));
    let mut rt_b = runtime(backend_b);
    rt_b.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt_b, WorkspaceId::ONE, &sib);
    bind(&mut rt_b, WorkspaceId::ONE, &marked);
    rt_b.note_restored_app(sib.app.clone(), outputs().main().frame);
    rt_b.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Mark,
        outputs(),
        &cancelled,
    )
    .unwrap();
    rt_b.backend.frames.insert(marked_dialog.clone(), offscreen);
    rt_b.backend.focused = Some(sib.clone());
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_b.backend.frames[&marked_dialog], offscreen,
        "ScratchpadCommand::Mark must record departing child dialog so sibling does not yank it"
    );
}

#[test]
fn restoring_scratchpad_summon_with_transient_modal_failure_does_not_ping_pong_to_parked_sibling() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Scratchpad window summoned onto ws 1 stays in ParkPhase::Restoring (CG frame lagging),
    // while sibling is parked on ws 3 and modal rescue transiently failed on summon. Next cycle
    // with modal focused must stay on ws 1 (not switch away to ws 3 and hide the Scratchpad).
    let sp_win = app_window(2, 20);
    let sib_ws3 = app_window(2, 21);
    let sp_modal = app_window(2, 22);
    let mut backend = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    let parked_sp = main_parked_frame(main_frame);
    backend.frames.insert(sp_win.clone(), parked_sp);
    backend.server_frames.insert(sp_win.clone(), parked_sp);
    backend.frozen_server_frames = true;
    backend
        .frames
        .insert(sib_ws3.clone(), main_parked_frame(main_frame));
    backend.frames.insert(sp_modal.clone(), offscreen);
    backend.refuses_position = Some(|target| target.width == 420);
    let mut rt = runtime_with_parked(
        backend,
        [(sp_win.clone(), main_frame), (sib_ws3.clone(), main_frame)],
    );
    rt.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt, WorkspaceId::THREE, &sib_ws3);
    rt.workspaces.stash(sp_win.clone(), Some((900, 700)));
    rt.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert!(rt.parked.is_restoring(&sp_win));

    // Next cycle: sp_modal is focused off-screen and becomes responsive -> stays on ws 1!
    rt.backend.focused = Some(sp_modal.clone());
    rt.backend.frontmost = Some(sp_win.app.clone());
    rt.backend.refuses_position = None;
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "Restoring Scratchpad summon must keep modal rescue on ws 1 instead of switching to ws 3"
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(rt.backend.frames[&sp_modal])
    );
}

#[test]
fn scratchpad_summon_and_modal_blocked_visible_parent_prune_parked_app_dialogs_and_rescue() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Mark a window + child dialog into Scratchpad (recording parked_app_dialogs), then
    // summon it back with Toggle (both sync and async ParkPhase::Restoring) -> child dialog MUST
    // be rescued onto Main!
    let sib = app_window(2, 20);
    let marked = app_window(2, 21);
    let marked_dialog = app_window(2, 22);
    let mut backend = FakeBackend {
        focused: Some(marked.clone()),
        frontmost: Some(marked.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &sib,
            &[(sib.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(sib.clone(), main_frame);
    backend.frames.insert(marked.clone(), main_frame);
    backend
        .frames
        .insert(marked_dialog.clone(), rect(100, 100, 420, 180));
    let mut rt = runtime(backend);
    rt.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt, WorkspaceId::ONE, &sib);
    bind(&mut rt, WorkspaceId::ONE, &marked);
    rt.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Mark,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(
        rt.parked_app_dialogs.get(&marked_dialog.window_id),
        Some(&marked)
    );
    rt.backend.frames.insert(marked_dialog.clone(), offscreen);

    // Keep CG frame lagging on summon so `marked` stays in ParkPhase::Restoring during summon!
    let parked_marked = rt.backend.frames[&marked];
    rt.backend
        .server_frames
        .insert(marked.clone(), parked_marked);
    rt.backend.frozen_server_frames = true;
    rt.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert!(rt.parked.is_restoring(&marked));
    assert!(
        main_rect.contains_center(rt.backend.frames[&marked_dialog]),
        "summoning marked Scratchpad window (even while Restoring) must rescue its child dialog"
    );

    // Case B: Modal-blocked visible parent recorded in parked_app_dialogs -> restore_visible
    // receives Unavailable from parent and MUST still rescue its blocking child dialog.
    let parent = app_window(3, 30);
    let blocking_dialog = app_window(3, 31);
    let mut backend_b = FakeBackend {
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_b
        .frames
        .insert(parent.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(blocking_dialog.clone(), offscreen);
    backend_b.refuses_position = Some(|target| target.width == 900);
    let mut rt_b = runtime_with_parked(backend_b, [(parent.clone(), main_frame)]);
    bind(&mut rt_b, WorkspaceId::ONE, &parent);
    rt_b.parked_app_dialogs
        .insert(blocking_dialog.window_id, parent.clone());
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert!(
        main_rect.contains_center(rt_b.backend.frames[&blocking_dialog]),
        "modal-blocked visible parent must prune parked_app_dialogs and rescue blocking dialog"
    );
}

#[test]
fn single_window_park_then_new_sibling_and_partial_gone_outgoing_batch_attribute_dialogs() {
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: Single-window app parks win_1 + dialog_1 on ws 1 -> later opens win_2 on ws 2 ->
    // win_2 parks and restores (ws 2 -> ws 3 -> ws 2) -> must NOT yank win_1's dialog_1!
    let win_1 = app_window(2, 20);
    let dialog_1 = app_window(2, 21);
    let win_2 = app_window(2, 22);
    let other_ws3 = window(10);
    let mut backend = FakeBackend::default();
    backend.frames.insert(win_1.clone(), main_frame);
    backend
        .frames
        .insert(dialog_1.clone(), rect(100, 100, 420, 180));
    backend.frames.insert(other_ws3.clone(), frame(40));
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &win_1);
    bind(&mut rt, WorkspaceId::THREE, &other_ws3);
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    rt.backend.frames.insert(dialog_1.clone(), offscreen);
    assert_eq!(rt.parked_app_dialogs.get(&dialog_1.window_id), Some(&win_1));

    // App later opens win_2 on ws 2, switches to ws 3, then back to ws 2.
    rt.backend.frames.insert(win_2.clone(), main_frame);
    bind(&mut rt, WorkspaceId::TWO, &win_2);
    rt.switch(WorkspaceId::THREE, outputs(), &cancelled)
        .unwrap();
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.backend.frames[&dialog_1], offscreen,
        "restoring a later-opened sibling win_2 must not yank single-window-parked win_1's dialog_1"
    );

    // Case B: Outgoing batch [w1 (Gone), w2 (Applied)] of same app must still bind dialog to w2.
    let w1_gone = app_window(3, 30);
    let w2_live = app_window(3, 31);
    let w2_dialog = app_window(3, 32);
    let mut backend_b = FakeBackend::default();
    // w1_gone is absent from backend_b.frames -> plan_park returns Gone; w2_live parks cleanly.
    backend_b.frames.insert(w2_live.clone(), main_frame);
    backend_b
        .frames
        .insert(w2_dialog.clone(), rect(100, 100, 420, 180));
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &w1_gone);
    bind(&mut rt_b, WorkspaceId::ONE, &w2_live);
    rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.parked_app_dialogs.get(&w2_dialog.window_id),
        Some(&w2_live),
        "dialog must bind to surviving parked w2 when w1 in the same outgoing batch was Gone"
    );
}

#[test]
fn cross_display_child_dialog_handoff_targets_dialog_display_and_guards_async_departure() {
    let main_frame = rect(50, 20, 900, 700);
    let sec_frame = rect(1050, 20, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: move_app with w1 on Main (ws 1), w2 + focused dialog_2 on Secondary (ws 6), and
    // remaining_sec on Secondary (ws 6) -> moving app to inactive ws 2 hands focus to
    // remaining_sec on Secondary (not Main).
    let w1 = app_window(2, 20);
    let w2 = app_window(2, 21);
    let dialog_2 = app_window(2, 22);
    let remaining_sec = window(11);
    let mut backend_a = FakeBackend {
        focused: Some(dialog_2.clone()),
        frontmost: Some(w1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &w1,
            &[(w1.clone(), main_frame), (w2.clone(), sec_frame)],
        )),
        ..FakeBackend::default()
    };
    backend_a.frames.insert(w1.clone(), main_frame);
    backend_a.frames.insert(w2.clone(), sec_frame);
    backend_a
        .frames
        .insert(dialog_2.clone(), rect(1200, 200, 420, 180));
    backend_a
        .frames
        .insert(remaining_sec.clone(), rect(1100, 50, 400, 300));
    let mut rt_a = runtime(backend_a);
    bind(&mut rt_a, WorkspaceId::ONE, &w1);
    bind(&mut rt_a, WorkspaceId::SIX, &w2);
    bind(&mut rt_a, WorkspaceId::SIX, &remaining_sec);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    rt_a.backend.focused = Some(dialog_2.clone());
    rt_a.backend.frontmost = Some(w1.app.clone());
    rt_a.move_app("com.example.App", WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_a.backend.focused,
        Some(remaining_sec),
        "move_app must hand focus to remaining window on the dialog's display (Secondary)"
    );

    // Case B: w1 + focused dialog_1 on Main (ws 1), sibling w2 on Secondary (ws 6). Moving w1 to
    // inactive ws 2 while dialog_1 is still on Main (async EDT departure) MUST guard dialog_1 so
    // once dialog_1 moves off-screen on the next cycle Main does NOT bounce back to ws 2.
    let m_w1 = app_window(3, 30);
    let m_dialog_1 = app_window(3, 31);
    let s_w2 = app_window(3, 32);
    let mut backend_b = FakeBackend {
        focused: Some(m_dialog_1.clone()),
        frontmost: Some(m_w1.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(m_w1.clone(), main_frame);
    backend_b
        .frames
        .insert(m_dialog_1.clone(), rect(100, 100, 420, 180));
    backend_b.frames.insert(s_w2.clone(), sec_frame);
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &m_w1);
    bind(&mut rt_b, WorkspaceId::SIX, &s_w2);
    rt_b.move_window(m_w1.clone(), WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(
        rt_b.focus
            .guards_departing_window(rt_b.backend.now(), &m_dialog_1),
        "dialog on Main must be guarded even when sibling w2 is visible on Secondary"
    );
    rt_b.backend.frames.insert(m_dialog_1.clone(), offscreen);
    rt_b.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt_b.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "Main must not bounce to ws 2 when guarded dialog_1 finishes moving off-screen"
    );
}

#[test]
fn scratchpad_hidden_parent_modal_focus_rescues_in_place_without_switching_to_parked_sibling() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has sp_win (marked into Scratchpad with sp_dialog) AND sib_ws3 parked on ws 3.
    // After DepartureGuard clears (focus moved to other_ws1), focusing sp_dialog off-screen must
    // NOT switch Main to sib_ws3's ws 3 (stranding sp_dialog); it must rescue sp_dialog in place
    // on ws 1!
    let other_ws1 = window(10);
    let sp_win = app_window(2, 20);
    let sp_dialog = app_window(2, 21);
    let sib_ws3 = app_window(2, 22);
    let mut backend = FakeBackend {
        focused: Some(sp_win.clone()),
        frontmost: Some(sp_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other_ws1,
            &[(other_ws1.clone(), frame(40))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other_ws1.clone(), frame(40));
    backend.frames.insert(sp_win.clone(), main_frame);
    backend
        .frames
        .insert(sp_dialog.clone(), rect(100, 100, 420, 180));
    backend
        .frames
        .insert(sib_ws3.clone(), main_parked_frame(main_frame));
    let mut rt = runtime_with_parked(backend, [(sib_ws3.clone(), main_frame)]);
    rt.config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    bind(&mut rt, WorkspaceId::ONE, &other_ws1);
    bind(&mut rt, WorkspaceId::ONE, &sp_win);
    bind(&mut rt, WorkspaceId::THREE, &sib_ws3);
    rt.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Mark,
        outputs(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(
        rt.parked_app_dialogs.get(&sp_dialog.window_id),
        Some(&sp_win)
    );

    // Focus settles onto other_ws1 (clearing DepartureGuard), sp_dialog moved off-screen.
    rt.backend.frames.insert(sp_dialog.clone(), offscreen);
    rt.backend.focused = Some(other_ws1.clone());
    rt.backend.frontmost = Some(other_ws1.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();

    // Now user triggers Quit / focuses sp_dialog off-screen -> stays on ws 1 and rescues sp_dialog!
    rt.backend.focused = Some(sp_dialog.clone());
    rt.backend.frontmost = Some(sp_win.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE),
        "Scratchpad-hidden parent modal must rescue in place rather than switching to sib_ws3"
    );
    assert!(
        main_rect.contains_center(rt.backend.frames[&sp_dialog]),
        "sp_dialog must be rescued onto Main"
    );
}

#[test]
fn batched_park_inactive_and_visible_sibling_preserve_closest_dialog_parent_attribution() {
    let main_frame_left = rect(50, 20, 400, 600);
    let main_frame_right = rect(550, 20, 400, 600);
    let dlg_over_left = rect(100, 200, 300, 180);
    let cancelled = AtomicBool::new(false);

    // Case A: park_inactive parks win_a (left, ws 2, owns dlg_over_left) and win_b (right, ws 3)
    // in one cycle while dlg_over_left is still on screen -> dlg_over_left MUST stay attributed to
    // closer win_a (never overwritten by win_b).
    let win_a = app_window(2, 20);
    let win_b = app_window(2, 21);
    let dlg_a = app_window(2, 22);
    let other_ws1 = window(10);
    let mut backend = FakeBackend {
        focused: Some(other_ws1.clone()),
        frontmost: Some(other_ws1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.Other",
            &other_ws1,
            &[(other_ws1.clone(), frame(40))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other_ws1.clone(), frame(40));
    backend.frames.insert(win_a.clone(), main_frame_left);
    backend.frames.insert(win_b.clone(), main_frame_right);
    backend.frames.insert(dlg_a.clone(), dlg_over_left);
    let mut rt = runtime(backend);
    bind(&mut rt, WorkspaceId::ONE, &other_ws1);
    bind(&mut rt, WorkspaceId::TWO, &win_a);
    bind(&mut rt, WorkspaceId::THREE, &win_b);
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.parked_app_dialogs.get(&dlg_a.window_id),
        Some(&win_a),
        "batched park_inactive must attribute dlg_a to closer win_a, not win_b"
    );

    // Case B: win_left (stays visible on ws 1, owns dlg_left) vs win_right (moves to inactive ws 2)
    // -> moving win_right must NOT steal dlg_left from strictly closer visible win_left!
    let win_left = app_window(3, 30);
    let win_right = app_window(3, 31);
    let dlg_left = app_window(3, 32);
    let mut backend_b = FakeBackend::default();
    backend_b.frames.insert(win_left.clone(), main_frame_left);
    backend_b.frames.insert(win_right.clone(), main_frame_right);
    backend_b.frames.insert(dlg_left.clone(), dlg_over_left);
    let mut rt_b = runtime(backend_b);
    bind(&mut rt_b, WorkspaceId::ONE, &win_left);
    bind(&mut rt_b, WorkspaceId::ONE, &win_right);
    rt_b.move_window(win_right.clone(), WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt_b.parked_app_dialogs.get(&dlg_left.window_id),
        None,
        "moving win_right must not attribute dlg_left owned by closer visible win_left"
    );
}

#[test]
fn pinned_float_same_and_cross_display_dragged_resolves_actual_display_in_modal_helpers() {
    let main_rect = outputs().main().frame;
    let sec_rect = outputs().secondary().unwrap().frame;
    let main_frame = rect(50, 20, 600, 500);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // App 2 has a pinned float whose home is ws 2 (Main), dragged onto Secondary (sec_frame),
    // plus a parked sibling on hidden ws 3 (Main). recently_restored_apps records Secondary ->
    // workspace_for_offscreen_modal must see the pinned float on Secondary and stay on ws 6
    // (Secondary's active workspace) instead of switching Main to ws 3!
    let pinned_dragged = app_window(2, 20);
    let sib_ws3 = app_window(2, 21);
    let modal = app_window(2, 22);
    let dragged_on_sec = rect(1150, 80, 500, 400);
    let mut backend = FakeBackend {
        focused: Some(modal.clone()),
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
    backend
        .frames
        .insert(sib_ws3.clone(), main_parked_frame(main_frame));
    backend.frames.insert(modal.clone(), offscreen);
    let mut rt = runtime_with_parked(backend, [(sib_ws3.clone(), main_frame)]);
    rt.workspaces.float(
        pinned_dragged.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    rt.workspaces.pin(pinned_dragged.clone());
    bind(&mut rt, WorkspaceId::THREE, &sib_ws3);
    rt.note_restored_app(pinned_dragged.app.clone(), sec_rect);

    let visible = rt.visible_workspaces(&outputs());
    let snap = rt.backend.window_server_frames();
    assert_eq!(
        rt.workspace_for_offscreen_modal(&modal, offscreen, &visible, snap.as_ref(), &outputs()),
        Some(WorkspaceId::SIX),
        "dragged pinned float on Secondary must resolve to Secondary's active ws 6"
    );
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
    // And clear_recently_restored_if_hidden keeps Secondary (not home Main).
    rt.clear_recently_restored_if_hidden(&pinned_dragged.app, &outputs());
    assert_eq!(
        rt.recently_restored_apps
            .get(&pinned_dragged.app)
            .map(|(r, _)| *r),
        Some(sec_rect)
    );
    let _ = cancelled;
}
