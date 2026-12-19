//! Issue #824 Part B (`[settings] per_display_workspaces = true`): independent workspaces `1–10`
//! on each connected display, scoped switching/moving/routing, HUD/menu display, cross-display
//! workspace moves (`⌥⇧Tab`), and clean recovery on secondary display disconnect.

mod rehome;

use super::*;

fn sec_ws(n: u8) -> WorkspaceId {
    WorkspaceId::for_pool(1, n).unwrap()
}

fn per_display_config(extra: &str) -> Config {
    Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n{extra}"
    ))
    .unwrap()
}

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

#[test]
fn each_display_gets_independent_workspaces_one_through_ten() {
    let main_win = window(10);
    let sec_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 1,
        },
        window_id: 20,
    };
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    backend.frames.insert(sec_win.clone(), frame(1050));
    let mut rt = runtime_with_config(backend, per_display_config(""));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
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
                    id: sec_win.app.clone(),
                    bundle_id: "com.example.Sec".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: sec_win.clone(),
                    frame: frame(1050),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    let status = act(&mut rt, outputs(), WorkerAction::Retile);

    // Both displays start on their own Workspace "1".
    assert_eq!(rt.workspaces.workspace_of(&main_win), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&sec_win), Some(sec_ws(1)));
    assert_eq!(status.active, vec![ws(1), sec_ws(1)]);
    assert_eq!(
        status
            .layouts
            .iter()
            .map(|l| l.workspace.as_str())
            .collect::<Vec<_>>(),
        vec!["1", "1"]
    );
    assert_eq!(status.menu.len(), 2);
    assert_eq!(status.menu[0].workspaces[0].workspace.to_string(), "1");
    assert_eq!(status.menu[1].workspaces[0].workspace.to_string(), "1");
    assert_ne!(
        status.menu[0].workspaces[0].workspace.index(),
        status.menu[1].workspaces[0].workspace.index(),
        "menu tags remain distinct per display"
    );

    // Pressing ⌥2 while focused on Main switches Main to 2; Secondary stays on its 1.
    let s1 = act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(2)));
    assert_eq!(s1.active, vec![ws(2), sec_ws(1)]);
    assert!(rt.parked.contains_key(&main_win));
    assert!(!rt.parked.contains_key(&sec_win));

    // Focus right onto Secondary's window, then press ⌥2: Secondary switches to its 2 while Main stays on 2!
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.backend.focused, Some(sec_win.clone()));
    let s2 = act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(2)));
    assert_eq!(s2.active, vec![ws(2), sec_ws(2)]);
    assert!(rt.parked.contains_key(&sec_win));

    // Secondary's empty Workspace 2 holds focus intent: pressing ⌥1 switches Secondary back to 1!
    let s3 = act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(1)));
    assert_eq!(s3.active, vec![ws(2), sec_ws(1)]);
    assert!(!rt.parked.contains_key(&sec_win));

    // Clicking Main's Workspace 1 directly in the HUD / status menu (SelectWorkspace(ws(1)))
    // switches Main even while keyboard focus is on Secondary!
    let s4 = act(&mut rt, outputs(), WorkerAction::SelectWorkspace(ws(1)));
    assert_eq!(s4.active, vec![ws(1), sec_ws(1)]);
    assert!(!rt.parked.contains_key(&main_win));
}

#[test]
fn move_focused_and_move_workspace_to_display_work_in_per_display_mode() {
    let main_win = window(10);
    let sec_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 1,
        },
        window_id: 20,
    };
    let mut backend = FakeBackend {
        focused: Some(sec_win.clone()),
        frontmost: Some(sec_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    backend.frames.insert(sec_win.clone(), frame(1050));
    let mut rt = runtime_with_config(backend, per_display_config(""));
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);
    bind(&mut rt, sec_ws(1), &sec_win);

    // Focused on Secondary: ⌥⇧7 (MoveFocusedFollow(7)) moves sec_win to Secondary's 7, not Main's 7!
    let moved = act(&mut rt, outputs(), WorkerAction::MoveFocusedFollow(ws(7)));
    assert_eq!(rt.workspaces.workspace_of(&sec_win), Some(sec_ws(7)));
    assert_eq!(moved.active, vec![ws(1), sec_ws(7)]);

    rt.backend.parked_writes.clear();
    // ⌥⇧Tab (MoveWorkspaceToDisplay(Next)) switches Main to 7 first and moves sec_win directly
    // on-screen without park/unpark thrash or writing [[workspaces]] overrides into config.toml!
    let across = act(
        &mut rt,
        outputs(),
        WorkerAction::MoveWorkspaceToDisplay(DisplayTarget::Next),
    );
    assert_eq!(rt.workspaces.workspace_of(&sec_win), Some(ws(7)));
    assert_eq!(across.active, vec![ws(7), sec_ws(7)]);
    assert!(
        !rt.backend.parked_writes.contains(&sec_win),
        "moved window moved on-screen without park/unpark thrash"
    );
    assert!(rt.backend.persisted_monitors.is_empty());
}

#[test]
fn route_rules_target_focused_display_workspace_in_per_display_mode() {
    let main_win = window(10);
    let routed_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 3,
            launched_at: 1,
        },
        window_id: 30,
    };
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let config = per_display_config(
        "[[rules]]\nbundle_id = \"com.example.Routed\"\naction = \"route\"\nworkspace = 3\n",
    );
    let mut rt = runtime_with_config(backend, config);
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);

    // Focus empty Secondary via ⌥L, then open com.example.Routed (even with frame on Main):
    // route workspace = 3 resolves to Secondary's Workspace 3!
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    assert_eq!(rt.focus.history().current, Some(sec_ws(1)));

    rt.backend.frames.insert(routed_win.clone(), frame(100));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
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
                    id: routed_win.app.clone(),
                    bundle_id: "com.example.Routed".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: routed_win.clone(),
                    frame: frame(100),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);

    assert_eq!(rt.workspaces.workspace_of(&routed_win), Some(sec_ws(3)));
    assert!(rt.parked.contains_key(&routed_win));
}

#[test]
fn disconnecting_secondary_display_rehomes_visible_and_parked_windows_onto_main() {
    let main_win = window(10);
    let sec_vis = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 1,
        },
        window_id: 20,
    };
    let sec_hidden = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 3,
            launched_at: 1,
        },
        window_id: 30,
    };
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    backend.frames.insert(sec_vis.clone(), frame(1050));
    backend.frames.insert(sec_hidden.clone(), frame(1100));
    let mut rt = runtime_with_config(backend, per_display_config(""));
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);
    bind(&mut rt, sec_ws(1), &sec_vis);
    bind(&mut rt, sec_ws(2), &sec_hidden);

    // Park sec_hidden onto Secondary's Workspace 2.
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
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
                    id: sec_vis.app.clone(),
                    bundle_id: "com.example.SecVis".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: sec_vis.clone(),
                    frame: frame(1050),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: sec_hidden.app.clone(),
                    bundle_id: "com.example.SecHidden".into(),
                },
                focused: None,
                windows: Vec::new(),
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert!(rt.parked.contains_key(&sec_hidden));

    // Unplug Secondary: only Main remains.
    let single = macos::DisplayOutputs::new(vec![outputs().main().clone()]).unwrap();
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
                windows: vec![crate::ObservedWindow {
                    id: main_win.clone(),
                    frame: rt.backend.frames[&main_win],
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: sec_vis.app.clone(),
                    bundle_id: "com.example.SecVis".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: sec_vis.clone(),
                    frame: rt.backend.frames[&sec_vis],
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    let status = act(&mut rt, single.clone(), WorkerAction::Retile);

    assert_eq!(status.active, vec![ws(1)]);
    assert_eq!(rt.workspaces.workspace_of(&main_win), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&sec_vis), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&sec_hidden), Some(ws(2)));
    // Recovery frame for parked sec_hidden was clamped onto Main (0..1000), never stranded on Secondary!
    let recovery = rt.parked.get(&sec_hidden).copied().unwrap();
    assert!(
        single.main().frame.contains_center(recovery),
        "clamped recovery onto Main: {recovery:?}"
    );
    rt.workspaces.state().validate().unwrap();
}

#[test]
fn clamshell_and_primary_display_swap_rehome_extra_pool_without_duplicate_main_pools() {
    let main_win = window(10);
    let sec_vis = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 1,
        },
        window_id: 20,
    };
    let sec_hidden = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 3,
            launched_at: 1,
        },
        window_id: 30,
    };
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    backend.frames.insert(sec_vis.clone(), frame(1050));
    backend.frames.insert(sec_hidden.clone(), frame(1100));
    let mut rt = runtime_with_config(backend, per_display_config(""));
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);
    bind(&mut rt, sec_ws(1), &sec_vis);
    bind(&mut rt, sec_ws(2), &sec_hidden);

    // Park sec_hidden on Secondary's Workspace 2.
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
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
                    id: sec_vis.app.clone(),
                    bundle_id: "com.example.SecVis".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: sec_vis.clone(),
                    frame: frame(1050),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: sec_hidden.app.clone(),
                    bundle_id: "com.example.SecHidden".into(),
                },
                focused: None,
                windows: Vec::new(),
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert!(rt.parked.contains_key(&sec_hidden));

    // Close laptop lid (clamshell mode): "secondary-id" is still connected, now as is_main = true!
    let clamshell = macos::DisplayOutputs::new(vec![macos::DisplayOutput {
        id: "secondary-id".into(),
        name: "Secondary".into(),
        frame: crate::Rect {
            x: 0,
            y: 0,
            width: 1000,
            height: 800,
        },
        is_main: true,
    }])
    .unwrap();
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
                windows: vec![crate::ObservedWindow {
                    id: main_win.clone(),
                    frame: rt.backend.frames[&main_win],
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: sec_vis.app.clone(),
                    bundle_id: "com.example.SecVis".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: sec_vis.clone(),
                    frame: rt.backend.frames[&sec_vis],
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    let status = act(&mut rt, clamshell.clone(), WorkerAction::Retile);

    assert_eq!(status.active, vec![ws(1)]);
    assert!(!rt.workspaces.is_enabled(sec_ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&main_win), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&sec_vis), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&sec_hidden), Some(ws(2)));
    let recovery = rt.parked.get(&sec_hidden).copied().unwrap();
    assert!(clamshell.main().frame.contains_center(recovery));
    rt.workspaces.state().validate().unwrap();
}

#[test]
fn launch_on_switch_works_per_display_and_routes_arriving_window_to_secondary_pool() {
    let main_win = window(10);
    let launched_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 9,
            launched_at: 1,
        },
        window_id: 90,
    };
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let config =
        per_display_config("[[workspaces]]\nworkspace = 2\nlaunch = \"com.example.Notes\"\n");
    let mut rt = runtime_with_config(backend, config);
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);

    // Focus empty Secondary (sec_ws(1)), then press ⌥2: switches Secondary to sec_ws(2) and launches Notes!
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    let switched = act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(2)));
    assert_eq!(switched.active, vec![ws(1), sec_ws(2)]);
    assert!(
        rt.backend
            .calls
            .contains(&BackendCall::LaunchApplication("com.example.Notes".into()))
    );

    // Notes opens its initial window on Main's coordinates while Secondary shows sec_ws(2):
    // pending launch routes it straight onto sec_ws(2) on Secondary!
    rt.backend.frames.insert(launched_win.clone(), frame(100));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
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
                    bundle_id: "com.example.Notes".into(),
                },
                focused: None,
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
    assert_eq!(rt.workspaces.workspace_of(&launched_win), Some(sec_ws(2)));
    assert!(rt.backend.frames[&launched_win].x >= 1000);
}

#[test]
fn relaunched_routed_app_keeps_remembered_display_pool_and_split_weights() {
    let main_win = window(10);
    let coder_v1 = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 20,
            launched_at: 1,
        },
        window_id: 200,
    };
    let logs = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 30,
            launched_at: 1,
        },
        window_id: 300,
    };
    let config = per_display_config(
        "[[rules]]\nbundle_id = \"com.example.Coder\"\naction = \"route\"\nworkspace = 2\n\
         [[rules]]\nbundle_id = \"com.example.Logs\"\naction = \"route\"\nworkspace = 2\n",
    );
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    let mut rt = runtime_with_config(backend, config);
    rt.restore_window_memory(crate::window_memory::WindowMemory::default());
    rt.memory.started_at = Some(rt.backend.now() - crate::app::memory::RECALL_WINDOW);
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);

    // Focus Secondary and switch Secondary to sec_ws(2), then open Coder and Logs there at 70/30.
    act(&mut rt, outputs(), WorkerAction::Focus(Direction::Right));
    act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(2)));
    rt.backend.frames.insert(coder_v1.clone(), frame(1050));
    rt.backend.frames.insert(logs.clone(), frame(1550));
    rt.backend.focused = Some(coder_v1.clone());
    rt.backend.frontmost = Some(coder_v1.app.clone());
    let obs_two = |coder: &crate::PhysicalWindowId,
                   coder_rect: crate::Rect,
                   logs_rect: crate::Rect,
                   main_rect: crate::Rect| crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: main_win.clone(),
                    frame: main_rect,
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: coder.app.clone(),
                    bundle_id: "com.example.Coder".into(),
                },
                focused: Some(coder.clone()),
                windows: vec![crate::ObservedWindow {
                    id: coder.clone(),
                    frame: coder_rect,
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: logs.app.clone(),
                    bundle_id: "com.example.Logs".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: logs.clone(),
                    frame: logs_rect,
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    };
    rt.backend.observation = Some(obs_two(
        &coder_v1,
        frame(1050),
        frame(1550),
        rt.backend.frames[&main_win],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    act(
        &mut rt,
        outputs(),
        WorkerAction::ResizeTo(crate::Axis::Horizontal, 700),
    );
    assert_eq!(rt.backend.frames[&coder_v1].width, 700);
    assert_eq!(rt.backend.frames[&logs].width, 300);

    // Settle window memory on sec_ws(2).
    rt.backend.observation = Some(obs_two(
        &coder_v1,
        rt.backend.frames[&coder_v1],
        rt.backend.frames[&logs],
        rt.backend.frames[&main_win],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    rt.backend
        .advance(crate::app::memory::MEMORY_SETTLE + Duration::from_secs(1));
    rt.backend.observation = Some(obs_two(
        &coder_v1,
        rt.backend.frames[&coder_v1],
        rt.backend.frames[&logs],
        rt.backend.frames[&main_win],
    ));
    act(&mut rt, outputs(), WorkerAction::Retile);
    assert!(rt.memory.memory.get("com.example.Coder").is_some());

    // Hide sec_ws(2) by switching Secondary back to sec_ws(1), then focus Main (ws(1)).
    act(&mut rt, outputs(), WorkerAction::SwitchWorkspace(ws(1)));
    rt.backend.focused = Some(main_win.clone());
    rt.backend.frontmost = Some(main_win.app.clone());
    act(&mut rt, outputs(), WorkerAction::SelectWorkspace(ws(1)));

    // Coder quits while hidden on sec_ws(2) and relaunches within RELAUNCH_WINDOW, spawning on Main!
    let mut running: HashSet<AppInstanceId> = [main_win.app.clone(), logs.app.clone()]
        .into_iter()
        .collect();
    rt.backend.frames.remove(&coder_v1);
    rt.backend.running_apps = Some(running.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: main_win.app.clone(),
                bundle_id: "com.example.Main".into(),
            },
            focused: Some(main_win.clone()),
            windows: vec![crate::ObservedWindow {
                id: main_win.clone(),
                frame: rt.backend.frames[&main_win],
                resizable: true,
                title: None,
                document: None,
            }],
        }],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);

    let coder_v2 = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 21,
            launched_at: 2,
        },
        window_id: 201,
    };
    running.insert(coder_v2.app.clone());
    rt.backend.running_apps = Some(running);
    rt.backend.advance(Duration::from_secs(2));
    rt.backend.frames.insert(coder_v2.clone(), frame(100));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
                windows: vec![crate::ObservedWindow {
                    id: main_win.clone(),
                    frame: rt.backend.frames[&main_win],
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: coder_v2.app.clone(),
                    bundle_id: "com.example.Coder".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: coder_v2.clone(),
                    frame: frame(100),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);

    // Relaunched Coder returns to Secondary's sec_ws(2) (NOT Main's ws(2)) AND keeps its 700/300 split!
    assert_eq!(rt.workspaces.workspace_of(&coder_v2), Some(sec_ws(2)));
    assert_eq!(
        rt.workspaces.workspace_of(&coder_v2),
        rt.workspaces.workspace_of(&logs)
    );
    act(&mut rt, outputs(), WorkerAction::SelectWorkspace(sec_ws(2)));
    assert_eq!(rt.backend.frames[&coder_v2].x, 1000);
    assert_eq!(rt.backend.frames[&coder_v2].width, 700);
    assert_eq!(rt.backend.frames[&logs].width, 300);
}

#[test]
fn numbered_workspace_route_ignores_leftover_monitor_while_named_workspace_keeps_it() {
    let m = WorkspaceId::named('M').unwrap();
    let main_win = window(10);
    let num_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 40,
            launched_at: 1,
        },
        window_id: 400,
    };
    let named_win = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 50,
            launched_at: 1,
        },
        window_id: 500,
    };
    let config = per_display_config(
        "[[workspaces]]\nworkspace = 3\nmonitor = \"secondary\"\n\
         [[workspaces]]\nworkspace = \"M\"\nmonitor = \"secondary\"\n\
         [[rules]]\nbundle_id = \"com.example.Num\"\naction = \"route\"\nworkspace = 3\n\
         [[rules]]\nbundle_id = \"com.example.Named\"\naction = \"route\"\nworkspace = \"M\"\n",
    );
    let mut backend = FakeBackend {
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_win.clone(), frame(50));
    backend.frames.insert(num_win.clone(), frame(100));
    backend.frames.insert(named_win.clone(), frame(150));
    let mut rt = runtime_with_config(backend, config);
    rt.note_outputs(&outputs());
    bind(&mut rt, ws(1), &main_win);
    assert_eq!(
        rt.workspaces.assignment(m),
        &DisplaySelector::Secondary,
        "named workspaces keep their configured monitor under per_display_workspaces"
    );

    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: main_win.app.clone(),
                    bundle_id: "com.example.Main".into(),
                },
                focused: Some(main_win.clone()),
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
                    id: num_win.app.clone(),
                    bundle_id: "com.example.Num".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: num_win.clone(),
                    frame: frame(100),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: named_win.app.clone(),
                    bundle_id: "com.example.Named".into(),
                },
                focused: None,
                windows: vec![crate::ObservedWindow {
                    id: named_win.clone(),
                    frame: frame(150),
                    resizable: true,
                    title: None,
                    document: None,
                }],
            },
        ],
    });
    act(&mut rt, outputs(), WorkerAction::Retile);

    assert_eq!(
        rt.workspaces.workspace_of(&num_win),
        Some(ws(3)),
        "numbered workspace route must ignore leftover [[workspaces]] monitor = secondary and follow focused Main"
    );
    assert_eq!(rt.workspaces.workspace_of(&named_win), Some(m));
    let named_recovery = rt.parked.get(&named_win).copied().unwrap();
    assert!(
        named_recovery.x >= 1000,
        "named workspace M keeps its secondary monitor recovery frame: {named_recovery:?}"
    );
}

#[test]
fn per_display_named_workspaces_boot_switch_restart_and_unplug_cleanly() {
    let outs = outputs();
    let ext = outs.displays()[1].id.clone();
    let named_a = WorkspaceId::named('A').unwrap();
    let main_only = macos::DisplayOutputs::new(vec![outs.main().clone()]).unwrap();
    let visible_on_ext = |rt: &WorkspaceRuntime<FakeBackend>| {
        rt.visible_workspaces(&outs)
            .iter()
            .find(|resolved| resolved.display_id == ext)
            .map(|resolved| resolved.workspace)
    };

    // 1. monitor = '<ext>' cold boots onto pool workspace 1 (not A), and restart preserves pool workspace 3.
    let cfg_uuid = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = '{ext}'\n"
    ))
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), cfg_uuid.clone());
    rt.sync_display_pools(&outs);
    let pool1_ws1 = WorkspaceId::for_pool(1, 1).unwrap();
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();
    assert_eq!(visible_on_ext(&rt), Some(pool1_ws1));

    rt.workspaces.switch_on(&ext, pool1_ws3, Some(pool1_ws1));
    let saved_ws3 = rt.workspaces.state();
    let mut restarted = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        cfg_uuid.clone(),
        Some(saved_ws3),
    );
    restarted.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&restarted), Some(pool1_ws3));

    // Switching to A and restarting preserves A on ext.
    restarted
        .workspaces
        .switch_on(&ext, named_a, Some(pool1_ws3));
    let saved_a = restarted.workspaces.state();
    let mut restarted_a = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        cfg_uuid,
        Some(saved_a),
    );
    restarted_a.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&restarted_a), Some(named_a));

    // Unplug + reconnect while showing A preserves A; while showing pool ws 3 restores pool ws 1.
    restarted_a.sync_display_pools(&main_only);
    restarted_a.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&restarted_a), Some(named_a));
    rt.sync_display_pools(&main_only);
    rt.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&rt), Some(pool1_ws1));

    // 2. monitor = 'secondary': switching to A AFTER initial sync_display_pools works,
    //    unplug while showing A restores A, and unplug after switching away to pool ws 2 restores pool ws 1.
    let cfg_sec = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let mut rt_sec = runtime_with_config(FakeBackend::default(), cfg_sec);
    rt_sec.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&rt_sec), Some(pool1_ws1));
    rt_sec.workspaces.switch_on(&ext, named_a, Some(pool1_ws1));
    assert_eq!(visible_on_ext(&rt_sec), Some(named_a));

    rt_sec.sync_display_pools(&main_only);
    rt_sec.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&rt_sec), Some(named_a));

    let pool1_ws2 = WorkspaceId::for_pool(1, 2).unwrap();
    rt_sec.workspaces.switch_on(&ext, pool1_ws2, Some(named_a));
    assert_eq!(visible_on_ext(&rt_sec), Some(pool1_ws2));
    rt_sec.sync_display_pools(&main_only);
    rt_sec.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&rt_sec), Some(pool1_ws1));
}

#[test]
fn menu_number_shortcuts_bind_only_to_focused_display() {
    let mut rt = runtime_with_config(FakeBackend::default(), per_display_config(""));
    let menu = rt.status(0, &outputs()).menu;
    assert!(menu[0].bind_number_shortcuts && !menu[1].bind_number_shortcuts);
    rt.record_focused_workspace(sec_ws(1));
    let menu = rt.status(0, &outputs()).menu;
    assert!(!menu[0].bind_number_shortcuts && menu[1].bind_number_shortcuts);
}
