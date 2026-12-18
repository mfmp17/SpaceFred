use crate::journal::{AnomalyKind, JournalEvent, WindowRole};

use super::*;

fn anomaly_kinds(runtime: &mut WorkspaceRuntime<FakeBackend>) -> Vec<(AnomalyKind, u32)> {
    let outputs = outputs();
    let visible = runtime.visible_workspaces(&outputs);
    let server = runtime.backend.window_server_frames().unwrap();
    let windows = runtime.arranged_windows(&server);
    let mut kinds: Vec<_> = runtime
        .anomalies(&outputs, &visible, &windows, &server)
        .into_iter()
        .map(|anomaly| (anomaly.kind, anomaly.window))
        .collect();
    kinds.sort();
    kinds
}

#[test]
fn a_hidden_workspace_window_left_on_screen_is_a_leak() {
    let leaked = window(10);
    let mut backend = FakeBackend {
        observation: Some(observation(&leaked, frame(50))),
        ..FakeBackend::default()
    };
    backend.frames.insert(leaked.clone(), frame(50));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::new(2).unwrap(), &leaked);

    assert_eq!(anomaly_kinds(&mut runtime), vec![(AnomalyKind::Leaked, 10)]);

    // Once parked off screen, the model and the screen agree again.
    runtime
        .switch(
            WorkspaceId::new(2).unwrap(),
            outputs(),
            &AtomicBool::new(false),
        )
        .unwrap();
    runtime
        .switch(WorkspaceId::ONE, outputs(), &AtomicBool::new(false))
        .unwrap();
    assert!(runtime.parked.contains_key(&leaked));
    assert_eq!(anomaly_kinds(&mut runtime), Vec::new());
}

#[test]
fn owned_windows_the_window_server_lost_and_unadopted_windows_are_reported() {
    let ghost = window(10);
    let stray = window(11);
    let mut backend = FakeBackend {
        observation: Some(observation(&stray, frame(500))),
        ..FakeBackend::default()
    };
    backend.frames.insert(stray.clone(), frame(500));
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &ghost);
    // The stray window has been observed but not reconciled yet.
    runtime.journal.observation = runtime.backend.observation.clone();

    assert_eq!(
        anomaly_kinds(&mut runtime),
        vec![(AnomalyKind::Unadopted, 11), (AnomalyKind::Missing, 10)]
    );
}

#[test]
fn journal_writes_a_snapshot_then_only_diffs() {
    let tiled = window(10);
    let mut backend = FakeBackend {
        observation: Some(observation(&tiled, frame(50))),
        ..FakeBackend::default()
    };
    backend.frames.insert(tiled.clone(), frame(50));
    let mut runtime = runtime(backend);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime.check_arrangement(&outputs());
    let Some(JournalEvent::Snapshot { arrangement }) = runtime.backend.journal.last() else {
        panic!("expected a snapshot, got {:?}", runtime.backend.journal);
    };
    assert_eq!(arrangement.active, vec![WorkspaceId::ONE, WorkspaceId::SIX]);
    assert_eq!(arrangement.windows.len(), 1);
    assert_eq!(arrangement.windows[0].owner, Some(WorkspaceId::ONE));
    assert_eq!(arrangement.windows[0].role, WindowRole::Tiled);
    assert_eq!(arrangement.windows[0].bundle_id, "com.example.Test");

    // Unchanged arrangements write nothing, even after the throttle.
    let written = runtime.backend.journal.len();
    runtime.journal.last_check = None;
    runtime.check_arrangement(&outputs());
    assert_eq!(runtime.backend.journal.len(), written);

    runtime
        .switch(WorkspaceId::new(2).unwrap(), outputs(), &cancelled)
        .unwrap();
    runtime.journal.last_check = None;
    runtime.check_arrangement(&outputs());
    let Some(JournalEvent::Diff {
        active, changes, ..
    }) = runtime.backend.journal.last()
    else {
        panic!("expected a diff, got {:?}", runtime.backend.journal.last());
    };
    assert_eq!(
        active.as_deref(),
        Some([WorkspaceId::new(2).unwrap(), WorkspaceId::SIX].as_slice())
    );
    assert_eq!(changes.len(), 1);
    assert!(changes[0].after.as_ref().is_some_and(|after| after.parked));
}

#[test]
fn a_wrong_mark_snapshots_the_screen_it_was_accepted_on_not_the_settled_one() {
    let tiled = window(10);
    let mut backend = FakeBackend {
        observation: Some(observation(&tiled, frame(50))),
        ..FakeBackend::default()
    };
    backend.frames.insert(tiled.clone(), frame(50));
    let mut runtime = runtime(backend);
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime.check_arrangement(&outputs());
    // The user marks while a busy switch still shows workspace 2 at the old frame…
    let moment = crate::app::journal::WrongMoment {
        t: 1_000,
        active: vec![WorkspaceId::new(2).unwrap(), WorkspaceId::SIX],
        frames: HashMap::from([(10, frame(50))]),
    };
    // …and the worker reaches the mark only after the window has settled.
    runtime.backend.frames.insert(tiled.clone(), frame(60));
    let written = runtime.backend.journal.len();
    runtime.mark_wrong(Some(Box::new(moment)), &outputs());
    runtime.check_arrangement(&outputs());

    let events = &runtime.backend.journal[written..];
    assert!(matches!(events[0], JournalEvent::MarkedWrong), "{events:?}");
    let JournalEvent::Snapshot { arrangement } = &events[1] else {
        panic!("expected a snapshot after the mark, got {events:?}");
    };
    assert_eq!(
        arrangement.active,
        vec![WorkspaceId::new(2).unwrap(), WorkspaceId::SIX]
    );
    assert_eq!(arrangement.windows[0].frame, Some(frame(50)));
    // The settled arrangement still follows, as a diff from the marked one.
    let JournalEvent::Diff {
        active, changes, ..
    } = &events[2]
    else {
        panic!("expected a diff to the settled frames, got {events:?}");
    };
    assert_eq!(
        active.as_deref(),
        Some([WorkspaceId::ONE, WorkspaceId::SIX].as_slice())
    );
    assert_eq!(changes[0].after.as_ref().unwrap().frame, Some(frame(60)));
}

#[test]
fn journal_lines_never_contain_window_titles_or_documents() {
    let tiled = window(10);
    let mut observed = observation(&tiled, frame(50));
    if let crate::AppObservation::Complete { windows, .. } = &mut observed.applications[0] {
        windows[0].title = Some("Private document".into());
        windows[0].document = Some("file:///Users/example/private/secret.rs".into());
    }
    let mut backend = FakeBackend {
        observation: Some(observed),
        ..FakeBackend::default()
    };
    backend.frames.insert(tiled.clone(), frame(50));
    let mut runtime = runtime(backend);
    runtime.journal_start(false);
    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    runtime.check_arrangement(&outputs());
    let mut lines = Vec::new();
    for event in &runtime.backend.journal {
        let json = serde_json::to_string(event).unwrap();
        assert!(!json.contains("Private document"), "{json}");
        assert!(!json.contains("title"), "{json}");
        assert!(!json.contains("secret.rs"), "{json}");
        assert!(!json.contains("document"), "{json}");
        lines.push(crate::journal::JournalLine {
            t: 1_000,
            event: event.clone(),
        });
    }
    let doctor = crate::journal::summarize(&lines, 0, 2_000, 0);
    assert!(!doctor.contains("Private document"), "{doctor}");
    assert!(!doctor.contains("secret.rs"), "{doctor}");
}

#[test]
fn constrained_tile_only_reports_overlap_with_a_visible_tiled_neighbor() {
    let first = window(10);
    let second = window(11);
    let mut runtime = runtime(FakeBackend::default());
    for id in [&first, &second] {
        bind(&mut runtime, WorkspaceId::ONE, id);
    }
    let left = crate::Rect {
        width: 530,
        height: 800,
        ..crate::Rect::default()
    };
    runtime.backend.frames.insert(first.clone(), left);
    let right = crate::Rect {
        x: 500,
        width: 500,
        ..left
    };
    runtime.backend.frames.insert(second.clone(), right);
    runtime.frame_state[WorkspaceId::ONE.index()]
        .constrained
        .insert(first.clone(), (crate::Rect { width: 500, ..left }, left));
    assert!(
        anomaly_kinds(&mut runtime).contains(&(AnomalyKind::ConstrainedOverlap, first.window_id))
    );
    runtime
        .backend
        .frames
        .insert(first.clone(), crate::Rect { width: 490, ..left });
    assert!(
        !anomaly_kinds(&mut runtime)
            .iter()
            .any(|(kind, _)| *kind == AnomalyKind::ConstrainedOverlap)
    );
}

#[test]
fn visible_overflowing_window_whose_center_falls_in_display_gap_is_not_stranded() {
    let wide = window(10);
    let mut runtime = runtime(FakeBackend::default());
    bind(&mut runtime, WorkspaceId::ONE, &wide);
    let staggered = macos::DisplayOutputs::new(vec![
        macos::DisplayOutput {
            id: "main".into(),
            name: "Main".into(),
            frame: crate::Rect {
                x: 0,
                y: 0,
                width: 1000,
                height: 800,
            },
            is_main: true,
        },
        macos::DisplayOutput {
            id: "secondary".into(),
            name: "Secondary".into(),
            frame: crate::Rect {
                x: 1000,
                y: 900,
                width: 1000,
                height: 800,
            },
            is_main: false,
        },
    ])
    .unwrap();
    runtime.backend.frames.insert(
        wide.clone(),
        crate::Rect {
            x: 0,
            y: 0,
            width: 2200,
            height: 800,
        },
    );
    let visible = runtime.visible_workspaces(&staggered);
    let server = runtime.backend.window_server_frames().unwrap();
    let windows = runtime.arranged_windows(&server);
    let anomalies = runtime.anomalies(&staggered, &visible, &windows, &server);
    assert!(
        !anomalies.iter().any(
            |anomaly| anomaly.kind == AnomalyKind::Stranded && anomaly.window == wide.window_id
        ),
        "visible overflowing window should not be reported as stranded: {anomalies:?}"
    );
}

#[test]
fn check_arrangement_skips_anomalies_while_locked_or_asleep_and_clears_pending() {
    let parked = window(20);
    let outputs = outputs();
    let main = outputs.main().frame;
    let drifted = crate::Rect {
        x: main.x - main.width + 6,
        y: main.y + main.height - 32,
        width: main.width,
        height: main.height,
    };
    let mut backend = FakeBackend::default();
    backend.frames.insert(parked.clone(), drifted);
    let mut runtime = runtime_with_parked(backend, [(parked.clone(), main)]);
    bind(&mut runtime, WorkspaceId::new(2).unwrap(), &parked);

    // 1. Brief transient starts while awake (still under ANOMALY_SETTLE).
    runtime.check_arrangement(&outputs);
    runtime.backend.advance(Duration::from_secs(1));

    // 2. Screen locks for two hours: check_arrangement clears pending and records no anomaly.
    runtime.backend.screen_locked = true;
    runtime.check_arrangement(&outputs);
    runtime.backend.advance(Duration::from_secs(2 * 3600));
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "lock-screen drift must not record anomalies: {:?}",
        runtime.backend.journal
    );

    // 3. Same while displays are asleep.
    runtime.backend.screen_locked = false;
    runtime.backend.displays_asleep = true;
    runtime.backend.advance(Duration::from_secs(60));
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "display-sleep drift must not record anomalies: {:?}",
        runtime.backend.journal
    );

    // 4. Immediately after unlock, the earlier pre-lock pending timer was cleared so a
    // single check does not fire an anomaly spanning the lock period.
    runtime.backend.displays_asleep = false;
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "pre-lock pending anomaly must not bridge lock duration onto unlock: {:?}",
        runtime.backend.journal
    );

    // 5. Even with zero cycles during an unchecked gap (e.g. sleep/lock where fallback
    // refreshes were skipped), a pre-gap pending transient must not fire on the first wake check.
    runtime.backend.advance(Duration::from_secs(600));
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "unchecked sleep/lock gap must reset pending anomalies: {:?}",
        runtime.backend.journal
    );

    // 6. If the window remains visibly parked across awake checks past ANOMALY_SETTLE, it still reports.
    for _ in 0..3 {
        runtime.backend.advance(Duration::from_secs(2));
        runtime.check_arrangement(&outputs);
    }
    assert!(
        runtime.backend.journal.iter().any(|event| matches!(
            event,
            JournalEvent::Anomaly {
                anomaly,
                ..
            } if anomaly.kind == AnomalyKind::ParkedVisible && anomaly.window == parked.window_id
        )),
        "persistent unlocked drift must still report ParkedVisible: {:?}",
        runtime.backend.journal
    );
}

#[test]
fn check_arrangement_skips_anomalies_during_mission_control_and_space_transitions() {
    let tiled = window(10);
    let parked = window(20);
    let outputs = outputs();
    let main = outputs.main().frame;
    let thumb_tiled = crate::Rect {
        x: 200,
        y: 120,
        width: 300,
        height: 180,
    };
    let thumb_parked = crate::Rect {
        x: 600,
        y: 120,
        width: 86,
        height: 48,
    };
    let mut backend = FakeBackend {
        observation: Some(observation(&tiled, main)),
        ..FakeBackend::default()
    };
    backend.frames.insert(tiled.clone(), main);
    backend
        .frames
        .insert(parked.clone(), main_parked_frame(main));
    let mut runtime = runtime_with_parked(backend, [(parked.clone(), main)]);
    bind(&mut runtime, WorkspaceId::ONE, &tiled);
    bind(&mut runtime, WorkspaceId::new(2).unwrap(), &parked);
    let cancelled = AtomicBool::new(false);

    // Establish settled state on screen.
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    runtime.check_arrangement(&outputs);

    // 1. Short Mission Control glance (< ANOMALY_SETTLE total gap) clears a pre-MC
    // pending timer so it cannot bridge MC and fire immediately after MC closes.
    runtime
        .backend
        .server_frames
        .insert(tiled.clone(), thumb_tiled);
    runtime
        .backend
        .server_frames
        .insert(parked.clone(), thumb_parked);
    runtime.backend.advance(Duration::from_secs(1));
    runtime.check_arrangement(&outputs);
    runtime.cycle_cues_cache = None;
    runtime.backend.mission_control_active = true;
    runtime.backend.advance(Duration::from_secs(1));
    runtime.check_arrangement(&outputs);
    runtime.backend.mission_control_active = false;
    runtime.backend.advance(Duration::from_secs(2));
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "short Mission Control glance must reset pending anomalies: {:?}",
        runtime.backend.journal
    );

    // 2. Sustained Mission Control (5s): WindowServer reports scaled thumbnails for both
    // visible tiles and parked windows; neither cycle() nor check_arrangement() may log anomalies.
    runtime.backend.mission_control_active = true;
    for _ in 0..5 {
        runtime.backend.advance(Duration::from_secs(1));
        runtime.cycle(outputs.clone(), &cancelled).unwrap();
        runtime.check_arrangement(&outputs);
    }
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "Mission Control thumbnails must not record anomalies: {:?}",
        runtime.backend.journal
    );

    // 3. Mission Control closes: exit zoom settle still holds off anomaly checks.
    runtime.backend.mission_control_active = false;
    runtime.backend.advance(Duration::from_millis(100));
    runtime.cycle(outputs.clone(), &cancelled).unwrap();
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "Mission Control exit settle must not record anomalies: {:?}",
        runtime.backend.journal
    );

    // 4. After Mission Control exit settle expires, a Space slide hold independently
    // skips anomaly checks and clears any pending timer within ANOMALY_SETTLE.
    runtime.backend.advance(Duration::from_secs(1));
    runtime.check_arrangement(&outputs);
    runtime.backend.advance(Duration::from_secs(1));
    runtime.backend.space_changed_at = Some(runtime.backend.now());
    runtime.check_arrangement(&outputs);
    runtime.backend.advance(Duration::from_secs(2));
    runtime.check_arrangement(&outputs);
    assert!(
        !runtime
            .backend
            .journal
            .iter()
            .any(|event| matches!(event, JournalEvent::Anomaly { .. })),
        "active Space slide must skip anomalies and reset pending: {:?}",
        runtime.backend.journal
    );

    // 5. After holds expire, a persistent visible parked window still reports ParkedVisible.
    runtime.backend.server_frames.insert(tiled.clone(), main);
    for _ in 0..3 {
        runtime.backend.advance(Duration::from_secs(2));
        runtime.check_arrangement(&outputs);
    }
    assert!(
        runtime.backend.journal.iter().any(|event| matches!(
            event,
            JournalEvent::Anomaly { anomaly, .. }
                if anomaly.kind == AnomalyKind::ParkedVisible && anomaly.window == parked.window_id
        )),
        "persistent post-MC drift must still report ParkedVisible: {:?}",
        runtime.backend.journal
    );
}
