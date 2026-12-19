use crate::swipe::Fingers;

use super::*;

#[test]
fn trackpad_swipe_parses_directly_without_a_lab() {
    assert!(Config::default().trackpad_swipe());
    assert!(Config::parse("version = 1").unwrap().trackpad_swipe());
    assert!(
        !Config::parse("version = 1\n[settings]\ntrackpad_swipe = false\n")
            .unwrap()
            .trackpad_swipe()
    );
    assert!(
        Config::parse("version = 1\n[settings]\ntrackpad_swipe = true\n")
            .unwrap()
            .trackpad_swipe()
    );
    assert!(Config::parse("version = 1\n[settings]\ntrackpad_swipe = \"off\"\n").is_err());
}

#[test]
fn trackpad_swipe_fingers_defaults_to_three_validates_and_honors_legacy_lab() {
    assert_eq!(Config::default().swipe_fingers(), Fingers::Three);
    assert_eq!(
        Config::parse("version = 1").unwrap().swipe_fingers(),
        Fingers::Three
    );
    assert_eq!(
        Config::parse("version = 1\n[settings]\ntrackpad_swipe_fingers = 3\n")
            .unwrap()
            .swipe_fingers(),
        Fingers::Three
    );
    assert_eq!(
        Config::parse("version = 1\n[settings]\ntrackpad_swipe_fingers = 4\n")
            .unwrap()
            .swipe_fingers(),
        Fingers::Four
    );
    // Legacy [labs] four_finger_swipe = true still resolves to 4 fingers when unset.
    assert_eq!(
        Config::parse("version = 1\n[labs]\nfour_finger_swipe = true\n")
            .unwrap()
            .swipe_fingers(),
        Fingers::Four
    );
    // Explicit settings.trackpad_swipe_fingers overrides legacy [labs] four_finger_swipe.
    assert_eq!(
        Config::parse(
            "version = 1\n[settings]\ntrackpad_swipe_fingers = 3\n[labs]\nfour_finger_swipe = true\n"
        )
        .unwrap()
        .swipe_fingers(),
        Fingers::Three
    );

    for invalid in [0, 2, 5, -3] {
        let err = Config::parse(&format!(
            "version = 1\n[settings]\ntrackpad_swipe_fingers = {invalid}\n"
        ))
        .unwrap_err();
        assert_eq!(
            err,
            format!("settings.trackpad_swipe_fingers must be 3 or 4, got {invalid}")
        );
    }
    for non_int in ["3.5", "\"4\"", "true"] {
        let source = format!("version = 1\n[settings]\ntrackpad_swipe_fingers = {non_int}\n");
        assert!(Config::parse(&source).is_err(), "{source}");
    }
}

#[test]
fn trackpad_swipe_threshold_defaults_to_fifteen_and_validates_bounds() {
    assert_eq!(
        Config::default().trackpad_swipe_threshold(),
        SwipeThreshold::NORMAL
    );
    assert_eq!(
        Config::parse("version = 1")
            .unwrap()
            .trackpad_swipe_threshold(),
        SwipeThreshold::NORMAL
    );
    for percent in [3, 6, 10, 15, 25, 40] {
        let config = Config::parse(&format!(
            "version = 1\n[settings]\ntrackpad_swipe_threshold = {percent}\n"
        ))
        .unwrap();
        assert_eq!(config.trackpad_swipe_threshold().percent(), percent as u8);
    }

    for invalid in [-1, 0, 2, 41, 100] {
        let err = Config::parse(&format!(
            "version = 1\n[settings]\ntrackpad_swipe_threshold = {invalid}\n"
        ))
        .unwrap_err();
        assert_eq!(
            err,
            format!("settings.trackpad_swipe_threshold must be between 3 and 40%, got {invalid}")
        );
    }

    for non_int in ["15.5", "\"15\"", "true", "\"short\""] {
        let source = format!("version = 1\n[settings]\ntrackpad_swipe_threshold = {non_int}\n");
        assert!(Config::parse(&source).is_err(), "{source}");
    }
}

#[test]
fn saving_a_workspace_monitor_keeps_trackpad_swipe_threshold() {
    let dir = std::env::temp_dir().join(format!(
        "spaceman-config-swipe-threshold-{}-{}",
        std::process::id(),
        now().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(
        &path,
        "version = 1\n[settings]\ntrackpad_swipe_threshold = 6\n",
    )
    .unwrap();
    let saved =
        save_workspace_monitor_at(&path, WorkspaceId::TWO, &DisplaySelector::Secondary).unwrap();
    assert_eq!(saved.trackpad_swipe_threshold(), SwipeThreshold::SHORT);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("trackpad_swipe_threshold = 6")
    );
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn trackpad_swipe_suppress_scroll_defaults_true_and_parses_explicit_bool() {
    assert!(Config::default().trackpad_swipe_suppress_scroll());
    assert!(
        Config::parse("version = 1")
            .unwrap()
            .trackpad_swipe_suppress_scroll()
    );
    assert!(
        Config::parse("version = 1\n[settings]\ntrackpad_swipe_suppress_scroll = true\n")
            .unwrap()
            .trackpad_swipe_suppress_scroll()
    );
    assert!(
        !Config::parse("version = 1\n[settings]\ntrackpad_swipe_suppress_scroll = false\n")
            .unwrap()
            .trackpad_swipe_suppress_scroll()
    );
    assert!(
        Config::parse("version = 1\n[settings]\ntrackpad_swipe_suppress_scroll = \"no\"\n")
            .is_err()
    );
}
