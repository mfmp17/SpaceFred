//! Issue #824 Part A (Always On): directional focus (`⌥H/J/K/L`) crosses onto a neighboring
//! connected display even when its visible workspace is empty, shows its Workspace HUD, warps
//! the pointer when `mouse_follows_focus` is enabled, and makes subsequent `⌥1–0` switches or
//! newly opened windows (`⌘N` / Spotlight) act on that empty monitor without touching the mouse.

use super::*;

fn act(
    rt: &mut WorkspaceRuntime<FakeBackend>,
    outputs: macos::DisplayOutputs,
    action: WorkerAction,
) -> CycleStatus {
    let Some(WorkerResult::Status { result, .. }) = rt.execute(
        WorkerCommand::Action(action, outputs),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    result.unwrap()
}

fn warp_calls(rt: &WorkspaceRuntime<FakeBackend>) -> Vec<(i32, i32)> {
    rt.backend
        .calls
        .iter()
        .filter_map(|call| match *call {
            BackendCall::WarpPointer(point) => Some(point),
            _ => None,
        })
        .collect()
}

fn focus_calls(rt: &WorkspaceRuntime<FakeBackend>) -> Vec<u32> {
    rt.backend
        .calls
        .iter()
        .filter_map(|call| match call {
            BackendCall::Focus(window) => Some(window.window_id),
            _ => None,
        })
        .collect()
}

#[test]
fn directional_focus_crosses_onto_empty_monitor_shows_hud_and_switches_it() {
    let main_win = window(10);
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        pointer: Some((200, 200)),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    // Default config: zero [labs] flags required.
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &main_win);

    // debug target stays None because no AXWindow is focused on the empty display.
    assert_eq!(
        rt.focus_target(Some(&main_win), Direction::Right, &outputs()),
        None
    );

    let status = act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));
    assert_eq!(rt.focus.history().previous, Some(ws(1)));
    let hud = status.hud.expect("HUD shown on empty monitor");
    assert_eq!(hud.workspace, ws(6));
    assert_eq!(hud.kind, UiHudKind::Workspace);
    assert!(warp_calls(&rt).is_empty(), "mouse_follows_focus = off");

    // Pressing ⌥7 switches Secondary to 7 and keeps focus intent on Secondary.
    let switched = act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(7)));
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Secondary),
        Some(ws(7))
    );
    assert_eq!(rt.focus.history().current, Some(ws(7)));
    assert_eq!(switched.hud.unwrap().workspace, ws(7));

    // Pressing ⌥H (Left) crosses back to Main's window cleanly.
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Left));
    assert_eq!(rt.focus.history().current, Some(ws(1)));
    assert_eq!(focus_calls(&rt), vec![10]);
}

#[test]
fn mouse_follows_focus_warps_pointer_to_center_of_empty_monitor() {
    for mode in ["display", "window"] {
        let main_win = window(10);
        let mut backend = FakeBackend {
            focused: Some(main_win.clone()),
            frontmost: Some(main_win.app.clone()),
            pointer: Some((200, 200)),
            ..FakeBackend::default()
        };
        backend.frames.insert(main_win.clone(), frame(50));
        let config = Config::parse(&format!(
            "version = 1\n[settings]\nmouse_follows_focus = {mode:?}\n"
        ))
        .unwrap();
        let mut rt = runtime_with_config(backend, config);
        bind(&mut rt, ws(1), &main_win);

        act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
        // Secondary sits at x=1000..2000, y=0..800 -> center is (1500, 400).
        assert_eq!(warp_calls(&rt), vec![(1500, 400)], "mode = {mode}");
    }
}

#[test]
fn new_window_opened_after_focusing_empty_monitor_tiles_there_without_mouse_warp() {
    // Even with mouse_follows_focus = "off" (so macOS opens ⌘N on Main's coordinates),
    // focusing the empty monitor via ⌥L adopts and tiles the new window onto Secondary.
    let main_win = window(10);
    let new_win = window(20);
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &main_win);
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &main_win,
        &[(main_win.clone(), frame(50))],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);

    // 1. Focus right onto empty Secondary (Workspace 6).
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));

    // 2. Press ⌘N: Ghostty opens new_win with an initial macOS frame on Main (x=120),
    //    and macOS reports new_win as focused.
    let initial_main_frame = frame(120);
    rt.backend
        .frames
        .insert(new_win.clone(), initial_main_frame);
    rt.backend.focused = Some(new_win.clone());
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &new_win,
        &[
            (main_win.clone(), rt.backend.frames[&main_win]),
            (new_win.clone(), initial_main_frame),
        ],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);

    assert_eq!(rt.workspaces.workspace_of(&main_win), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&new_win), Some(ws(6)));
    assert!(
        rt.backend.frames[&new_win].x >= 1000,
        "new_win was tiled onto Secondary: {:?}",
        rt.backend.frames[&new_win]
    );
    assert!(rt.focus.empty_choice().is_none());
}

#[test]
fn spotlight_launcher_keeps_empty_monitor_focus_for_launched_app() {
    let main_win = window(10);
    let launcher_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 50,
            launched_at: 1,
        },
        window_id: 500,
    };
    let launched_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 60,
            launched_at: 1,
        },
        window_id: 600,
    };
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let config = Config::parse(
        "version = 1\n[[rules]]\nbundle_id = \"com.apple.Spotlight\"\naction = \"ignore\"\n",
    )
    .unwrap();
    let mut rt = runtime_with_config(backend, config);
    bind(&mut rt, ws(1), &main_win);

    // Focus empty Secondary.
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));

    // Spotlight opens on Main and takes focus: ignored overlay must NOT cancel empty monitor focus.
    rt.backend.frames.insert(launcher_win.clone(), frame(300));
    rt.backend.focused = Some(launcher_win.clone());
    rt.backend.frontmost = Some(launcher_win.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.mitchellh.ghostty".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: main_win.clone(),
                    frame: frame(50),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: launcher_win.app.clone(),
                    bundle_id: "com.apple.Spotlight".into(),
                },
                focused: Some(launcher_win.clone()),
                windows: vec![crate::ObservedWindow {
                    id: launcher_win.clone(),
                    frame: frame(300),
                    resizable: false,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert!(rt.focus.empty_choice().is_some());

    // Spotlight closes and Safari launches with an initial frame on Main.
    rt.backend.frames.remove(&launcher_win);
    rt.backend.frames.insert(launched_win.clone(), frame(100));
    rt.backend.focused = Some(launched_win.clone());
    rt.backend.frontmost = Some(launched_win.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.mitchellh.ghostty".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: main_win.clone(),
                    frame: frame(50),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: launched_win.app.clone(),
                    bundle_id: "com.apple.Safari".into(),
                },
                focused: Some(launched_win.clone()),
                windows: vec![crate::ObservedWindow {
                    id: launched_win.clone(),
                    frame: frame(100),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);

    assert_eq!(rt.workspaces.workspace_of(&launched_win), Some(ws(6)));
    assert!(rt.backend.frames[&launched_win].x >= 1000);
}

#[test]
fn quick_presses_across_columns_onto_empty_monitor_and_back_tolerate_lagging_ax() {
    let windows = [window(10), window(20), window(30)];
    let backend = FakeBackend {
        focused: Some(windows[0].clone()),
        frontmost: Some(windows[0].app.clone()),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    for w in &windows {
        bind(&mut rt, ws(1), w);
    }

    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right)); // 10 -> 20
    rt.backend.focused = Some(windows[0].clone());
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right)); // 20 -> 30
    rt.backend.focused = Some(windows[0].clone());
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right)); // 30 -> empty Secondary (ws 6)
    assert_eq!(rt.focus.history().current, Some(ws(6)));
    assert_eq!(focus_calls(&rt), vec![20, 30]);

    // AX catches up mid-stream to 20; empty_choice still recognizes 20 from the in-flight chain!
    rt.backend.focused = Some(windows[1].clone());
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Left)); // Secondary -> 30
    assert_eq!(focus_calls(&rt), vec![20, 30, 30]);
}

#[test]
fn vertical_focus_reaches_empty_monitor_above_or_below() {
    let stacked_displays = macos::DisplayOutputs::new(vec![
        macos::DisplayOutput {
            id: "bottom-main".into(),
            name: "Bottom".into(),
            frame: crate::Rect {
                x: 0,
                y: 800,
                width: 1000,
                height: 800,
            },
            is_main: true,
        },
        macos::DisplayOutput {
            id: "top-ext".into(),
            name: "Top".into(),
            frame: crate::Rect {
                x: 0,
                y: 0,
                width: 1000,
                height: 800,
            },
            is_main: false,
        },
    ])
    .unwrap();
    let bottom_win = window(10);
    let mut backend = FakeBackend {
        focused: Some(bottom_win.clone()),
        frontmost: Some(bottom_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(
        bottom_win.clone(),
        crate::Rect {
            x: 50,
            y: 850,
            width: 900,
            height: 700,
        },
    );
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &bottom_win);

    let status = act(
        &mut rt,
        stacked_displays.clone(),
        WorkerAction::Focus(Direction::Up),
    );
    assert_eq!(rt.focus.history().current, Some(ws(6)));
    assert_eq!(status.hud.unwrap().workspace, ws(6));
}

#[test]
fn pressing_focus_outward_again_on_outer_empty_monitor_does_not_ping_pong_back() {
    let main_win = window(10);
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &main_win);

    // 1st ⌥L: crosses onto rightmost empty Secondary (Workspace 6).
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));
    assert!(focus_calls(&rt).is_empty());

    // 2nd ⌥L: Secondary is the rightmost display, so pressing Right again is a no-op (no wrap back to Main).
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));
    assert!(rt.focus.empty_choice().is_some());
    assert!(focus_calls(&rt).is_empty());
}

#[test]
fn clicking_back_on_already_focused_window_clears_empty_monitor_choice() {
    let main_win = window(10);
    let new_win = window(20);
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        pointer: Some((200, 200)),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &main_win);

    // Focus right onto empty Secondary (Workspace 6).
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));

    // Advance clock 500 ms. A click BEFORE ⌥L (5.0 s ago >= 0.5 s elapsed) keeps empty_choice alive.
    rt.backend.advance(Duration::from_millis(500));
    rt.backend.recent_input = Some(macos::RecentInput {
        key_down: 0.1,
        mouse_down: 5.0,
        modifiers_changed: 0.1,
        command_held: false,
    });
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &main_win,
        &[(main_win.clone(), frame(50))],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert!(rt.focus.empty_choice().is_some());
    assert_eq!(rt.focus.history().current, Some(ws(6)));

    // Now the user clicks back on main_win on Display 1 (0.1 s ago < 0.5 s elapsed).
    rt.backend.recent_input = Some(macos::RecentInput {
        key_down: 1.0,
        mouse_down: 0.1,
        modifiers_changed: 1.0,
        command_held: false,
    });
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &main_win,
        &[(main_win.clone(), frame(50))],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert!(rt.focus.empty_choice().is_none());
    assert_eq!(rt.focus.history().current, Some(ws(1)));

    // Subsequent ⌘N opens on Display 1 (Workspace 1), not Display 2.
    rt.backend.frames.insert(new_win.clone(), frame(120));
    rt.backend.focused = Some(new_win.clone());
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &new_win,
        &[
            (main_win.clone(), rt.backend.frames[&main_win]),
            (new_win.clone(), frame(120)),
        ],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert_eq!(rt.workspaces.workspace_of(&new_win), Some(ws(1)));
}

#[test]
fn routed_apps_second_window_adopts_onto_focused_empty_monitor_while_off_display_window_stays_out()
{
    let main_win = window(10);
    let off_screen_win = window(15);
    let second_win = window(20);
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    // Bundle-level route rule (windows = "first" by default): first window routed to 1,
    // second window opens on the active/focused workspace.
    let config = Config::parse(
        "version = 1\n[[rules]]\nbundle_id = \"com.mitchellh.ghostty\"\naction = \"route\"\nworkspace = 1\n",
    )
    .unwrap();
    let mut rt = runtime_with_config(backend, config);
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &main_win,
        &[(main_win.clone(), frame(50))],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert_eq!(rt.workspaces.workspace_of(&main_win), Some(ws(1)));

    // Focus empty Secondary (ws 6).
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(ws(6)));

    // A window centered outside every managed display (x = -800) must NOT be adopted.
    let off_frame = frame(-800);
    rt.backend.frames.insert(off_screen_win.clone(), off_frame);
    rt.backend.focused = Some(off_screen_win.clone());
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &off_screen_win,
        &[
            (main_win.clone(), rt.backend.frames[&main_win]),
            (off_screen_win.clone(), off_frame),
        ],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert_eq!(rt.workspaces.workspace_of(&off_screen_win), None);
    assert!(rt.focus.empty_choice().is_some());

    // Now Ghostty opens a real second window on Main (⌘N): adopts onto empty Secondary (ws 6)!
    rt.backend.frames.remove(&off_screen_win);
    rt.backend.frames.insert(second_win.clone(), frame(120));
    rt.backend.focused = Some(second_win.clone());
    rt.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &second_win,
        &[
            (main_win.clone(), rt.backend.frames[&main_win]),
            (second_win.clone(), frame(120)),
        ],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert_eq!(rt.workspaces.workspace_of(&second_win), Some(ws(6)));
    assert!(rt.backend.frames[&second_win].x >= 1000);
}
