use serde_json::Value;
use spaceman::{WorkspaceId, config::Config};

use super::TempConfig;

#[test]
fn workspaces_list_assign_and_clear_round_trip() {
    let temp = TempConfig::new("workspaces");

    // Default list has 1..=10 (1-5 main, 6-10 secondary)
    let initial: Value = serde_json::from_str(
        temp.run(&["workspaces", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let entries = initial["workspaces"].as_array().unwrap();
    assert_eq!(entries.len(), 10);
    assert_eq!(entries[0]["workspace"], 1);
    assert_eq!(entries[0]["monitor"], "main");
    assert_eq!(entries[0]["configured"], false);
    assert_eq!(entries[5]["workspace"], 6);
    assert_eq!(entries[5]["monitor"], "secondary");
    assert_eq!(entries[5]["configured"], false);

    // Assign workspace 9 to main and workspace D to a named display
    let assign_9 = temp.run(&["workspaces", "assign", "9", "main", "--json"]);
    assert_eq!(assign_9.exit_code, 0);
    let assign_d = temp.run(&["workspaces", "assign", "d", "Studio Display"]);
    assert_eq!(assign_d.exit_code, 0);
    assert_eq!(
        assign_d.stdout.as_deref(),
        Some("assigned workspace D -> Studio Display")
    );

    // Updating existing workspace replaces in place without creating duplicates
    let update_9 = temp.run(&["workspaces", "assign", "9", "secondary"]);
    assert_eq!(update_9.exit_code, 0);

    let parsed = Config::parse(&temp.read()).unwrap();
    let mut workspaces = spaceman::Workspaces::default();
    parsed.configure_workspaces(&mut workspaces);
    assert_eq!(
        workspaces.assignment(WorkspaceId::named('D').unwrap()),
        &spaceman::DisplaySelector::Preferred("Studio Display".into())
    );

    // List now includes workspace D
    let after_assign: Value = serde_json::from_str(
        temp.run(&["workspaces", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let entries = after_assign["workspaces"].as_array().unwrap();
    assert_eq!(entries.len(), 11);
    assert_eq!(entries[8]["workspace"], 9);
    assert_eq!(entries[8]["monitor"], "secondary");
    assert_eq!(entries[8]["configured"], true);
    assert_eq!(entries[10]["workspace"], "D");
    assert_eq!(entries[10]["monitor"], "Studio Display");
    assert_eq!(entries[10]["configured"], true);

    // Clear workspace 9
    let clear_9 = temp.run(&["workspaces", "clear", "9", "--json"]);
    assert_eq!(clear_9.exit_code, 0);
    let clear_9_json: Value = serde_json::from_str(&clear_9.stdout.unwrap()).unwrap();
    assert_eq!(clear_9_json["cleared"], true);
    assert_eq!(clear_9_json["monitor"], "secondary");

    // Clearing again is idempotent
    let clear_9_again = temp.run(&["workspaces", "clear", "9", "--json"]);
    assert_eq!(clear_9_again.exit_code, 0);
    let clear_9_again_json: Value = serde_json::from_str(&clear_9_again.stdout.unwrap()).unwrap();
    assert_eq!(clear_9_again_json["cleared"], false);

    assert!(Config::parse(&temp.read()).is_ok());
}

#[test]
fn workspaces_rejects_invalid_inputs() {
    let temp = TempConfig::new("workspaces-invalid");
    assert_eq!(
        temp.run(&["workspaces", "assign", "11", "main"]).exit_code,
        1
    );
    assert_eq!(temp.run(&["workspaces", "assign", "1", "   "]).exit_code, 1);
    assert_eq!(temp.run(&["workspaces", "clear", "AA"]).exit_code, 1);
    assert_eq!(
        temp.run(&["workspaces", "launch", "2", "not a bundle"])
            .exit_code,
        1
    );
    assert_eq!(temp.run(&["workspaces", "launch", "2", "-a"]).exit_code, 1);
    assert!(!temp.path.exists());
}

#[test]
fn workspaces_launch_sets_preserves_across_monitor_edits_and_clears() {
    let temp = TempConfig::new("workspaces-launch");

    let set_two = temp.run(&[
        "workspaces",
        "launch",
        "2",
        "com.tinyspeck.slackmacgap",
        "--json",
    ]);
    assert_eq!(set_two.exit_code, 0, "stderr: {:?}", set_two.stderr);
    let set_two_json: Value = serde_json::from_str(&set_two.stdout.unwrap()).unwrap();
    assert_eq!(set_two_json["workspace"], 2);
    assert_eq!(set_two_json["launch"], "com.tinyspeck.slackmacgap");

    // Assigning and clearing monitor keeps launch intact.
    assert_eq!(
        temp.run(&["workspaces", "assign", "2", "secondary"])
            .exit_code,
        0
    );
    assert_eq!(temp.run(&["workspaces", "clear", "2"]).exit_code, 0);
    let listed: Value = serde_json::from_str(
        temp.run(&["workspaces", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let two_entry = &listed["workspaces"].as_array().unwrap()[1];
    assert_eq!(two_entry["monitor"], "main");
    assert_eq!(two_entry["launch"], "com.tinyspeck.slackmacgap");
    assert_eq!(two_entry["configured"], true);

    // Named workspace declared solely via launch stays enabled when launch is cleared.
    assert_eq!(
        temp.run(&["workspaces", "launch", "M", "com.apple.Music"])
            .exit_code,
        0
    );
    let clear_m = temp.run(&["workspaces", "launch", "M", "--clear", "--json"]);
    assert_eq!(clear_m.exit_code, 0);
    let clear_m_json: Value = serde_json::from_str(&clear_m.stdout.unwrap()).unwrap();
    assert_eq!(clear_m_json["cleared"], true);
    assert_eq!(
        Config::parse(&temp.read())
            .unwrap()
            .named_workspaces()
            .collect::<Vec<_>>(),
        vec![WorkspaceId::named('M').unwrap()]
    );

    // Clearing launch on numbered workspace 2 removes its now-empty [[workspaces]] entry.
    let clear_two = temp.run(&["workspaces", "launch", "2", "--clear", "--json"]);
    assert_eq!(clear_two.exit_code, 0);
    let clear_two_json: Value = serde_json::from_str(&clear_two.stdout.unwrap()).unwrap();
    assert_eq!(clear_two_json["cleared"], true);
    assert!(
        Config::parse(&temp.read())
            .unwrap()
            .workspace_launch(WorkspaceId::TWO)
            .is_none()
    );
}

#[test]
fn workspaces_clear_keeps_solely_declared_named_workspace_on_main() {
    let temp = TempConfig::new("workspaces-clear-named");
    temp.write("version = 1\n[[workspaces]]\nworkspace = \"D\"\nmonitor = \"secondary\"\n");

    let clear_d = temp.run(&["workspaces", "clear", "D"]);
    assert_eq!(clear_d.exit_code, 0, "stderr: {:?}", clear_d.stderr);
    assert_eq!(
        clear_d.stdout.as_deref(),
        Some("cleared workspace D (default: main)")
    );

    let after_clear: Value = serde_json::from_str(
        temp.run(&["workspaces", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let d_entry = after_clear["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["workspace"] == "D")
        .expect("solely declared named workspace D must remain listed");
    assert_eq!(d_entry["monitor"], "main");
    assert_eq!(d_entry["configured"], true);

    let parsed = Config::parse(&temp.read()).unwrap();
    let d = WorkspaceId::named('D').unwrap();
    assert_eq!(parsed.named_workspaces().collect::<Vec<_>>(), vec![d]);

    // Clearing again is idempotent and still preserves D on main.
    let clear_again = temp.run(&["workspaces", "clear", "D", "--json"]);
    assert_eq!(clear_again.exit_code, 0);
    let clear_again_json: Value = serde_json::from_str(&clear_again.stdout.unwrap()).unwrap();
    assert_eq!(clear_again_json["cleared"], false);
    assert_eq!(clear_again_json["monitor"], "main");
    assert_eq!(
        Config::parse(&temp.read())
            .unwrap()
            .named_workspaces()
            .collect::<Vec<_>>(),
        vec![d]
    );

    // Clearing an unconfigured named workspace does not declare it.
    let clear_z = temp.run(&["workspaces", "clear", "Z", "--json"]);
    assert_eq!(clear_z.exit_code, 0);
    let clear_z_json: Value = serde_json::from_str(&clear_z.stdout.unwrap()).unwrap();
    assert_eq!(clear_z_json["cleared"], false);
    assert_eq!(
        Config::parse(&temp.read())
            .unwrap()
            .named_workspaces()
            .collect::<Vec<_>>(),
        vec![d]
    );

    // When a route rule also references D, clearing removes the redundant [[workspaces]] entry.
    assert_eq!(
        temp.run(&[
            "rules",
            "add",
            "--app",
            "com.example.App",
            "--workspace",
            "D"
        ])
        .exit_code,
        0
    );
    let clear_routed = temp.run(&["workspaces", "clear", "D", "--json"]);
    assert_eq!(clear_routed.exit_code, 0);
    let clear_routed_json: Value = serde_json::from_str(&clear_routed.stdout.unwrap()).unwrap();
    assert_eq!(clear_routed_json["cleared"], true);
    assert!(!temp.read().contains("[[workspaces]]"));
    assert_eq!(
        Config::parse(&temp.read())
            .unwrap()
            .named_workspaces()
            .collect::<Vec<_>>(),
        vec![d]
    );
}

#[test]
fn workspaces_launch_supports_multi_app_arrays_and_keeps_single_string_toml_format() {
    let temp = TempConfig::new("workspaces-multi-launch");

    let single = temp.run(&[
        "workspaces",
        "launch",
        "2",
        "com.tinyspeck.slackmacgap",
        "--json",
    ]);
    assert_eq!(single.exit_code, 0);
    assert!(
        temp.read()
            .contains("launch = \"com.tinyspeck.slackmacgap\""),
        "single-app launch must serialize as a plain TOML string:\n{}",
        temp.read()
    );

    let multi = temp.run(&[
        "workspaces",
        "launch",
        "3",
        "com.mitchellh.ghostty",
        "com.apple.Notes",
        "com.brave.Browser",
        "--json",
    ]);
    assert_eq!(multi.exit_code, 0, "stderr: {:?}", multi.stderr);
    let multi_json: Value = serde_json::from_str(&multi.stdout.unwrap()).unwrap();
    assert_eq!(
        multi_json["launch"],
        serde_json::json!([
            "com.mitchellh.ghostty",
            "com.apple.Notes",
            "com.brave.Browser"
        ])
    );

    // Case-insensitive duplicates are rejected cleanly.
    let dup = temp.run(&[
        "workspaces",
        "launch",
        "3",
        "com.brave.Browser",
        "com.BRAVE.browser",
    ]);
    assert_eq!(dup.exit_code, 1);

    // Listing preserves single string for ws 2 and array for ws 3.
    let listed: Value = serde_json::from_str(
        temp.run(&["workspaces", "list", "--json"])
            .stdout
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let entries = listed["workspaces"].as_array().unwrap();
    assert_eq!(entries[1]["launch"], "com.tinyspeck.slackmacgap");
    assert_eq!(
        entries[2]["launch"],
        serde_json::json!([
            "com.mitchellh.ghostty",
            "com.apple.Notes",
            "com.brave.Browser"
        ])
    );

    // Unrelated `config set` preserves both single-string and array launches intact.
    assert_eq!(
        temp.run(&["config", "set", "hud_position", "top"])
            .exit_code,
        0
    );
    let parsed = Config::parse(&temp.read()).unwrap();
    assert_eq!(
        parsed.workspace_launch(WorkspaceId::TWO),
        Some("com.tinyspeck.slackmacgap")
    );
    assert_eq!(
        parsed.workspace_launches(WorkspaceId::THREE),
        &[
            "com.mitchellh.ghostty".to_owned(),
            "com.apple.Notes".to_owned(),
            "com.brave.Browser".to_owned(),
        ]
    );
}
