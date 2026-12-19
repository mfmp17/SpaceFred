use super::super::switching::{LAUNCH_DEBOUNCE, LAUNCH_ROUTE_TIMEOUT};
use super::*;

fn press(runtime: &mut WorkspaceRuntime<FakeBackend>, action: WorkerAction) -> CycleStatus {
    let cancelled = AtomicBool::new(false);
    let Some(WorkerResult::Status { result, .. }) =
        runtime.execute(WorkerCommand::Action(action, outputs()), &cancelled)
    else {
        panic!("an action reports status");
    };
    result.unwrap()
}

fn observe_cycle(runtime: &mut WorkspaceRuntime<FakeBackend>) -> CycleStatus {
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap()
}

fn launch_calls(runtime: &WorkspaceRuntime<FakeBackend>) -> Vec<String> {
    runtime
        .backend
        .calls
        .iter()
        .filter_map(|call| match call {
            BackendCall::LaunchApplication(bundle_id) => Some(bundle_id.clone()),
            _ => None,
        })
        .collect()
}

fn app_window(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: pid as u64,
        },
        window_id,
    }
}

#[test]
fn switch_launches_closed_app_debounces_repeats_and_routes_arriving_window() {
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let two = WorkspaceId::TWO;

    // First press switches to workspace 2 immediately and launches Slack once.
    press(&mut rt, WorkerAction::SwitchWorkspace(two));
    assert_eq!(rt.workspaces.active_for(&DisplaySelector::Main), Some(two));
    assert_eq!(launch_calls(&rt), vec!["com.tinyspeck.slackmacgap"]);

    // Rapid repeat presses within LAUNCH_DEBOUNCE do not re-spawn open(1).
    rt.backend.advance(Duration::from_millis(400));
    press(&mut rt, WorkerAction::SwitchWorkspace(two));
    assert_eq!(launch_calls(&rt), vec!["com.tinyspeck.slackmacgap"]);

    // Even if the user switches back to workspace 1 before Slack finishes starting,
    // the arriving initial window routes onto workspace 2 without a [[rules]] entry.
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::ONE));
    let slack = app_window(42, 200);
    let slack_frame = frame(80);
    rt.backend.frames.insert(slack.clone(), slack_frame);
    rt.backend.server_frames.insert(slack.clone(), slack_frame);
    rt.backend.observation = Some(observation_for(
        "com.tinyspeck.slackmacgap",
        &slack,
        slack_frame,
    ));
    observe_cycle(&mut rt);
    assert_eq!(rt.workspaces.workspace_of(&slack), Some(two));
    assert!(rt.parked.contains_key(&slack));

    // A second Slack window opened later adopts on the active workspace (1), not 2.
    let slack_second = app_window(42, 201);
    let second_frame = frame(240);
    rt.backend.frames.insert(slack_second.clone(), second_frame);
    rt.backend
        .server_frames
        .insert(slack_second.clone(), second_frame);
    rt.backend.observation = Some(observation_for_windows(
        "com.tinyspeck.slackmacgap",
        &slack_second,
        &[(slack_second.clone(), second_frame)],
    ));
    observe_cycle(&mut rt);
    assert_eq!(
        rt.workspaces.workspace_of(&slack_second),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn switch_focuses_live_app_on_target_workspace_without_launching_and_still_cycles_on_repeat() {
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let editor_on_one = app_window(10, 10);
    let notes_on_two = app_window(20, 20);
    let slack_on_two = app_window(30, 30);
    let mut backend = FakeBackend {
        focused: Some(editor_on_one.clone()),
        frontmost: Some(editor_on_one.app.clone()),
        ..FakeBackend::default()
    };
    for (idx, win) in [&editor_on_one, &notes_on_two, &slack_on_two]
        .into_iter()
        .enumerate()
    {
        let rect = frame(40 + idx as i32 * 250);
        backend.frames.insert(win.clone(), rect);
        backend.server_frames.insert(win.clone(), rect);
    }
    let mut rt = runtime_with_config(backend, config);
    rt.memory
        .bundles
        .insert(editor_on_one.app.clone(), "com.apple.dt.Xcode".into());
    rt.memory
        .bundles
        .insert(notes_on_two.app.clone(), "com.apple.Notes".into());
    rt.memory
        .bundles
        .insert(slack_on_two.app.clone(), "com.tinyspeck.slackmacgap".into());
    bind(&mut rt, WorkspaceId::ONE, &editor_on_one);
    bind(&mut rt, WorkspaceId::TWO, &notes_on_two);
    bind(&mut rt, WorkspaceId::TWO, &slack_on_two);
    // Even though Notes was remembered last on workspace 2, switching to 2
    // focuses workspace 2's configured launch app (Slack) without launching.
    rt.workspaces
        .remember_focus(WorkspaceId::TWO, &notes_on_two);

    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(launch_calls(&rt).is_empty());
    assert_eq!(rt.backend.focused, Some(slack_on_two.clone()));

    // Pressing Option+2 again while already focused on workspace 2 still cycles tiles.
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(launch_calls(&rt).is_empty());
    assert_eq!(rt.backend.focused, Some(notes_on_two));
}

#[test]
fn switch_does_not_launch_or_steal_when_app_is_already_open_on_another_workspace() {
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let slack_on_three = app_window(30, 30);
    let mut backend = FakeBackend::default();
    backend.frames.insert(slack_on_three.clone(), frame(60));
    backend
        .server_frames
        .insert(slack_on_three.clone(), frame(60));
    let mut rt = runtime_with_config(backend, config);
    rt.memory.bundles.insert(
        slack_on_three.app.clone(),
        "com.tinyspeck.slackmacgap".into(),
    );
    bind(&mut rt, WorkspaceId::THREE, &slack_on_three);

    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert!(launch_calls(&rt).is_empty());
    assert_eq!(
        rt.workspaces.workspace_of(&slack_on_three),
        Some(WorkspaceId::THREE)
    );
}

#[test]
fn named_workspace_enabled_solely_by_launch_switches_relaunches_after_debounce_and_beats_recall() {
    let m = WorkspaceId::named('M').unwrap();
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = "M"
launch = "com.apple.Music"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    assert!(rt.workspaces.is_enabled(m));

    // Seed window memory on workspace 3 during the startup recall window to ensure
    // a workspace-triggered launch routes to M rather than recalling workspace 3.
    let mut memory = crate::window_memory::WindowMemory::default();
    memory.record(
        "com.apple.Music",
        vec![crate::window_memory::RememberedWindow {
            workspace: WorkspaceId::THREE,
            frame: frame(100),
            floating: false,
            tile: None,
            title: None,
            document: None,
        }],
        1,
    );
    rt.memory.memory = memory;

    press(&mut rt, WorkerAction::SwitchWorkspace(m));
    assert_eq!(launch_calls(&rt), vec!["com.apple.Music"]);

    // After LAUNCH_DEBOUNCE elapses while still closed, pressing again retries.
    rt.backend.advance(LAUNCH_DEBOUNCE);
    press(&mut rt, WorkerAction::SwitchWorkspace(m));
    assert_eq!(
        launch_calls(&rt),
        vec!["com.apple.Music", "com.apple.Music"]
    );

    // Switch back to 1; Music opens within LAUNCH_ROUTE_TIMEOUT and lands on M, not 3.
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::ONE));
    let music = app_window(77, 700);
    let music_frame = frame(100);
    rt.backend.frames.insert(music.clone(), music_frame);
    rt.backend.server_frames.insert(music.clone(), music_frame);
    rt.backend.observation = Some(observation_for("com.apple.Music", &music, music_frame));
    observe_cycle(&mut rt);
    assert_eq!(rt.workspaces.workspace_of(&music), Some(m));

    // Past LAUNCH_ROUTE_TIMEOUT, stale pending entries expire cleanly.
    rt.backend.advance(LAUNCH_ROUTE_TIMEOUT);
    observe_cycle(&mut rt);
    assert!(rt.pending_launch_workspace("com.apple.Music").is_none());
}

#[test]
fn hidden_scratchpad_window_prevents_duplicate_launch_until_closed() {
    let config = Config::parse(
        r#"
version = 1
[labs]
scratchpad = true
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let slack = app_window(45, 450);
    let rect = frame(80);
    let mut backend = FakeBackend {
        focused: Some(slack.clone()),
        frontmost: Some(slack.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(slack.clone(), rect);
    backend.server_frames.insert(slack.clone(), rect);
    let mut rt = runtime_with_config(backend, config);
    rt.memory
        .bundles
        .insert(slack.app.clone(), "com.tinyspeck.slackmacgap".into());
    bind(&mut rt, WorkspaceId::ONE, &slack);

    // Hide Slack into the Scratchpad (shown_on = None, parked off-screen).
    press(
        &mut rt,
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Mark),
    );
    assert!(rt.workspaces.scratchpad().contains(&slack));
    assert_eq!(
        rt.workspaces.scratchpad().entry(&slack).unwrap().shown_on,
        None
    );

    // Measure baseline window_server_frames calls on a non-launch switch, then verify
    // activate_or_launch_for_workspace adds at most 1 call across live + scratchpad checks.
    rt.backend.server_frames_calls = 0;
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::THREE));
    let baseline_calls = rt.backend.server_frames_calls;

    // Switching to workspace 2 sees the live hidden Scratchpad window and does not launch.
    rt.backend.server_frames_calls = 0;
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(launch_calls(&rt).is_empty());
    assert_eq!(rt.backend.server_frames_calls, baseline_calls + 1);

    // Once that hidden Scratchpad window closes, switching launches Slack cleanly.
    rt.backend.frames.remove(&slack);
    rt.backend.server_frames.remove(&slack);
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert_eq!(launch_calls(&rt), vec!["com.tinyspeck.slackmacgap"]);
}

#[test]
fn splash_screen_keeps_pending_route_alive_while_rule_float_and_tile_settle_accurately() {
    // 1. Non-resizable startup splash must not consume pending launch route, even across
    //    a repeat switch while the splash is visible on the target workspace.
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    let two = WorkspaceId::TWO;
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::FOUR));
    rt.backend.server_frames_calls = 0;
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::THREE));
    let baseline_empty_switch = rt.backend.server_frames_calls;
    rt.backend.server_frames_calls = 0;
    press(&mut rt, WorkerAction::SwitchWorkspace(two));
    assert_eq!(
        rt.backend.server_frames_calls, baseline_empty_switch,
        "empty workspaces short-circuit before querying window_server_frames"
    );

    let splash = app_window(50, 500);
    let splash_rect = crate::Rect {
        x: 200,
        y: 200,
        width: 300,
        height: 200,
    };
    rt.backend.frames.insert(splash.clone(), splash_rect);
    rt.backend.server_frames.insert(splash.clone(), splash_rect);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: splash.app.clone(),
                bundle_id: "com.tinyspeck.slackmacgap".into(),
            },
            focused: Some(splash.clone()),
            windows: vec![crate::ObservedWindow {
                id: splash.clone(),
                frame: splash_rect,
                resizable: false,
                title: None,
                document: None,
            }],
        }],
    });
    observe_cycle(&mut rt);
    assert_eq!(rt.workspaces.floating_workspace_of(&splash), Some(two));
    assert_eq!(
        rt.pending_launch_workspace("com.tinyspeck.slackmacgap"),
        Some(two),
        "trait-floated splash must not mark pending launch satisfied"
    );

    // Repeat switch while splash is on workspace 2 still leaves pending route armed.
    press(&mut rt, WorkerAction::SwitchWorkspace(two));
    assert_eq!(
        rt.pending_launch_workspace("com.tinyspeck.slackmacgap"),
        Some(two)
    );

    // User switches back to workspace 1; Slack's main resizable window arrives and routes to 2.
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::ONE));
    let main_win = app_window(50, 501);
    let main_rect = frame(100);
    rt.backend.frames.remove(&splash);
    rt.backend.server_frames.remove(&splash);
    rt.backend.frames.insert(main_win.clone(), main_rect);
    rt.backend.server_frames.insert(main_win.clone(), main_rect);
    rt.backend.observation = Some(observation_for(
        "com.tinyspeck.slackmacgap",
        &main_win,
        main_rect,
    ));
    observe_cycle(&mut rt);
    assert_eq!(rt.workspaces.workspace_of(&main_win), Some(two));
    assert_eq!(
        rt.pending_launch_workspace("com.tinyspeck.slackmacgap"),
        None
    );

    // 2. Explicit `action = "float"` rule on a normal app marks pending launch satisfied.
    let float_cfg = Config::parse(
        r#"
version = 1
[[rules]]
bundle_id = "com.tinyspeck.slackmacgap"
action = "float"
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let mut float_rt = runtime_with_config(FakeBackend::default(), float_cfg);
    press(&mut float_rt, WorkerAction::SwitchWorkspace(two));
    press(
        &mut float_rt,
        WorkerAction::SwitchWorkspace(WorkspaceId::ONE),
    );
    let floated = app_window(60, 600);
    let floated_rect = frame(120);
    float_rt
        .backend
        .frames
        .insert(floated.clone(), floated_rect);
    float_rt
        .backend
        .server_frames
        .insert(floated.clone(), floated_rect);
    float_rt.backend.observation = Some(observation_for(
        "com.tinyspeck.slackmacgap",
        &floated,
        floated_rect,
    ));
    observe_cycle(&mut float_rt);
    assert_eq!(
        float_rt.workspaces.floating_workspace_of(&floated),
        Some(two)
    );
    assert_eq!(
        float_rt.pending_launch_workspace("com.tinyspeck.slackmacgap"),
        None,
        "rule-floated window satisfies pending launch immediately"
    );

    // 3. Built-in float (`com.apple.Stickies`) with `action = "tile"` tiles onto 2 and settles.
    let tile_cfg = Config::parse(
        r#"
version = 1
[[rules]]
bundle_id = "com.apple.Stickies"
action = "tile"
[[workspaces]]
workspace = 2
launch = "com.apple.Stickies"
"#,
    )
    .unwrap();
    let mut tile_rt = runtime_with_config(FakeBackend::default(), tile_cfg);
    press(&mut tile_rt, WorkerAction::SwitchWorkspace(two));
    press(
        &mut tile_rt,
        WorkerAction::SwitchWorkspace(WorkspaceId::ONE),
    );
    let stickies = app_window(61, 610);
    let stickies_rect = frame(140);
    tile_rt
        .backend
        .frames
        .insert(stickies.clone(), stickies_rect);
    tile_rt
        .backend
        .server_frames
        .insert(stickies.clone(), stickies_rect);
    tile_rt.backend.observation = Some(observation_for(
        "com.apple.Stickies",
        &stickies,
        stickies_rect,
    ));
    observe_cycle(&mut tile_rt);
    assert_eq!(tile_rt.workspaces.workspace_of(&stickies), Some(two));
    assert_eq!(tile_rt.pending_launch_workspace("com.apple.Stickies"), None);
}

#[test]
fn already_open_recall_does_not_beat_active_pending_launch_route() {
    let m = WorkspaceId::named('M').unwrap();
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = "M"
launch = "com.apple.Music"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);

    // Seed two remembered floating placements on workspace 3.
    let mut memory = crate::window_memory::WindowMemory::default();
    memory.record(
        "com.apple.Music",
        vec![
            crate::window_memory::RememberedWindow {
                workspace: WorkspaceId::THREE,
                frame: frame(80),
                floating: true,
                tile: None,
                title: None,
                document: None,
            },
            crate::window_memory::RememberedWindow {
                workspace: WorkspaceId::THREE,
                frame: frame(300),
                floating: true,
                tile: None,
                title: None,
                document: None,
            },
        ],
        1,
    );
    memory.mark_returning("com.apple.Music");
    rt.memory.memory = memory;

    // Music (pid 88) opens one window during startup, opening a 60s Recall with 1 entry left.
    let first = app_window(88, 801);
    let first_rect = frame(80);
    rt.backend.frames.insert(first.clone(), first_rect);
    rt.backend.server_frames.insert(first.clone(), first_rect);
    rt.backend.observation = Some(observation_for("com.apple.Music", &first, first_rect));
    observe_cycle(&mut rt);
    assert_eq!(
        rt.workspaces.floating_workspace_of(&first),
        Some(WorkspaceId::THREE)
    );

    // Music closes that window while pid 88 stays running (Recall remains open for pid 88).
    rt.backend.frames.remove(&first);
    rt.backend.server_frames.remove(&first);
    rt.backend
        .apps_confirming_no_windows
        .insert(first.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: first.app.clone(),
                bundle_id: "com.apple.Music".into(),
            },
            focused: None,
            windows: Vec::new(),
        }],
    });
    observe_cycle(&mut rt);
    rt.backend.apps_confirming_no_windows.clear();
    assert!(rt.memory.recalls.contains_key(&first.app));

    // Press Option+M: 0 live windows -> launches Music and arms pending route to M.
    press(&mut rt, WorkerAction::SwitchWorkspace(m));
    assert_eq!(launch_calls(&rt), vec!["com.apple.Music"]);
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::ONE));

    // Same running process (pid 88) opens a non-resizable floating window: it must
    // route to M, not get claimed by the still-open Recall for workspace 3.
    let reopened = app_window(88, 802);
    let reopened_rect = frame(300);
    rt.backend.frames.insert(reopened.clone(), reopened_rect);
    rt.backend
        .server_frames
        .insert(reopened.clone(), reopened_rect);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: reopened.app.clone(),
                bundle_id: "com.apple.Music".into(),
            },
            focused: Some(reopened.clone()),
            windows: vec![crate::ObservedWindow {
                id: reopened.clone(),
                frame: reopened_rect,
                resizable: false,
                title: None,
                document: None,
            }],
        }],
    });
    observe_cycle(&mut rt);
    assert_eq!(rt.workspaces.floating_workspace_of(&reopened), Some(m));
}

#[test]
fn remembered_non_matching_float_does_not_flicker_before_focusing_launch_tile() {
    let config = Config::parse(
        r#"
version = 1
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let editor_on_one = app_window(10, 10);
    let slack_tile = app_window(30, 30);
    let notes_float = app_window(20, 20);
    let mut backend = FakeBackend {
        focused: Some(editor_on_one.clone()),
        frontmost: Some(editor_on_one.app.clone()),
        ..FakeBackend::default()
    };
    for (idx, win) in [&editor_on_one, &slack_tile, &notes_float]
        .into_iter()
        .enumerate()
    {
        let rect = frame(40 + idx as i32 * 220);
        backend.frames.insert(win.clone(), rect);
        backend.server_frames.insert(win.clone(), rect);
    }
    let mut rt = runtime_with_config(backend, config);
    rt.memory
        .bundles
        .insert(editor_on_one.app.clone(), "com.apple.dt.Xcode".into());
    rt.memory
        .bundles
        .insert(slack_tile.app.clone(), "com.tinyspeck.slackmacgap".into());
    rt.memory
        .bundles
        .insert(notes_float.app.clone(), "com.apple.Notes".into());
    bind(&mut rt, WorkspaceId::ONE, &editor_on_one);
    bind(&mut rt, WorkspaceId::TWO, &slack_tile);
    rt.workspaces.float(
        notes_float.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    // Workspace 2 remembers Slack as its tile AND Notes as its last-focused float.
    rt.workspaces.remember_focus(WorkspaceId::TWO, &slack_tile);
    rt.workspaces.remember_focus(WorkspaceId::TWO, &notes_float);
    assert_eq!(
        rt.workspaces.preferred_float_focus(WorkspaceId::TWO),
        Some(notes_float.clone())
    );
    assert_eq!(
        rt.workspaces.preferred_focus(WorkspaceId::TWO),
        Some(slack_tile.clone())
    );

    rt.backend.calls.clear();
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    let focused_ids: Vec<u32> = rt
        .backend
        .calls
        .iter()
        .filter_map(|call| match call {
            BackendCall::Focus(win) => Some(win.window_id),
            _ => None,
        })
        .collect();
    assert_eq!(
        focused_ids,
        vec![slack_tile.window_id],
        "switch must focus Slack directly without focusing Notes float first"
    );
}

#[test]
fn set_aside_float_and_unreachable_parked_float_do_not_focus_or_relaunch_on_switch() {
    let cfg = Config::parse(
        r#"
version = 1
[labs]
scratchpad = true
[[rules]]
bundle_id = "com.tinyspeck.slackmacgap"
action = "float"
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();

    // 1. #496: minimized set-aside float on workspace 2 (parked while workspace 2 was away)
    //    must neither be focused nor unminimized via open(1) when switching to workspace 2.
    let editor = app_window(10, 10);
    let notes = app_window(20, 20);
    let minimized_slack = app_window(30, 30);
    let mut backend = FakeBackend {
        focused: Some(editor.clone()),
        frontmost: Some(editor.app.clone()),
        ..FakeBackend::default()
    };
    for (idx, win) in [&editor, &notes, &minimized_slack].into_iter().enumerate() {
        let rect = frame(50 + idx as i32 * 220);
        backend.frames.insert(win.clone(), rect);
        backend.server_frames.insert(win.clone(), rect);
    }
    backend.set_aside.insert(minimized_slack.clone());
    backend.ordered_out.insert(minimized_slack.window_id);
    let mut rt = runtime_with_config(backend, cfg.clone());
    rt.memory
        .bundles
        .insert(editor.app.clone(), "com.apple.dt.Xcode".into());
    rt.memory
        .bundles
        .insert(notes.app.clone(), "com.apple.Notes".into());
    rt.memory.bundles.insert(
        minimized_slack.app.clone(),
        "com.tinyspeck.slackmacgap".into(),
    );
    bind(&mut rt, WorkspaceId::ONE, &editor);
    bind(&mut rt, WorkspaceId::TWO, &notes);
    rt.workspaces
        .own_floating(minimized_slack.clone(), WorkspaceId::TWO);
    assert!(rt.mark_parked(minimized_slack.clone(), frame(490)));

    rt.backend.calls.clear();
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(
        launch_calls(&rt).is_empty(),
        "minimized float on workspace 2 must suppress open -b so it stays minimized in the Dock"
    );
    assert!(
        !rt.backend
            .calls
            .contains(&BackendCall::Focus(minimized_slack.clone()))
    );
    assert_eq!(rt.workspaces.preferred_float_focus(WorkspaceId::TWO), None);
    assert_eq!(rt.backend.focused, Some(notes.clone()));

    // Shown Scratchpad window that was minimized on workspace 2 also suppresses open -b.
    let mut sp_rt = runtime_with_config(FakeBackend::default(), cfg.clone());
    let sp_slack = app_window(35, 350);
    sp_rt.backend.frames.insert(sp_slack.clone(), frame(120));
    sp_rt
        .backend
        .server_frames
        .insert(sp_slack.clone(), frame(120));
    sp_rt
        .memory
        .bundles
        .insert(sp_slack.app.clone(), "com.tinyspeck.slackmacgap".into());
    sp_rt
        .workspaces
        .own_floating(sp_slack.clone(), WorkspaceId::TWO);
    press(&mut sp_rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    sp_rt.backend.focused = Some(sp_slack.clone());
    press(
        &mut sp_rt,
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Mark),
    );
    press(
        &mut sp_rt,
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Toggle),
    );
    assert_eq!(
        sp_rt
            .workspaces
            .scratchpad()
            .entry(&sp_slack)
            .unwrap()
            .shown_on,
        Some(WorkspaceId::TWO)
    );
    sp_rt.backend.set_aside.insert(sp_slack.clone());
    sp_rt.backend.ordered_out.insert(sp_slack.window_id);
    sp_rt.backend.focused = None;
    sp_rt.backend.calls.clear();
    press(&mut sp_rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    assert!(launch_calls(&sp_rt).is_empty());
    assert!(!sp_rt.backend.calls.contains(&BackendCall::Focus(sp_slack)));

    // 2. #846: unreachable parked float (listed in server_frames, Gone in AX) is skipped
    //    without being focused, remembered as focused, or relaunched.
    let stuck_slack = app_window(40, 400);
    let normal = frame(260);
    let mut stuck_backend = FakeBackend {
        focused: Some(editor.clone()),
        frontmost: Some(editor.app.clone()),
        ..FakeBackend::default()
    };
    for (idx, win) in [&editor, &notes].into_iter().enumerate() {
        let rect = frame(50 + idx as i32 * 220);
        stuck_backend.frames.insert(win.clone(), rect);
        stuck_backend.server_frames.insert(win.clone(), rect);
    }
    stuck_backend
        .server_frames
        .insert(stuck_slack.clone(), main_parked_frame(normal));
    let mut stuck_rt = runtime_with_config(stuck_backend, cfg);
    stuck_rt
        .memory
        .bundles
        .insert(editor.app.clone(), "com.apple.dt.Xcode".into());
    stuck_rt
        .memory
        .bundles
        .insert(notes.app.clone(), "com.apple.Notes".into());
    stuck_rt
        .memory
        .bundles
        .insert(stuck_slack.app.clone(), "com.tinyspeck.slackmacgap".into());
    bind(&mut stuck_rt, WorkspaceId::ONE, &editor);
    bind(&mut stuck_rt, WorkspaceId::TWO, &notes);
    stuck_rt
        .workspaces
        .own_floating(stuck_slack.clone(), WorkspaceId::TWO);
    stuck_rt
        .workspaces
        .remember_focus(WorkspaceId::TWO, &stuck_slack);
    assert!(stuck_rt.mark_parked(stuck_slack.clone(), normal));

    stuck_rt.backend.calls.clear();
    press(
        &mut stuck_rt,
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO),
    );
    assert_eq!(
        stuck_rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::TWO)
    );
    assert!(stuck_rt.parked.contains_key(&stuck_slack));
    assert!(launch_calls(&stuck_rt).is_empty());
    assert!(
        !stuck_rt
            .backend
            .calls
            .contains(&BackendCall::Focus(stuck_slack.clone()))
    );
    assert_eq!(stuck_rt.backend.focused, Some(notes.clone()));

    // Pressing ⌥2 again while workspace 2 is already visible and focus is unmanaged still
    // avoids focusing the unreachable parked float.
    stuck_rt.backend.focused = None;
    stuck_rt.backend.calls.clear();
    press(
        &mut stuck_rt,
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO),
    );
    assert!(launch_calls(&stuck_rt).is_empty());
    assert!(
        !stuck_rt
            .backend
            .calls
            .contains(&BackendCall::Focus(stuck_slack))
    );
    assert_eq!(stuck_rt.backend.focused, Some(notes));
}

#[test]
fn active_launch_wins_over_bundle_route_while_preserving_management_and_ignore() {
    // 1. Tiled app with bundle-level `route = 3` (`windows = "all"`) + title `ignore` rule:
    //    launching from workspace 2 sends the initial non-ignored window to workspace 2,
    //    keeps ignored popups ignored, and lets subsequent windows follow `route = 3`.
    let config = Config::parse(
        r#"
version = 1
[[rules]]
bundle_id = "com.tinyspeck.slackmacgap"
title = "Auth Helper"
action = "ignore"
[[rules]]
bundle_id = "com.tinyspeck.slackmacgap"
action = "route"
workspace = 3
windows = "all"
[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"
"#,
    )
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::TWO));
    press(&mut rt, WorkerAction::SwitchWorkspace(WorkspaceId::ONE));
    assert_eq!(launch_calls(&rt), vec!["com.tinyspeck.slackmacgap"]);

    let ignored = app_window(70, 700);
    let ignored_rect = frame(80);
    rt.backend.frames.insert(ignored.clone(), ignored_rect);
    rt.backend
        .server_frames
        .insert(ignored.clone(), ignored_rect);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: ignored.app.clone(),
                bundle_id: "com.tinyspeck.slackmacgap".into(),
            },
            focused: Some(ignored.clone()),
            windows: vec![crate::ObservedWindow {
                id: ignored.clone(),
                frame: ignored_rect,
                resizable: true,
                title: Some("Auth Helper".into()),
                document: None,
            }],
        }],
    });
    observe_cycle(&mut rt);
    assert_eq!(rt.workspaces.workspace_of_any(&ignored), None);
    assert_eq!(
        rt.pending_launch_workspace("com.tinyspeck.slackmacgap"),
        Some(WorkspaceId::TWO)
    );

    let main_win = app_window(70, 701);
    let main_rect = frame(140);
    rt.backend.frames.insert(main_win.clone(), main_rect);
    rt.backend.server_frames.insert(main_win.clone(), main_rect);
    rt.backend.observation = Some(observation_for(
        "com.tinyspeck.slackmacgap",
        &main_win,
        main_rect,
    ));
    observe_cycle(&mut rt);
    assert_eq!(
        rt.workspaces.workspace_of(&main_win),
        Some(WorkspaceId::TWO),
        "initial window from workspace 2 launch must route to 2 over bundle route = 3"
    );
    assert_eq!(
        rt.pending_launch_workspace("com.tinyspeck.slackmacgap"),
        None
    );

    let second_win = app_window(70, 702);
    let second_rect = frame(220);
    rt.backend.frames.insert(second_win.clone(), second_rect);
    rt.backend
        .server_frames
        .insert(second_win.clone(), second_rect);
    rt.backend.observation = Some(observation_for_windows(
        "com.tinyspeck.slackmacgap",
        &second_win,
        &[(second_win.clone(), second_rect)],
    ));
    observe_cycle(&mut rt);
    assert_eq!(
        rt.workspaces.workspace_of(&second_win),
        Some(WorkspaceId::THREE),
        "once launch is satisfied, subsequent windows follow the bundle route rule"
    );

    // 2. Built-in float (`com.apple.Stickies`) with bundle-level `route = 3` keeps Float
    //    management while routing its launched initial window to workspace 2.
    let stickies_cfg = Config::parse(
        r#"
version = 1
[[rules]]
bundle_id = "com.apple.Stickies"
action = "route"
workspace = 3
[[workspaces]]
workspace = 2
launch = "com.apple.Stickies"
"#,
    )
    .unwrap();
    let mut stickies_rt = runtime_with_config(FakeBackend::default(), stickies_cfg);
    press(
        &mut stickies_rt,
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO),
    );
    press(
        &mut stickies_rt,
        WorkerAction::SwitchWorkspace(WorkspaceId::ONE),
    );
    let stickies = app_window(71, 710);
    let stickies_rect = frame(160);
    stickies_rt
        .backend
        .frames
        .insert(stickies.clone(), stickies_rect);
    stickies_rt
        .backend
        .server_frames
        .insert(stickies.clone(), stickies_rect);
    stickies_rt.backend.observation = Some(observation_for(
        "com.apple.Stickies",
        &stickies,
        stickies_rect,
    ));
    observe_cycle(&mut stickies_rt);
    assert_eq!(
        stickies_rt.workspaces.floating_workspace_of(&stickies),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        stickies_rt.pending_launch_workspace("com.apple.Stickies"),
        None
    );
}
