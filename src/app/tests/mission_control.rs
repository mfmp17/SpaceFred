//! Mission Control, App Exposé, and Show Desktop: holding background cycles,
//! pointer gestures, hover focus, and focused-window shortcuts while an overview
//! (or its exit zoom animation) is on screen, without falsely claiming a Space
//! slide on same-desktop dismissal or fighting small thumbnails and edge-pushed
//! frames.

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

fn observe_apps(
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(crate::PhysicalWindowId, crate::Rect)],
) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: windows
            .iter()
            .map(|(window, frame)| crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: window.app.clone(),
                    bundle_id: format!("com.example.App{}", window.app.pid),
                },
                focused: (focused == Some(window)).then(|| window.clone()),
                windows: vec![crate::ObservedWindow {
                    id: window.clone(),
                    frame: *frame,
                    resizable: true,
                    title: None,
                    document: None,
                }],
            })
            .collect(),
    }
}

#[test]
fn mission_control_holds_cycles_preserves_settled_offscreen_and_settles_without_space_slide() {
    let left = app_window(1, 10);
    let right = app_window(2, 20);
    let hidden = app_window(3, 30);
    let other_space = app_window(4, 40);
    let outputs = outputs();
    let parked_hidden = main_parked_frame(frame(100));

    let mut backend = FakeBackend {
        tracks_all_window_ids: true,
        focused: Some(left.clone()),
        frontmost: Some(left.app.clone()),
        observation: Some(observe_apps(
            Some(&left),
            &[(left.clone(), frame(20)), (right.clone(), frame(520))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(left.clone(), frame(20));
    backend.frames.insert(right.clone(), frame(520));
    backend.frames.insert(hidden.clone(), parked_hidden);
    backend.server_frames.insert(other_space.clone(), frame(80));
    backend.ordered_out.insert(other_space.window_id);

    let mut runtime = runtime_with_parked(backend, [(hidden.clone(), frame(100))]);
    bind(&mut runtime, WorkspaceId::TWO, &hidden);
    let cancelled = AtomicBool::new(false);

    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let left_tiled = runtime.backend.frames[&left];
    let right_tiled = runtime.backend.frames[&right];
    assert!(runtime.settled_offscreen(other_space.window_id));

    // Mission Control opens: WindowServer shows scaled thumbnails on screen
    // (including hidden workspace and other-Space previews).
    runtime.backend.mission_control_active = true;
    runtime.backend.server_frames.insert(
        left.clone(),
        crate::Rect {
            x: 80,
            y: 80,
            width: 320,
            height: 220,
        },
    );
    runtime.backend.server_frames.insert(
        right.clone(),
        crate::Rect {
            x: 440,
            y: 80,
            width: 320,
            height: 220,
        },
    );
    runtime.backend.server_frames.insert(
        hidden.clone(),
        crate::Rect {
            x: 700,
            y: 500,
            width: 360,
            height: 260,
        },
    );
    runtime.backend.ordered_out.remove(&other_space.window_id);
    let snapshots_before = runtime.backend.snapshot_count;
    runtime.backend.calls.clear();

    // Hold Mission Control open for 4 s across 250 ms rechecks (> OMISSION_SETTLE
    // and > REPARK_ATTEMPT_LIMIT).
    for _ in 0..16 {
        let status = runtime.cycle(outputs.clone(), &cancelled).unwrap();
        assert!(status.close_recheck.is_some());
        assert!(status.space_hold_until.is_some());
        runtime.backend.advance(MISSION_CONTROL_RECHECK);
    }
    runtime.cycle(outputs.clone(), &cancelled).unwrap();

    assert_eq!(runtime.backend.snapshot_count, snapshots_before);
    assert!(runtime.backend.calls.is_empty());
    assert_eq!(runtime.parked.reparks(&hidden), 0);
    assert_eq!(
        runtime.workspaces.workspace_of(&hidden),
        Some(WorkspaceId::TWO)
    );
    assert!(
        runtime.settled_offscreen(other_space.window_id),
        "Mission Control thumbnails must not overwrite settled off-screen Space state"
    );

    // Mission Control closes, but thumbnails are still zooming back for 350 ms.
    runtime.backend.mission_control_active = false;
    let now = runtime.backend.now();
    let exiting = runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let hold_until = exiting.space_hold_until.expect("exit settle holds layout");
    assert_eq!(hold_until, now + MISSION_CONTROL_SETTLE);
    assert_eq!(runtime.backend.snapshot_count, snapshots_before);

    // Focused-window commands wait out the exit settle; explicit workspace switches do not.
    assert_eq!(
        held_by_space_change(
            &QueuedInput::Action(WorkerAction::Focus(Direction::Right)),
            None,
            None,
            Some(hold_until),
            now + Duration::from_millis(100),
        ),
        Some(hold_until)
    );
    assert_eq!(
        held_by_space_change(
            &QueuedInput::Action(WorkerAction::SwitchWorkspace(WorkspaceId::TWO)),
            None,
            None,
            Some(hold_until),
            now + Duration::from_millis(100),
        ),
        None
    );

    // Real frames return once the exit zoom finishes; same-desktop dismissal is not a Space slide.
    runtime.backend.server_frames.remove(&left);
    runtime.backend.server_frames.remove(&right);
    runtime.backend.server_frames.remove(&hidden);
    runtime.backend.ordered_out.insert(other_space.window_id);
    runtime.backend.observation = Some(observe_apps(
        Some(&left),
        &[(left.clone(), left_tiled), (right.clone(), right_tiled)],
    ));
    runtime.backend.advance(MISSION_CONTROL_SETTLE);

    assert!(!runtime.space_slide_just_settled());
    runtime.cycle(outputs, &cancelled).unwrap();
    assert_eq!(runtime.backend.snapshot_count, snapshots_before + 1);
    assert_eq!(runtime.backend.frames[&left], left_tiled);
    assert_eq!(runtime.backend.frames[&right], right_tiled);
    assert_eq!(
        runtime.workspaces.workspace_of(&hidden),
        Some(WorkspaceId::TWO)
    );
}

#[test]
fn clicking_or_dragging_thumbnails_during_mission_control_or_exit_settle_is_ignored() {
    let left = app_window(1, 10);
    let right = app_window(2, 20);
    let outputs = outputs();
    let mut backend = FakeBackend {
        focused: Some(left.clone()),
        frontmost: Some(left.app.clone()),
        observation: Some(observe_apps(
            Some(&left),
            &[(left.clone(), frame(20)), (right.clone(), frame(520))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(left.clone(), frame(20));
    backend.frames.insert(right.clone(), frame(520));
    let mut runtime = runtime(backend);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let left_before = runtime.backend.frames[&left];
    let right_before = runtime.backend.frames[&right];

    // Mission Control active: thumbnail click zoomed width (Resize) and drag to top Spaces bar (Drop).
    runtime.backend.mission_control_active = true;
    runtime.backend.calls.clear();
    let thumbnail_zoom = crate::Rect {
        x: 120,
        y: 120,
        width: 310,
        height: 240,
    };
    runtime.execute(
        WorkerCommand::Gesture(
            FinalGesture::Resize(left.clone(), thumbnail_zoom),
            false,
            outputs.clone(),
        ),
        &cancelled,
    );
    runtime.execute(
        WorkerCommand::Gesture(
            FinalGesture::Drop {
                window: left.clone(),
                point: (500, 8),
                bounds: Some(crate::app::input::PointerBounds {
                    min_x: 200,
                    max_x: 500,
                    min_y: 8,
                    max_y: 300,
                }),
                pressed_at: Some(runtime.backend.now()),
            },
            false,
            outputs.clone(),
        ),
        &cancelled,
    );
    assert!(runtime.backend.calls.is_empty());

    // Mission Control dismissed 100 ms ago: a mouse-up landing mid-zoom is still ignored.
    runtime.backend.mission_control_active = false;
    runtime.backend.advance(Duration::from_millis(100));
    runtime.execute(
        WorkerCommand::Gesture(
            FinalGesture::Resize(left.clone(), thumbnail_zoom),
            false,
            outputs.clone(),
        ),
        &cancelled,
    );
    assert!(runtime.backend.calls.is_empty());

    // After exit settle, split weights and horizontal columns are untouched.
    runtime.backend.observation = Some(observe_apps(
        Some(&left),
        &[(left.clone(), left_before), (right.clone(), right_before)],
    ));
    runtime.backend.advance(MISSION_CONTROL_SETTLE);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let placements = runtime
        .workspaces
        .engine(WorkspaceId::ONE)
        .placements(&runtime.layout_settings(outputs.main().frame));
    assert_eq!(placements[0].frame, left_before);
    assert_eq!(placements[1].frame, right_before);
}

#[test]
fn selecting_a_parked_window_in_mission_control_switches_cleanly_once_settled() {
    let one_tile = app_window(1, 10);
    let two_tile = app_window(2, 20);
    let outputs = outputs();
    let normal = crate::Rect {
        x: 50,
        y: 50,
        width: 400,
        height: 300,
    };
    let parked = main_parked_frame(normal);

    let mut backend = FakeBackend {
        focused: Some(one_tile.clone()),
        frontmost: Some(one_tile.app.clone()),
        observation: Some(observe_apps(
            Some(&one_tile),
            &[(one_tile.clone(), frame(50))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(one_tile.clone(), frame(50));
    backend.frames.insert(two_tile.clone(), parked);
    let mut runtime = runtime_with_parked(backend, [(two_tile.clone(), normal)]);
    bind(&mut runtime, WorkspaceId::ONE, &one_tile);
    bind(&mut runtime, WorkspaceId::TWO, &two_tile);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();

    // User clicks `two_tile`'s thumbnail on the main thread (`mission_control_at` recorded),
    // and Mission Control starts dismissing before the worker's activation cycle runs.
    runtime.backend.mission_control_at = Some(runtime.backend.now());
    runtime.backend.advance(Duration::from_millis(50));
    runtime.backend.focused = Some(two_tile.clone());
    runtime.backend.frontmost = Some(two_tile.app.clone());
    // While still zooming out, writes could fail or see thumbnail bounds on screen.
    runtime.backend.position_outcome = Some(macos::ApplyOutcome::Unavailable);

    let held = runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert!(held.space_hold_until.is_some());
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.parked.contains_key(&two_tile));

    // Once the 350 ms exit settle finishes, focus-follow switches cleanly to Workspace 2.
    runtime.backend.position_outcome = None;
    runtime.backend.advance(MISSION_CONTROL_SETTLE);
    runtime.cycle(outputs, &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        runtime.workspaces.workspace_of(&two_tile),
        Some(WorkspaceId::TWO)
    );
    assert!(!runtime.parked.contains_key(&two_tile));
    assert!(runtime.parked.contains_key(&one_tile));
}

#[test]
fn focus_follows_mouse_holds_during_mission_control_and_resumes_after_settle() {
    let left = app_window(1, 10);
    let right = app_window(2, 20);
    let outputs = outputs();
    let config = Config::parse("version = 1\n[labs]\nfocus_follows_mouse = true\n").unwrap();
    let mut backend = FakeBackend {
        focused: Some(left.clone()),
        frontmost: Some(left.app.clone()),
        observation: Some(observe_apps(
            Some(&left),
            &[(left.clone(), frame(20)), (right.clone(), frame(520))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(left.clone(), frame(20));
    backend.frames.insert(right.clone(), frame(520));
    let mut runtime = runtime_with_config(backend, config);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();

    let hover_point = (750, 300);
    runtime.backend.pointer = Some(hover_point);

    // Active Mission Control suppresses hover focus.
    runtime.backend.mission_control_active = true;
    runtime.backend.calls.clear();
    runtime
        .focus_hovered(right.window_id, hover_point, outputs.clone())
        .unwrap();
    assert_eq!(runtime.backend.focused.as_ref(), Some(&left));
    assert!(runtime.backend.calls.is_empty());

    // Still suppressed 100 ms into exit settle.
    runtime.backend.mission_control_active = false;
    runtime.backend.advance(Duration::from_millis(100));
    runtime
        .focus_hovered(right.window_id, hover_point, outputs.clone())
        .unwrap();
    assert_eq!(runtime.backend.focused.as_ref(), Some(&left));

    // Resumes cleanly once settled.
    runtime.backend.advance(MISSION_CONTROL_SETTLE);
    runtime
        .focus_hovered(right.window_id, hover_point, outputs)
        .unwrap();
    assert_eq!(runtime.backend.focused.as_ref(), Some(&right));
}

#[test]
fn small_scaled_thumbnails_and_transient_edge_pushed_tiles_are_not_fought() {
    let tiled = app_window(1, 10);
    let small_parked = app_window(2, 20);
    let outputs = outputs();
    let small_original = crate::Rect {
        x: 100,
        y: 100,
        width: 400,
        height: 300,
    };
    let parked_pos = main_parked_frame(small_original);
    // Scaled by < 64 px (360x270 vs 400x300): still a scaled Exposé thumbnail while AX is parked.
    let lightly_scaled_thumbnail = crate::Rect {
        x: 250,
        y: 250,
        width: 360,
        height: 270,
    };

    let mut backend = FakeBackend {
        observation: Some(observe_apps(Some(&tiled), &[(tiled.clone(), frame(20))])),
        frontmost: Some(tiled.app.clone()),
        focused: Some(tiled.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(tiled.clone(), outputs.main().frame);
    backend.frames.insert(small_parked.clone(), parked_pos);
    backend
        .server_frames
        .insert(small_parked.clone(), lightly_scaled_thumbnail);
    // Show Desktop / Genie pushes `tiled`'s WindowServer bounds off the bottom of every display
    // while AX stays centered on Main.
    backend.server_frames.insert(
        tiled.clone(),
        crate::Rect {
            x: 20,
            y: 760,
            width: 1000,
            height: 800,
        },
    );

    let mut runtime = runtime_with_parked(backend, [(small_parked.clone(), small_original)]);
    bind(&mut runtime, WorkspaceId::ONE, &tiled);
    bind(&mut runtime, WorkspaceId::TWO, &small_parked);

    for _ in 0..=REPARK_ATTEMPT_LIMIT {
        let server_frames = runtime.backend.window_server_frames().unwrap();
        let visible = runtime.visible_workspaces(&outputs);
        runtime.park_inactive(
            &outputs,
            &visible,
            &server_frames,
            &AtomicBool::new(false),
            &mut 0,
        );
        runtime.recover_stranded_visible(
            &outputs,
            &visible,
            &server_frames,
            &AtomicBool::new(false),
            &mut 0,
        );
        runtime.backend.advance(Duration::from_secs(3));
    }

    assert_eq!(runtime.parked.reparks(&small_parked), 0);
    assert_eq!(
        runtime.workspaces.workspace_of(&small_parked),
        Some(WorkspaceId::TWO)
    );
    assert!(runtime.backend.calls.is_empty());
}

#[test]
fn switching_macos_desktops_through_mission_control_preserves_and_restores_departed_layout() {
    let left = app_window(1, 10);
    let right = app_window(2, 20);
    let other_desktop = app_window(3, 30);
    let outputs = outputs();

    let mut backend = FakeBackend {
        tracks_all_window_ids: true,
        focused: Some(left.clone()),
        frontmost: Some(left.app.clone()),
        observation: Some(observe_apps(
            Some(&left),
            &[(left.clone(), frame(20)), (right.clone(), frame(520))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(left.clone(), frame(20));
    backend.frames.insert(right.clone(), frame(520));
    backend
        .server_frames
        .insert(other_desktop.clone(), frame(80));
    backend.ordered_out.insert(other_desktop.window_id);

    let mut runtime = runtime(backend);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();

    // Give Desktop 1 a custom 70/30 split so a fresh adoption would lose it.
    let widened = crate::Rect {
        x: 0,
        y: 0,
        width: 700,
        height: 800,
    };
    runtime.backend.frames.insert(left.clone(), widened);
    runtime
        .resize_window(left.clone(), widened, false, outputs.clone(), &cancelled)
        .unwrap();
    let custom_left = runtime.backend.frames[&left];
    let custom_right = runtime.backend.frames[&right];
    assert_eq!(custom_left.width, 700);

    // Open Mission Control: thumbnails move on screen, then user clicks Desktop 2.
    runtime.backend.mission_control_active = true;
    runtime.cycle(outputs.clone(), &cancelled).unwrap();

    runtime.backend.mission_control_active = false;
    runtime.backend.space_changed_at = Some(runtime.backend.now());
    runtime.backend.focused = Some(other_desktop.clone());
    runtime.backend.frontmost = Some(other_desktop.app.clone());
    runtime.backend.ordered_out.insert(left.window_id);
    runtime.backend.ordered_out.insert(right.window_id);
    runtime.backend.ordered_out.remove(&other_desktop.window_id);
    runtime
        .backend
        .server_frames
        .insert(left.clone(), custom_left);
    runtime
        .backend
        .server_frames
        .insert(right.clone(), custom_right);
    runtime
        .backend
        .frames
        .insert(other_desktop.clone(), frame(80));
    runtime.backend.observation = Some(observe_apps(
        Some(&other_desktop),
        &[(other_desktop.clone(), frame(80))],
    ));

    // Held through both Mission Control exit and Space slide settle.
    let held = runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert!(held.space_hold_until.is_some());

    runtime.backend.advance(SPACE_TRANSITION_SETTLE);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&other_desktop),
        Some(WorkspaceId::ONE)
    );

    // Return to Desktop 1 via Mission Control (observing in reverse order):
    // the saved 70/30 left | right layout is restored intact.
    runtime.backend.mission_control_active = true;
    runtime.cycle(outputs.clone(), &cancelled).unwrap();

    runtime.backend.mission_control_active = false;
    runtime.backend.space_changed_at = Some(runtime.backend.now());
    runtime.backend.focused = Some(right.clone());
    runtime.backend.frontmost = Some(right.app.clone());
    runtime.backend.ordered_out.insert(other_desktop.window_id);
    runtime.backend.ordered_out.remove(&left.window_id);
    runtime.backend.ordered_out.remove(&right.window_id);
    runtime.backend.observation = Some(observe_apps(
        Some(&right),
        &[(right.clone(), custom_right), (left.clone(), custom_left)],
    ));

    runtime.backend.advance(SPACE_TRANSITION_SETTLE);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let placements = runtime
        .workspaces
        .engine(WorkspaceId::ONE)
        .placements(&runtime.layout_settings(outputs.main().frame));
    assert_eq!(placements[0].window.as_ref(), Some(&left));
    assert_eq!(placements[0].frame.width, 700);
    assert_eq!(placements[1].window.as_ref(), Some(&right));
}

#[test]
fn dragging_a_tile_into_mission_control_does_not_abandon_and_layout_until_mission_control_closes() {
    let left = app_window(1, 10);
    let right = app_window(2, 20);
    let outputs = outputs();

    let mut backend = FakeBackend {
        focused: Some(left.clone()),
        frontmost: Some(left.app.clone()),
        observation: Some(observe_apps(
            Some(&left),
            &[(left.clone(), frame(20)), (right.clone(), frame(520))],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(left.clone(), frame(20));
    backend.frames.insert(right.clone(), frame(520));
    let mut runtime = runtime(backend);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let left_before = runtime.backend.frames[&left];
    let right_before = runtime.backend.frames[&right];

    // Begin a real title-bar drag on the desktop (`preview: true` sets `runtime.gesture`).
    runtime.backend.mouse_down = true;
    runtime.execute(
        WorkerCommand::Gesture(
            FinalGesture::Drop {
                window: left.clone(),
                point: (750, 300),
                bounds: Some(crate::app::input::PointerBounds {
                    min_x: 250,
                    max_x: 750,
                    min_y: 250,
                    max_y: 300,
                }),
                pressed_at: Some(runtime.backend.now()),
            },
            true,
            outputs.clone(),
        ),
        &cancelled,
    );
    assert!(runtime.gesture.is_some());

    // User carries the drag to the top screen edge, opening Mission Control, and releases.
    runtime.backend.mission_control_active = true;
    runtime.backend.mouse_down = false;
    runtime.backend.calls.clear();

    // Neither `Retile` nor `FocusHovered` may run `abandon_gesture` / `layout_workspace` while MC is open.
    runtime.execute(
        WorkerCommand::Action(WorkerAction::Retile, outputs.clone()),
        &cancelled,
    );
    runtime.execute(
        WorkerCommand::Action(
            WorkerAction::FocusHovered {
                window_id: right.window_id,
                point: (750, 300),
            },
            outputs.clone(),
        ),
        &cancelled,
    );
    assert!(
        runtime.backend.calls.is_empty(),
        "abandon_gesture must not write tile frames while Mission Control is open"
    );
    assert!(runtime.gesture.is_some());

    // Once Mission Control closes and exit settle finishes, the next Retile abandons the
    // previewed drag and restores the saved layout cleanly.
    runtime.backend.mission_control_active = false;
    runtime
        .backend
        .advance(MISSION_CONTROL_RECHECK + MISSION_CONTROL_SETTLE);
    runtime.backend.observation = Some(observe_apps(
        Some(&left),
        &[(left.clone(), left_before), (right.clone(), right_before)],
    ));
    runtime.execute(
        WorkerCommand::Action(WorkerAction::Retile, outputs),
        &cancelled,
    );
    assert!(runtime.gesture.is_none());
    assert_eq!(runtime.backend.frames[&left], left_before);
    assert_eq!(runtime.backend.frames[&right], right_before);
}

#[test]
fn one_pixel_hidpi_rounding_still_recovers_stranded_tiles_and_reparks_drifted_windows() {
    assert!(is_focused_command(&QueuedInput::Action(
        WorkerAction::Focus(Direction::Right)
    )));
    assert!(!is_focused_command(&QueuedInput::Action(
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO)
    )));

    let stranded_tile = app_window(1, 10);
    let drifted_parked = app_window(2, 20);
    let outputs = outputs();

    // Off-display stranded bottom sliver whose CGWindowList width/height differ by 1 px from AXSize.
    let ax_sliver = crate::Rect {
        x: 20,
        y: 795,
        width: 500,
        height: 400,
    };
    let cg_sliver = crate::Rect {
        width: 499,
        height: 399,
        ..ax_sliver
    };

    // Parked window that drifted onto the screen in CGWindowList with 1-px smaller size than AXSize.
    let original = crate::Rect {
        x: 100,
        y: 100,
        width: 500,
        height: 400,
    };
    let parked_pos = main_parked_frame(original);
    let cg_drifted = crate::Rect {
        x: 120,
        y: 120,
        width: 499,
        height: 399,
    };

    let mut backend = FakeBackend {
        frontmost: Some(stranded_tile.app.clone()),
        focused: Some(stranded_tile.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(stranded_tile.clone(), ax_sliver);
    backend
        .server_frames
        .insert(stranded_tile.clone(), cg_sliver);
    backend.frames.insert(drifted_parked.clone(), parked_pos);
    backend
        .server_frames
        .insert(drifted_parked.clone(), cg_drifted);

    let mut runtime = runtime_with_parked(backend, [(drifted_parked.clone(), original)]);
    bind(&mut runtime, WorkspaceId::ONE, &stranded_tile);
    bind(&mut runtime, WorkspaceId::TWO, &drifted_parked);

    let server_frames = runtime.backend.window_server_frames().unwrap();
    let visible = runtime.visible_workspaces(&outputs);
    runtime.park_inactive(
        &outputs,
        &visible,
        &server_frames,
        &AtomicBool::new(false),
        &mut 0,
    );
    runtime.recover_stranded_visible(
        &outputs,
        &visible,
        &server_frames,
        &AtomicBool::new(false),
        &mut 0,
    );

    // 1-px rounding did NOT fool repark into treating `drifted_parked` as an Exposé thumbnail...
    assert_eq!(runtime.parked.reparks(&drifted_parked), 1);
    // ...and did NOT fool stranded recovery into skipping `stranded_tile`.
    assert_eq!(runtime.backend.frames[&stranded_tile], outputs.main().frame);
}
