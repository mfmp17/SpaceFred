use serde_json::Value;
use spaceman::{
    WorkspaceId,
    config::{Config, DispositionPatch, HudStyle, WindowDisposition},
};

use super::{TempConfig, sample_window};

#[test]
fn edits_preserve_other_sections_and_named_rule_workspaces_appear_in_list() {
    let temp = TempConfig::new("preserve");
    // The example leaves `[shortcuts]` commented out so copying it changes nothing; add one
    // here so every edit below has to carry a real table through untouched.
    let mut source = include_str!("../../../config.example.toml").to_owned();
    source.push_str(
        "\n[shortcuts]\ndefaults = true\n\n[shortcuts.bindings]\n\"alt+shift+b\" = \"balance\"\n",
    );
    temp.write(&source);

    // Verify example config parses cleanly through all read commands
    assert_eq!(temp.run(&["config", "check", "--json"]).exit_code, 0);
    let initial_rules: Value = serde_json::from_str(
        temp.run(&["rules", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let initial_rule_count = initial_rules["rules"].as_array().unwrap().len();
    assert!(initial_rule_count >= 4);

    // Edit settings, add a named-workspace rule (W), and assign workspace 3
    assert_eq!(temp.run(&["config", "set", "hud", "false"]).exit_code, 0);
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.Writer",
            "--workspace",
            "W",
        ])
        .exit_code,
        0
    );
    assert_eq!(
        temp.run(&["workspaces", "assign", "3", "secondary"])
            .exit_code,
        0
    );

    // Re-parse with strict Config::parse and verify all sections survived intact
    let parsed = Config::parse(&temp.read()).unwrap();
    assert!(!parsed.hud());
    assert_eq!(parsed.hud_style(), HudStyle::Icons);
    assert_eq!(
        parsed.patch("com.example.Writer", &sample_window(None)),
        DispositionPatch::from(WindowDisposition::Route(WorkspaceId::named('W').unwrap()))
    );
    assert_eq!(
        parsed.patch("com.granola.app", &sample_window(None)),
        DispositionPatch::from(WindowDisposition::Ignored)
    );
    // The appended [shortcuts] table survives every edit above.
    assert!(parsed.shortcuts().defaults);
    assert_eq!(parsed.shortcuts().bindings.len(), 1);
    assert_eq!(parsed.shortcuts().bindings[0].source, "alt+shift+b");

    // Named workspace W (only referenced by a rule) appears in workspaces list with default main
    let workspaces: Value = serde_json::from_str(
        temp.run(&["workspaces", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let w_entry = workspaces["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["workspace"] == "W")
        .expect("workspace W from rule should appear in workspaces list");
    assert_eq!(w_entry["monitor"], "main");
    assert_eq!(w_entry["configured"], false);
}
