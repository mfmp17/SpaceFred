//! #894: Off-screen modal dialogs spawned by parked apps (e.g. IntelliJ's layer-3 `JDialog`
//! "Confirm Exit" or AppKit's layer-8 `NSAlert` during macOS Shut Down) must pull the app's
//! workspace onto screen and be rescued onto the display instead of staying stranded off-screen.

use super::*;

fn main_workspace(runtime: &WorkspaceRuntime<FakeBackend>) -> Option<WorkspaceId> {
    runtime.workspaces.active_for(&DisplaySelector::Main)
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
        panic!("expected cycle result");
    };
    result.unwrap();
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

#[test]
fn offscreen_focused_modal_of_parked_app_follows_workspace_and_rescues_modal_onto_screen() {
    let other = window(10);
    let intellij_main = app_window(2, 20);
    let intellij_modal = app_window(2, 21);
    let two = WorkspaceId::TWO;
    let main_frame = rect(50, 20, 900, 700);
    // IntelliJ JDialog runs at NSFloatingWindowLevel (layer 3) centered over its parked parent.
    let offscreen_modal_frame = rect(2999, 2039, 420, 180);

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
    let cancelled = AtomicBool::new(false);

    runtime.switch(two, outputs(), &cancelled).unwrap();
    assert_eq!(main_workspace(&runtime), Some(two));
    assert!(runtime.parked.contains_key(&intellij_main));

    runtime
        .backend
        .frames
        .insert(intellij_modal.clone(), offscreen_modal_frame);
    runtime
        .backend
        .window_layers
        .insert(intellij_modal.window_id, 3);
    runtime.backend.focused = Some(intellij_modal.clone());
    runtime.backend.frontmost = Some(intellij_main.app.clone());
    runtime.backend.calls.clear();

    runtime.cycle(outputs(), &cancelled).unwrap();

    assert_eq!(main_workspace(&runtime), Some(WorkspaceId::ONE));
    assert!(!runtime.parked.contains_key(&intellij_main));
    let rescued_modal = runtime.backend.frames[&intellij_modal];
    assert!(
        outputs().main().frame.contains_center(rescued_modal),
        "layer-3 JDialog modal must be centered on screen, got {rescued_modal:?}"
    );
    assert_eq!(runtime.backend.focused, Some(intellij_modal.clone()));
    assert!(
        !runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Focus(win) if win == &intellij_main)),
        "focus must not be stolen from the modal dialog back to the parent window: {:?}",
        runtime.backend.calls
    );
}

#[test]
fn layer_8_appkit_modal_is_rescued_while_non_dialog_layer_3_overlay_is_untouched() {
    let main_win = app_window(2, 20);
    let alert_layer8 = app_window(2, 21);
    let pip_layer3 = app_window(2, 22);
    let main_frame = rect(50, 20, 900, 700);
    let alert_frame = rect(2999, 2039, 420, 180);
    let pip_frame = rect(2999, 2039, 320, 200);

    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(main_win.clone(), main_parked_frame(main_frame));
    backend.frames.insert(alert_layer8.clone(), alert_frame);
    backend.window_layers.insert(alert_layer8.window_id, 8);
    backend.frames.insert(pip_layer3.clone(), pip_frame);
    backend.window_layers.insert(pip_layer3.window_id, 3);
    backend.ignored_offscreen.insert(pip_layer3.clone());
    let mut runtime = runtime_with_parked(backend, [(main_win.clone(), main_frame)]);
    runtime.note_outputs(&outputs());

    assert_eq!(runtime.restore_all(), 0);
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&alert_layer8]),
        "layer-8 NSAlert modal must be rescued onto screen"
    );
    assert_eq!(
        runtime.backend.frames[&pip_layer3], pip_frame,
        "non-dialog layer-3 overlay must not be yanked"
    );
}

#[test]
fn multi_workspace_nearest_live_parked_skips_closed_parked_sibling_and_rescues_modal() {
    // IntelliJ has Project A parked on Workspace 1, Project C parked on Workspace 3 (closer to
    // the modal but already closed / absent from window server), and Project B open on Workspace 2.
    let project_a = app_window(2, 20);
    let project_c_closed = app_window(2, 23);
    let project_b = app_window(2, 22);
    let modal = app_window(2, 21);
    let two = WorkspaceId::TWO;
    let three = WorkspaceId::THREE;
    let frame_a = rect(50, 20, 900, 700);
    let frame_b = rect(60, 30, 900, 700);
    let frame_c = rect(80, 40, 900, 700);
    let offscreen_modal = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend {
        focused: Some(project_b.clone()),
        frontmost: Some(project_a.app.clone()),
        observation: Some(observation_for_windows(
            "com.jetbrains.intellij",
            &project_b,
            &[(project_b.clone(), frame_b)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(project_a.clone(), frame_a);
    backend.frames.insert(project_b.clone(), frame_b);
    backend.frames.insert(project_c_closed.clone(), frame_c);
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &project_a);
    bind(&mut runtime, three, &project_c_closed);
    bind(&mut runtime, two, &project_b);
    let cancelled = AtomicBool::new(false);

    // Park Workspace 1 and Workspace 3, ending on Workspace 2.
    runtime.switch(three, outputs(), &cancelled).unwrap();
    runtime.switch(two, outputs(), &cancelled).unwrap();
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(runtime.parked.contains_key(&project_a));
    assert!(runtime.parked.contains_key(&project_c_closed));

    // During Shut Down, Project B and parked Project C close cleanly; Project A spawns a modal.
    runtime.backend.frames.remove(&project_b);
    runtime.backend.frames.remove(&project_c_closed);
    runtime
        .backend
        .frames
        .insert(modal.clone(), offscreen_modal);
    runtime.backend.window_layers.insert(modal.window_id, 3);
    runtime.backend.focused = Some(modal.clone());
    runtime.backend.frontmost = Some(project_a.app.clone());
    runtime.backend.calls.clear();

    runtime.cycle(outputs(), &cancelled).unwrap();

    // Must choose Workspace 1 (live parked Project A), never Workspace 3 (closed Project C).
    assert_eq!(main_workspace(&runtime), Some(WorkspaceId::ONE));
    assert!(!runtime.parked.contains_key(&project_a));
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&modal])
    );
}

#[test]
fn restore_all_retries_transient_position_failure_and_unresolved_title_rules() {
    let intellij_main = app_window(2, 20);
    let intellij_modal = app_window(2, 21);
    let unrelated = app_window(9, 99);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_modal_frame = rect(2999, 2039, 420, 180);
    let unrelated_frame = rect(3100, 2100, 300, 200);

    let config = Config::parse(
        "version = 1\n[[rules]]\ntitle = \"Picture in Picture\"\naction = \"ignore\"\n",
    )
    .unwrap();
    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(intellij_main.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(intellij_modal.clone(), offscreen_modal_frame);
    backend.frames.insert(unrelated.clone(), unrelated_frame);
    // Pass 1: AXTitle transiently times out while global title rule exists -> unresolved probe.
    backend.rule_probes.insert(
        intellij_modal.window_id,
        ("com.jetbrains.intellij", None, false),
    );
    let mut runtime = runtime_with_parked(backend, [(intellij_main.clone(), main_frame)]);
    runtime.replace_config(config);
    runtime.note_outputs(&outputs());

    // Pass 1: main window restores, unresolved title rule counts as failed == 1 so Exit retries.
    assert_eq!(runtime.restore_all(), 1);
    assert!(!runtime.parked.contains_key(&intellij_main));
    assert_eq!(
        runtime.backend.frames[&intellij_modal],
        offscreen_modal_frame
    );

    // Pass 2: title resolves (not ignored), but set_position transiently fails -> still failed == 1.
    runtime.backend.rule_probes.insert(
        intellij_modal.window_id,
        ("com.jetbrains.intellij", Some("Confirm Exit"), true),
    );
    runtime.backend.refuses_position = Some(|target| target.width == 420);
    assert_eq!(runtime.restore_all(), 1);
    assert_eq!(
        runtime.backend.frames[&intellij_modal],
        offscreen_modal_frame
    );

    // Pass 3: set_position succeeds -> recently_restored_apps kept IntelliJ eligible -> rescues!
    runtime.backend.refuses_position = None;
    assert_eq!(runtime.restore_all(), 0);
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&intellij_modal])
    );
    assert_eq!(runtime.backend.frames[&unrelated], unrelated_frame);
}

#[test]
fn passive_switches_and_direct_switches_never_trap_focus_on_unmanaged_window_of_same_app() {
    let app_tile_ws1 = app_window(2, 20);
    let app_tile_ws2 = app_window(2, 21);
    let app_tile_ws6 = app_window(2, 23);
    let app_unmanaged_ws1 = app_window(2, 22);

    let mut backend = FakeBackend {
        focused: Some(app_unmanaged_ws1.clone()),
        frontmost: Some(app_tile_ws1.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(app_tile_ws1.clone(), frame(50));
    backend.frames.insert(app_tile_ws2.clone(), frame(60));
    backend
        .frames
        .insert(app_tile_ws6.clone(), rect(1050, 20, 400, 300));
    backend.frames.insert(app_unmanaged_ws1.clone(), frame(120));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_tile_ws1);
    bind(&mut runtime, WorkspaceId::TWO, &app_tile_ws2);
    bind(&mut runtime, WorkspaceId::SIX, &app_tile_ws6);
    let cancelled = AtomicBool::new(false);

    // Menu-bar / HUD / scrub SelectWorkspace (CommandOrigin::Passive) must focus Workspace 2's tile.
    act(
        &mut runtime,
        outputs(),
        WorkerAction::SelectWorkspace(WorkspaceId::TWO),
    );
    assert_eq!(runtime.backend.focused, Some(app_tile_ws2));

    // Trackpad Swipe (CommandOrigin::Passive) back to Workspace 1 while unmanaged window focused.
    runtime.backend.focused = Some(app_unmanaged_ws1.clone());
    act(
        &mut runtime,
        outputs(),
        WorkerAction::Swipe(
            crate::swipe::Swipe::Right,
            crate::swipe::Fingers::Three,
            (500, 400),
        ),
    );
    assert_eq!(runtime.backend.focused, Some(app_tile_ws1.clone()));

    // Explicit direct switch to Display 2 Workspace 6 (⌥6) while unmanaged window focused on Display 1.
    runtime.backend.focused = Some(app_unmanaged_ws1);
    runtime
        .switch(WorkspaceId::SIX, outputs(), &cancelled)
        .unwrap();
    assert_eq!(runtime.backend.focused, Some(app_tile_ws6));
}

#[test]
fn offscreen_ignored_or_minimized_focused_window_never_triggers_workspace_switch() {
    let other = window(10);
    let app_main = app_window(2, 20);
    let ignored_popup = app_window(2, 21);
    let two = WorkspaceId::TWO;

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
    backend.frames.insert(app_main.clone(), frame(100));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_main);
    bind(&mut runtime, two, &other);
    let cancelled = AtomicBool::new(false);

    runtime.switch(two, outputs(), &cancelled).unwrap();
    assert_eq!(main_workspace(&runtime), Some(two));

    // Off-screen ignored chrome (e.g. Emacs posframe) becomes focused: must NOT switch to ws 1!
    let offscreen = rect(2999, 2039, 300, 200);
    runtime
        .backend
        .frames
        .insert(ignored_popup.clone(), offscreen);
    runtime
        .backend
        .ignored_offscreen
        .insert(ignored_popup.clone());
    runtime.backend.focused = Some(ignored_popup.clone());
    runtime.backend.frontmost = Some(app_main.app.clone());

    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(main_workspace(&runtime), Some(two));
    assert_eq!(runtime.backend.frames[&ignored_popup], offscreen);

    // Same if minimized / set_aside.
    runtime.backend.ignored_offscreen.remove(&ignored_popup);
    runtime.backend.set_aside.insert(ignored_popup.clone());
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(main_workspace(&runtime), Some(two));
    assert_eq!(runtime.backend.frames[&ignored_popup], offscreen);
}

#[test]
fn recently_restored_app_rescues_delayed_unfocused_modal_in_cycle_and_expires_after_ttl() {
    let other = window(10);
    let intellij_main = app_window(2, 20);
    let delayed_modal = app_window(2, 21);
    let late_modal = app_window(2, 22);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);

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
    backend
        .frames
        .insert(intellij_main.clone(), main_parked_frame(main_frame));
    let mut runtime = runtime_with_parked(backend, [(intellij_main.clone(), main_frame)]);
    bind(&mut runtime, WorkspaceId::ONE, &intellij_main);
    bind(&mut runtime, WorkspaceId::ONE, &other);
    let cancelled = AtomicBool::new(false);

    // Cycle 1: intellij_main restores on Workspace 1 (leaving `parked` empty).
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(runtime.parked.is_empty());

    // 50ms later, IntelliJ spawns its modal off-screen while `other` still holds focus.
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
        "delayed unfocused modal within TTL must be rescued even after parked is empty"
    );

    // After the 5s TTL expires, an off-screen window of that app is no longer rescued.
    runtime
        .backend
        .advance(WorkspaceRuntime::<FakeBackend>::RECENT_RESTORE_WINDOW);
    runtime.backend.frames.insert(late_modal.clone(), offscreen);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.backend.frames[&late_modal], offscreen);
}

#[test]
fn scratchpad_summon_rescues_offscreen_modal_of_summoned_app() {
    let other = window(10);
    let sp_win = app_window(2, 20);
    let sp_modal = app_window(2, 21);
    let sp_frame = rect(100, 100, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);

    let config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    let mut backend = FakeBackend {
        focused: Some(sp_win.clone()),
        frontmost: Some(sp_win.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &sp_win,
            &[(sp_win.clone(), sp_frame), (other.clone(), frame(50))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other.clone(), frame(50));
    backend.frames.insert(sp_win.clone(), sp_frame);
    let mut runtime = runtime_with_config(backend, config);
    bind(&mut runtime, WorkspaceId::ONE, &sp_win);
    bind(&mut runtime, WorkspaceId::ONE, &other);

    // Mark sp_win into the Scratchpad (parks it off-screen).
    act(
        &mut runtime,
        outputs(),
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Mark),
    );
    assert!(runtime.parked.contains_key(&sp_win));

    // App spawns an off-screen modal while parked in the Scratchpad.
    runtime.backend.frames.insert(sp_modal.clone(), offscreen);
    runtime.backend.window_layers.insert(sp_modal.window_id, 8);

    // Summoning the Scratchpad window must also rescue its off-screen modal onto screen.
    act(
        &mut runtime,
        outputs(),
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Toggle),
    );
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&sp_modal]),
        "Scratchpad summon must rescue off-screen modal dialog"
    );
}

#[test]
fn restore_visible_rescues_offscreen_modal_without_double_writing_in_same_cycle() {
    let intellij_main = app_window(2, 20);
    let intellij_modal = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_modal_frame = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend {
        focused: Some(intellij_modal.clone()),
        frontmost: Some(intellij_main.app.clone()),
        observation: Some(observation_for_windows(
            "com.jetbrains.intellij",
            &intellij_main,
            &[(intellij_main.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(intellij_main.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(intellij_modal.clone(), offscreen_modal_frame);
    let mut runtime = runtime_with_parked(backend, [(intellij_main.clone(), main_frame)]);
    bind(&mut runtime, WorkspaceId::ONE, &intellij_main);
    let cancelled = AtomicBool::new(false);

    runtime.cycle(outputs(), &cancelled).unwrap();

    assert!(!runtime.parked.contains_key(&intellij_main));
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&intellij_modal])
    );
    let modal_moves = runtime
        .backend
        .calls
        .iter()
        .filter(|call| matches!(call, BackendCall::SetPosition(w, _) if w == &intellij_modal))
        .count();
    assert_eq!(modal_moves, 1, "must not double-rescue modal in one cycle");
}

#[test]
fn restore_all_skips_tiny_minimized_ordered_out_and_partial_windows() {
    let main_win = app_window(2, 20);
    let tiny = app_window(2, 21);
    let minimized = app_window(2, 22);
    let ordered_out = app_window(2, 23);
    let ignored_chrome = app_window(2, 24);
    let partial = app_window(2, 25);
    let main_frame = rect(50, 20, 900, 700);
    let tiny_frame = rect(2999, 2039, 20, 20);
    let min_frame = rect(2999, 2039, 400, 200);
    let ord_frame = rect(2999, 2039, 400, 200);
    let ign_frame = rect(2999, 2039, 400, 200);
    let partial_frame = rect(1900, 100, 400, 300);

    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(main_win.clone(), main_parked_frame(main_frame));
    backend.frames.insert(tiny.clone(), tiny_frame);
    backend.frames.insert(minimized.clone(), min_frame);
    backend.set_aside.insert(minimized.clone());
    backend.frames.insert(ordered_out.clone(), ord_frame);
    backend.ordered_out.insert(ordered_out.window_id);
    backend.frames.insert(ignored_chrome.clone(), ign_frame);
    backend.ignored_offscreen.insert(ignored_chrome.clone());
    backend.frames.insert(partial.clone(), partial_frame);

    let mut runtime = runtime_with_parked(backend, [(main_win.clone(), main_frame)]);
    runtime.note_outputs(&outputs());
    assert_eq!(runtime.restore_all(), 0);

    assert_eq!(runtime.backend.frames[&tiny], tiny_frame);
    assert_eq!(runtime.backend.frames[&minimized], min_frame);
    assert_eq!(runtime.backend.frames[&ordered_out], ord_frame);
    assert_eq!(runtime.backend.frames[&ignored_chrome], ign_frame);
    assert_eq!(runtime.backend.frames[&partial], partial_frame);
}

#[test]
fn onscreen_new_window_of_parked_app_does_not_trigger_focus_follow_away_from_active_workspace() {
    let other = window(10);
    let app_old = app_window(2, 20);
    let app_new_onscreen = app_window(2, 22);
    let two = WorkspaceId::TWO;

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
    backend.frames.insert(app_old.clone(), frame(100));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_old);
    bind(&mut runtime, two, &other);
    let cancelled = AtomicBool::new(false);

    runtime.switch(two, outputs(), &cancelled).unwrap();
    assert_eq!(main_workspace(&runtime), Some(two));
    assert!(runtime.parked.contains_key(&app_old));

    let onscreen_frame = rect(120, 80, 600, 500);
    runtime
        .backend
        .frames
        .insert(app_new_onscreen.clone(), onscreen_frame);
    runtime.backend.focused = Some(app_new_onscreen.clone());
    runtime.backend.frontmost = Some(app_old.app.clone());
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: other.app.clone(),
                    bundle_id: "com.example.Other".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: other.clone(),
                    frame: frame(50),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: app_old.app.clone(),
                    bundle_id: "com.example.App".into(),
                },
                focused: Some(app_new_onscreen.clone()),
                windows: vec![crate::ObservedWindow {
                    id: app_new_onscreen.clone(),
                    frame: onscreen_frame,
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });

    runtime.cycle(outputs(), &cancelled).unwrap();

    // SpaceFred follows the activated app to the workspace its windows already
    // live on, instead of tiling the new window into the workspace on screen.
    assert_eq!(main_workspace(&runtime), Some(WorkspaceId::ONE));
    assert!(!runtime.parked.contains_key(&app_old));
    assert_eq!(
        runtime.workspaces.workspace_of_any(&app_old),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn offscreen_modal_focus_failure_falls_through_to_workspace_entry_window() {
    let other = window(10);
    let app_main = app_window(2, 20);
    let modal = app_window(2, 21);
    let two = WorkspaceId::TWO;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_modal_frame = rect(2999, 2039, 420, 180);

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
    backend.frames.insert(app_main.clone(), main_frame);
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &app_main);
    bind(&mut runtime, two, &other);
    let cancelled = AtomicBool::new(false);

    runtime.switch(two, outputs(), &cancelled).unwrap();
    runtime
        .backend
        .frames
        .insert(modal.clone(), offscreen_modal_frame);
    runtime.backend.focused = Some(modal.clone());
    runtime.backend.frontmost = Some(app_main.app.clone());
    // Modal rejects focus_window (e.g. dismissed right after rescue) -> must fall through to
    // focus_workspace_entry and attempt focusing app_main.
    runtime.backend.focus_outcome = Some(false);
    runtime.backend.calls.clear();

    runtime.cycle(outputs(), &cancelled).unwrap();

    assert_eq!(main_workspace(&runtime), Some(WorkspaceId::ONE));
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&modal])
    );
    assert!(
        runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Focus(win) if win == &app_main)),
        "failed focus on modal must fall through to workspace entry window: {:?}",
        runtime.backend.calls
    );
}

#[test]
fn ordered_out_option_all_window_with_global_title_ignore_rule_does_not_stall_restore_all() {
    let main_win = app_window(2, 20);
    let ordered_out_tab = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen_tab_frame = rect(2999, 2039, 900, 700);

    let config = Config::parse(
        "version = 1\n[[rules]]\ntitle = \"Picture in Picture\"\naction = \"ignore\"\n",
    )
    .unwrap();
    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(main_win.clone(), main_parked_frame(main_frame));
    backend
        .frames
        .insert(ordered_out_tab.clone(), offscreen_tab_frame);
    backend.ordered_out.insert(ordered_out_tab.window_id);
    // Ordered-out tab is absent from AXWindows -> window_rule_probe would return resolved=false.
    backend
        .rule_probes
        .insert(ordered_out_tab.window_id, ("com.apple.Safari", None, false));
    let mut runtime = runtime_with_parked(backend, [(main_win.clone(), main_frame)]);
    runtime.replace_config(config);
    runtime.note_outputs(&outputs());

    // Must reject ordered-out window via is_rescuable_offscreen_window BEFORE stale_window_ignored
    // so restore_all returns 0 instead of stalling Quit/Restart forever.
    assert_eq!(runtime.restore_all(), 0);
    assert_eq!(
        runtime.backend.frames[&ordered_out_tab],
        offscreen_tab_frame
    );
}

#[test]
fn restore_all_refreshes_retry_window_past_five_seconds_until_modal_recovers() {
    let main_win = app_window(2, 20);
    let modal = app_window(2, 21);
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(main_win.clone(), main_parked_frame(main_frame));
    backend.frames.insert(modal.clone(), offscreen);
    backend.refuses_position = Some(|target| target.width == 420);
    let mut runtime = runtime_with_parked(backend, [(main_win.clone(), main_frame)]);
    runtime.note_outputs(&outputs());

    // Pass 1 (t=0s): main_win unparks; modal transiently fails.
    assert_eq!(runtime.restore_all(), 1);
    assert!(runtime.parked.is_empty());

    // Retries at t=2s, t=4s, t=6s (past 5s RECENT_RESTORE_WINDOW!) must NOT drop the app.
    for _ in 0..3 {
        runtime.backend.advance(Duration::from_secs(2));
        assert_eq!(runtime.restore_all(), 1);
    }

    // At t=8s, app finishes flushing and accepts set_position -> modal rescued cleanly.
    runtime.backend.advance(Duration::from_secs(2));
    runtime.backend.refuses_position = None;
    assert_eq!(runtime.restore_all(), 0);
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime.backend.frames[&modal])
    );
}

#[test]
fn reparking_app_prunes_recently_restored_apps_so_cycle_does_not_yank_unfocused_window() {
    let other = window(10);
    let app_main = app_window(2, 20);
    let app_offscreen = app_window(2, 21);
    let two = WorkspaceId::TWO;
    let main_frame = rect(50, 20, 900, 700);
    let offscreen = rect(2999, 2039, 420, 180);

    let mut backend = FakeBackend {
        focused: None,
        frontmost: None,
        observation: Some(observation_for_windows(
            "com.example.App",
            &app_main,
            &[(app_main.clone(), main_frame)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(other.clone(), frame(50));
    backend
        .frames
        .insert(app_main.clone(), main_parked_frame(main_frame));
    let mut runtime = runtime_with_parked(backend, [(app_main.clone(), main_frame)]);
    bind(&mut runtime, WorkspaceId::ONE, &app_main);
    bind(&mut runtime, two, &other);
    let cancelled = AtomicBool::new(false);

    // Cycle 1 restores app_main on Workspace 1 (recording recently_restored_apps).
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(runtime.recently_restored_apps.contains_key(&app_main.app));

    // Switch to Workspace 2 (re-parks app_main): must prune recently_restored_apps.
    runtime.switch(two, outputs(), &cancelled).unwrap();
    assert!(!runtime.recently_restored_apps.contains_key(&app_main.app));

    // Unfocused off-screen window of the re-parked app must NOT be yanked onto Workspace 2.
    runtime
        .backend
        .frames
        .insert(app_offscreen.clone(), offscreen);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.backend.frames[&app_offscreen], offscreen);
}

#[test]
fn cross_display_scratchpad_summon_and_lab_off_rescue_modal_onto_target_display() {
    let other = window(10);
    let sp_win = app_window(2, 20);
    let sp_modal = app_window(2, 21);
    let main_frame = rect(50, 20, 700, 500);
    let secondary_summon = rect(1150, 100, 700, 500);
    let offscreen = rect(2999, 2039, 420, 180);

    // Case A: delayed finish_scratchpad_summon onto Secondary (x=1000..2000) rescues onto Secondary.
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
    backend
        .frames
        .insert(sp_win.clone(), main_parked_frame(main_frame));
    backend.frames.insert(sp_modal.clone(), offscreen);
    let mut runtime = runtime_with_parked(backend, [(sp_win.clone(), main_frame)]);
    let config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    runtime.replace_config(config);
    runtime.workspaces.stash(sp_win.clone(), None);
    runtime
        .workspaces
        .show_scratchpad(&sp_win, WorkspaceId::SIX);
    let now = runtime.backend.now();
    runtime
        .parked
        .summon_written(&sp_win, secondary_summon, now);
    runtime.backend.advance(Duration::from_secs(1));
    let cancelled = AtomicBool::new(false);

    runtime.cycle(outputs(), &cancelled).unwrap();
    let secondary_frame = outputs().secondary().unwrap().frame;
    assert!(
        secondary_frame.contains_center(runtime.backend.frames[&sp_modal]),
        "cross-display Scratchpad summon must rescue modal onto Secondary, got {:?}",
        runtime.backend.frames[&sp_modal]
    );

    // Case B: Scratchpad Lab turned off restores hidden windows and rescues their off-screen modal.
    let sp_win2 = app_window(3, 30);
    let sp_modal2 = app_window(3, 31);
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
        .insert(sp_win2.clone(), main_parked_frame(main_frame));
    backend2.frames.insert(sp_modal2.clone(), offscreen);
    let mut runtime2 = runtime_with_parked(backend2, [(sp_win2.clone(), main_frame)]);
    runtime2.workspaces.stash(sp_win2.clone(), None);
    // Default config has scratchpad = false -> execute() runs sync_scratchpad, restoring hidden windows + modal.
    act(&mut runtime2, outputs(), WorkerAction::Retile);
    assert!(
        outputs()
            .main()
            .frame
            .contains_center(runtime2.backend.frames[&sp_modal2]),
        "Scratchpad Lab-off restore must rescue off-screen modal"
    );
}

#[test]
fn single_gap_over_3s_still_retries_modal_rescue_and_onscreen_sibling_does_not_arm_failed_follow() {
    let main_rect = outputs().main().frame;
    let main_frame = rect(50, 20, 900, 700);
    let onscreen_dlg = rect(140, 140, 420, 180);
    let offscreen = rect(2999, 2039, 420, 180);
    let cancelled = AtomicBool::new(false);

    // 1. Single 5s gap (> 3s FAILED_FOLLOW_RETRY_WINDOW) between rollback and next cycle:
    //    `retry_follow_after_space_change` forgets `failed_follow_at`, yet `modal_rescue_pending`
    //    remains armed and rescues `dlg` once app 2 recovers!
    let in_ws2 = app_window(2, 20);
    let dlg = app_window(2, 21);
    let mut backend_a = FakeBackend {
        focused: Some(dlg.clone()),
        frontmost: Some(in_ws2.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![],
        }),
        ..FakeBackend::default()
    };
    backend_a
        .frames
        .insert(in_ws2.clone(), main_parked_frame(main_frame));
    backend_a.frames.insert(dlg.clone(), offscreen);
    backend_a.unanswering.insert(in_ws2.app.clone());
    let mut rt_a = runtime_with_parked(backend_a, [(in_ws2.clone(), main_frame)]);
    bind(&mut rt_a, WorkspaceId::TWO, &in_ws2);

    assert!(
        rt_a.switch(WorkspaceId::TWO, outputs(), &cancelled)
            .is_err()
    );
    assert!(rt_a.focus.modal_rescue_pending());
    assert!(rt_a.focus.failed_follow_at().is_none());

    // Single silent 5-second stall (> 3s FAILED_FOLLOW_RETRY_WINDOW).
    rt_a.backend.advance(Duration::from_secs(5));
    rt_a.backend.unanswering.remove(&in_ws2.app);
    rt_a.cycle(outputs(), &cancelled).unwrap();
    assert!(
        main_rect.contains_center(rt_a.backend.frames[&dlg]),
        "focused off-screen modal must still rescue after a single >= 3s stall"
    );
    assert!(!rt_a.focus.modal_rescue_pending());

    // 2. Multi-window App 3: outgoing ws 1 has an ON-SCREEN child dialog `dlg_ws1` focused while
    //    incoming ws 2's off-screen modal `dlg_ws2` fails transiently on rollback. Neither
    //    `failed_follow_at` nor `modal_rescue_pending` may be armed for `dlg_ws1`!
    let out_ws1 = app_window(3, 30);
    let dlg_ws1 = app_window(3, 31);
    let in_ws2_b = app_window(3, 32);
    let dlg_ws2 = app_window(3, 33);
    let mut backend_b = FakeBackend {
        focused: Some(dlg_ws1.clone()),
        frontmost: Some(out_ws1.app.clone()),
        ..FakeBackend::default()
    };
    backend_b.frames.insert(out_ws1.clone(), main_frame);
    backend_b.frames.insert(dlg_ws1.clone(), onscreen_dlg);
    backend_b
        .frames
        .insert(in_ws2_b.clone(), main_parked_frame(main_frame));
    backend_b.frames.insert(dlg_ws2.clone(), offscreen);
    backend_b.unanswering.insert(out_ws1.app.clone());
    let mut rt_b = runtime_with_parked(backend_b, [(in_ws2_b.clone(), main_frame)]);
    bind(&mut rt_b, WorkspaceId::ONE, &out_ws1);
    bind(&mut rt_b, WorkspaceId::TWO, &in_ws2_b);
    assert!(
        rt_b.switch(WorkspaceId::TWO, outputs(), &cancelled)
            .is_err()
    );
    assert!(rt_b.focus.failed_follow_at().is_none());
    assert!(!rt_b.focus.modal_rescue_pending());
}
