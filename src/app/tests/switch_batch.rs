//! A switch parks and restores in batches (#628): one `parked-windows.json`
//! write per side however many windows move, with every outgoing recovery
//! frame durable before the first window leaves the screen.

use super::*;

fn target() -> WorkspaceId {
    WorkspaceId::new(2).unwrap()
}

struct Switch {
    runtime: WorkspaceRuntime<FakeBackend>,
    outgoing: Vec<crate::PhysicalWindowId>,
    incoming: Vec<crate::PhysicalWindowId>,
}

/// Workspace 1 shows `outgoing` windows; workspace 2 holds `incoming`
/// parked ones.
fn fixture(outgoing: u32, incoming: u32) -> Switch {
    let outgoing: Vec<_> = (0..outgoing).map(|n| window(10 + n)).collect();
    let incoming: Vec<_> = (0..incoming).map(|n| window(40 + n)).collect();
    let mut backend = FakeBackend::default();
    let mut parked = HashMap::new();
    for (n, window) in (0..).zip(&outgoing) {
        backend.frames.insert(window.clone(), frame(40 + 20 * n));
    }
    for (n, window) in (0..).zip(&incoming) {
        let normal = frame(60 + 20 * n);
        backend
            .frames
            .insert(window.clone(), main_parked_frame(normal));
        parked.insert(window.clone(), normal);
    }
    let mut runtime = runtime_with_parked(backend, parked);
    for window in &outgoing {
        bind(&mut runtime, WorkspaceId::ONE, window);
    }
    for window in &incoming {
        bind(&mut runtime, target(), window);
    }
    runtime.backend.calls.clear();
    Switch {
        runtime,
        outgoing,
        incoming,
    }
}

fn persists(runtime: &WorkspaceRuntime<FakeBackend>) -> usize {
    runtime
        .backend
        .calls
        .iter()
        .filter(|call| **call == BackendCall::Persist)
        .count()
}

fn moved(runtime: &WorkspaceRuntime<FakeBackend>, window: &crate::PhysicalWindowId) -> bool {
    runtime
        .backend
        .calls
        .iter()
        .any(|call| matches!(call, BackendCall::SetPosition(moved, _) if moved == window))
}

#[test]
fn a_switch_writes_parked_windows_once_per_side_however_many_windows_move() {
    for windows in [1, 3, 6] {
        let Switch {
            mut runtime,
            outgoing,
            incoming,
        } = fixture(windows, windows);

        runtime
            .switch(target(), outputs(), &AtomicBool::new(false))
            .unwrap();

        assert_eq!(
            runtime.workspaces.active_for(&DisplaySelector::Main),
            Some(target())
        );
        assert!(
            outgoing
                .iter()
                .all(|window| runtime.parked.contains_key(window))
        );
        assert!(
            incoming
                .iter()
                .all(|window| !runtime.parked.contains_key(window))
        );
        // One write retires every incoming record, one records every outgoing one.
        assert_eq!(persists(&runtime), 2, "{windows} window(s) a side");
        let persisted: HashSet<_> = runtime.backend.persisted.keys().cloned().collect();
        assert_eq!(persisted, outgoing.iter().cloned().collect());
    }
}

#[test]
fn every_outgoing_recovery_frame_is_durable_before_the_first_window_moves() {
    let Switch {
        mut runtime,
        outgoing,
        ..
    } = fixture(3, 0);
    let normals: Vec<_> = outgoing
        .iter()
        .map(|window| runtime.backend.frames[window])
        .collect();

    runtime
        .switch(target(), outputs(), &AtomicBool::new(false))
        .unwrap();

    let calls = &runtime.backend.calls;
    let first_park = calls
        .iter()
        .position(
            |call| matches!(call, BackendCall::SetPosition(window, _) if outgoing.contains(window)),
        )
        .unwrap();
    let persist_positions: Vec<_> = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| **call == BackendCall::Persist)
        .map(|(index, _)| index)
        .collect();
    // The only write comes before any park, so it already holds every frame.
    assert_eq!(persist_positions.len(), 1);
    assert!(persist_positions[0] < first_park);
    for (window, normal) in outgoing.iter().zip(normals) {
        assert_eq!(runtime.backend.persisted.get(window), Some(&normal));
        assert!(moved(&runtime, window));
    }
}

#[test]
fn an_outgoing_batch_that_cannot_persist_moves_nothing_and_keeps_the_workspace() {
    let Switch {
        mut runtime,
        outgoing,
        ..
    } = fixture(3, 0);
    let before: Vec<_> = outgoing
        .iter()
        .map(|window| runtime.backend.frames[window])
        .collect();
    runtime.backend.fail_persist = true;

    let Err(error) = runtime.switch(target(), outputs(), &AtomicBool::new(false)) else {
        panic!("the switch went through");
    };

    assert!(error.contains("could not be parked"), "{error}");
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    for (window, frame) in outgoing.iter().zip(before) {
        assert!(!moved(&runtime, window));
        assert!(!runtime.parked.contains_key(window));
        assert_eq!(runtime.backend.frames[window], frame);
    }
    assert!(runtime.backend.persisted.is_empty());
}

#[test]
fn a_park_that_fails_mid_batch_brings_every_outgoing_window_back_and_leaves_no_record() {
    let Switch {
        mut runtime,
        outgoing,
        ..
    } = fixture(3, 0);
    let before: Vec<_> = outgoing
        .iter()
        .map(|window| runtime.backend.frames[window])
        .collect();
    runtime.backend.refuses_parking.insert(outgoing[1].clone());

    let Err(error) = runtime.switch(target(), outputs(), &AtomicBool::new(false)) else {
        panic!("the switch went through");
    };

    assert!(error.contains("could not be parked"), "{error}");
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    for (window, frame) in outgoing.iter().zip(before) {
        assert!(!runtime.parked.contains_key(window), "{window:?}");
        assert_eq!(runtime.backend.frames[window], frame, "{window:?}");
    }
    // The window after the failure was never moved, and its record is gone
    // from disk too.
    assert!(!moved(&runtime, &outgoing[2]));
    assert!(runtime.backend.persisted.is_empty());
}

#[test]
fn a_switch_cancelled_mid_park_restores_the_moved_and_forgets_the_unmoved() {
    let Switch {
        mut runtime,
        outgoing,
        ..
    } = fixture(3, 0);
    let before: Vec<_> = outgoing
        .iter()
        .map(|window| runtime.backend.frames[window])
        .collect();
    let cancelled = Arc::new(AtomicBool::new(false));
    runtime.backend.cancel_on_position = Some(cancelled.clone());

    let Err(error) = runtime.switch(target(), outputs(), &cancelled) else {
        panic!("the switch went through");
    };

    assert_eq!(error, WorkerError::Cancelled);
    for (window, frame) in outgoing.iter().zip(before) {
        assert!(!runtime.parked.contains_key(window), "{window:?}");
        assert_eq!(runtime.backend.frames[window], frame, "{window:?}");
    }
    assert!(!moved(&runtime, &outgoing[1]));
    assert!(!moved(&runtime, &outgoing[2]));
    assert!(runtime.backend.persisted.is_empty());
}

/// A restore whose removal cannot be persisted keeps its recovery record:
/// metadata leaves only once its removal is durable. The switch rolls back
/// and the outgoing workspace never moves.
#[test]
fn an_incoming_batch_whose_removal_cannot_persist_keeps_every_record() {
    let Switch {
        mut runtime,
        outgoing,
        incoming,
    } = fixture(2, 3);
    runtime.backend.fail_persist = true;

    let Err(error) = runtime.switch(target(), outputs(), &AtomicBool::new(false)) else {
        panic!("the switch went through");
    };

    assert!(error.contains("did not finish restoring"), "{error}");
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    for window in &incoming {
        assert!(runtime.parked.contains_key(window), "{window:?}");
    }
    for window in &outgoing {
        assert!(!moved(&runtime, window));
        assert!(!runtime.parked.contains_key(window));
    }
}

/// The incoming windows are confirmed together: a window the window server
/// does not show yet stays recorded while the others retire in one write.
#[test]
fn incoming_windows_that_have_not_arrived_keep_their_records_until_they_do() {
    let Switch {
        mut runtime,
        incoming,
        ..
    } = fixture(1, 3);
    let lagging = incoming[1].clone();
    let parked_at = runtime.backend.frames[&lagging];
    runtime
        .backend
        .server_frames
        .insert(lagging.clone(), parked_at);
    // Only `lagging` has a window-server frame of its own, and it lags.
    runtime.backend.frozen_server_frames = true;
    let confirmed: Vec<_> = incoming
        .iter()
        .filter(|window| **window != lagging)
        .cloned()
        .collect();

    let batch = runtime.restore_incoming(&incoming, &outputs(), &AtomicBool::new(false));

    assert_eq!(batch.done, incoming);
    assert!(batch.stopped.is_none());
    assert!(runtime.parked.contains_key(&lagging));
    assert!(
        confirmed
            .iter()
            .all(|window| !runtime.parked.contains_key(window))
    );
    assert_eq!(persists(&runtime), 1);
    assert!(runtime.backend.persisted.contains_key(&lagging));
}

/// #844: a parked float that Accessibility reports gone while the window
/// server still lists it used to roll back every switch to its workspace.
/// The switch now goes ahead without it, and its recovery frame stays (#328).
#[test]
fn an_unreachable_parked_float_no_longer_blocks_its_workspace() {
    let Switch {
        mut runtime,
        outgoing,
        incoming,
    } = fixture(1, 1);
    let stuck = window(70);
    let normal = frame(200);
    // Listed by the window server, unreachable through Accessibility.
    runtime
        .backend
        .server_frames
        .insert(stuck.clone(), main_parked_frame(normal));
    assert!(runtime.mark_parked(stuck.clone(), normal));
    runtime.workspaces.own_floating(stuck.clone(), target());

    runtime
        .switch(target(), outputs(), &AtomicBool::new(false))
        .unwrap();

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(target())
    );
    assert!(!runtime.parked.contains_key(&incoming[0]));
    assert!(runtime.parked.contains_key(&outgoing[0]));
    assert_eq!(runtime.parked.get(&stuck), Some(&normal));
    assert_eq!(runtime.backend.persisted.get(&stuck), Some(&normal));
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&stuck),
        Some(target())
    );
    // The attempt is recorded, so cycles retry it at the restore throttle
    // rather than writing to it every cycle.
    assert!(runtime.parked.last_write(&stuck).is_some());
}

/// #844: leaving that workspace again keeps the unreachable float parked on
/// it. Forgetting it as closed would leave its recovery entry unowned, and
/// every cycle would stop at "Recovery pending" until Accessibility found it.
#[test]
fn leaving_a_workspace_with_an_unreachable_parked_float_keeps_it_there() {
    let Switch { mut runtime, .. } = fixture(1, 1);
    let stuck = window(70);
    let normal = frame(200);
    runtime
        .backend
        .server_frames
        .insert(stuck.clone(), main_parked_frame(normal));
    assert!(runtime.mark_parked(stuck.clone(), normal));
    runtime.workspaces.own_floating(stuck.clone(), target());
    let cancelled = AtomicBool::new(false);

    runtime.switch(target(), outputs(), &cancelled).unwrap();
    runtime
        .switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&stuck),
        Some(target())
    );
    assert_eq!(runtime.parked.get(&stuck), Some(&normal));
    assert_eq!(runtime.backend.persisted.get(&stuck), Some(&normal));
    // The fake has no observation to offer, so the cycle may stop later, but
    // never at the unowned-recovery check that runs before observing.
    if let Err(error) = runtime.cycle(outputs(), &cancelled) {
        assert!(!error.contains("Recovery pending"), "{error}");
    }
}

/// #844: an unreachable parked *tile* still has to be laid out, so the switch
/// to its workspace rolls back as before; it keeps its recovery frame and its
/// workspace, and the workspace that was showing stays.
#[test]
fn an_unreachable_parked_tile_still_rolls_its_switch_back() {
    let Switch {
        mut runtime,
        outgoing,
        ..
    } = fixture(1, 0);
    let stuck = window(70);
    let normal = frame(200);
    runtime
        .backend
        .server_frames
        .insert(stuck.clone(), main_parked_frame(normal));
    assert!(runtime.mark_parked(stuck.clone(), normal));
    bind(&mut runtime, target(), &stuck);
    // Laying out the unreachable tile reports it gone, as Accessibility does.
    runtime.backend.managed_outcome = Some(macos::ApplyOutcome::Gone);

    assert!(
        runtime
            .switch(target(), outputs(), &AtomicBool::new(false))
            .is_err()
    );

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert!(!runtime.parked.contains_key(&outgoing[0]));
    assert_eq!(runtime.workspaces.workspace_of(&stuck), Some(target()));
    assert_eq!(runtime.parked.get(&stuck), Some(&normal));
    assert_eq!(runtime.backend.persisted.get(&stuck), Some(&normal));
}

#[test]
fn parked_float_from_disconnected_display_restores_onto_workspaces_replacement_display() {
    let all = three_outputs();
    let displays = all.displays();
    let original = frame(displays[1].frame.x + 100);
    let floated = window(61);
    for same_coords in [false, true] {
        let backend = FakeBackend {
            frames: HashMap::from([(floated.clone(), original)]),
            observation: Some(observation(&floated, original)),
            focused: Some(floated.clone()),
            frontmost: Some(floated.app.clone()),
            ..FakeBackend::default()
        };
        let mut rt = runtime(backend);
        for action in [
            WorkerAction::Retile,
            WorkerAction::ToggleFloat,
            WorkerAction::SelectWorkspace(WorkspaceId::new(7).unwrap()),
        ] {
            rt.backend.frames.insert(floated.clone(), original);
            let Some(WorkerResult::Status { result, .. }) = rt.execute(
                WorkerCommand::Action(action, all.clone()),
                &AtomicBool::new(false),
            ) else {
                panic!("missing worker status");
            };
            assert_eq!(result.unwrap().failed, 0);
        }
        assert_eq!(
            rt.workspaces.floating_workspace_of(&floated),
            Some(WorkspaceId::SIX)
        );
        assert!(rt.parked.contains_key(&floated));

        // Replace secondary display (displays[1]) with displays[2] (either offset or same coords).
        let mut replacement = displays[2].clone();
        if same_coords {
            replacement.frame = displays[1].frame;
        }
        let replacement_frame = replacement.frame;
        let connected = macos::DisplayOutputs::new(vec![displays[0].clone(), replacement]).unwrap();

        let Some(WorkerResult::Status { result, .. }) = rt.execute(
            WorkerCommand::Action(WorkerAction::SelectWorkspace(WorkspaceId::SIX), connected),
            &AtomicBool::new(false),
        ) else {
            panic!("missing worker status");
        };
        assert_eq!(result.unwrap().failed, 0);
        assert!(
            !rt.parked.contains_key(&floated),
            "same_coords={same_coords}: park record should retire after confirming arrival"
        );
        let restored = rt.backend.frames[&floated];
        assert!(
            replacement_frame.contains_center(restored),
            "same_coords={same_coords}: expected float on replacement secondary {replacement_frame:?}, got {restored:?}"
        );
    }
}

#[test]
fn oversized_parked_float_restores_and_confirms_on_narrow_replacement_secondary() {
    let all = three_outputs();
    let displays = all.displays();
    let original = crate::Rect {
        x: displays[1].frame.x + 50,
        y: 100,
        width: 1800,
        height: 600,
    };
    let floated = window(62);
    let backend = FakeBackend {
        frames: HashMap::from([(floated.clone(), original)]),
        observation: Some(observation(&floated, original)),
        focused: Some(floated.clone()),
        frontmost: Some(floated.app.clone()),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    for action in [
        WorkerAction::Retile,
        WorkerAction::ToggleFloat,
        WorkerAction::SelectWorkspace(WorkspaceId::new(7).unwrap()),
    ] {
        rt.backend.frames.insert(floated.clone(), original);
        let Some(WorkerResult::Status { result, .. }) = rt.execute(
            WorkerCommand::Action(action, all.clone()),
            &AtomicBool::new(false),
        ) else {
            panic!("missing worker status");
        };
        assert_eq!(result.unwrap().failed, 0);
    }
    let parked_before = rt.parked.record(&floated).cloned().unwrap();
    assert_eq!(parked_before.original, original);
    assert_eq!(
        parked_before.original_display.as_deref(),
        Some(displays[1].id.as_str())
    );

    // Replace secondary with an 800px-wide display so the 1800px float's center lies outside it.
    let mut narrow = displays[2].clone();
    narrow.frame = crate::Rect {
        x: displays[0].frame.width,
        y: 0,
        width: 800,
        height: 900,
    };
    let expected = crate::Rect {
        x: narrow.frame.x,
        y: 100,
        width: 1800,
        height: 600,
    };
    assert!(!narrow.frame.contains_center(expected));
    assert!(!displays[0].frame.contains_center(expected));
    let connected = macos::DisplayOutputs::new(vec![displays[0].clone(), narrow.clone()]).unwrap();
    rt.note_outputs(&connected);

    // While unconfirmed, incoming_recovery_target must NOT mutate parked or write to disk.
    let parked_pos = rt.backend.frames[&floated];
    rt.backend.server_frames.insert(floated.clone(), parked_pos);
    rt.backend.frozen_server_frames = true;
    rt.backend.calls.clear();

    let batch = rt.restore_incoming(
        std::slice::from_ref(&floated),
        &connected,
        &AtomicBool::new(false),
    );
    assert!(batch.stopped.is_none());
    assert_eq!(rt.backend.frames[&floated], expected);
    assert_eq!(rt.parked.record(&floated).unwrap().original, original);
    assert_eq!(
        rt.parked.record(&floated).unwrap().original_display,
        parked_before.original_display
    );
    assert_eq!(persists(&rt), 0);

    // Once the window server shows the clamped frame, wait_for_reveal confirms it in one persist.
    rt.backend.server_frames.insert(floated.clone(), expected);
    assert!(rt.wait_for_reveal(
        std::slice::from_ref(&floated),
        &connected,
        &AtomicBool::new(false),
    ));
    assert!(!rt.parked.contains_key(&floated));
    assert_eq!(persists(&rt), 1);

    // Re-parking and switching back while still on the narrow connected secondary keeps it anchored.
    rt.parked
        .insert(floated.clone(), expected, Some(narrow.id.clone()));
    assert_eq!(
        rt.incoming_recovery_target(&floated, &connected),
        Some(expected)
    );
}

#[test]
fn post_restart_parked_float_restores_to_secondary_without_mutating_parked() {
    let connected = outputs();
    let secondary = connected.secondary().unwrap().frame;
    let floated = window(63);
    // Recorded on a now-disconnected display; loaded from disk so original_display is None.
    let original = crate::Rect {
        x: 4200,
        y: 120,
        width: 400,
        height: 300,
    };
    let parked_pos = main_parked_frame(original);
    let mut backend = FakeBackend {
        frames: HashMap::from([(floated.clone(), parked_pos)]),
        ..FakeBackend::default()
    };
    backend.server_frames.insert(floated.clone(), parked_pos);
    backend.frozen_server_frames = true;

    let mut rt = runtime_with_parked(backend, HashMap::from([(floated.clone(), original)]));
    rt.note_outputs(&connected);
    rt.workspaces
        .own_floating(floated.clone(), WorkspaceId::SIX);
    assert_eq!(rt.parked.record(&floated).unwrap().original_display, None);
    rt.backend.calls.clear();

    let batch = rt.restore_incoming(
        std::slice::from_ref(&floated),
        &connected,
        &AtomicBool::new(false),
    );
    assert!(batch.stopped.is_none());
    let written = rt.backend.frames[&floated];
    assert!(
        secondary.contains_center(written),
        "expected float clamped onto secondary {secondary:?}, got {written:?}"
    );
    // Park record and #406 recovery_target stay untouched before confirmation, with zero disk writes.
    assert_eq!(rt.parked.record(&floated).unwrap().original, original);
    assert_eq!(rt.parked.record(&floated).unwrap().original_display, None);
    assert_eq!(persists(&rt), 0);
    assert!(
        connected
            .main()
            .frame
            .contains_center(rt.recovery_target(&floated).unwrap())
    );

    // Arrival confirms against the same pure target and retires in one persist.
    rt.backend.server_frames.insert(floated.clone(), written);
    assert!(rt.wait_for_reveal(
        std::slice::from_ref(&floated),
        &connected,
        &AtomicBool::new(false),
    ));
    assert!(!rt.parked.contains_key(&floated));
    assert_eq!(persists(&rt), 1);
}

#[test]
fn rollback_switch_preserves_original_display_across_same_coords_replacement() {
    let all = three_outputs();
    let displays = all.displays();
    let main = displays[0].clone();
    let old_secondary = displays[1].clone();
    let mut replacement = displays[2].clone();
    replacement.frame = old_secondary.frame;
    let connected = macos::DisplayOutputs::new(vec![main.clone(), replacement.clone()]).unwrap();

    let original = crate::Rect {
        x: old_secondary.frame.x + 120,
        y: 120,
        width: 400,
        height: 300,
    };
    let outgoing = window(64);
    let floated = window(65);
    let parked_pos = main_parked_frame(original);
    let mut backend = FakeBackend {
        frames: HashMap::from([(outgoing.clone(), frame(40)), (floated.clone(), parked_pos)]),
        ..FakeBackend::default()
    };
    backend.refuses_parking.insert(outgoing.clone());

    let mut rt = runtime(backend);
    rt.note_outputs(&all);
    bind(&mut rt, WorkspaceId::ONE, &outgoing);
    rt.workspaces.own_floating(floated.clone(), target());
    rt.parked
        .insert(floated.clone(), original, Some(old_secondary.id.clone()));
    rt.persist_parked().unwrap();

    // Unplug old_secondary and plug in replacement at the exact same coordinates.
    rt.note_outputs(&connected);
    rt.backend.calls.clear();

    let cancelled = AtomicBool::new(false);
    let Err(error) = rt.switch(target(), connected.clone(), &cancelled) else {
        panic!("switch should roll back when outgoing parking fails");
    };
    assert!(error.contains("could not be parked"), "{error}");
    assert_eq!(
        rt.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );

    // Reveal was confirmed onto main before outgoing park failed and rolled back.
    assert!(
        rt.backend.calls.iter().any(|call| matches!(
            call,
            BackendCall::SetPosition(w, rect) if w == &floated && main.frame.contains_center(*rect)
        )),
        "expected float reveal to land on main before rollback"
    );

    // Reinstated record preserves the disconnected display id and fresh parked phase.
    let record = rt.parked.record(&floated).unwrap();
    assert_eq!(record.original, original);
    assert_eq!(
        record.original_display.as_deref(),
        Some(old_secondary.id.as_str())
    );
    assert!(!rt.parked.is_restoring(&floated));
    assert_eq!(rt.parked.reparks(&floated), 0);
    assert_eq!(rt.backend.persisted.get(&floated), Some(&original));

    // Pause/quit (#406) and retry switch both target main, not the replacement display.
    let pause_target = rt.recovery_target(&floated).unwrap();
    assert!(
        main.frame.contains_center(pause_target),
        "expected #406 recovery_target on main {:?}, got {pause_target:?}",
        main.frame
    );
    let retry_target = rt.incoming_recovery_target(&floated, &connected).unwrap();
    assert!(
        main.frame.contains_center(retry_target),
        "expected retry incoming_recovery_target on main {:?}, got {retry_target:?}",
        main.frame
    );

    // Once outgoing can park, retrying the switch places the float on main.
    rt.backend.refuses_parking.remove(&outgoing);
    rt.switch(target(), connected, &cancelled).unwrap();
    assert!(!rt.parked.contains_key(&floated));
    let restored = rt.backend.frames[&floated];
    assert!(
        main.frame.contains_center(restored),
        "expected retried switch to restore float onto main {:?}, got {restored:?}",
        main.frame
    );
}
