use serde_json::Value;
use spaceman::{
    WorkspaceId,
    config::{Config, DispositionPatch, WindowDisposition},
};

use super::{TempConfig, sample_window};

#[test]
fn rules_list_add_position_and_remove_by_index_and_bundle_id() {
    let temp = TempConfig::new("rules");

    assert_eq!(
        temp.run(&["rules", "list"]).stdout.as_deref(),
        Some("No rules configured.")
    );

    // Add route rule (creates version = 1 file)
    let r1 = temp.run(&[
        "rules",
        "add",
        "--app",
        "com.tinyspeck.slackmacgap",
        "--workspace",
        "2",
        "--json",
    ]);
    assert_eq!(r1.exit_code, 0);
    let r1_json: Value = serde_json::from_str(&r1.stdout.unwrap()).unwrap();
    assert_eq!(r1_json["rule"]["index"], 1);
    assert_eq!(r1_json["rule"]["bundle_id"], "com.tinyspeck.slackmacgap");
    assert_eq!(r1_json["rule"]["action"], "route");
    assert_eq!(r1_json["rule"]["workspace"], 2);

    // Add named workspace route rule (lowercase normalizes to uppercase)
    let r2 = temp.run(&["rules", "add", "--app=ai.opencode.desktop", "--workspace=d"]);
    assert_eq!(r2.exit_code, 0);
    assert_eq!(
        r2.stdout.as_deref(),
        Some("added rule 2: bundle_id=ai.opencode.desktop -> workspace D")
    );

    // Insert title-specific float rule at position 1 (first-match wins!)
    let r3 = temp.run(&[
        "rules",
        "add",
        "--app",
        "com.tinyspeck.slackmacgap",
        "--title",
        "Preferences",
        "--float",
        "--position",
        "1",
    ]);
    assert_eq!(r3.exit_code, 0);

    // Add ignore rule
    let r4 = temp.run(&["rules", "add", "--app", "com.granola.app", "--ignore"]);
    assert_eq!(r4.exit_code, 0);

    // Validate with real Config::parse and check first-match semantics
    let config = Config::parse(&temp.read()).unwrap();
    assert_eq!(
        config.patch(
            "com.tinyspeck.slackmacgap",
            &sample_window(Some("Preferences"))
        ),
        DispositionPatch::from(WindowDisposition::Floating)
    );
    assert_eq!(
        config.patch("com.tinyspeck.slackmacgap", &sample_window(Some("General"))),
        DispositionPatch::from(WindowDisposition::Route(WorkspaceId::TWO))
    );
    assert_eq!(
        config.patch("ai.opencode.desktop", &sample_window(None)),
        DispositionPatch::from(WindowDisposition::Route(WorkspaceId::named('D').unwrap()))
    );
    assert_eq!(
        config.patch("com.granola.app", &sample_window(None)),
        DispositionPatch::from(WindowDisposition::Ignored)
    );

    // List as JSON
    let listed: Value = serde_json::from_str(
        temp.run(&["rules", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(listed["rules"].as_array().unwrap().len(), 4);
    assert_eq!(listed["rules"][0]["title"], "Preferences");
    assert_eq!(listed["rules"][0]["action"], "float");
    assert_eq!(listed["rules"][2]["workspace"], "D");

    // Remove by 1-based index (remove com.granola.app at index 4)
    let rem_idx = temp.run(&["rules", "remove", "4", "--json"]);
    assert_eq!(rem_idx.exit_code, 0);
    let rem_idx_json: Value = serde_json::from_str(&rem_idx.stdout.unwrap()).unwrap();
    assert_eq!(rem_idx_json["removed"].as_array().unwrap().len(), 1);
    assert_eq!(rem_idx_json["removed"][0]["bundle_id"], "com.granola.app");
    assert_eq!(rem_idx_json["remaining"], 3);

    // Remove by --app bundle-id (removes both slack rules)
    let rem_app = temp.run(&[
        "rules",
        "remove",
        "--app",
        "com.tinyspeck.slackmacgap",
        "--json",
    ]);
    assert_eq!(rem_app.exit_code, 0);
    let rem_app_json: Value = serde_json::from_str(&rem_app.stdout.unwrap()).unwrap();
    assert_eq!(rem_app_json["removed"].as_array().unwrap().len(), 2);
    assert_eq!(rem_app_json["remaining"], 1);

    // Remove last remaining rule by positional bundle-id
    let rem_pos_app = temp.run(&["rules", "remove", "ai.opencode.desktop"]);
    assert_eq!(rem_pos_app.exit_code, 0);
    assert_eq!(
        temp.run(&["rules", "list"]).stdout.as_deref(),
        Some("No rules configured.")
    );
    assert!(Config::parse(&temp.read()).is_ok());
}

#[test]
fn rules_add_tile_writes_a_tile_rule() {
    let temp = TempConfig::new("rules-tile");

    let added = temp.run(&[
        "rules",
        "add",
        "--app",
        "com.apple.systempreferences",
        "--tile",
    ]);
    assert_eq!(added.exit_code, 0);
    assert_eq!(
        added.stdout.as_deref(),
        Some("added rule 1: bundle_id=com.apple.systempreferences -> tile")
    );
    let config = Config::parse(&temp.read()).unwrap();
    assert_eq!(
        config.patch("com.apple.systempreferences", &sample_window(None)),
        DispositionPatch::from(WindowDisposition::Tiled)
    );

    for conflicting in [
        &["--tile", "--float"][..],
        &["--ignore", "--tile"],
        &["--tile=yes"],
    ] {
        let mut args = vec!["rules", "add", "--app", "com.example.App"];
        args.extend_from_slice(conflicting);
        assert_eq!(temp.run(&args).exit_code, 1, "{conflicting:?}");
    }
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.App",
            "--tile",
            "--workspace",
            "2"
        ])
        .exit_code,
        1
    );
}

#[test]
fn rules_rejects_invalid_inputs() {
    let temp = TempConfig::new("rules-invalid");

    // Missing matcher
    assert_eq!(temp.run(&["rules", "add", "--float"]).exit_code, 1);
    // Missing action
    assert_eq!(
        temp.run(&["rules", "add", "--app", "com.example.App"])
            .exit_code,
        1
    );
    // Conflicting actions
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.App",
            "--float",
            "--ignore"
        ])
        .exit_code,
        1
    );
    // Invalid workspace
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.App",
            "--workspace",
            "11"
        ])
        .exit_code,
        1
    );
    // Out of range position (0 or 2 when empty)
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.App",
            "--float",
            "--position",
            "0"
        ])
        .exit_code,
        1
    );
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.App",
            "--float",
            "--position",
            "2"
        ])
        .exit_code,
        1
    );
    // Remove out-of-range / nonexistent
    assert_eq!(temp.run(&["rules", "remove", "0"]).exit_code, 1);
    assert_eq!(temp.run(&["rules", "remove", "1"]).exit_code, 1);
    assert_eq!(
        temp.run(&["rules", "remove", "com.missing.App"]).exit_code,
        1
    );
    assert!(!temp.path.exists());
}

#[test]
fn rules_add_accepts_literal_help_flag_as_title() {
    let config = TempConfig::new("rules-add-help-title");

    let added = config.run(&[
        "rules",
        "add",
        "--app",
        "com.example.Editor",
        "--title",
        "--help",
        "--float",
        "--json",
    ]);
    assert_eq!(added.exit_code, 0, "stderr: {:?}", added.stderr);
    let parsed: Value =
        serde_json::from_str(added.stdout.as_deref().unwrap()).expect("valid json output");
    assert_eq!(parsed["rule"]["title"], "--help");
    assert_eq!(parsed["rule"]["action"], "float");

    let listed = config.run(&["rules", "list", "--json"]);
    assert_eq!(listed.exit_code, 0);
    let list_json: Value =
        serde_json::from_str(listed.stdout.as_deref().unwrap()).expect("valid json list");
    assert_eq!(list_json["rules"][0]["title"], "--help");

    let help_only = config.run(&["rules", "add", "--help"]);
    assert_eq!(help_only.exit_code, 0);
    assert!(
        help_only
            .stdout
            .as_deref()
            .is_some_and(|out| out.contains("Manage ordered, first-match window rules"))
    );
}

#[test]
fn rules_remove_matches_bundle_id_ascii_case_insensitively() {
    let config = TempConfig::new("rules-remove-case-insensitive");
    let added = config.run(&["rules", "add", "--app", "com.apple.Safari", "--float"]);
    assert_eq!(added.exit_code, 0, "stderr: {:?}", added.stderr);

    let removed = config.run(&["rules", "remove", "COM.APPLE.SAFARI", "--json"]);
    assert_eq!(removed.exit_code, 0, "stderr: {:?}", removed.stderr);
    let parsed: Value =
        serde_json::from_str(removed.stdout.as_deref().unwrap()).expect("valid json output");
    assert_eq!(parsed["removed"][0]["bundle_id"], "com.apple.Safari");
    assert_eq!(parsed["remaining"], 0);
}
