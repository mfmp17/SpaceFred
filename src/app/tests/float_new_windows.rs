//! Tests for `[settings] float_new_windows = true` (#905).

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

fn float_default_config(extra: &str) -> Config {
    Config::parse(&format!(
        "version = 1\n[settings]\nfloat_new_windows = true\n{extra}"
    ))
    .unwrap()
}

fn obs(id: &crate::PhysicalWindowId, frame: crate::Rect) -> crate::ObservedWindow {
    crate::ObservedWindow {
        id: id.clone(),
        frame,
        resizable: true,
        title: None,
        document: None,
    }
}

fn complete_app(
    id: AppInstanceId,
    bundle_id: &str,
    focused: Option<crate::PhysicalWindowId>,
    windows: Vec<crate::ObservedWindow>,
) -> crate::AppObservation {
    crate::AppObservation::Complete {
        app: crate::ObservedApplication {
            id,
            bundle_id: bundle_id.into(),
        },
        focused,
        windows,
    }
}

#[test]
fn new_window_floats_without_resizing_existing_tiles_and_toggle_float_tiles_into_layout() {
    let cancelled = AtomicBool::new(false);
    let existing_a = app_window(1, 10);
    let existing_b = app_window(2, 20);
    let third = app_window(3, 30);
    let third_native = rect(180, 120, 480, 360);

    let mut backend = FakeBackend::default();
    backend.frames.insert(existing_a.clone(), frame(1));
    backend.frames.insert(existing_b.clone(), frame(2));
    backend.frames.insert(third.clone(), third_native);
    backend.focused = Some(third.clone());
    backend.frontmost = Some(third.app.clone());
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![
            complete_app(
                existing_a.app.clone(),
                "com.example.A",
                None,
                vec![obs(&existing_a, frame(1))],
            ),
            complete_app(
                existing_b.app.clone(),
                "com.example.B",
                None,
                vec![obs(&existing_b, frame(2))],
            ),
            complete_app(
                third.app.clone(),
                "com.example.C",
                Some(third.clone()),
                vec![obs(&third, third_native)],
            ),
        ],
    });

    let mut rt = runtime(backend);
    rt.config = float_default_config("layout = \"columns\"\n");
    bind(&mut rt, WorkspaceId::ONE, &existing_a);
    bind(&mut rt, WorkspaceId::ONE, &existing_b);

    rt.cycle(outputs(), &cancelled).unwrap();
    let frame_a_before = rt.backend.frames[&existing_a];
    let frame_b_before = rt.backend.frames[&existing_b];
    assert!(rt.workspaces.is_manual_float(&third));
    assert_eq!(
        rt.workspaces.floating_workspace_of(&third),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(rt.backend.frames[&third], third_native);
    assert_eq!(
        rt.workspaces.workspace_of(&existing_a),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        rt.workspaces.workspace_of(&existing_b),
        Some(WorkspaceId::ONE)
    );

    // Second cycle still preserves the two tiles untouched and keeps `third` floating.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.backend.frames[&existing_a], frame_a_before);
    assert_eq!(rt.backend.frames[&existing_b], frame_b_before);
    assert!(rt.workspaces.is_manual_float(&third));

    // Pressing Option+Shift+Space (`toggle_float`) promotes `third` into the Columns layout.
    rt.toggle_float(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&third), Some(WorkspaceId::ONE));
    assert!(!rt.workspaces.is_manual_float(&third));
    assert_eq!(rt.workspaces.windows(WorkspaceId::ONE).len(), 3);
    // All three columns share equal width (~333 pt on 1000 pt Main display).
    assert!(rt.backend.frames[&third].width < frame_a_before.width);
    // Subsequent cycle keeps `third` tiled even with `float_new_windows = true`.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&third), Some(WorkspaceId::ONE));
}

#[test]
fn turning_float_new_windows_off_keeps_already_floated_windows_floating() {
    let cancelled = AtomicBool::new(false);
    let win = app_window(1, 10);
    let native = rect(140, 110, 500, 380);
    let mut backend = FakeBackend::default();
    backend.frames.insert(win.clone(), native);
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            win.app.clone(),
            "com.example.App",
            Some(win.clone()),
            vec![obs(&win, native)],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_manual_float(&win));

    // Turning `float_new_windows` back off must NOT hijack windows that floated as manual.
    rt.config = Config::default();
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_manual_float(&win));
    assert_eq!(rt.workspaces.workspace_of(&win), None);
}

#[test]
fn explicit_tile_rule_overrides_float_default_and_route_rule_floats_on_target_workspace() {
    let cancelled = AtomicBool::new(false);
    let tiled_win = app_window(1, 10);
    let routed_win = app_window(2, 20);
    let launch_win = app_window(3, 30);
    let native = rect(120, 90, 500, 380);
    let mut backend = FakeBackend::default();
    backend.frames.insert(tiled_win.clone(), native);
    backend.frames.insert(routed_win.clone(), native);
    backend.frames.insert(launch_win.clone(), native);
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![
            complete_app(
                tiled_win.app.clone(),
                "com.example.Tiled",
                None,
                vec![obs(&tiled_win, native)],
            ),
            complete_app(
                routed_win.app.clone(),
                "com.example.Routed",
                None,
                vec![obs(&routed_win, native)],
            ),
            complete_app(
                launch_win.app.clone(),
                "com.example.Launch",
                None,
                vec![obs(&launch_win, native)],
            ),
        ],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config(concat!(
        "\n[[rules]]\nbundle_id = \"com.example.Tiled\"\naction = \"tile\"\n",
        "\n[[rules]]\nbundle_id = \"com.example.Routed\"\naction = \"route\"\nworkspace = 2\n",
        "\n[[workspaces]]\nworkspace = 3\nlaunch = \"com.example.Launch\"\n",
    ));
    // Switching to Workspace 3 via action launches `com.example.Launch`, then return to
    // Workspace 1 so the launched window routes across workspaces and clears `pending_launch`.
    rt.execute(
        WorkerCommand::Action(WorkerAction::SwitchWorkspace(WorkspaceId::THREE), outputs()),
        &cancelled,
    );
    assert_eq!(
        rt.pending_launch_workspace("com.example.Launch"),
        Some(WorkspaceId::THREE)
    );
    rt.execute(
        WorkerCommand::Action(WorkerAction::SwitchWorkspace(WorkspaceId::ONE), outputs()),
        &cancelled,
    );

    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.workspace_of(&tiled_win),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        rt.workspaces.floating_workspace_of(&routed_win),
        Some(WorkspaceId::TWO)
    );
    assert!(rt.workspaces.is_manual_float(&routed_win));
    assert_eq!(
        rt.workspaces.floating_workspace_of(&launch_win),
        Some(WorkspaceId::THREE)
    );
    assert!(
        rt.pending_launch_workspace("com.example.Launch").is_none(),
        "floating a workspace-launched window under float_new_windows must clear pending launch"
    );
}

#[test]
fn relaunch_recalls_remembered_tile_while_subsequent_new_window_floats() {
    let cancelled = AtomicBool::new(false);
    let first_run = app_window(10, 100);
    let relaunched = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 11,
            launched_at: 2,
        },
        window_id: 101,
    };
    let second_cmd_n = crate::PhysicalWindowId {
        app: relaunched.app.clone(),
        window_id: 102,
    };
    let native = rect(140, 100, 500, 380);

    let mut backend = FakeBackend::default();
    backend.frames.insert(first_run.clone(), frame(1));
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            first_run.app.clone(),
            "com.example.Browser",
            Some(first_run.clone()),
            vec![obs(&first_run, frame(1))],
        )],
    });
    let mut rt = runtime(backend);
    rt.restore_window_memory(crate::window_memory::WindowMemory::default());
    rt.config = float_default_config("");
    rt.backend.running_apps = Some(HashSet::from([first_run.app.clone()]));
    bind(&mut rt, WorkspaceId::ONE, &first_run);
    for c in 1..=2 {
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: c,
            mouse_down: false,
            applications: vec![complete_app(
                first_run.app.clone(),
                "com.example.Browser",
                Some(first_run.clone()),
                vec![obs(&first_run, rt.backend.frames[&first_run])],
            )],
        });
        rt.cycle(outputs(), &cancelled).unwrap();
    }
    rt.backend.advance(crate::app::memory::MEMORY_SETTLE);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            first_run.app.clone(),
            "com.example.Browser",
            Some(first_run.clone()),
            vec![obs(&first_run, rt.backend.frames[&first_run])],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.memory.memory.get("com.example.Browser").is_some());

    // Quit browser so `window_memory` keeps its remembered tiled placement.
    rt.backend.running_apps = Some(HashSet::new());
    rt.backend.frames.remove(&first_run);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![crate::AppObservation::Terminated {
            app: first_run.app.clone(),
        }],
    });
    rt.cycle(outputs(), &cancelled).unwrap();

    // Relaunch browser: remembered tiled window restores TILED despite `float_new_windows = true`.
    rt.backend.running_apps = Some(HashSet::from([relaunched.app.clone()]));
    rt.backend.frames.insert(relaunched.clone(), native);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            relaunched.app.clone(),
            "com.example.Browser",
            Some(relaunched.clone()),
            vec![obs(&relaunched, native)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.workspace_of(&relaunched),
        Some(WorkspaceId::ONE),
        "recalled tiled placement must restore tiled even when float_new_windows = true"
    );

    // Opening a brand-new Cmd+N window in the same running browser floats at native size.
    let tiled_frame = rt.backend.frames[&relaunched];
    rt.backend.frames.insert(second_cmd_n.clone(), native);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 4,
        mouse_down: false,
        applications: vec![complete_app(
            relaunched.app.clone(),
            "com.example.Browser",
            Some(second_cmd_n.clone()),
            vec![obs(&relaunched, tiled_frame), obs(&second_cmd_n, native)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_manual_float(&second_cmd_n));
    assert_eq!(rt.backend.frames[&second_cmd_n], native);
    assert_eq!(rt.backend.frames[&relaunched], tiled_frame);
}

#[test]
fn native_tab_replacement_on_tiled_window_stays_tiled_under_float_new_windows() {
    let cancelled = AtomicBool::new(false);
    let tab1 = app_window(20, 200);
    let tab2 = app_window(20, 201);
    let mut backend = FakeBackend::default();
    backend.frames.insert(tab1.clone(), frame(1));
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            tab1.app.clone(),
            "com.mitchellh.ghostty",
            Some(tab1.clone()),
            vec![obs(&tab1, frame(1))],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tab1);
    rt.cycle(outputs(), &cancelled).unwrap();
    let tile_rect = rt.backend.frames[&tab1];

    // Switch native tab: `tab1` replaced by `tab2` at the exact tile frame with focus.
    rt.backend.frames.remove(&tab1);
    rt.backend.frames.insert(tab2.clone(), tile_rect);
    rt.backend.focused = Some(tab2.clone());
    rt.backend.frontmost = Some(tab2.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![complete_app(
            tab2.app.clone(),
            "com.mitchellh.ghostty",
            Some(tab2.clone()),
            vec![obs(&tab2, tile_rect)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.workspace_of(&tab2),
        Some(WorkspaceId::ONE),
        "incoming native tab of a tiled window must replace its tile instead of floating"
    );
    assert!(!rt.workspaces.is_manual_float(&tab2));
}

#[test]
fn cmd_n_sibling_at_same_frame_as_onscreen_tile_floats_immediately_without_1s_hold() {
    let cancelled = AtomicBool::new(false);
    let tile_a = app_window(30, 300);
    let sibling_b = app_window(30, 301);

    let mut backend = FakeBackend::default();
    backend.frames.insert(tile_a.clone(), frame(1));
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            tile_a.app.clone(),
            "com.example.App",
            Some(tile_a.clone()),
            vec![obs(&tile_a, frame(1))],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tile_a);
    rt.cycle(outputs(), &cancelled).unwrap();
    let tile_frame = rt.backend.frames[&tile_a];

    // Brand-new focused Cmd+N sibling spawns at the EXACT frame of on-screen `tile_a`.
    // Must float immediately (zero 1s `TAB_HANDOFF_SETTLE` hold) so `toggle_float` and `switch`
    // work right away!
    rt.backend.frames.insert(sibling_b.clone(), tile_frame);
    rt.backend.focused = Some(sibling_b.clone());
    rt.backend.frontmost = Some(sibling_b.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![complete_app(
            tile_a.app.clone(),
            "com.example.App",
            Some(sibling_b.clone()),
            vec![obs(&tile_a, tile_frame), obs(&sibling_b, tile_frame)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        rt.workspaces.is_manual_float(&sibling_b),
        "new Cmd+N sibling at on-screen tile frame must float immediately, not be held Ignored"
    );
    // Switching workspaces parks `sibling_b` immediately without leaking.
    rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    assert!(rt.parked.contains_key(&sibling_b));
    // Returning and pressing Option+Shift+Space tiles `sibling_b` without waiting 1s.
    rt.switch(WorkspaceId::ONE, outputs(), &cancelled).unwrap();
    rt.backend.focused = Some(sibling_b.clone());
    rt.toggle_float(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.workspace_of(&sibling_b),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn explicit_tile_rule_overrides_recalled_floating_memory_on_relaunch() {
    let cancelled = AtomicBool::new(false);
    let v1 = app_window(31, 310);
    let v2 = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 32,
            launched_at: 2,
        },
        window_id: 311,
    };
    let native = rect(140, 100, 500, 380);
    let mut backend = FakeBackend::default();
    backend.frames.insert(v1.clone(), native);
    backend.running_apps = Some(HashSet::from([v1.app.clone()]));
    let mut rt = runtime(backend);
    rt.restore_window_memory(crate::window::memory::WindowMemory::default());
    rt.config = float_default_config("");

    // First session under `float_new_windows = true`: `v1` floats and commits `floating: true` to memory.
    for c in 1..=2 {
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: c,
            mouse_down: false,
            applications: vec![complete_app(
                v1.app.clone(),
                "com.example.Notes",
                Some(v1.clone()),
                vec![obs(&v1, native)],
            )],
        });
        rt.cycle(outputs(), &cancelled).unwrap();
    }
    rt.backend.advance(crate::app::memory::MEMORY_SETTLE);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            v1.app.clone(),
            "com.example.Notes",
            Some(v1.clone()),
            vec![obs(&v1, native)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.memory.memory.get("com.example.Notes").unwrap().windows[0].floating);

    // User quits Notes, adds explicit `action = "tile"` rule, and relaunches Notes.
    rt.backend.running_apps = Some(HashSet::new());
    rt.backend.frames.remove(&v1);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 4,
        mouse_down: false,
        applications: vec![crate::AppObservation::Terminated { app: v1.app }],
    });
    rt.cycle(outputs(), &cancelled).unwrap();

    rt.config =
        float_default_config("\n[[rules]]\nbundle_id = \"com.example.Notes\"\naction = \"tile\"\n");
    rt.backend.running_apps = Some(HashSet::from([v2.app.clone()]));
    rt.backend.frames.insert(v2.clone(), native);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 5,
        mouse_down: false,
        applications: vec![complete_app(
            v2.app.clone(),
            "com.example.Notes",
            Some(v2.clone()),
            vec![obs(&v2, native)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.workspace_of(&v2),
        Some(WorkspaceId::ONE),
        "explicit action = tile must override recalled floating = true on relaunch"
    );
    assert!(!rt.workspaces.is_manual_float(&v2));
}

#[test]
fn non_resizable_splash_does_not_consume_route_or_launch_for_main_default_float() {
    let cancelled = AtomicBool::new(false);
    let splash = app_window(33, 330);
    let main_win = app_window(33, 331);
    let splash_rect = rect(300, 260, 320, 200);
    let main_rect = rect(120, 90, 700, 500);
    let mut splash_obs = obs(&splash, splash_rect);
    splash_obs.resizable = false;

    let mut backend = FakeBackend::default();
    backend.frames.insert(splash.clone(), splash_rect);
    let mut rt = runtime(backend);
    rt.config = float_default_config(
        "\n[[rules]]\nbundle_id = \"com.example.Ide\"\naction = \"route\"\nworkspace = 2\n",
    );
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            splash.app.clone(),
            "com.example.Ide",
            Some(splash.clone()),
            vec![splash_obs.clone()],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.floating_workspace_of(&splash),
        Some(WorkspaceId::TWO)
    );

    // Main resizable window arrives while the non-resizable splash is still open: MUST route to 2.
    rt.backend.frames.insert(main_win.clone(), main_rect);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![complete_app(
            splash.app.clone(),
            "com.example.Ide",
            Some(main_win.clone()),
            vec![splash_obs, obs(&main_win, main_rect)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.floating_workspace_of(&main_win),
        Some(WorkspaceId::TWO),
        "automatic non-resizable splash must not consume first-window route for main default float"
    );
    assert!(rt.workspaces.is_manual_float(&main_win));
}

mod edge_cases;
