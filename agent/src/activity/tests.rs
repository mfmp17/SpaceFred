use spaceman::{
    WorkspaceId,
    journal::{Anomaly, AnomalyKind, AnomalyState, JournalEvent, JournalLine, PlacementSource},
};

use super::{DoctorReport, Tone};

#[test]
fn summarizes_empty_journal_without_warnings() {
    let report = DoctorReport::from_lines(&[], 100_000, 0);
    assert_eq!(report.total_events, 0);
    assert_eq!(report.anomalies, 0);
    assert_eq!(report.restore_failures, 0);
    assert!(report.rows.is_empty());
}

#[test]
fn aggregates_recalls_restores_wrong_placements_and_open_anomalies() {
    let now = 500_000;
    let lines = vec![
        JournalLine {
            t: 100_000,
            event: JournalEvent::Start {
                version: "0.1.6".into(),
                pid: 99,
                restored_state: true,
                slots: 4,
                parked: 2,
                remembered_apps: 5,
            },
        },
        JournalLine {
            t: 120_000,
            event: JournalEvent::Recall {
                bundle_id: "com.apple.Safari".into(),
                window: 10,
                workspace: WorkspaceId::ONE,
                floating: false,
            },
        },
        JournalLine {
            t: 150_000,
            event: JournalEvent::WrongPlacement {
                bundle_id: "com.apple.Terminal".into(),
                window: 12,
                source: PlacementSource::Active,
                placed: WorkspaceId::ONE,
                moved_to: WorkspaceId::THREE,
                after_ms: 4_000,
            },
        },
        JournalLine {
            t: 200_000,
            event: JournalEvent::Anomaly {
                state: AnomalyState::Begin,
                anomaly: Anomaly {
                    kind: AnomalyKind::Misplaced,
                    window: 12,
                    bundle_id: "com.apple.Terminal".into(),
                    workspace: Some(WorkspaceId::THREE),
                    frame: None,
                    expected: None,
                },
                duration_ms: None,
            },
        },
        JournalLine {
            t: 300_000,
            event: JournalEvent::Restore {
                reason: "pause".into(),
                requested: 2,
                failed: 0,
            },
        },
        JournalLine {
            t: 499_500,
            event: JournalEvent::MarkedWrong,
        },
    ];

    let report = DoctorReport::from_lines(&lines, now, 1);
    assert_eq!(report.total_events, 6);
    assert_eq!(report.skipped_lines, 1);
    assert_eq!(report.starts, 1);
    assert_eq!(report.recalled_windows, 1);
    assert_eq!(report.wrong_placements, 1);
    assert_eq!(report.anomalies, 1);
    assert_eq!(report.open_anomalies, 1);
    assert_eq!(report.top_anomaly, Some((AnomalyKind::Misplaced, 1)));
    assert_eq!(report.restores, 1);
    assert_eq!(report.restore_failures, 0);
    assert_eq!(report.last_snapshot.as_deref(), Some("just now"));
    assert_eq!(report.rows[0].title, "Snapshot saved");
    assert_eq!(report.rows[0].age, "just now");
    assert_eq!(report.rows[0].tone, Tone::Normal);
    assert_eq!(report.rows[2].title, "Misplaced: Terminal on Workspace 3");
}

#[test]
fn workspace_switch_diffs_stay_out_of_recent_activity() {
    let switch = |t| JournalLine {
        t,
        event: JournalEvent::Diff {
            active: Some(vec![WorkspaceId::TWO]),
            displays: None,
            changes: Vec::new(),
        },
    };
    let mut lines = vec![JournalLine {
        t: 1_000,
        event: JournalEvent::Stop,
    }];
    lines.extend((0..40).map(|i| switch(2_000 + i)));

    let report = DoctorReport::from_lines(&lines, 10_000, 0);
    assert_eq!(report.total_events, 41);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].title, "Agent stopped cleanly");
}

#[test]
fn activity_pane_tails_appends_waits_for_partial_lines_and_reloads_on_rotation() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("spaceman-activity-tail-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    let live = dir.join("journal.jsonl");
    let rotated = dir.join("journal.1.jsonl");
    let stop_line = |t| format!("{{\"t\":{t},\"kind\":\"stop\"}}\n");
    let marked_line = |t| format!("{{\"t\":{t},\"kind\":\"marked_wrong\"}}\n");

    std::fs::write(&live, stop_line(10_000)).unwrap();
    let mut pane = super::ActivityPane::default();
    assert!(pane.poll_paths(&live, &rotated, 20_000));
    assert_eq!(pane.report.total_events, 1);
    // Unchanged file is a no-op.
    assert!(!pane.poll_paths(&live, &rotated, 20_000));

    // Append a partial line without trailing newline: ignored until completed.
    let second = marked_line(15_000);
    let split = second.len() / 2;
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&live)
            .unwrap();
        f.write_all(&second.as_bytes()[..split]).unwrap();
    }
    assert!(pane.poll_paths(&live, &rotated, 20_000));
    assert_eq!(pane.report.total_events, 1);
    assert_eq!(pane.report.skipped_lines, 0);

    // Finish the line: incremental tail picks it up cleanly.
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&live)
            .unwrap();
        f.write_all(&second.as_bytes()[split..]).unwrap();
    }
    assert!(pane.poll_paths(&live, &rotated, 20_000));
    assert_eq!(pane.report.total_events, 2);
    assert_eq!(pane.report.skipped_lines, 0);

    // Rotate live -> rotated and start a smaller live file: triggers full reload.
    std::fs::rename(&live, &rotated).unwrap();
    std::fs::write(&live, stop_line(18_000)).unwrap();
    assert!(pane.poll_paths(&live, &rotated, 20_000));
    assert_eq!(pane.report.total_events, 3);

    // Atomically replace live via rename with a larger file (len >= live_offset)
    // whose first line has a different byte length than the prior live_offset (34 != 26),
    // while leaving rotated untouched: (dev, ino) mismatch must force a full reload
    // from byte 0 (without (dev, ino), seeking to byte 26 slices mid-JSON and skips a line).
    let replacement = dir.join("journal.jsonl.new");
    let replaced_body = format!(
        "{}{}{}{}",
        marked_line(18_500),
        marked_line(19_000),
        marked_line(19_500),
        marked_line(19_800),
    );
    assert!(replaced_body.len() as u64 >= std::fs::metadata(&live).unwrap().len());
    std::fs::write(&replacement, replaced_body).unwrap();
    std::fs::rename(&replacement, &live).unwrap();
    assert!(pane.poll_paths(&live, &rotated, 20_000));
    // 2 events in rotated (1 Stop + 1 MarkedWrong) + 4 MarkedWrong in replaced live = 6 total,
    // 0 skipped, and the stale 18_000 Stop row is gone (only 1 Stop remains from rotated).
    assert_eq!(pane.report.total_events, 6);
    assert_eq!(pane.report.skipped_lines, 0);
    assert_eq!(
        pane.report
            .rows
            .iter()
            .filter(|row| row.title == "Agent stopped cleanly")
            .count(),
        1
    );

    drop(std::fs::remove_dir_all(&dir));
}
