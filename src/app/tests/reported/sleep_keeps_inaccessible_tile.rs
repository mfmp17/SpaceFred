//! #739: a background wake with the displays asleep ran out the Accessibility
//! grace of a window the window server still listed, and Spaceman forgot a
//! live tile. Reported by @lorenzprattes.

use super::super::*;

#[test]
fn time_with_every_display_asleep_never_retires_a_listed_window() {
    let live = window(10);
    let closed = window(11);
    let mut backend = FakeBackend {
        observation: Some(observation(&live, frame(50))),
        frame_outcome: Some(macos::WindowAccessError::Gone),
        ..FakeBackend::default()
    };
    backend.server_frames.insert(live.clone(), frame(50));
    let mut runtime = runtime(backend);
    let workspace = WorkspaceId::new(2).unwrap();
    bind(&mut runtime, workspace, &live);
    let (outputs, cancelled) = (outputs(), AtomicBool::new(false));

    // Accessibility loses the window just before the lid closes.
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));
    bind(&mut runtime, workspace, &closed);

    // A background wake well past the grace, every display still asleep.
    runtime.backend.displays_asleep = true;
    runtime
        .backend
        .advance(crate::app::parking::INACCESSIBLE_GRACE * 20);
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));
    // A window the window server no longer lists still goes, asleep or not.
    assert_eq!(runtime.workspaces.workspace_of(&closed), None);

    // The display wakes: the grace starts over rather than expiring at once.
    runtime.backend.displays_asleep = false;
    runtime.backend.advance(Duration::from_secs(1));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));

    // Accessibility reaches the same window again: its slot survived.
    runtime.backend.frame_outcome = None;
    runtime.backend.frames.insert(live.clone(), frame(50));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));
    assert!(runtime.inaccessible_since.is_empty());
}

#[test]
fn an_awake_grace_still_retires_a_persistently_inaccessible_window() {
    let stuck = window(10);
    let mut backend = FakeBackend {
        observation: Some(observation(&stuck, frame(50))),
        frame_outcome: Some(macos::WindowAccessError::Gone),
        ..FakeBackend::default()
    };
    backend.server_frames.insert(stuck.clone(), frame(50));
    let mut runtime = runtime(backend);
    let workspace = WorkspaceId::new(2).unwrap();
    bind(&mut runtime, workspace, &stuck);
    let (outputs, cancelled) = (outputs(), AtomicBool::new(false));

    runtime.backend.displays_asleep = true;
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    runtime.backend.displays_asleep = false;
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    runtime
        .backend
        .advance(crate::app::parking::INACCESSIBLE_GRACE);
    runtime.cycle(outputs, &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&stuck), None);
}

/// #961: a grace started during a brief lock-screen wake ran out on the first
/// check after the next wake, 14 minutes later, with no check in between.
/// Reported by @matthumble.
#[test]
fn a_grace_left_from_an_earlier_wake_restarts_after_unchecked_sleep() {
    let live = window(10);
    let mut backend = FakeBackend {
        observation: Some(observation(&live, frame(50))),
        frame_outcome: Some(macos::WindowAccessError::Gone),
        ..FakeBackend::default()
    };
    backend.server_frames.insert(live.clone(), frame(50));
    let mut runtime = runtime(backend);
    let workspace = WorkspaceId::new(4).unwrap();
    bind(&mut runtime, workspace, &live);
    let (outputs, cancelled) = (outputs(), AtomicBool::new(false));

    // A brief wake starts the grace; the displays then sleep with no checks.
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    runtime.backend.advance(Duration::from_secs(14 * 60));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));
    runtime.backend.advance(Duration::from_secs(1));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));

    // A full grace of awake checks still retires it.
    for _ in 0..3 {
        runtime.backend.advance(Duration::from_secs(10));
        runtime.cycle(outputs.clone(), &cancelled).unwrap();
    }
    assert_eq!(runtime.workspaces.workspace_of(&live), None);
}

#[test]
fn time_on_the_lock_screen_never_retires_a_listed_window() {
    let live = window(10);
    let mut backend = FakeBackend {
        observation: Some(observation(&live, frame(50))),
        frame_outcome: Some(macos::WindowAccessError::Gone),
        screen_locked: true,
        ..FakeBackend::default()
    };
    backend.server_frames.insert(live.clone(), frame(50));
    let mut runtime = runtime(backend);
    let workspace = WorkspaceId::new(4).unwrap();
    bind(&mut runtime, workspace, &live);
    let (outputs, cancelled) = (outputs(), AtomicBool::new(false));

    for _ in 0..12 {
        runtime.cycle(outputs.clone(), &cancelled).unwrap();
        runtime.backend.advance(Duration::from_secs(10));
    }
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));

    // Unlocked, Accessibility reaches it again and the slot survived.
    runtime.backend.screen_locked = false;
    runtime.backend.frame_outcome = None;
    runtime.backend.frames.insert(live.clone(), frame(50));
    runtime.cycle(outputs, &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&live), Some(workspace));
    assert!(runtime.inaccessible_since.is_empty());
}

#[test]
fn locked_or_asleep_cycles_defer_repark_until_unlocked_and_throttle_failed_reparks() {
    let active = window(10);
    let parked = window(20);
    let hidden_ws = WorkspaceId::new(2).unwrap();
    let outputs = outputs();
    let main = outputs.main().frame;
    let drifted = crate::Rect {
        x: main.x - main.width + 6,
        y: main.y + main.height - 32,
        width: main.width,
        height: main.height,
    };
    let mut backend = FakeBackend {
        observation: Some(observation(&active, main)),
        screen_locked: true,
        ..FakeBackend::default()
    };
    backend.frames.insert(active.clone(), main);
    backend.frames.insert(parked.clone(), drifted);
    let mut runtime = runtime_with_parked(backend, [(parked.clone(), main)]);
    bind(&mut runtime, WorkspaceId::ONE, &active);
    bind(&mut runtime, hidden_ws, &parked);
    runtime.note_outputs(&outputs);
    let cancelled = AtomicBool::new(false);

    // Locked screen: macOS nudged the parked window onto the edge, but AX cannot move it.
    for _ in 0..5 {
        runtime.cycle(outputs.clone(), &cancelled).unwrap();
        runtime.backend.advance(Duration::from_secs(5));
    }
    assert!(
        runtime.backend.parked_writes.is_empty(),
        "must not attempt re-park writes while the screen is locked"
    );
    assert_eq!(runtime.parked.reparks(&parked), 0);

    // Sleeping displays: still defer re-park without touching AX.
    runtime.backend.screen_locked = false;
    runtime.backend.displays_asleep = true;
    for _ in 0..3 {
        runtime.cycle(outputs.clone(), &cancelled).unwrap();
        runtime.backend.advance(Duration::from_secs(5));
    }
    assert!(
        runtime.backend.parked_writes.is_empty(),
        "must not attempt re-park writes while displays are asleep"
    );

    // Unlocked + awake, but the app transiently refuses parking: throttle retries to the
    // settle grace without incrementing `reparks`.
    runtime.backend.displays_asleep = false;
    runtime.backend.refuses_parking.insert(parked.clone());
    for _ in 0..5 {
        runtime.cycle(outputs.clone(), &cancelled).unwrap();
        runtime.backend.advance(Duration::from_millis(100));
    }
    assert_eq!(runtime.backend.parked_writes.len(), 1);
    assert_eq!(runtime.parked.reparks(&parked), 0);

    // Once past settle grace and the app accepts parking, the next cycle re-parks it.
    runtime.backend.refuses_parking.remove(&parked);
    runtime.backend.advance(Duration::from_secs(3));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    assert_eq!(runtime.backend.parked_writes.len(), 2);
    assert!(!crate::geometry::shows_on(
        runtime.backend.frames[&parked],
        &outputs.frames().collect::<Vec<_>>()
    ));
}

#[test]
fn display_change_while_locked_defers_repark_until_unlocked() {
    let parked = window(20);
    let hidden_ws = WorkspaceId::new(2).unwrap();
    let initial = outputs();
    let changed = macos::DisplayOutputs::new(vec![macos::DisplayOutput {
        id: "main".into(),
        name: "Main".into(),
        frame: crate::Rect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        },
        is_main: true,
    }])
    .unwrap();
    let mut backend = FakeBackend {
        screen_locked: true,
        ..FakeBackend::default()
    };
    backend.frames.insert(parked.clone(), changed.main().frame);
    let mut runtime = runtime_with_parked(backend, [(parked.clone(), initial.main().frame)]);
    bind(&mut runtime, hidden_ws, &parked);
    runtime.note_outputs(&initial);

    // Display topology changes while locked: mark awaiting_display without calling AX.
    runtime.follow_displays(&changed);
    assert!(runtime.parked.awaits_display(&parked));
    assert!(runtime.backend.parked_writes.is_empty());

    // Unlock: follow_displays re-parks the window and clears awaiting_display.
    runtime.backend.screen_locked = false;
    runtime.follow_displays(&changed);
    assert!(!runtime.parked.awaits_display(&parked));
    assert_eq!(runtime.backend.parked_writes.len(), 1);
}
