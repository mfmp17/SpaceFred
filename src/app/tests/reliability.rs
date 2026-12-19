use super::*;

#[test]
fn floating_disposition_wins_over_pending_replacement_reservation() {
    for resizable in [true, false] {
        let old = window(10);
        let replacement = window(11);
        let mut observed = observation_for("com.mitchellh.ghostty", &replacement, frame(50));
        let crate::AppObservation::Complete { windows, .. } = &mut observed.applications[0] else {
            unreachable!()
        };
        windows[0].resizable = resizable;
        let config = if resizable {
            Config::parse(
                "version = 1\n[[rules]]\nbundle_id = 'com.mitchellh.ghostty'\naction = 'float'",
            )
            .unwrap()
        } else {
            Config::default()
        };
        let backend = FakeBackend {
            frames: HashMap::from([(replacement.clone(), frame(50))]),
            observation: Some(observed),
            ..FakeBackend::default()
        };
        let mut runtime = runtime_with_config(backend, config);
        runtime
            .workspaces
            .engine_mut(WorkspaceId::ONE)
            .insert_slot(Slot {
                id: SlotId(1),
                binding: BindingState::Unresolved {
                    previous: old,
                    candidates: vec![replacement.clone()],
                    since: 0,
                },
            });
        runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
        assert_eq!(runtime.workspaces.workspace_of(&replacement), None);
        assert_eq!(
            runtime.workspaces.floating_workspace_of(&replacement),
            Some(WorkspaceId::ONE)
        );
    }
}

#[test]
fn parked_window_in_a_display_gap_is_not_reparked_or_exempted() {
    let mut displays = three_outputs().displays().to_vec();
    displays[1].frame.y = 900;
    let outputs = macos::DisplayOutputs::new(displays).unwrap();
    let window = window(10);
    let original = crate::Rect {
        x: 1100,
        y: 1000,
        width: 100,
        height: 100,
    };
    // Off the secondary display's right edge, below the third display.
    let parked = crate::Rect {
        x: 1999,
        y: 1600,
        ..original
    };
    assert!(!crate::geometry::shows_on(
        parked,
        &outputs.frames().collect::<Vec<_>>()
    ));
    assert!(outputs.union().contains_center(parked));
    assert!(
        !outputs
            .frames()
            .any(|display| display.contains_center(parked))
    );
    let backend = FakeBackend {
        frames: HashMap::from([(window.clone(), parked)]),
        observation: Some(observation(&window, parked)),
        ..FakeBackend::default()
    };
    let mut runtime = WorkspaceRuntime::with_backend(
        ManagementScope::Both,
        backend,
        HashMap::from([(window.clone(), original)]),
    );
    let workspace = WorkspaceId::new(7).unwrap();
    bind(&mut runtime, workspace, &window);
    for _ in 0..10 {
        runtime
            .cycle(outputs.clone(), &AtomicBool::new(false))
            .unwrap();
    }
    assert!(runtime.parked.reparks(&window) == 0);
    assert!(!runtime.parked.is_exempt(&window));
    assert!(
        !runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::SetPosition(_, _)))
    );
    assert_eq!(runtime.parked.get(&window), Some(&original));
}

#[test]
fn ambiguous_ghostty_replacement_stays_reserved_on_its_original_display() {
    let old = window(10);
    let other = window(20);
    let replacement = window(11);
    let outputs = outputs();
    let backend = FakeBackend {
        frames: HashMap::from([(old.clone(), frame(50)), (other.clone(), frame(1050))]),
        focused: Some(old.clone()),
        frontmost: Some(old.app.clone()),
        observation: Some(observation_for_windows(
            "com.mitchellh.ghostty",
            &old,
            &[(old.clone(), frame(50)), (other.clone(), frame(1050))],
        )),
        ..FakeBackend::default()
    };
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &old);
    bind(&mut runtime, WorkspaceId::SIX, &other);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    let slot = runtime
        .workspaces
        .engine(WorkspaceId::ONE)
        .model()
        .workspace
        .slots[0]
        .id;
    runtime.backend.frames.remove(&old);
    let changed_frame = crate::Rect {
        width: 997,
        ..outputs.main().frame
    };
    runtime
        .backend
        .frames
        .insert(replacement.clone(), changed_frame);
    runtime.backend.focused = Some(replacement.clone());
    runtime.backend.observation = Some(observation_for_windows(
        "com.mitchellh.ghostty",
        &replacement,
        &[
            (replacement.clone(), changed_frame),
            (other.clone(), outputs.secondary().unwrap().frame),
        ],
    ));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert!(matches!(
        runtime
            .workspaces
            .engine(WorkspaceId::ONE)
            .model()
            .workspace
            .slots[0]
            .binding,
        BindingState::Unresolved { .. }
    ));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_ne!(
        runtime.workspaces.workspace_of(&replacement),
        Some(WorkspaceId::SIX)
    );
    // Even drift to the other display must not steal a reserved candidate.
    runtime
        .backend
        .frames
        .insert(replacement.clone(), frame(1050));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_ne!(
        runtime.workspaces.workspace_of(&replacement),
        Some(WorkspaceId::SIX)
    );
    // Fresh exact evidence at the settling boundary still preserves identity.
    runtime
        .backend
        .frames
        .insert(replacement.clone(), outputs.main().frame);
    runtime.cycle(outputs, &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&replacement),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime
            .workspaces
            .engine(WorkspaceId::ONE)
            .model()
            .workspace
            .slots[0]
            .id,
        slot
    );
}

#[test]
fn startup_recovers_parked_window_missing_from_valid_workspace_state() {
    let window = window(10);
    let outputs = outputs();
    let normal = frame(50);
    let parked = crate::geometry::parked_frame(
        outputs.main().frame,
        &outputs.frames().collect::<Vec<_>>(),
        normal,
    );
    // Crash after durable parking, before new ownership was persisted.
    let backend = FakeBackend {
        frames: HashMap::from([(window.clone(), parked)]),
        observation: Some(observation(&window, normal)),
        ..FakeBackend::default()
    };
    let mut runtime = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        backend,
        HashMap::from([(window.clone(), normal)]),
        Config::default(),
        Some(Workspaces::default().state()),
    );
    runtime
        .cycle(outputs.clone(), &AtomicBool::new(false))
        .unwrap();
    assert!(
        outputs
            .main()
            .frame
            .contains_center(runtime.backend.frames[&window])
    );
    assert!(!runtime.parked.contains_key(&window));
    assert!(!runtime.backend.persisted.contains_key(&window));
    assert_eq!(
        runtime.workspaces.workspace_of(&window),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn orphan_recovery_failure_prevents_adoption_until_durable_confirmation() {
    let window = window(10);
    let normal = frame(50);
    let backend = FakeBackend {
        fail_persist: true,
        frames: HashMap::from([(window.clone(), frame(-5000))]),
        observation: Some(observation(&window, normal)),
        ..FakeBackend::default()
    };
    let mut runtime = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        backend,
        HashMap::from([(window.clone(), normal)]),
        Config::default(),
        Some(Workspaces::default().state()),
    );
    assert!(runtime.cycle(outputs(), &AtomicBool::new(false)).is_err());
    assert_eq!(runtime.parked.get(&window), Some(&normal));
    assert_eq!(runtime.workspaces.workspace_of(&window), None);
    runtime.backend.fail_persist = false;
    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    assert!(!runtime.parked.contains_key(&window));
    assert_eq!(
        runtime.workspaces.workspace_of(&window),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn switch_keeps_outgoing_visible_when_incoming_reveal_never_arrives() {
    let outgoing = window(10);
    let incoming = window(20);
    let outputs = outputs();
    let normal = frame(100);
    let parked = crate::geometry::parked_frame(
        outputs.main().frame,
        &outputs.frames().collect::<Vec<_>>(),
        normal,
    );
    let backend = FakeBackend {
        frames: HashMap::from([(outgoing.clone(), frame(50)), (incoming.clone(), parked)]),
        server_frames: HashMap::from([(incoming.clone(), parked)]),
        frozen_server_frames: true,
        ..FakeBackend::default()
    };
    let mut runtime = WorkspaceRuntime::with_backend(
        ManagementScope::Both,
        backend,
        HashMap::from([(incoming.clone(), normal)]),
    );
    bind(&mut runtime, WorkspaceId::ONE, &outgoing);
    let target = WorkspaceId::new(2).unwrap();
    bind(&mut runtime, target, &incoming);
    assert!(
        runtime
            .switch(target, outputs.clone(), &AtomicBool::new(false))
            .is_err()
    );
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert!(
        outputs
            .main()
            .frame
            .contains_center(runtime.backend.window_server_frame(&outgoing).unwrap())
    );
    // Rollback must supersede the outstanding asynchronous reveal write too.
    assert!(
        !outputs
            .main()
            .frame
            .contains_center(runtime.backend.frames[&incoming])
    );
    assert_eq!(runtime.parked.get(&incoming), Some(&normal));
    assert!(!runtime.parked.contains_key(&outgoing));
    runtime.backend.frozen_server_frames = false;
    runtime
        .switch(target, outputs, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(target)
    );
    assert!(!runtime.parked.contains_key(&incoming));
}

#[test]
fn a_cycle_cancelled_while_reading_apps_writes_nothing() {
    // A shortcut pressed while a background retile reads every app's windows
    // cancels it. It returns before laying anything out, rather than holding the
    // shortcut until each unresponsive app's reads time out.
    let left = window(10);
    let right = window(20);
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut backend = FakeBackend {
        observation: Some(observation_for_windows(
            "com.example.Test",
            &left,
            &[(left.clone(), frame(50)), (right.clone(), frame(60))],
        )),
        cancel_on_snapshot: Some(Arc::clone(&cancelled)),
        ..FakeBackend::default()
    };
    backend.frames.insert(left.clone(), frame(50));
    backend.frames.insert(right.clone(), frame(60));
    let mut runtime = runtime(backend);

    let error = runtime.cycle(outputs(), &cancelled).err().unwrap();
    assert_eq!(error, WorkerError::Cancelled);
    assert_eq!(runtime.backend.snapshot_count, 1);
    assert!(
        !runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Apply(..))),
        "{:?}",
        runtime.backend.calls
    );
    assert_eq!(runtime.workspaces.workspace_of(&left), None);

    // The next cycle, uncancelled, tiles both windows.
    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&left),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.workspace_of(&right),
        Some(WorkspaceId::ONE)
    );
    assert!(
        runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Apply(..)))
    );
}

#[test]
fn cross_space_unowned_parked_window_throttles_without_wedging_and_blocks_once_reachable() {
    let orphan = window(77);
    let active_win = window(78);
    let normal = frame(100);
    let parked_at = frame(5000);
    let backend = FakeBackend {
        frames: HashMap::from([(orphan.clone(), parked_at), (active_win.clone(), frame(50))]),
        server_frames: HashMap::from([
            (orphan.clone(), parked_at),
            (active_win.clone(), frame(50)),
        ]),
        position_outcome: Some(macos::ApplyOutcome::Gone),
        observation: Some(observation(&active_win, frame(50))),
        ..FakeBackend::default()
    };
    let mut runtime = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        backend,
        HashMap::from([(orphan.clone(), normal)]),
        Config::default(),
        Some(Workspaces::default().state()),
    );
    let position_calls = |calls: &[BackendCall]| {
        calls
            .iter()
            .filter(|call| matches!(call, BackendCall::SetPosition(id, _) if id == &orphan))
            .count()
    };

    // Cycle 1: orphan is on another macOS Space (AX Gone while WindowServer lists it) -> does not wedge tiling.
    let status = runtime
        .cycle(outputs(), &AtomicBool::new(false))
        .expect("cross-Space orphan must not wedge tiling");
    assert_eq!(status.failed, 1);
    assert!(runtime.parked.contains_key(&orphan));
    assert_eq!(position_calls(&runtime.backend.calls), 1);
    assert_eq!(
        runtime.workspaces.workspace_of(&active_win),
        Some(WorkspaceId::ONE)
    );

    // Cycle 2 immediately after: throttled by RESTORE_RETRY_INTERVAL, no duplicate restore write.
    let status2 = runtime
        .cycle(outputs(), &AtomicBool::new(false))
        .expect("throttled cross-Space orphan must not wedge tiling");
    assert_eq!(status2.failed, 1);
    assert_eq!(position_calls(&runtime.backend.calls), 1);

    // Advance past RESTORE_RETRY_INTERVAL and make the orphan reachable again, with frozen server_frames
    // so confirmation stays pending: clears inaccessible_since and returns Recovery pending.
    runtime.backend.advance(RESTORE_RETRY_INTERVAL * 2);
    runtime.backend.position_outcome = None;
    runtime.backend.frozen_server_frames = true;
    let err = match runtime.cycle(outputs(), &AtomicBool::new(false)) {
        Err(error) => error,
        Ok(_) => panic!("reachable unconfirmed orphan must block adoption until recovered"),
    };
    assert!(err.contains("Recovery pending"), "unexpected error: {err}");
    assert_eq!(position_calls(&runtime.backend.calls), 2);
}

#[test]
fn cross_space_orphan_unthrottles_on_space_arrival_and_recovers_if_observed_early() {
    let orphan = window(81);
    let active_win = window(82);
    let normal = frame(120);
    let parked_at = frame(5000);
    let backend = FakeBackend {
        frames: HashMap::from([(orphan.clone(), parked_at), (active_win.clone(), frame(50))]),
        server_frames: HashMap::from([
            (orphan.clone(), parked_at),
            (active_win.clone(), frame(50)),
        ]),
        position_outcome: Some(macos::ApplyOutcome::Gone),
        observation: Some(observation(&active_win, frame(50))),
        ..FakeBackend::default()
    };
    let mut runtime = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        backend,
        HashMap::from([(orphan.clone(), normal)]),
        Config::default(),
        Some(Workspaces::default().state()),
    );

    // Cycle 1 marks orphan cross-Space.
    let status = runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    assert_eq!(status.failed, 1);

    // Space switch happens 50ms after Cycle 1 and settles 700ms later (total 750ms < 1000ms RESTORE_RETRY_INTERVAL):
    // space_changed_at >= attempted_at unthrottles recovery immediately on arrival.
    runtime.backend.advance(Duration::from_millis(50));
    runtime.backend.space_changed_at = Some(runtime.backend.now());
    runtime.backend.advance(Duration::from_millis(700));
    runtime.backend.position_outcome = None;
    let status2 = runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    assert_eq!(status2.failed, 0);
    assert!(!runtime.parked.contains_key(&orphan));
    assert_eq!(runtime.backend.frames[&orphan], normal);

    // Now test the pre-report case: orphan appears in observation before the 1s throttle expires
    // and without space_changed_at; it must restore its saved recovery frame instead of being adopted
    // at a clamped frame.
    let orphan2 = window(83);
    let clamped = frame(900);
    let backend2 = FakeBackend {
        frames: HashMap::from([(orphan2.clone(), clamped), (active_win.clone(), frame(50))]),
        server_frames: HashMap::from([(orphan2.clone(), clamped), (active_win.clone(), frame(50))]),
        position_outcome: Some(macos::ApplyOutcome::Gone),
        observation: Some(observation(&active_win, frame(50))),
        ..FakeBackend::default()
    };
    let mut rt2 = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        backend2,
        HashMap::from([(orphan2.clone(), normal)]),
        Config::default(),
        Some(Workspaces::default().state()),
    );
    rt2.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    // 100ms later (< 1000ms), orphan2 is observed by AX while recovery confirmation is frozen.
    rt2.backend.advance(Duration::from_millis(100));
    rt2.backend.position_outcome = None;
    rt2.backend.frozen_server_frames = true;
    rt2.backend.observation = Some(observation(&orphan2, clamped));
    let err = match rt2.cycle(outputs(), &AtomicBool::new(false)) {
        Err(error) => error,
        Ok(_) => panic!("observed unrecovered orphan must block adoption until recovery settles"),
    };
    assert!(err.contains("Recovery pending"), "unexpected error: {err}");
    assert_eq!(rt2.workspaces.workspace_of(&orphan2), None);
    assert_eq!(rt2.parked.get(&orphan2), Some(&normal));

    // Even if set_restore_frame transiently returns Gone while observed, it must still block adoption.
    rt2.backend.frozen_server_frames = false;
    rt2.backend.position_outcome = Some(macos::ApplyOutcome::Gone);
    let err2 = match rt2.cycle(outputs(), &AtomicBool::new(false)) {
        Err(error) => error,
        Ok(_) => panic!("refuted Gone on observed orphan must still block adoption"),
    };
    assert!(
        err2.contains("Recovery pending"),
        "unexpected error: {err2}"
    );
    assert_eq!(rt2.workspaces.workspace_of(&orphan2), None);
    assert_eq!(rt2.parked.get(&orphan2), Some(&normal));
}

#[test]
fn retire_confirmed_gone_window_keeps_ownership_when_persist_fails() {
    let gone = window(91);
    let saved = frame(120);
    let backend = FakeBackend {
        fail_persist: true,
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, HashMap::from([(gone.clone(), saved)]));
    bind(&mut rt, WorkspaceId::TWO, &gone);

    assert!(!rt.retire_confirmed_gone_window(WorkspaceId::TWO, &gone));
    assert_eq!(rt.parked.get(&gone), Some(&saved));
    assert_eq!(rt.workspaces.workspace_of(&gone), Some(WorkspaceId::TWO));

    rt.backend.fail_persist = false;
    assert!(rt.retire_confirmed_gone_window(WorkspaceId::TWO, &gone));
    assert!(!rt.parked.contains_key(&gone));
    assert_eq!(rt.workspaces.workspace_of(&gone), None);
}

#[test]
fn write_park_double_failure_keeps_parked_aligned_with_disk() {
    let win = window(92);
    let original = frame(100);
    let translated = frame(1100);
    let outs = outputs();
    let backend = FakeBackend {
        frames: HashMap::from([(win.clone(), original)]),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.note_outputs(&outs);
    let plan = rt
        .plan_park(
            &win,
            outs.main().frame,
            crate::app::parking::Relocate::At(translated),
            &outs,
            None,
        )
        .unwrap()
        .expect("on-screen window should produce a park plan");
    assert!(rt.record_recovery(&win, plan.recovery));
    assert_eq!(rt.backend.persisted.get(&win), Some(&translated));

    rt.backend.calls.clear();
    rt.backend.position_outcome = Some(macos::ApplyOutcome::Unavailable);
    rt.backend.fail_persist = true;
    assert_eq!(rt.write_park(plan), macos::ApplyOutcome::Unavailable);
    assert_eq!(
        rt.parked.get(&win),
        rt.backend.persisted.get(&win),
        "in-memory parked map must match what remains durably on disk"
    );
    assert_eq!(rt.parked.get(&win), Some(&translated));
    assert!(
        rt.backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::SetPosition(w, rect) if w == &win && *rect == original)),
        "failed unparked write must still attempt physical restore to original frame"
    );
}

#[test]
fn restore_visible_batches_window_server_frames_lookup() {
    let windows = [window(93), window(94), window(95)];
    let targets = [frame(50), frame(250), frame(450)];
    let mut backend = FakeBackend::default();
    let mut parked = HashMap::new();
    for (win, target) in windows.iter().zip(targets) {
        backend
            .frames
            .insert(win.clone(), main_parked_frame(target));
        parked.insert(win.clone(), target);
    }
    let mut rt = runtime_with_parked(backend, parked);
    for win in &windows {
        bind(&mut rt, WorkspaceId::ONE, win);
    }
    let outs = outputs();
    let visible = rt.visible_workspaces(&outs);
    let mut rescued = HashSet::new();
    let mut failed = 0;
    rt.backend.server_frames_calls = 0;
    rt.backend.calls.clear();

    rt.restore_visible(
        &visible,
        &outs,
        &mut rescued,
        &AtomicBool::new(false),
        &mut failed,
    );

    assert_eq!(failed, 0);
    for win in &windows {
        assert!(!rt.parked.contains_key(win));
    }
    assert_eq!(rt.backend.server_frames_calls, 1);
    let persist_calls = rt
        .backend
        .calls
        .iter()
        .filter(|call| matches!(call, BackendCall::Persist))
        .count();
    assert_eq!(persist_calls, 1);
}
