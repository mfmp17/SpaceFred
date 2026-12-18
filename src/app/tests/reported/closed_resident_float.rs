//! Closing the last floating window of a resident / menu-bar app (such as 1Password)
//! drops the app out of `observation.applications` while `is_process_running` stays true.
//! Spaceman schedules a prompt close recheck during the close animation, retires unparked
//! floats once WindowServer drops them from `OptionAll`, preserves `off_desktop` (#768) and
//! incarnation-glitch (#735) floats, and cleans up parked/remembered state on real exits.

use super::super::*;

fn act(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    action: WorkerAction,
) -> Result<(), WorkerError> {
    match runtime.execute(
        WorkerCommand::Action(action, outputs()),
        &AtomicBool::new(false),
    ) {
        Some(WorkerResult::Status { result, .. }) => result.map(|_| ()),
        _ => panic!("expected worker status"),
    }
}

fn resident_app_window(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: 1,
        },
        window_id,
    }
}

fn app_snapshot(
    bundle_id: &str,
    app: &AppInstanceId,
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(crate::PhysicalWindowId, crate::Rect)],
) -> crate::AppObservation {
    crate::AppObservation::Complete {
        app: crate::ObservedApplication {
            id: app.clone(),
            bundle_id: bundle_id.into(),
        },
        focused: focused.cloned(),
        windows: windows
            .iter()
            .map(|(id, frame)| crate::ObservedWindow {
                id: id.clone(),
                frame: *frame,
                resizable: true,
                title: None,
                document: None,
            })
            .collect(),
    }
}

#[test]
fn closed_floating_window_of_resident_app_schedules_recheck_and_retires_from_workspace_and_hud() {
    let vault = resident_app_window(41, 410);
    let vault_frame = frame(120);
    let config = Config::parse(
        "version = 1\n\
         [labs]\n\
         command_tab = true\n\
         [[rules]]\n\
         bundle_id = 'com.1password.1password'\n\
         action = 'route'\n\
         workspace = 2\n",
    )
    .unwrap();
    let backend = FakeBackend {
        frames: [(vault.clone(), vault_frame)].into(),
        focused: Some(vault.clone()),
        frontmost: Some(vault.app.clone()),
        running_apps: Some([vault.app.clone()].into()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_snapshot(
                "com.1password.1password",
                &vault.app,
                Some(&vault),
                &[(vault.clone(), vault_frame)],
            )],
        }),
        ..FakeBackend::default()
    };
    let mut runtime = runtime_with_config(backend, config);

    act(
        &mut runtime,
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO),
    )
    .unwrap();
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&vault),
        Some(WorkspaceId::TWO)
    );
    let hud_before = runtime.hud_for(WorkspaceId::TWO, UiHudKind::Workspace, None, &outputs());
    let ws_two_before = hud_before.displays[0]
        .workspaces
        .iter()
        .find(|ws| ws.workspace == WorkspaceId::TWO)
        .expect("Workspace 2 shown in HUD");
    assert_eq!(ws_two_before.floating, vec!["com.1password.1password"]);

    // Step 1: AX drops the closing window while WindowServer still animates it on screen.
    runtime.backend.focused = None;
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_snapshot(
            "com.1password.1password",
            &vault.app,
            None,
            &[],
        )],
    });
    let before = runtime.backend.now();
    let closing = runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&vault),
        Some(WorkspaceId::TWO),
        "closing float keeps its workspace while WindowServer still shows it on screen"
    );
    let recheck = closing
        .close_recheck
        .expect("settling omitted float must schedule a prompt close_recheck");
    assert!(
        recheck <= before + Duration::from_millis(200),
        "close_recheck should fire promptly (~75ms)"
    );

    // Step 2: WindowServer destroys the closed window; 1Password stays running with 0
    // on-screen windows, so `snapshot` no longer includes 1Password in `applications`.
    runtime.backend.advance(Duration::from_millis(75));
    runtime.backend.frames.remove(&vault);
    runtime.backend.server_frames.remove(&vault);
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    let Some(WorkerResult::Status {
        result, switcher, ..
    }) = runtime.execute(
        WorkerCommand::Action(WorkerAction::Retile, outputs()),
        &AtomicBool::new(false),
    )
    else {
        panic!("expected worker status");
    };
    let settled = result.unwrap();
    assert_eq!(settled.close_recheck, None);
    assert_eq!(runtime.workspaces.floating_workspace_of(&vault), None);
    assert!(runtime.workspaces.windows(WorkspaceId::TWO).is_empty());
    assert!(!runtime.omitted_windows.contains_key(&vault));
    let saved = runtime
        .backend
        .workspace_state
        .clone()
        .expect("workspace state persisted");
    let mut restored = Workspaces::default();
    restored.restore(saved);
    assert!(
        restored.floating_entries().next().is_none(),
        "persisted workspace state must drop the closed float"
    );

    // Switching back to Workspace 1 leaves Workspace 2 absent from the HUD and switcher.
    act(
        &mut runtime,
        WorkerAction::SwitchWorkspace(WorkspaceId::ONE),
    )
    .unwrap();
    let hud_after = runtime.hud_for(WorkspaceId::ONE, UiHudKind::Workspace, None, &outputs());
    assert!(
        !hud_after.displays[0]
            .workspaces
            .iter()
            .any(|ws| ws.workspace == WorkspaceId::TWO || !ws.floating.is_empty()),
        "ghost float must not linger in Workspace HUD: {hud_after:?}"
    );
    assert!(
        switcher.expect("command_tab enabled").displays[0]
            .workspaces
            .iter()
            .all(|ws| ws.floating.is_empty()),
        "ghost float must not linger in switcher snapshot"
    );

    // Reopening a new 1Password window on Workspace 1 fires its first-window route to
    // Workspace 2 again because no ghost window keeps `app_owns_windows` true.
    let reopened = resident_app_window(41, 411);
    runtime.backend.frames.insert(reopened.clone(), vault_frame);
    runtime.backend.focused = Some(reopened.clone());
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_snapshot(
            "com.1password.1password",
            &reopened.app,
            Some(&reopened),
            &[(reopened.clone(), vault_frame)],
        )],
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&reopened),
        Some(WorkspaceId::TWO)
    );
}

#[test]
fn closed_pinned_or_shown_scratchpad_float_of_resident_app_is_retired() {
    // Hand-pinned float closed while its home workspace (1) is hidden and Workspace 2 shows.
    let pinned = resident_app_window(51, 510);
    let pinned_frame = frame(140);
    let mut runtime = runtime(FakeBackend {
        frames: [(pinned.clone(), pinned_frame)].into(),
        focused: Some(pinned.clone()),
        frontmost: Some(pinned.app.clone()),
        running_apps: Some([pinned.app.clone()].into()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_snapshot(
                "com.1password.1password",
                &pinned.app,
                Some(&pinned),
                &[(pinned.clone(), pinned_frame)],
            )],
        }),
        ..FakeBackend::default()
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    act(&mut runtime, WorkerAction::TogglePin).unwrap();
    assert!(runtime.workspaces.is_pinned(&pinned));
    act(
        &mut runtime,
        WorkerAction::SwitchWorkspace(WorkspaceId::TWO),
    )
    .unwrap();
    assert!(!runtime.parked.contains_key(&pinned));

    runtime.backend.frames.remove(&pinned);
    runtime.backend.focused = None;
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(runtime.workspaces.floating_workspace_of(&pinned), None);
    assert!(!runtime.workspaces.is_pinned(&pinned));

    // Shown Scratchpad window of a resident app closed while shown.
    let pad_win = resident_app_window(52, 520);
    let config = Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap();
    let mut runtime = runtime_with_config(
        FakeBackend {
            frames: [(pad_win.clone(), pinned_frame)].into(),
            focused: Some(pad_win.clone()),
            frontmost: Some(pad_win.app.clone()),
            running_apps: Some([pad_win.app.clone()].into()),
            observation: Some(crate::NativeObservation {
                cycle: 0,
                mouse_down: false,
                applications: vec![app_snapshot(
                    "com.1password.1password",
                    &pad_win.app,
                    Some(&pad_win),
                    &[(pad_win.clone(), pinned_frame)],
                )],
            }),
            ..FakeBackend::default()
        },
        config,
    );
    act(&mut runtime, WorkerAction::Retile).unwrap();
    act(
        &mut runtime,
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Mark),
    )
    .unwrap();
    act(
        &mut runtime,
        WorkerAction::Scratchpad(crate::scratchpad::ScratchpadCommand::Toggle),
    )
    .unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&pad_win),
        Some(WorkspaceId::ONE)
    );
    assert!(!runtime.parked.contains_key(&pad_win));

    runtime.backend.frames.remove(&pad_win);
    runtime.backend.focused = None;
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert!(!runtime.workspaces.scratchpad().contains(&pad_win));
    assert_eq!(runtime.workspaces.floating_workspace_of(&pad_win), None);
}

#[test]
fn live_absent_or_unverified_floats_keep_residency() {
    let float = resident_app_window(61, 610);
    let float_frame = frame(160);
    let make_runtime = || {
        let mut runtime = runtime_with_config(
            FakeBackend {
                frames: [(float.clone(), float_frame)].into(),
                focused: Some(float.clone()),
                frontmost: Some(float.app.clone()),
                running_apps: Some([float.app.clone()].into()),
                observation: Some(crate::NativeObservation {
                    cycle: 0,
                    mouse_down: false,
                    applications: vec![app_snapshot(
                        "com.1password.1password",
                        &float.app,
                        Some(&float),
                        &[(float.clone(), float_frame)],
                    )],
                }),
                ..FakeBackend::default()
            },
            Config::parse(
                "version = 1\n[[rules]]\nbundle_id = 'com.1password.1password'\naction = 'float'\n",
            )
            .unwrap(),
        );
        act(&mut runtime, WorkerAction::Retile).unwrap();
        assert_eq!(
            runtime.workspaces.floating_workspace_of(&float),
            Some(WorkspaceId::ONE)
        );
        runtime
    };

    // 1. Minimized (⌘M) or hidden (⌘H) solo float: absent from observation, still in OptionAll.
    let mut minimized = make_runtime();
    minimized.backend.frames.remove(&float);
    minimized
        .backend
        .server_frames
        .insert(float.clone(), float_frame);
    minimized.backend.ordered_out.insert(float.window_id);
    minimized.backend.set_aside.insert(float.clone());
    minimized.backend.focused = None;
    minimized.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    minimized.backend.advance(OMISSION_SETTLE * 5);
    act(&mut minimized, WorkerAction::Retile).unwrap();
    assert_eq!(
        minimized.workspaces.floating_workspace_of(&float),
        Some(WorkspaceId::ONE)
    );

    // 2. Solo float on another macOS Space (#768): absent from observation, still in OptionAll.
    let mut other_space = make_runtime();
    other_space.backend.frames.remove(&float);
    other_space
        .backend
        .server_frames
        .insert(float.clone(), float_frame);
    other_space.backend.ordered_out.insert(float.window_id);
    other_space.backend.focused = None;
    other_space.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    other_space.backend.advance(OMISSION_SETTLE * 5);
    act(&mut other_space, WorkerAction::Retile).unwrap();
    assert_eq!(
        other_space.workspaces.floating_workspace_of(&float),
        Some(WorkspaceId::ONE)
    );

    // 3. Parked float on a hidden workspace still listed by WindowServer.
    let mut parked = make_runtime();
    act(&mut parked, WorkerAction::SwitchWorkspace(WorkspaceId::TWO)).unwrap();
    assert!(parked.parked.contains_key(&float));
    parked.backend.focused = None;
    parked.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    act(&mut parked, WorkerAction::Retile).unwrap();
    assert!(parked.parked.contains_key(&float));
    assert_eq!(
        parked.workspaces.floating_workspace_of(&float),
        Some(WorkspaceId::ONE)
    );

    // 4. Failed WindowServer snapshot (`window_server_frames() == None`) never retires a float,
    //    whether the app is absent from `observation.applications` or observed with `windows: []`.
    let mut unavailable = make_runtime();
    unavailable.backend.frames.remove(&float);
    unavailable.backend.server_snapshot_unavailable = true;
    unavailable.backend.focused = None;
    unavailable.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    unavailable.backend.advance(OMISSION_SETTLE * 5);
    act(&mut unavailable, WorkerAction::Retile).unwrap();
    assert_eq!(
        unavailable.workspaces.floating_workspace_of(&float),
        Some(WorkspaceId::ONE)
    );

    unavailable.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_snapshot(
            "com.1password.1password",
            &float.app,
            None,
            &[],
        )],
    });
    act(&mut unavailable, WorkerAction::Retile).unwrap();
    assert_eq!(
        unavailable.workspaces.floating_workspace_of(&float),
        Some(WorkspaceId::ONE)
    );
}

/// #768: an off-desktop float keeps its `off_desktop` omission marker across cycles where
/// its app has zero on-screen windows on the arriving Space (both when a Desktop 2 sibling
/// later closes and when the float was solo on Desktop 1 from the start), so opening a new
/// window of the same app on Desktop 2 past `SLIDE_ARRIVAL_WINDOW` does not retire the
/// Desktop 1 float.
#[test]
fn off_desktop_float_survives_absent_cycles_and_new_window_on_arriving_desktop() {
    // Case A: sibling on Desktop 2 keeps the app observed at the slide, then closes after
    // SLIDE_ARRIVAL_WINDOW, then a new window opens on Desktop 2.
    let w1 = resident_app_window(71, 710);
    let w2 = resident_app_window(71, 711);
    let w3 = resident_app_window(71, 712);
    let mut runtime = runtime(FakeBackend {
        frames: [(w1.clone(), frame(100)), (w2.clone(), frame(500))].into(),
        focused: Some(w1.clone()),
        frontmost: Some(w1.app.clone()),
        running_apps: Some([w1.app.clone()].into()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_snapshot(
                "com.example.Notes",
                &w1.app,
                Some(&w1),
                &[(w1.clone(), frame(100)), (w2.clone(), frame(500))],
            )],
        }),
        ..FakeBackend::default()
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    act(&mut runtime, WorkerAction::ToggleFloat).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&w1),
        Some(WorkspaceId::ONE)
    );

    // Slide to Desktop 2: `w1` stays on Desktop 1 (ordered out in OptionAll), `w2` is on Desktop 2.
    runtime.backend.space_changed_at = Some(runtime.backend.now() - Duration::from_secs(1));
    runtime.backend.frames.remove(&w1);
    runtime.backend.server_frames.insert(w1.clone(), frame(100));
    runtime.backend.ordered_out.insert(w1.window_id);
    runtime.backend.focused = Some(w2.clone());
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_snapshot(
            "com.example.Notes",
            &w1.app,
            Some(&w2),
            &[(w2.clone(), frame(500))],
        )],
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert!(runtime.omitted_windows[&w1].is_off_desktop());

    // Advance well past SLIDE_ARRIVAL_WINDOW (2 s), then close Desktop 2's `w2` so the app
    // drops out of `observation.applications` while `w1` remains on Desktop 1.
    runtime.backend.advance(Duration::from_secs(5));
    runtime.backend.frames.remove(&w2);
    runtime.backend.focused = None;
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&w1),
        Some(WorkspaceId::ONE)
    );
    assert!(
        runtime
            .omitted_windows
            .get(&w1)
            .is_some_and(cycle::Omission::is_off_desktop),
        "absent-app sweep must preserve off_desktop marker"
    );

    // Open a new window `w3` of the same app on Desktop 2 long after the slide settled.
    runtime.backend.frames.insert(w3.clone(), frame(300));
    runtime.backend.focused = Some(w3.clone());
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_snapshot(
            "com.example.Notes",
            &w1.app,
            Some(&w3),
            &[(w3.clone(), frame(300))],
        )],
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&w1),
        Some(WorkspaceId::ONE),
        "Desktop 1 float must keep its residency when a new window opens on Desktop 2"
    );
    assert_eq!(runtime.workspaces.workspace_of(&w3), Some(WorkspaceId::ONE));

    // Case B: solo float `solo` on Desktop 1 from the start -> slide to empty Desktop 2 ->
    // advance past SLIDE_ARRIVAL_WINDOW -> open `later` of the same app on Desktop 2.
    let solo = resident_app_window(72, 720);
    let later = resident_app_window(72, 721);
    let mut solo_rt = super::super::runtime(FakeBackend {
        frames: [(solo.clone(), frame(120))].into(),
        focused: Some(solo.clone()),
        frontmost: Some(solo.app.clone()),
        running_apps: Some([solo.app.clone()].into()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_snapshot(
                "com.example.Solo",
                &solo.app,
                Some(&solo),
                &[(solo.clone(), frame(120))],
            )],
        }),
        ..FakeBackend::default()
    });
    act(&mut solo_rt, WorkerAction::Retile).unwrap();
    act(&mut solo_rt, WorkerAction::ToggleFloat).unwrap();
    assert_eq!(
        solo_rt.workspaces.floating_workspace_of(&solo),
        Some(WorkspaceId::ONE)
    );

    solo_rt.backend.space_changed_at = Some(solo_rt.backend.now() - Duration::from_secs(1));
    solo_rt.backend.frames.remove(&solo);
    solo_rt
        .backend
        .server_frames
        .insert(solo.clone(), frame(120));
    solo_rt.backend.ordered_out.insert(solo.window_id);
    solo_rt.backend.focused = None;
    solo_rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    act(&mut solo_rt, WorkerAction::Retile).unwrap();
    assert!(
        solo_rt
            .omitted_windows
            .get(&solo)
            .is_some_and(cycle::Omission::is_off_desktop),
        "absent-app sweep right after a Space slide must record off_desktop"
    );

    solo_rt.backend.advance(Duration::from_secs(5));
    act(&mut solo_rt, WorkerAction::Retile).unwrap();

    solo_rt.backend.frames.insert(later.clone(), frame(400));
    solo_rt.backend.focused = Some(later.clone());
    solo_rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_snapshot(
            "com.example.Solo",
            &solo.app,
            Some(&later),
            &[(later.clone(), frame(400))],
        )],
    });
    act(&mut solo_rt, WorkerAction::Retile).unwrap();
    assert_eq!(
        solo_rt.workspaces.floating_workspace_of(&solo),
        Some(WorkspaceId::ONE),
        "solo Desktop 1 float must keep its residency when a sibling opens later on Desktop 2"
    );
    assert_eq!(
        solo_rt.workspaces.workspace_of(&later),
        Some(WorkspaceId::ONE)
    );
}

/// #735: a transient incarnation lookup miss (`is_process_running == false`) while
/// WindowServer still lists the app's floats keeps both visible and parked floats untouched;
/// a real process exit retires them, clears `float_frames`, and cleans up parked state in
/// the same cycle instead of stranding unowned parked records.
#[test]
fn incarnation_glitch_keeps_floats_and_real_exit_cleans_parked_and_float_frames_in_same_cycle() {
    let visible_float = resident_app_window(81, 810);
    let parked_float = resident_app_window(81, 811);
    let mut runtime = runtime(FakeBackend {
        frames: [
            (visible_float.clone(), frame(100)),
            (parked_float.clone(), frame(500)),
        ]
        .into(),
        focused: Some(visible_float.clone()),
        frontmost: Some(visible_float.app.clone()),
        running_apps: Some([visible_float.app.clone()].into()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_snapshot(
                "com.example.App",
                &visible_float.app,
                Some(&visible_float),
                &[
                    (visible_float.clone(), frame(100)),
                    (parked_float.clone(), frame(500)),
                ],
            )],
        }),
        ..FakeBackend::default()
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    act(&mut runtime, WorkerAction::ToggleFloat).unwrap();
    assert!(runtime.float_frames.contains_key(&visible_float));

    runtime.backend.focused = Some(parked_float.clone());
    act(&mut runtime, WorkerAction::ToggleFloat).unwrap();
    act(&mut runtime, WorkerAction::MoveFocused(WorkspaceId::TWO)).unwrap();
    assert!(runtime.parked.contains_key(&parked_float));
    assert!(runtime.backend.persisted.contains_key(&parked_float));

    // Step 1: Incarnation lookup transiently misses (`running_apps` empty), while
    // WindowServer still lists both floats.
    runtime.backend.running_apps = Some(HashSet::new());
    runtime.backend.focused = None;
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&visible_float),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&parked_float),
        Some(WorkspaceId::TWO)
    );
    assert!(runtime.parked.contains_key(&parked_float));
    assert!(runtime.float_frames.contains_key(&visible_float));

    // Step 2: Real process exit — WindowServer no longer lists either window.
    runtime.backend.frames.clear();
    runtime.backend.server_frames.clear();
    act(&mut runtime, WorkerAction::Retile).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&visible_float),
        None
    );
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&parked_float),
        None
    );
    assert!(
        !runtime.parked.contains_key(&parked_float),
        "exited app's parked float must be cleaned up in the same cycle"
    );
    assert!(!runtime.backend.persisted.contains_key(&parked_float));
    assert!(!runtime.float_frames.contains_key(&visible_float));
}
