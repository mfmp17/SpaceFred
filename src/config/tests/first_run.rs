use std::path::PathBuf;

use crate::{
    config::{Config, FIRST_RUN_STATE_MARKERS, load_path, now, seed_first_run_config_at},
    journal::{JOURNAL_FILE, ROTATED_JOURNAL_FILE},
    shortcuts::Modifiers,
};

struct TempSupportDir(PathBuf);

impl TempSupportDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "spaceman-first-run-{label}-{}-{}",
            std::process::id(),
            now().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempSupportDir {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[test]
fn brand_new_install_on_option_punctuation_layout_seeds_ctrl_alt_once() {
    let dir = TempSupportDir::new("german");
    let config_path = dir.0.join("config.toml");

    let seeded = seed_first_run_config_at(&dir.0, &config_path, || true).unwrap();
    assert!(seeded);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&config_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o600,
            "seeded config.toml must be mode 0600 from creation"
        );
    }

    let config = load_path(&config_path).unwrap();
    assert_eq!(
        config.shortcuts().modifier,
        Modifiers {
            control: true,
            option: true,
            ..Modifiers::default()
        }
    );

    // If the user switches back to plain Option (saving `version = 1`), a subsequent start
    // leaves their `config.toml` completely untouched.
    std::fs::write(&config_path, "# Spaceman configuration.\nversion = 1\n").unwrap();
    let reseeded = seed_first_run_config_at(&dir.0, &config_path, || {
        panic!("must not inspect layout once config.toml exists")
    })
    .unwrap();
    assert!(!reseeded);
    assert_eq!(
        load_path(&config_path).unwrap().shortcuts().modifier,
        Modifiers::OPTION
    );
}

#[test]
fn brand_new_install_on_us_layout_leaves_option_default_without_writing_config() {
    let dir = TempSupportDir::new("us");
    let config_path = dir.0.join("config.toml");

    let seeded = seed_first_run_config_at(&dir.0, &config_path, || false).unwrap();
    assert!(!seeded);
    assert!(!config_path.exists());
    assert_eq!(Config::default().shortcuts().modifier, Modifiers::OPTION);
}

#[test]
fn existing_install_state_markers_including_journal_prevent_first_run_modifier_seeding() {
    assert!(FIRST_RUN_STATE_MARKERS.contains(&JOURNAL_FILE));
    assert!(FIRST_RUN_STATE_MARKERS.contains(&ROTATED_JOURNAL_FILE));
    assert!(FIRST_RUN_STATE_MARKERS.contains(&crate::config::PAUSED_AFTER_SKIP_FILE));

    for marker in FIRST_RUN_STATE_MARKERS {
        let dir = TempSupportDir::new(marker);
        let config_path = dir.0.join("config.toml");
        std::fs::write(dir.0.join(marker), b"{}\n").unwrap();

        let seeded = seed_first_run_config_at(&dir.0, &config_path, || {
            panic!("existing marker {marker} must skip layout seeding")
        })
        .unwrap();
        assert!(!seeded, "{marker}");
        assert!(!config_path.exists(), "{marker}");
    }
}

#[cfg(unix)]
#[test]
fn dangling_config_symlink_is_never_overwritten_on_first_run() {
    let dir = TempSupportDir::new("symlink");
    let config_path = dir.0.join("config.toml");
    std::os::unix::fs::symlink(dir.0.join("missing-target.toml"), &config_path).unwrap();

    let seeded = seed_first_run_config_at(&dir.0, &config_path, || true).unwrap();
    assert!(!seeded);
    assert!(
        std::fs::symlink_metadata(&config_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn paused_after_skip_marker_round_trips_as_owner_only_and_clears_idempotently() {
    let dir = TempSupportDir::new("paused-after-skip");
    assert!(!crate::config::paused_after_skip_at(&dir.0));
    crate::config::clear_paused_after_skip_at(&dir.0);

    crate::config::record_paused_after_skip_at(&dir.0).unwrap();
    assert!(crate::config::paused_after_skip_at(&dir.0));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let marker = dir.0.join(crate::config::PAUSED_AFTER_SKIP_FILE);
        let mode = std::fs::metadata(marker).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "paused-after-skip must be owner-only (0600)");
    }

    crate::config::clear_paused_after_skip_at(&dir.0);
    assert!(!crate::config::paused_after_skip_at(&dir.0));
    crate::config::clear_paused_after_skip_at(&dir.0);
}
