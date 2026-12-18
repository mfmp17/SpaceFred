//! Activity pane: the last 24 hours of the arrangement journal (`journal.jsonl`), summarized
//! with the same [`Summary`] as `spaceman doctor`, plus `procwatch` process vitals.

#[cfg(test)]
mod tests;

use std::{
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use rune::{El, Tx, row, text};
use spaceman::journal::{
    AnomalyKind, AnomalyState, JournalEvent, JournalLine, SecureInputState, Summary,
    TapDisabledReason, human_age, human_duration, short_bundle_name,
};

use crate::{
    Pane, Ui,
    controls::{self, ButtonKind, Paint},
    playground::{Scene, reset_fixture},
    view::scroll_body,
};

pub(crate) const SCENES: &[Scene] = &[("activity", |ui| {
    reset_fixture(ui, Pane::Activity);
    ui.activity = ActivityPane::fixture_healthy();
})];

const WINDOW_24H_MS: u64 = 24 * 3_600 * 1_000;
const MAX_ROWS: usize = 16;
const VITALS_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Normal,
    Success,
    Warning,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityRow {
    pub title: String,
    pub detail: String,
    pub age: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DoctorReport {
    pub total_events: usize,
    pub skipped_lines: usize,
    pub starts: usize,
    pub restores: usize,
    pub restore_failures: usize,
    pub recalled_windows: usize,
    pub wrong_placements: usize,
    pub anomalies: usize,
    pub open_anomalies: usize,
    pub top_anomaly: Option<(AnomalyKind, usize)>,
    /// How long ago the last snapshot was saved by hand.
    pub last_snapshot: Option<String>,
    pub rows: Vec<ActivityRow>,
}

impl DoctorReport {
    #[must_use]
    pub fn from_lines(lines: &[JournalLine], now_ms: u64, skipped_lines: usize) -> Self {
        let summary = Summary::new(lines, now_ms.saturating_sub(WINDOW_24H_MS), now_ms);
        let rows = summary
            .lines
            .iter()
            .rev()
            .filter_map(|line| activity_row(line, now_ms))
            .take(MAX_ROWS)
            .collect();
        Self {
            total_events: summary.lines.len(),
            skipped_lines,
            starts: summary.starts.len(),
            restores: summary.restores.len(),
            restore_failures: summary.restore_failures,
            recalled_windows: summary.recalled(),
            wrong_placements: summary.wrong_placements(),
            anomalies: summary.anomaly_count(),
            open_anomalies: summary.open_anomalies(),
            top_anomaly: summary.top_anomaly(),
            last_snapshot: summary.marked.last().map(|t| human_age(now_ms, *t)),
            rows,
        }
    }
}

/// The Recent activity row for `line`, or `None` for bookkeeping (snapshots, diffs, memory).
fn activity_row(line: &JournalLine, now_ms: u64) -> Option<ActivityRow> {
    let row = |title: String, detail: String, tone| ActivityRow {
        title,
        detail,
        age: human_age(now_ms, line.t),
        tone,
    };
    Some(match &line.event {
        JournalEvent::Start {
            version,
            restored_state,
            slots,
            parked,
            remembered_apps,
            ..
        } => {
            let state = if *restored_state {
                "Resumed saved workspaces"
            } else {
                "Fresh workspace state"
            };
            row(
                format!("Agent started (v{version})"),
                format!(
                    "{state} · {slots} slots, {parked} parked, {remembered_apps} apps in memory"
                ),
                Tone::Normal,
            )
        }
        JournalEvent::Stop => row(
            "Agent stopped cleanly".into(),
            "Parked windows restored before exit.".into(),
            Tone::Success,
        ),
        JournalEvent::Restore {
            reason,
            requested,
            failed: 0,
        } => row(
            format!("Restored {requested} parked window{}", plural(*requested)),
            human_restore_reason(reason),
            Tone::Success,
        ),
        JournalEvent::Restore { reason, failed, .. } => row(
            format!("Window restore had {failed} failure{}", plural(*failed)),
            human_restore_reason(reason),
            Tone::Warning,
        ),
        JournalEvent::Recall {
            bundle_id,
            workspace,
            floating,
            ..
        } => {
            let mode = if *floating { "floating" } else { "tiled" };
            row(
                format!(
                    "Recalled {} to Workspace {workspace}",
                    short_bundle_name(bundle_id)
                ),
                format!("Matched remembered {mode} placement ({bundle_id})"),
                Tone::Normal,
            )
        }
        JournalEvent::WrongPlacement {
            bundle_id,
            source,
            placed,
            moved_to,
            ..
        } => row(
            format!(
                "Hand-moved {} from {placed} to {moved_to}",
                short_bundle_name(bundle_id)
            ),
            format!("Originally {}", source.label()),
            Tone::Warning,
        ),
        JournalEvent::Anomaly {
            state: AnomalyState::Begin,
            anomaly,
            ..
        } => {
            let workspace = anomaly
                .workspace
                .map_or_else(String::new, |ws| format!(" on Workspace {ws}"));
            row(
                format!(
                    "{}: {}{workspace}",
                    anomaly.kind.display_label(),
                    short_bundle_name(&anomaly.bundle_id)
                ),
                capitalized(anomaly.kind.meaning()),
                Tone::Warning,
            )
        }
        JournalEvent::Anomaly {
            state: AnomalyState::End,
            anomaly,
            duration_ms,
        } => row(
            format!(
                "Resolved {}: {}",
                anomaly.kind.display_label().to_lowercase(),
                short_bundle_name(&anomaly.bundle_id)
            ),
            format!(
                "Settled after {}",
                human_duration(duration_ms.unwrap_or_default())
            ),
            Tone::Success,
        ),
        JournalEvent::MarkedWrong => row(
            "Snapshot saved".into(),
            "Recorded the full arrangement for spaceman doctor.".into(),
            Tone::Normal,
        ),
        JournalEvent::SecureInput {
            state: SecureInputState::Blocked,
            app,
            ..
        } => row(
            "Secure Input paused ⌥ shortcuts".into(),
            match app {
                Some(app) => format!("Held by {app}. ⌃⌥ and ⌘⌥ shortcuts keep working."),
                None => "⌃⌥ and ⌘⌥ shortcuts keep working.".into(),
            },
            Tone::Warning,
        ),
        JournalEvent::EventTapDisabled {
            reason: TapDisabledReason::Timeout,
        } => row(
            "macOS turned off the key check".into(),
            "Spaceman was slow to answer and turned it back on.".into(),
            Tone::Warning,
        ),
        JournalEvent::Diff { .. }
        | JournalEvent::SecureInput { .. }
        | JournalEvent::EventTapDisabled { .. }
        | JournalEvent::Snapshot { .. }
        | JournalEvent::RecallExpired { .. }
        | JournalEvent::Remembered { .. } => return None,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

#[derive(Clone, Default)]
pub struct ActivityPane {
    live_stamp: Option<FileStamp>,
    rotated_stamp: Option<FileStamp>,
    live_offset: u64,
    lines: Vec<JournalLine>,
    skipped: usize,
    loaded: bool,
    vitals: String,
    vitals_at: Option<Instant>,
    pub error: Option<String>,
    pub report: DoctorReport,
    fixture_vitals: Option<String>,
}

impl ActivityPane {
    /// Primes vitals and journal state when entering the Activity pane so the
    /// initial instant frame renders populated data instead of blank defaults.
    pub fn prepare_open(&mut self, fixture: bool) {
        if fixture {
            return;
        }
        self.vitals_at = None;
        let _ = self.poll(true, false);
    }

    /// Polls the journal (incrementally tailing appends) and refreshes process vitals at 1 Hz
    /// while the Activity pane is visible.
    pub fn poll(&mut self, visible: bool, fixture: bool) -> bool {
        if !visible || fixture {
            return false;
        }
        let mut changed = false;
        let now = Instant::now();
        if self
            .vitals_at
            .is_none_or(|at| now.saturating_duration_since(at) >= VITALS_POLL_INTERVAL)
        {
            self.vitals_at = Some(now);
            let next = process_vitals();
            if next != self.vitals {
                self.vitals = next;
                changed = true;
            }
        }
        let Some((live, rotated)) = spaceman::journal::default_paths() else {
            if !self.loaded {
                self.loaded = true;
                self.error = Some("HOME is unavailable".into());
                return true;
            }
            return changed;
        };
        if self.poll_paths(&live, &rotated, spaceman::journal::unix_millis()) {
            changed = true;
        }
        changed
    }

    /// Reads or incrementally tails `live` (with `rotated` fallback on first load or rotation).
    pub(crate) fn poll_paths(&mut self, live: &Path, rotated: &Path, now_ms: u64) -> bool {
        let live_stamp = file_stamp(live);
        let rotated_stamp = file_stamp(rotated);
        if self.loaded && self.live_stamp == live_stamp && self.rotated_stamp == rotated_stamp {
            return false;
        }
        let live_len = live_stamp.map_or(0, |stamp| stamp.len);
        let same_live_file = match (self.live_stamp, live_stamp) {
            #[cfg(unix)]
            (Some(prev), Some(curr)) => prev.dev == curr.dev && prev.ino == curr.ino,
            #[cfg(not(unix))]
            (Some(_), Some(_)) => true,
            _ => false,
        };
        let can_tail = self.loaded
            && self.error.is_none()
            && self.rotated_stamp == rotated_stamp
            && same_live_file
            && live_len >= self.live_offset;
        if can_tail {
            if live_len > self.live_offset {
                match spaceman::journal::read_from(live, self.live_offset) {
                    Ok((appended, skipped, next_offset)) => {
                        self.live_offset = next_offset;
                        self.skipped += skipped;
                        self.lines.extend(appended);
                        let cutoff = now_ms.saturating_sub(WINDOW_24H_MS);
                        self.lines.retain(|line| line.t >= cutoff);
                        self.live_stamp = live_stamp;
                        self.report = DoctorReport::from_lines(&self.lines, now_ms, self.skipped);
                        return true;
                    }
                    Err(error) => {
                        self.error = Some(error);
                        self.live_stamp = live_stamp;
                        return true;
                    }
                }
            }
            self.live_stamp = live_stamp;
            return false;
        }
        self.reload_paths(live, rotated, live_stamp, rotated_stamp, now_ms);
        true
    }

    fn reload_paths(
        &mut self,
        live: &Path,
        rotated: &Path,
        live_stamp: Option<FileStamp>,
        rotated_stamp: Option<FileStamp>,
        now_ms: u64,
    ) {
        self.loaded = true;
        self.live_stamp = live_stamp;
        self.rotated_stamp = rotated_stamp;
        match read_full(rotated, live) {
            Ok((mut lines, skipped, live_offset)) => {
                let cutoff = now_ms.saturating_sub(WINDOW_24H_MS);
                lines.retain(|line| line.t >= cutoff);
                self.error = None;
                self.lines = lines;
                self.skipped = skipped;
                self.live_offset = live_offset;
                self.report = DoctorReport::from_lines(&self.lines, now_ms, skipped);
            }
            Err(error) => {
                self.error = Some(error);
                self.lines.clear();
                self.skipped = 0;
                self.live_offset = 0;
            }
        }
    }

    #[must_use]
    fn fixture_healthy() -> Self {
        let now_ms = 1_700_000_000_000;
        let at = |secs_ago: u64| now_ms - secs_ago * 1_000;
        let lines = vec![
            JournalLine {
                t: at(3_400),
                event: JournalEvent::Start {
                    version: spaceman::build_version().into(),
                    pid: 4120,
                    restored_state: true,
                    slots: 6,
                    parked: 3,
                    remembered_apps: 9,
                },
            },
            JournalLine {
                t: at(3_380),
                event: JournalEvent::Recall {
                    bundle_id: "com.apple.Safari".into(),
                    window: 101,
                    workspace: spaceman::WorkspaceId::ONE,
                    floating: false,
                },
            },
            JournalLine {
                t: at(3_378),
                event: JournalEvent::Recall {
                    bundle_id: "com.apple.MobileSMS".into(),
                    window: 108,
                    workspace: spaceman::WorkspaceId::TWO,
                    floating: false,
                },
            },
            JournalLine {
                t: at(420),
                event: JournalEvent::Restore {
                    reason: "pause".into(),
                    requested: 3,
                    failed: 0,
                },
            },
        ];
        Self {
            live_stamp: None,
            rotated_stamp: None,
            live_offset: 0,
            lines: Vec::new(),
            skipped: 0,
            loaded: true,
            vitals: String::new(),
            vitals_at: None,
            error: None,
            report: DoctorReport::from_lines(&lines, now_ms, 0),
            fixture_vitals: Some("28 MB · 34 fds".into()),
        }
    }
}

pub fn pane(ui: &Ui, p: Paint) -> El {
    let report = &ui.activity.report;
    let vitals = ui
        .activity
        .fixture_vitals
        .as_deref()
        .unwrap_or(ui.activity.vitals.as_str());

    let (runtime_desc, runtime_dot) = match ui.agent.as_ref() {
        Some(agent) if agent.automatic => {
            let active = if agent.active_workspaces.is_empty() {
                "Automatic tiling active".to_owned()
            } else {
                let list = agent
                    .active_workspaces
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" · ");
                format!("Automatic tiling · Workspaces {list}")
            };
            (active, p.success())
        }
        Some(agent) if !agent.accessibility => (
            format!(
                "Paused · {} permission required",
                spaceman::permission_guide::list_name()
            ),
            p.warning(),
        ),
        Some(_) => ("Paused · Parked windows restored".into(), p.muted()),
        None => ("Agent disconnected".into(), p.muted()),
    };

    let vitals_badge = row()
        .key("vitals-badge")
        .gap(8.0)
        .center_y()
        .children((!vitals.is_empty()).then(|| {
            text(vitals)
                .key("vitals")
                .font(p.tabular(p.meta()))
                .color(p.faint())
        }))
        .child(controls::status_dot(runtime_dot));

    let (anomaly_desc, anomaly_color, anomaly_dot) = if report.anomalies == 0 {
        ("None".to_owned(), p.muted(), p.success())
    } else {
        let mut parts = vec![format!("{} lasting over 3s", report.anomalies)];
        if let Some((kind, count)) = report.top_anomaly {
            parts.push(format!("mostly {} ({count}×)", kind.display_label()));
        }
        if report.open_anomalies > 0 {
            parts.push(format!("{} still open", report.open_anomalies));
        }
        (parts.join(" · "), p.warning(), p.warning())
    };

    let memory_desc = format!(
        "{} window{} recalled on relaunch · {} hand-moved within 2m",
        report.recalled_windows,
        plural(report.recalled_windows),
        report.wrong_placements
    );
    let mut recovery_desc = format!(
        "{} start{} · {} restore{}",
        report.starts,
        plural(report.starts),
        report.restores,
        plural(report.restores)
    );
    if report.restore_failures > 0 {
        recovery_desc.push_str(&format!(" ({} failed)", report.restore_failures));
    }
    let recovery_dot = if report.restore_failures == 0 {
        p.success()
    } else {
        p.warning()
    };

    let mut sections = vec![controls::section(
        p,
        "health",
        "Health (last 24 hours)",
        vec![
            controls::setting_row(
                p,
                "runtime",
                "Runtime",
                Some((runtime_desc, p.muted())),
                vitals_badge,
            ),
            controls::setting_row(
                p,
                "anomalies",
                "Layout issues",
                Some((anomaly_desc, anomaly_color)),
                controls::status_dot(anomaly_dot),
            ),
            controls::setting_row(
                p,
                "memory",
                "Placement recall",
                Some((memory_desc, p.muted())),
                text(format!("{} events", report.total_events))
                    .key("event-count")
                    .font(p.tabular(p.meta()))
                    .color(p.faint()),
            ),
            controls::setting_row(
                p,
                "recovery",
                "Window recovery",
                Some((recovery_desc, p.muted())),
                controls::status_dot(recovery_dot),
            ),
        ],
    )];

    let journal_rows = if let Some(error) = &ui.activity.error {
        vec![controls::setting_row(
            p,
            "journal-error",
            "Couldn't read arrangement journal",
            Some((error.clone(), p.danger())),
            controls::status_dot(p.danger()),
        )]
    } else if report.rows.is_empty() {
        vec![controls::setting_row(
            p,
            "journal-empty",
            "No arrangement events yet",
            Some((
                "Starts, restores, recalls, and layout issues show up here".into(),
                p.muted(),
            )),
            controls::status_dot(p.k.c.border_strong),
        )]
    } else {
        report
            .rows
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let detail_color = match entry.tone {
                    Tone::Warning => p.warning(),
                    Tone::Normal | Tone::Success => p.muted(),
                };
                controls::setting_row(
                    p,
                    &format!("entry-{index}"),
                    &entry.title,
                    Some((entry.detail.clone(), detail_color)),
                    text(entry.age.clone())
                        .key("age")
                        .font(p.tabular(p.meta()))
                        .color(p.faint()),
                )
            })
            .collect()
    };
    sections.push(controls::section(
        p,
        "journal",
        "Recent activity",
        journal_rows,
    ));

    let journal_path = spaceman::journal::default_paths().map_or_else(
        || "journal.jsonl".into(),
        |(live, _)| controls::home_relative(&live),
    );
    let mut diagnostics = vec![controls::setting_row(
        p,
        "journal-file",
        "Journal",
        Some((journal_path, p.muted())),
        controls::button(
            p,
            "reveal-journal",
            "Show in Finder",
            ButtonKind::Secondary,
            |_: &mut Ui, _: &mut Tx| {
                if let Some((live, _)) = spaceman::journal::default_paths() {
                    controls::reveal_in_finder(&live);
                }
            },
        ),
    )];
    if ui.agent.as_ref().is_some_and(|agent| agent.automatic) {
        let snapshot_desc = report.last_snapshot.as_ref().map_or_else(
            || "Records the current arrangement for spaceman doctor".to_owned(),
            |age| format!("Last saved {age}"),
        );
        diagnostics.push(controls::setting_row(
            p,
            "snapshot",
            "Snapshot",
            Some((snapshot_desc, p.muted())),
            controls::button(
                p,
                "save-snapshot",
                "Save snapshot",
                ButtonKind::Secondary,
                |ui: &mut Ui, _: &mut Tx| ui.mark_wrong(),
            ),
        ));
    }
    sections.push(controls::section(
        p,
        "diagnostics",
        "Diagnostics",
        diagnostics,
    ));

    scroll_body("activity-body", controls::page("sections", sections))
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Some(FileStamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
        #[cfg(unix)]
        dev: metadata.dev(),
        #[cfg(unix)]
        ino: metadata.ino(),
    })
}

fn read_full(rotated: &Path, live: &Path) -> Result<(Vec<JournalLine>, usize, u64), String> {
    let (mut lines, mut skipped) = spaceman::journal::read(&[rotated])?;
    let (live_lines, live_skipped, live_offset) = spaceman::journal::read_from(live, 0)?;
    lines.extend(live_lines);
    skipped += live_skipped;
    Ok((lines, skipped, live_offset))
}

pub(crate) fn process_vitals() -> String {
    let usage = procwatch::usage();
    match (usage.footprint, usage.fds) {
        (Some(footprint), Some(fds)) => format!("{} MB · {fds} fds", footprint >> 20),
        (Some(footprint), None) => format!("{} MB", footprint >> 20),
        _ => String::new(),
    }
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn human_restore_reason(reason: &str) -> String {
    match reason {
        "pause" => "Paused automatic tiling".into(),
        "restore all" => "Paused or quitting SpaceFred".into(),
        "startup without saved workspaces" => "Startup recovery without saved workspaces".into(),
        other => other.into(),
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
