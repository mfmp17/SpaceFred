use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use spaceman::{AppInstanceId, ObservedWindow, PhysicalWindowId, Rect};

mod builtin_display;
mod config;
mod edits;
mod labs;
mod regressions;
mod rules;
mod workspaces;

use super::{Outcome, try_run_with_config_path};

struct TempConfig {
    dir: PathBuf,
    path: PathBuf,
}

impl TempConfig {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "spaceman-cli-test-{label}-{}-{id}",
            std::process::id()
        ));
        let path = dir.join("config.toml");
        Self { dir, path }
    }

    fn write(&self, source: &str) {
        fs::create_dir_all(&self.dir).unwrap();
        fs::write(&self.path, source).unwrap();
    }

    fn read(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }

    fn run(&self, args: &[&str]) -> Outcome {
        run_cli(args, Some(&self.path))
    }
}

impl Drop for TempConfig {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

fn run_cli(args: &[&str], config_path: Option<&Path>) -> Outcome {
    let (&command, rest) = args.split_first().expect("args must be non-empty");
    try_run_with_config_path("spaceman", command, rest, config_path)
        .expect("command should be handled by cli module")
}

fn sample_window(title: Option<&str>) -> ObservedWindow {
    ObservedWindow {
        id: PhysicalWindowId {
            app: AppInstanceId {
                pid: 42,
                launched_at: 1,
            },
            window_id: 99,
        },
        frame: Rect::default(),
        resizable: true,
        title: title.map(std::sync::Arc::from),
        document: None,
    }
}

#[test]
fn help_and_version_exit_zero_on_stdout() {
    for args in [
        &["--help"][..],
        &["-h"][..],
        &["help"][..],
        &["help", "config"][..],
        &["config", "--help"][..],
        &["config", "-h"][..],
        &["config", "set", "--help"][..],
        &["rules", "--help"][..],
        &["rules", "add", "--help"][..],
        &["workspaces", "--help"][..],
        &["workspaces", "assign", "--help"][..],
        &["replay", "--help"][..],
        &["doctor", "--help"][..],
        &["config-check", "--help"][..],
    ] {
        let outcome = run_cli(args, None);
        assert_eq!(outcome.exit_code, 0, "args: {args:?}");
        assert!(outcome.stdout.as_deref().is_some_and(|s| !s.is_empty()));
        assert!(outcome.stderr.is_none());
    }

    #[cfg(target_os = "macos")]
    for args in [
        &["ctl", "--help"][..],
        &["ctl", "-h"][..],
        &["ctl", "help"][..],
        &["help", "ctl"][..],
        &["open", "--help"][..],
        &["help", "open"][..],
        &["snapshot", "--help"][..],
        &["displays", "--help"][..],
    ] {
        let outcome = run_cli(args, None);
        assert_eq!(outcome.exit_code, 0, "args: {args:?}");
        assert!(outcome.stdout.as_deref().is_some_and(|s| !s.is_empty()));
        assert!(outcome.stderr.is_none());
    }

    let expected_version = format!("spaceman {}", spaceman::build_version());
    for flag in ["--version", "-V"] {
        let outcome = run_cli(&[flag], None);
        assert_eq!(outcome.exit_code, 0);
        assert_eq!(outcome.stdout.as_deref(), Some(expected_version.as_str()));
        assert!(outcome.stderr.is_none());
    }

    let unknown = run_cli(&["help", "nonexistent"], None);
    assert_eq!(unknown.exit_code, 2);
    assert!(unknown.stderr.unwrap().contains("unknown command"));
}

#[cfg(target_os = "macos")]
#[test]
fn ctl_help_describes_restart_as_exit_without_relaunch() {
    let outcome = run_cli(&["ctl", "--help"], None);
    assert_eq!(outcome.exit_code, 0);
    let stdout = outcome.stdout.expect("ctl --help stdout");
    assert!(
        !stdout.contains("restart or quit"),
        "ctl --help should not promise relaunch:\n{stdout}"
    );
    assert!(
        stdout.contains("does not relaunch"),
        "ctl --help should state restart exits without relaunching:\n{stdout}"
    );
}
