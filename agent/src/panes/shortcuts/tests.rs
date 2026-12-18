//! Workspace swipe picker (`Off · 3 fingers · 4 fingers`) and `Swipe distance` visibility.

use spaceman::{
    config::Config,
    swipe::{Fingers, SwipeThreshold},
};

use super::{
    SecureInputBadge,
    swipe::{
        SWIPE_PRESETS, SwipeMode, rows as swipe_rows, set_swipe_mode, set_swipe_threshold,
        swipe_distance_description, swipe_preset_index,
    },
};
use crate::{controls::Paint, rules::Doc};

#[test]
fn workspace_swipe_picker_switches_modes_and_clears_legacy_four_finger_lab() {
    let mut ui = crate::playground::blank_fixture();
    ui.doc = Doc::parse("version = 1\n");
    assert_eq!(SwipeMode::of(&ui.doc), SwipeMode::Three);

    set_swipe_mode(&mut ui, SwipeMode::Four);
    assert_eq!(SwipeMode::of(&ui.doc), SwipeMode::Four);
    let parsed = Config::parse(&ui.doc.source()).unwrap();
    assert!(parsed.trackpad_swipe());
    assert_eq!(parsed.swipe_fingers(), Fingers::Four);

    set_swipe_mode(&mut ui, SwipeMode::Off);
    assert_eq!(SwipeMode::of(&ui.doc), SwipeMode::Off);
    assert!(!Config::parse(&ui.doc.source()).unwrap().trackpad_swipe());

    set_swipe_mode(&mut ui, SwipeMode::Three);
    assert_eq!(SwipeMode::of(&ui.doc), SwipeMode::Three);
    let parsed = Config::parse(&ui.doc.source()).unwrap();
    assert!(parsed.trackpad_swipe());
    assert_eq!(parsed.swipe_fingers(), Fingers::Three);
    assert!(!ui.doc.source().contains("trackpad_swipe"));

    // Legacy [labs] four_finger_swipe = true reads as 4 fingers and clears when changed in Settings.
    ui.doc = Doc::parse("version = 1\n[labs]\nfour_finger_swipe = true\n");
    assert_eq!(SwipeMode::of(&ui.doc), SwipeMode::Four);
    set_swipe_mode(&mut ui, SwipeMode::Three);
    assert_eq!(SwipeMode::of(&ui.doc), SwipeMode::Three);
    assert!(!ui.doc.source().contains("four_finger_swipe"));
    assert_eq!(
        Config::parse(&ui.doc.source()).unwrap().swipe_fingers(),
        Fingers::Three
    );
}

#[test]
fn the_shortcuts_pane_hides_swipe_distance_only_when_swipe_is_off() {
    let p = Paint::new(true, 2.0);
    let mut ui = crate::playground::blank_fixture();
    assert_eq!(swipe_rows(&ui, p).len(), 2, "swipe row + swipe distance");
    let _ = super::pane(&ui, p);
    set_swipe_mode(&mut ui, SwipeMode::Four);
    assert_eq!(swipe_rows(&ui, p).len(), 2);
    let _ = super::pane(&ui, p);
    set_swipe_mode(&mut ui, SwipeMode::Off);
    assert_eq!(
        swipe_rows(&ui, p).len(),
        1,
        "distance hides while swipes are off"
    );
    let _ = super::pane(&ui, p);
}

#[test]
fn swipe_distance_presets_and_custom_toml_values_round_trip() {
    let p = Paint::new(true, 2.0);
    let mut ui = crate::playground::blank_fixture();
    ui.doc = Doc::parse("version = 1\n");

    // Default is Normal (15%), selected at index 1.
    assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::NORMAL);
    assert_eq!(
        swipe_preset_index(ui.doc.trackpad_swipe_threshold()),
        Some(1)
    );
    assert_eq!(
        swipe_distance_description(ui.doc.trackpad_swipe_threshold()),
        "15% of trackpad width"
    );

    // Picking Short writes 6.
    set_swipe_threshold(&mut ui, SWIPE_PRESETS[0].1);
    assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::SHORT);
    assert_eq!(
        swipe_preset_index(ui.doc.trackpad_swipe_threshold()),
        Some(0)
    );
    assert_eq!(
        swipe_distance_description(ui.doc.trackpad_swipe_threshold()),
        "6% of trackpad width"
    );
    assert!(
        ui.doc.source().contains("trackpad_swipe_threshold = 6"),
        "{}",
        ui.doc.source()
    );
    assert_eq!(
        Config::parse(&ui.doc.source())
            .unwrap()
            .trackpad_swipe_threshold(),
        SwipeThreshold::SHORT
    );

    // Picking Long writes 25.
    set_swipe_threshold(&mut ui, SWIPE_PRESETS[2].1);
    assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::LONG);
    assert_eq!(
        swipe_preset_index(ui.doc.trackpad_swipe_threshold()),
        Some(2)
    );
    assert_eq!(
        swipe_distance_description(ui.doc.trackpad_swipe_threshold()),
        "25% of trackpad width"
    );
    assert!(
        ui.doc.source().contains("trackpad_swipe_threshold = 25"),
        "{}",
        ui.doc.source()
    );

    // Picking Normal (15%) clears the key from config.toml.
    set_swipe_threshold(&mut ui, SWIPE_PRESETS[1].1);
    assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::NORMAL);
    assert!(!ui.doc.source().contains("trackpad_swipe_threshold"));
    assert!(!ui.doc.source().contains("[settings]"));

    // A custom TOML percentage (e.g. 4%) shows None selected and names the custom value,
    // and clicking any preset switches cleanly back to it.
    ui.doc = Doc::parse("version = 1\n[settings]\ntrackpad_swipe_threshold = 4\n");
    let custom = ui.doc.trackpad_swipe_threshold();
    assert_eq!(custom.percent(), 4);
    assert_eq!(swipe_preset_index(custom), None);
    assert_eq!(
        swipe_distance_description(custom),
        "Custom: 4% of trackpad width (config.toml)"
    );
    let _ = super::pane(&ui, p);

    set_swipe_threshold(&mut ui, SWIPE_PRESETS[0].1);
    assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::SHORT);
    assert_eq!(
        swipe_preset_index(ui.doc.trackpad_swipe_threshold()),
        Some(0)
    );
    assert!(ui.doc.source().contains("trackpad_swipe_threshold = 6"));
}

fn shortcuts(source: &str) -> spaceman::shortcuts::Shortcuts {
    Config::parse(source).unwrap().shortcuts().clone()
}

#[test]
fn a_rejected_table_marks_the_rows_only_while_the_previous_shortcuts_run() {
    let p = Paint::new(true, 2.0);
    let mut ui = crate::playground::blank_fixture();
    let rejected = "Shortcuts not applied: no shortcut registered".to_owned();
    // Rolled back: the agent publishes the table that still runs.
    ui.agent = Some(spaceman::app::UiAgentSnapshot {
        automatic: true,
        last_error: Some(rejected.clone()),
        running_shortcuts: Some(shortcuts("version = 1\n")),
        ..Default::default()
    });
    assert!(super::running_shortcuts(&ui).is_some());
    let _ = super::pane(&ui, p);
    // The saved table turns the built-ins off, so the running workspace keys get their own rows.
    ui.doc = Doc::parse(concat!(
        "version = 1\n[shortcuts]\ndefaults = false\n",
        "[shortcuts.bindings]\n\"ctrl+alt+d\" = \"switch next\"\n",
    ));
    let _ = super::pane(&ui, p);
    // The rollback failed too, or tiling was paused: the reason stays, nothing runs.
    for automatic in [false, true] {
        ui.agent = Some(spaceman::app::UiAgentSnapshot {
            automatic,
            last_error: Some(rejected.clone()),
            running_shortcuts: None,
            ..Default::default()
        });
        assert!(super::running_shortcuts(&ui).is_none());
        let _ = super::pane(&ui, p);
    }
}

#[test]
fn a_row_names_the_chord_that_still_runs() {
    let running =
        shortcuts("version = 1\n[shortcuts.bindings]\n\"ctrl+alt+y\" = \"focus right\"\n");
    let saved = shortcuts(concat!(
        "version = 1\n[shortcuts]\ndefaults = false\n",
        "[shortcuts.bindings]\n\"ctrl+alt+y\" = \"switch next\"\n",
    ));
    let focus_right = super::catalog::find("focus-right").unwrap();
    let note = super::running_note(&running, &saved, &[], focus_right).unwrap();
    assert!(note.starts_with("Still runs"), "{note}");
    assert_eq!(super::running_note(&saved, &saved, &[], focus_right), None);
    let float = super::catalog::find("float").unwrap();
    assert!(super::running_note(&running, &saved, &[], float).is_some());
}

#[test]
fn secure_input_badge_stays_hidden_until_secure_input_is_active() {
    use spaceman::app::UiSecureInput;

    let option = shortcuts("version = 1\n");
    assert_eq!(
        SecureInputBadge::of(None, &option),
        None,
        "no badge when Secure Input is off"
    );

    let app = UiSecureInput::App("1Password".into());
    let reported = UiSecureInput::Reported("loginwindow".into());
    assert_eq!(
        SecureInputBadge::of(Some(&app), &option),
        Some(SecureInputBadge {
            active: false,
            label: "Paused by 1Password (Secure Input)".to_owned(),
        })
    );
    assert_eq!(
        SecureInputBadge::of(Some(&reported), &option),
        Some(SecureInputBadge {
            active: false,
            label: "Paused by Secure Input (reported: loginwindow)".to_owned(),
        })
    );
    assert_eq!(
        SecureInputBadge::of(Some(&UiSecureInput::Unknown), &option),
        Some(SecureInputBadge {
            active: false,
            label: "Paused by Secure Input".to_owned(),
        })
    );

    for modifier in ["ctrl+alt", "cmd+alt", "ctrl+alt+cmd"] {
        let immune = shortcuts(&format!(
            "version = 1\n[shortcuts]\nmodifier = \"{modifier}\"\n"
        ));
        assert_eq!(SecureInputBadge::of(None, &immune), None, "{modifier}");
        assert_eq!(
            SecureInputBadge::of(Some(&app), &immune),
            Some(SecureInputBadge {
                active: true,
                label: "Active during Secure Input (1Password)".to_owned(),
            }),
            "{modifier}"
        );
    }

    let custom_with_plain_alt = shortcuts(concat!(
        "version = 1\n[shortcuts]\nmodifier = \"ctrl+alt\"\n",
        "[shortcuts.bindings]\n\"alt+1\" = \"switch 1\"\n",
    ));
    assert_eq!(
        SecureInputBadge::of(Some(&app), &custom_with_plain_alt),
        Some(SecureInputBadge {
            active: false,
            label: "Paused by 1Password (Secure Input)".to_owned(),
        })
    );

    // When a saved ctrl+alt table was rejected while plain-Option shortcuts still run,
    // the pane evaluates SecureInputBadge against running_shortcuts rather than saved doc.
    let p = Paint::new(true, 2.0);
    let mut ui = crate::playground::blank_fixture();
    ui.doc = Doc::parse("version = 1\n[shortcuts]\nmodifier = \"ctrl+alt\"\n");
    ui.agent = Some(spaceman::app::UiAgentSnapshot {
        automatic: true,
        secure_input: Some(app.clone()),
        running_shortcuts: Some(option.clone()),
        ..Default::default()
    });
    let live = super::running_shortcuts(&ui).unwrap_or(&option);
    assert_eq!(
        SecureInputBadge::of(Some(&app), live),
        Some(SecureInputBadge {
            active: false,
            label: "Paused by 1Password (Secure Input)".to_owned(),
        })
    );
    let _ = super::pane(&ui, p);
}

#[test]
fn clicking_swipe_distance_segments_switches_from_custom_and_clears_default() {
    use rune::motion_gate::Run;

    let mut ui = crate::playground::blank_fixture();
    crate::playground::reset_fixture(&mut ui, crate::Pane::Shortcuts);
    ui.doc = Doc::parse("version = 1\n[settings]\ntrackpad_swipe_threshold = 4\n");

    let rt = rune::Runtime::new(
        ui,
        crate::view::view,
        (1200.0, 840.0),
        rune::Env::new(true, 2.0),
    );
    let mut run = Run::new(rt, 60.0);
    run.step();

    run.act("short", |rt| Run::tap(rt, "swipe-distance-picker/segment0"));
    run.rt.update_if(|ui, _| {
        assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::SHORT);
        assert!(ui.doc.source().contains("trackpad_swipe_threshold = 6"));
        false
    });

    run.act("long", |rt| Run::tap(rt, "swipe-distance-picker/segment2"));
    run.rt.update_if(|ui, _| {
        assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::LONG);
        assert!(ui.doc.source().contains("trackpad_swipe_threshold = 25"));
        false
    });

    run.act("normal", |rt| {
        Run::tap(rt, "swipe-distance-picker/segment1");
    });
    run.rt.update_if(|ui, _| {
        assert_eq!(ui.doc.trackpad_swipe_threshold(), SwipeThreshold::NORMAL);
        assert!(!ui.doc.source().contains("trackpad_swipe_threshold"));
        false
    });
}
