//! #886: `[labs] focus_border` and `[labs] dim_inactive_displays` visual focus cues.

use super::*;

fn display(id: &str, name: &str, frame: crate::Rect, is_main: bool) -> macos::DisplayOutput {
    macos::DisplayOutput {
        id: id.into(),
        name: name.into(),
        frame,
        is_main,
    }
}

fn two_display_outputs() -> macos::DisplayOutputs {
    macos::DisplayOutputs::with_bounds(
        vec![
            display("main-id", "Main", rect(0, 30, 2560, 1410), true),
            display("sec-id", "Secondary", rect(2560, 30, 2560, 1410), false),
        ],
        vec![rect(0, 0, 2560, 1440), rect(2560, 0, 2560, 1440)],
    )
    .unwrap()
}

fn single_display_outputs() -> macos::DisplayOutputs {
    macos::DisplayOutputs::with_bounds(
        vec![display("main-id", "Main", rect(0, 30, 2560, 1410), true)],
        vec![rect(0, 0, 2560, 1440)],
    )
    .unwrap()
}

fn runtime_with_labs(toml: &str, backend: FakeBackend) -> WorkspaceRuntime<FakeBackend> {
    runtime_with_config(backend, Config::parse(toml).unwrap())
}

#[test]
fn disabled_labs_emit_empty_cues() {
    let w = window(10);
    let tile = rect(0, 30, 1280, 1410);
    let mut backend = FakeBackend {
        focused: Some(w.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(w.clone(), tile);
    let mut rt = runtime_with_labs("version = 1\n", backend);
    assert_eq!(
        rt.focus_cues(&two_display_outputs(), Some(&w), Some(&w)),
        UiFocusCues::default()
    );
}

#[test]
fn focus_border_and_dim_inactive_displays_track_focused_window_across_monitors() {
    let w1 = window(10);
    let w2 = window(20);
    let left = rect(0, 30, 1280, 1410);
    let right = rect(2560, 30, 2560, 1410);
    let mut backend = FakeBackend::default();
    backend.frames.insert(w1.clone(), left);
    backend.frames.insert(w2.clone(), right);
    let mut rt = runtime_with_labs(
        "version = 1\n[labs]\nfocus_border = true\ndim_inactive_displays = true\n",
        backend,
    );
    let outs = two_display_outputs();

    // Focused on Main -> border on Main, Secondary dimmed.
    let cues = rt.focus_cues(&outs, Some(&w1), Some(&w1));
    assert_eq!(
        cues.border,
        Some(UiFocusBorder {
            display_id: "main-id".into(),
            screen: rect(0, 0, 2560, 1440),
            frame: left,
        })
    );
    assert_eq!(cues.dimmed_displays, vec!["sec-id".to_owned()]);

    // Focused on Secondary -> border on Secondary, Main dimmed.
    let cues = rt.focus_cues(&outs, Some(&w2), Some(&w2));
    assert_eq!(
        cues.border,
        Some(UiFocusBorder {
            display_id: "sec-id".into(),
            screen: rect(2560, 0, 2560, 1440),
            frame: right,
        })
    );
    assert_eq!(cues.dimmed_displays, vec!["main-id".to_owned()]);
}

#[test]
fn single_display_never_dims_and_native_fullscreen_skips_border_even_with_notch() {
    let w = window(10);
    let outs = single_display_outputs();
    let screen = outs.screens()[0];
    // Notched MacBook native fullscreen sits below the camera housing (`frame != screen`).
    let notched_fullscreen = rect(0, 38, 2560, 1402);
    let mut backend = FakeBackend::default();
    backend.frames.insert(w.clone(), notched_fullscreen);
    backend.native_fullscreen.insert(w.clone());
    let mut rt = runtime_with_labs(
        "version = 1\n[labs]\nfocus_border = true\ndim_inactive_displays = true\n",
        backend,
    );
    let cues = rt.focus_cues(&outs, Some(&w), Some(&w));
    assert_eq!(
        cues.border, None,
        "native fullscreen must not draw a border even on notched displays"
    );
    assert!(
        cues.dimmed_displays.is_empty(),
        "single display must never dim"
    );

    // Non-native-fullscreen window (e.g. hidden menu bar, 0 gap) still gets a border.
    rt.backend.native_fullscreen.remove(&w);
    rt.backend.frames.insert(w.clone(), screen);
    let cues = rt.focus_cues(&outs, Some(&w), Some(&w));
    assert_eq!(cues.border.as_ref().map(|b| b.frame), Some(screen));
    assert!(cues.dimmed_displays.is_empty());
}

#[test]
fn mission_control_and_offscreen_focus_clear_border() {
    let w = window(10);
    let left = rect(0, 30, 1280, 1410);
    let mut backend = FakeBackend::default();
    backend.frames.insert(w.clone(), left);
    backend.mission_control_active = true;
    let mut rt = runtime_with_labs(
        "version = 1\n[labs]\nfocus_border = true\ndim_inactive_displays = true\n",
        backend,
    );
    assert_eq!(
        rt.focus_cues(&two_display_outputs(), Some(&w), Some(&w)),
        UiFocusCues::default()
    );

    // Off-screen (ordered out) focused window with no workspace history clears cues.
    rt.backend.mission_control_active = false;
    rt.backend.ordered_out.insert(w.window_id);
    assert_eq!(
        rt.focus_cues(&two_display_outputs(), Some(&w), Some(&w)),
        UiFocusCues::default()
    );
}

#[test]
fn choosing_empty_workspace_or_emptying_active_display_keeps_other_display_dimmed() {
    let w1 = window(10);
    let left = rect(0, 30, 1280, 1410);
    let outs = two_display_outputs();
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        frontmost: Some(w1.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), left);
    let mut rt = runtime_with_labs(
        "version = 1\n[labs]\nfocus_border = true\ndim_inactive_displays = true\n",
        backend,
    );
    bind(&mut rt, WorkspaceId::ONE, &w1);

    // 1. Switch to empty Workspace 2 on Main (`⌥2`): Main stays active, Secondary stays dimmed.
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(
            WorkerAction::SelectWorkspace(WorkspaceId::TWO),
            outs.clone(),
        ),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    assert_eq!(focus_cues.border, None);
    assert_eq!(focus_cues.dimmed_displays, vec!["sec-id".to_owned()]);

    // 2. Switch to empty Workspace 6 on Secondary (`⌥6`): Secondary becomes active, Main dims.
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(
            WorkerAction::SelectWorkspace(WorkspaceId::SIX),
            outs.clone(),
        ),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    assert_eq!(focus_cues.border, None);
    assert_eq!(focus_cues.dimmed_displays, vec!["main-id".to_owned()]);
}

#[test]
fn empty_desktop_click_undims_clicked_display_without_clobbering_menu_switches_or_passive_hover() {
    let outs = two_display_outputs();
    let backend = FakeBackend {
        pointer: Some((500, 500)),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_labs(
        "version = 1\n[labs]\nfocus_border = true\ndim_inactive_displays = true\n",
        backend,
    );
    rt.record_focused_workspace(WorkspaceId::ONE);

    // 1. Clicking menu bar / HUD on Main to select empty Workspace 6 on Secondary must NOT be
    // clobbered by `mouse_down <= key_down` with the pointer still sitting on Main.
    rt.backend.recent_input = Some(macos::RecentInput {
        key_down: 10.0,
        mouse_down: 0.05,
        modifiers_changed: 10.0,
        command_held: false,
    });
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(
            WorkerAction::SelectWorkspace(WorkspaceId::SIX),
            outs.clone(),
        ),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    assert_eq!(focus_cues.border, None);
    assert_eq!(focus_cues.dimmed_displays, vec!["main-id".to_owned()]);
    assert_eq!(rt.focus.history().current, Some(WorkspaceId::SIX));

    // 2. Passive cursor motion onto Main 2s later (no new click since the switch: mouse_down 2.05s
    // ago vs 2.0s elapsed) keeps Secondary active and Main dimmed.
    rt.backend.advance(Duration::from_secs(2));
    rt.backend.recent_input = Some(macos::RecentInput {
        key_down: 12.0,
        mouse_down: 2.05,
        modifiers_changed: 12.0,
        command_held: false,
    });
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outs.clone()),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    assert_eq!(focus_cues.dimmed_displays, vec!["main-id".to_owned()]);
    assert_eq!(rt.focus.history().current, Some(WorkspaceId::SIX));

    // 3. Actually clicking empty desktop on Main (click 0.05s ago < 2s elapsed) moves focus cues
    // and workspace history to Main, dimming Secondary — and subsequent desktop keystrokes keep
    // Main bright.
    rt.backend.recent_input = Some(macos::RecentInput {
        key_down: 12.0,
        mouse_down: 0.05,
        modifiers_changed: 12.0,
        command_held: false,
    });
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outs.clone()),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    assert_eq!(focus_cues.border, None);
    assert_eq!(focus_cues.dimmed_displays, vec!["sec-id".to_owned()]);
    assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));

    // 4. Subsequent desktop keystroke while pointer moves to Secondary keeps Main active.
    rt.backend.advance(Duration::from_secs(1));
    rt.backend.pointer = Some((3200, 500));
    rt.backend.recent_input = Some(macos::RecentInput {
        key_down: 0.05,
        mouse_down: 1.05,
        modifiers_changed: 1.05,
        command_held: false,
    });
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outs.clone()),
        &AtomicBool::new(false),
    ) else {
        panic!("missing worker status");
    };
    assert_eq!(focus_cues.dimmed_displays, vec!["sec-id".to_owned()]);
    assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
}

#[test]
fn management_scope_excludes_unmanaged_displays_from_border_and_dim() {
    let w_main = window(10);
    let w_sec = window(20);
    let left = rect(0, 30, 1280, 1410);
    let right = rect(2560, 30, 1280, 1410);
    let outs = two_display_outputs();
    let mut backend = FakeBackend::default();
    backend.frames.insert(w_main.clone(), left);
    backend.frames.insert(w_sec.clone(), right);
    let mut rt = WorkspaceRuntime::with_backend(
        ManagementScope::parse("main").unwrap(),
        backend,
        HashMap::new(),
    );
    rt.replace_config(
        Config::parse(
            "version = 1
[labs]
focus_border = true
dim_inactive_displays = true
",
        )
        .unwrap(),
    );

    // Managed Main gets border; unmanaged Secondary is never dimmed.
    let cues = rt.focus_cues(&outs, Some(&w_main), Some(&w_main));
    assert_eq!(
        cues.border.as_ref().map(|b| b.display_id.as_str()),
        Some("main-id")
    );
    assert!(cues.dimmed_displays.is_empty());

    // Unmanaged Secondary gets neither border nor dim.
    let cues = rt.focus_cues(&outs, Some(&w_sec), Some(&w_sec));
    assert_eq!(cues.border, None);
    assert!(cues.dimmed_displays.is_empty());
}

#[test]
fn explicit_command_and_exact_spacing_retile_never_reuse_stale_cycle_cues_cache() {
    let w1 = window(10);
    let w2 = window(20);
    let outs = two_display_outputs();
    let main_frame = outs.main().frame;
    let half_w = main_frame.width / 2;
    let left = rect(main_frame.x, main_frame.y, half_w, main_frame.height);
    let right = rect(
        main_frame.x + half_w,
        main_frame.y,
        main_frame.width - half_w,
        main_frame.height,
    );
    let mut backend = FakeBackend {
        focused: Some(w1.clone()),
        frontmost: Some(w1.app.clone()),
        observation: Some(observation_for_windows(
            "com.example.App",
            &w1,
            &[(w1.clone(), left), (w2.clone(), right)],
        )),
        ..FakeBackend::default()
    };
    backend.frames.insert(w1.clone(), left);
    backend.frames.insert(w2.clone(), right);
    let mut rt = WorkspaceRuntime::with_backend_and_config(
        ManagementScope::Both,
        backend,
        HashMap::new(),
        Config::parse("version = 1\n[labs]\nfocus_border = true\n").unwrap(),
    );
    // Initial Retile binds both windows at exact frames.
    let _ = rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outs.clone()),
        &AtomicBool::new(false),
    );
    // 1. Explicit Focus(Right) calls cycle() internally (which sees zero layout writes) and then
    //    moves focus to w2: published focus_cues must reflect w2's frame, not pre-command w1.
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(WorkerAction::Focus(Direction::Right), outs.clone()),
        &AtomicBool::new(false),
    ) else {
        panic!("missing status");
    };
    assert_eq!(
        focus_cues.border.as_ref().map(|b| b.frame),
        Some(right),
        "Focus(Right) must not serve stale pre-command focus from cycle_cues_cache"
    );

    // 2. Exact-spacing retile: w2 is at right - 3px (within tolerance, so cycle() does zero writes
    //    and populates cache with the slightly off frame), then exact_spacing_workspaces lays out
    //    w2 to exact `right`. focus_cues must observe the post-layout exact frame.
    let slightly_off = rect(right.x, right.y, right.width - 3, right.height);
    rt.backend.frames.insert(w2.clone(), slightly_off);
    rt.backend.observation = Some(observation_for_windows(
        "com.example.App",
        &w2,
        &[(w1.clone(), left), (w2.clone(), slightly_off)],
    ));
    rt.exact_spacing_workspaces.insert(WorkspaceId::ONE);
    let Some(WorkerResult::Status { focus_cues, .. }) = rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outs),
        &AtomicBool::new(false),
    ) else {
        panic!("missing status");
    };
    assert_eq!(
        focus_cues.border.as_ref().map(|b| b.frame),
        Some(right),
        "exact_spacing_workspaces layout pass must invalidate cycle_cues_cache"
    );
}
