use super::*;

#[test]
fn doc_edit_and_save_preserves_external_edits_symlinks_and_detects_conflicts() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "spaceman-agent-doc-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("dotfiles.toml");
    let link = dir.join("config.toml");
    std::fs::write(
        &target,
        concat!(
            "version = 1\n\n",
            "[settings]\n",
            "hud = true\n\n",
            "[[rules]]\n",
            "bundle_id = \"com.apple.TextEdit\"\n",
            "action = \"route\"\n",
            "workspace = 1\n",
        ),
    )
    .unwrap();
    std::os::unix::fs::symlink("dotfiles.toml", &link).unwrap();

    let mut doc = Doc::load_from(link.clone());
    let dragged = doc.rules()[0].clone();

    // Simulate an external save changing hud = true -> hud = false while the user holds the card.
    std::fs::write(
        &target,
        concat!(
            "version = 1\n\n",
            "[settings]\n",
            "hud = false\n\n",
            "[[rules]]\n",
            "bundle_id = \"com.apple.TextEdit\"\n",
            "action = \"route\"\n",
            "workspace = 1\n",
        ),
    )
    .unwrap();

    doc.edit_and_save(|fresh| fresh.place_matching(&dragged, Place::Workspace(ws("2"))))
        .unwrap();

    // Symlink stays intact and both the external HUD edit and workspace move survive.
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let on_disk = std::fs::read_to_string(&target).unwrap();
    let parsed = spaceman::config::Config::parse(&on_disk).unwrap();
    assert!(
        !parsed.hud(),
        "external hud = false must survive:\n{on_disk}"
    );
    assert!(!doc.hud());
    assert_eq!(doc.rules()[0].place, Place::Workspace(ws("2")));

    // Shifted index: external edit inserts a new rule above TextEdit before another move.
    let dragged_again = doc.rules()[0].clone();
    std::fs::write(
        &target,
        concat!(
            "version = 1\n\n",
            "[settings]\n",
            "hud = false\n\n",
            "[[rules]]\n",
            "bundle_id = \"com.apple.Safari\"\n",
            "action = \"float\"\n\n",
            "[[rules]]\n",
            "bundle_id = \"com.apple.TextEdit\"\n",
            "action = \"route\"\n",
            "workspace = 2\n",
        ),
    )
    .unwrap();
    doc.edit_and_save(|fresh| fresh.place_matching(&dragged_again, Place::Workspace(ws("3"))))
        .unwrap();
    assert_eq!(doc.rules().len(), 2);
    assert_eq!(
        doc.rules()[0].bundle_id.as_deref(),
        Some("com.apple.Safari")
    );
    assert_eq!(doc.rules()[0].place, Place::Float);
    assert_eq!(
        doc.rules()[1].bundle_id.as_deref(),
        Some("com.apple.TextEdit")
    );
    assert_eq!(doc.rules()[1].place, Place::Workspace(ws("3")));

    // Conflict: external edit deletes TextEdit's rule and changes hud back to true.
    let stale_rule = doc.rules()[1].clone();
    std::fs::write(
        &target,
        concat!(
            "version = 1\n\n",
            "[settings]\n",
            "hud = true\n\n",
            "[[rules]]\n",
            "bundle_id = \"com.apple.Safari\"\n",
            "action = \"float\"\n",
        ),
    )
    .unwrap();
    let err = doc
        .edit_and_save(|fresh| fresh.place_matching(&stale_rule, Place::Workspace(ws("4"))))
        .unwrap_err();
    assert!(err.contains("changed externally"), "{err}");
    // External file survives untouched and doc refreshes to match disk so the user can retry.
    assert!(doc.hud());
    assert_eq!(doc.rules().len(), 1);
    assert_eq!(
        doc.rules()[0].bundle_id.as_deref(),
        Some("com.apple.Safari")
    );
    let disk_after_conflict = std::fs::read_to_string(&target).unwrap();
    assert!(
        spaceman::config::Config::parse(&disk_after_conflict)
            .unwrap()
            .hud()
    );
    assert!(!disk_after_conflict.contains("TextEdit"));

    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn empty_inline_workspaces_array_supports_assigning_a_display() {
    let mut doc = Doc::parse("version = 1\nworkspaces = []\n");
    assert_eq!(doc.error, None);
    assert_eq!(doc.monitor(ws("2")), None);
    doc.set_monitor(ws("2"), Some("secondary"));
    let saved = doc.source();
    assert!(
        spaceman::config::Config::parse(&saved).is_ok(),
        "invalid TOML:\n{saved}"
    );
    assert_eq!(
        Doc::parse(&saved).monitor(ws("2")).as_deref(),
        Some("secondary")
    );
}

const COMMENTED: &str = "version = 1\n\n# My window rules.\n\n[[rules]]\nbundle_id = \"com.example.A\"\naction = \"float\"\n\n# Disabled for now:\n# [[rules]]\n# bundle_id = \"com.example.B\"\n# action = \"ignore\"\n\n[[rules]]\nbundle_id = \"com.example.C\"\naction = \"float\"\n";

#[test]
fn removing_a_rule_keeps_a_commented_out_rule() {
    let mut doc = Doc::parse(COMMENTED);
    doc.remove(1);
    let source = doc.source();
    assert!(source.contains("Disabled for now"), "{source}");
    assert!(source.contains("My window rules"), "{source}");
    assert!(
        spaceman::config::Config::parse(&source).is_ok(),
        "invalid TOML:\n{source}"
    );
    assert_eq!(Doc::parse(&source).rules().len(), 1);
}

#[test]
fn removing_the_first_rule_keeps_the_heading_comment() {
    let mut doc = Doc::parse(COMMENTED);
    doc.remove(0);
    let source = doc.source();
    assert!(source.contains("My window rules"), "{source}");
    assert!(source.contains("Disabled for now"), "{source}");
    assert!(
        spaceman::config::Config::parse(&source).is_ok(),
        "invalid TOML:\n{source}"
    );
    let rules = Doc::parse(&source).rules();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].bundle_id.as_deref(), Some("com.example.C"));
}

#[test]
fn control_changing_a_rule_keeps_both_comments() {
    let mut doc = Doc::parse(COMMENTED);
    doc.place(1, Place::Ignore);
    assert!(doc.source().contains("Disabled for now") && doc.source().contains("My window rules"));
}

#[test]
fn removing_all_rules_or_rules_before_another_section_keeps_detached_comments_in_place() {
    // Removing both rules in either order preserves both comments.
    for order in [[0, 0], [1, 0]] {
        let mut doc = Doc::parse(COMMENTED);
        for index in order {
            doc.remove(index);
        }
        let source = doc.source();
        assert!(doc.rules().is_empty(), "{source}");
        assert!(source.contains("My window rules"), "{source}");
        assert!(source.contains("Disabled for now"), "{source}");
        assert!(
            spaceman::config::Config::parse(&source).is_ok(),
            "invalid TOML:\n{source}"
        );
    }

    // With another section following [[rules]], preserved comments stay before that section.
    let with_following = format!("{COMMENTED}\n[shortcuts.bindings]\n\"alt+h\" = \"none\"\n");
    let mut doc = Doc::parse(&with_following);
    doc.remove(1);
    let source = doc.source();
    assert!(
        source.find("Disabled for now").unwrap() < source.find("[shortcuts.bindings]").unwrap(),
        "comment should stay before following section:\n{source}"
    );
    assert!(spaceman::config::Config::parse(&source).is_ok());

    // A comment directly above a removed rule (no blank line) goes with it, while a heading
    // separated by a blank line above it survives.
    let attached = concat!(
        "version = 1\n\n",
        "# Section heading.\n\n",
        "# Float app A.\n",
        "[[rules]]\n",
        "bundle_id = \"com.example.A\"\n",
        "action = \"float\"\n\n",
        "[[rules]]\n",
        "bundle_id = \"com.example.C\"\n",
        "action = \"float\"\n",
    );
    let mut doc = Doc::parse(attached);
    doc.remove(0);
    let source = doc.source();
    assert!(source.contains("Section heading"), "{source}");
    assert!(!source.contains("Float app A"), "{source}");
    assert!(spaceman::config::Config::parse(&source).is_ok());

    // A trailing comment at EOF after the only rule survives removing that rule.
    let eof_comment = concat!(
        "version = 1\n\n",
        "# Heading.\n\n",
        "[[rules]]\n",
        "bundle_id = \"com.example.A\"\n",
        "action = \"float\"\n\n",
        "# Footer at EOF.\n",
    );
    let mut doc = Doc::parse(eof_comment);
    doc.remove(0);
    let source = doc.source();
    assert!(source.contains("Heading."), "{source}");
    assert!(source.contains("Footer at EOF."), "{source}");
    assert!(
        source.find("Heading.").unwrap() < source.find("Footer at EOF.").unwrap(),
        "{source}"
    );
    assert!(spaceman::config::Config::parse(&source).is_ok());

    // Detached comments around and inside an inline rules array also survive rule removal.
    let inline = concat!(
        "version = 1\n\n",
        "# Inline rules heading.\n\n",
        "rules = [\n",
        "  # First block.\n\n",
        "  { bundle_id = \"com.example.A\", action = \"float\" },\n\n",
        "  # Disabled inline rule:\n",
        "  # { bundle_id = \"com.example.B\", action = \"ignore\" },\n\n",
        "  { bundle_id = \"com.example.C\", action = \"float\" },\n",
        "]\n",
    );
    let mut doc = Doc::parse(inline);
    doc.remove(1);
    let source = doc.source();
    assert!(source.contains("Inline rules heading."), "{source}");
    assert!(source.contains("First block."), "{source}");
    assert!(source.contains("Disabled inline rule:"), "{source}");
    assert!(spaceman::config::Config::parse(&source).is_ok());
    doc.remove(0);
    let empty_inline = doc.source();
    assert!(
        empty_inline.contains("Inline rules heading."),
        "{empty_inline}"
    );
    assert!(empty_inline.contains("First block."), "{empty_inline}");
    assert!(
        empty_inline.contains("Disabled inline rule:"),
        "{empty_inline}"
    );
    assert!(spaceman::config::Config::parse(&empty_inline).is_ok());
}

#[test]
fn workspace_display_edits_preserve_key_and_detached_comments() {
    let nine = WorkspaceId::new(9).unwrap();

    // 1. Updating monitor in a [[workspaces]] table preserves the comment above monitor.
    let mut doc = Doc::parse(
        "version = 1\n\n[[workspaces]]\n# Unchanged workspace key.\nworkspace = 9\n# Display note.\nmonitor = \"Studio Display\"\n",
    );
    doc.set_monitor(nine, Some("main"));
    assert!(doc.source().contains("# Unchanged workspace key."));
    assert!(doc.source().contains("# Display note."));
    assert_eq!(doc.monitor(nine).as_deref(), Some("main"));
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());

    // 2. Clearing a [[workspaces]] table preserves detached heading comments above it.
    let mut doc = Doc::parse(
        "version = 1\n\n# Display note.\n\n[[workspaces]]\nworkspace = 9\nmonitor = \"Studio Display\"\n\n[[workspaces]]\nworkspace = 4\nmonitor = \"secondary\"\n",
    );
    doc.set_monitor(nine, None);
    assert!(doc.source().contains("# Display note."));
    assert_eq!(doc.monitor(nine), None);
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());

    // 3. Clearing the last entry of an inline workspaces array preserves detached comments.
    let mut doc = Doc::parse(
        "version = 1\n\n# Display note.\n\nworkspaces = [\n  { workspace = 9, monitor = \"Studio Display\" },\n]\n",
    );
    doc.set_monitor(nine, None);
    assert!(doc.source().contains("# Display note."));
    assert_eq!(doc.monitor(nine), None);
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());

    // 4. Control: an attached comment with no blank line above a removed entry still goes with it.
    let mut doc = Doc::parse(
        "version = 1\n\n# Display note.\n[[workspaces]]\nworkspace = 9\nmonitor = \"Studio Display\"\n",
    );
    doc.set_monitor(nine, None);
    assert!(!doc.source().contains("# Display note."));
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
}

#[test]
fn rule_placement_and_settings_edits_preserve_retained_key_comments() {
    const SOURCE: &str = "version = 1\n\n# Detached rules heading.\n\n[[rules]]\n# Bundle note.\nbundle_id = \"com.example.App\"\n# Action note.\naction = \"route\"\n# Workspace note.\nworkspace = 2\n";

    // Route -> route keeps comments above both retained action and workspace keys.
    let mut doc = Doc::parse(SOURCE);
    doc.place(0, Place::Workspace(WorkspaceId::new(3).unwrap()));
    let saved = doc.source();
    assert!(spaceman::config::Config::parse(&saved).is_ok());
    assert!(saved.contains("# Detached rules heading."));
    assert!(saved.contains("# Bundle note."));
    assert!(saved.contains("# Action note."));
    assert!(saved.contains("# Workspace note."));
    assert_eq!(
        doc.rules()[0].place,
        Place::Workspace(WorkspaceId::new(3).unwrap())
    );

    // Route -> float removes workspace and keeps the comment above retained action.
    let mut doc = Doc::parse(SOURCE);
    doc.place(0, Place::Float);
    let saved = doc.source();
    assert!(spaceman::config::Config::parse(&saved).is_ok());
    assert!(!saved.contains("workspace ="));
    assert!(saved.contains("# Bundle note."));
    assert!(saved.contains("# Action note."));
    assert_eq!(doc.rules()[0].place, Place::Float);

    // Settings / gaps / shortcut modifier updates also preserve comments above retained keys.
    let mut doc = Doc::parse(
        "version = 1\n\n[settings]\n# Mode note.\nmouse_follows_focus = \"display\"\n\n[settings.gaps]\n# Gap note.\ninner = 8\n\n[shortcuts]\n# Modifier note.\nmodifier = \"control\"\n",
    );
    doc.set_mouse_follows_focus(spaceman::config::MouseFollowsFocus::Window);
    let mut spacing = doc.spacing();
    spaceman::spacing::SpacingKey::Inner.set(&mut spacing, 12);
    doc.set_spacing(spacing);
    doc.set_shortcut_modifier(spaceman::shortcuts::Modifiers {
        control: true,
        option: true,
        command: false,
        shift: false,
    });
    let saved = doc.source();
    assert!(spaceman::config::Config::parse(&saved).is_ok());
    assert!(saved.contains("# Mode note."));
    assert!(saved.contains("# Gap note."));
    assert!(saved.contains("# Modifier note."));
}

#[test]
fn clearing_last_layout_spacing_preserves_detached_section_headings() {
    use spaceman::spacing::Spacing;
    let width_source =
        "version = 1\n\n# Layout notes.\n\n[settings]\nsingle_window_max_width = 1680\n";
    let mut doc = Doc::parse(width_source);
    doc.set_spacing(Spacing::NONE);
    let saved = doc.source();
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");
    assert!(saved.contains("# Layout notes."), "{saved}");
    assert!(!saved.contains("[settings]"), "{saved}");

    let gaps_source = "version = 1\n\n# Gap notes.\n\n[settings.gaps]\ninner = 6\n";
    let mut doc = Doc::parse(gaps_source);
    doc.set_spacing(Spacing::NONE);
    let saved = doc.source();
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");
    assert!(saved.contains("# Gap notes."), "{saved}");
    assert!(!saved.contains("[settings.gaps]"), "{saved}");
}
