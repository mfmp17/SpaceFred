use super::*;

mod comments;
mod spacing;

const SOURCE: &str = r#"# SpaceFred configuration.

version = 1

[[rules]]
bundle_id = "anomaly.hex"
action = "float"

[[rules]]
# OpenCode Browser's agent window.
bundle_id = "com.brave.Browser"
title = "OpenCode Browser agents - Brave"
action = "route"
workspace = 9

[[rules]]
bundle_id = "com.apple.MobileSMS"
action = "route"
workspace = "M"

[[workspaces]]
workspace = "5"
monitor = "main"
"#;

fn ws(name: &str) -> WorkspaceId {
    WorkspaceId::parse(name).unwrap()
}

#[test]
fn reads_rules_in_file_order() {
    let doc = Doc::parse(SOURCE);
    assert_eq!(doc.error, None);
    let rules = doc.rules();
    assert_eq!(rules.len(), 3);
    assert_eq!(rules[0].place, Place::Float);
    assert_eq!(rules[1].place, Place::Workspace(ws("9")));
    assert_eq!(
        rules[1].title.as_deref(),
        Some("OpenCode Browser agents - Brave")
    );
    assert_eq!(rules[2].place, Place::Workspace(ws("M")));
}

#[test]
fn moving_a_rule_keeps_comments_and_the_rest_of_the_file() {
    let mut doc = Doc::parse(SOURCE);
    doc.place(1, Place::Float);
    doc.place(0, Place::Workspace(ws("3")));
    let source = doc.source();
    assert!(source.contains("# OpenCode Browser's agent window."));
    assert!(source.contains("title = \"OpenCode Browser agents - Brave\""));
    let rules = Doc::parse(&source).rules();
    assert_eq!(rules[0].place, Place::Workspace(ws("3")));
    assert_eq!(rules[1].place, Place::Float);
    assert!(spaceman::config::Config::parse(&source).is_ok());
    assert!(
        source.contains("workspace = 3\n"),
        "numbers stay integers:\n{source}"
    );
}

#[test]
fn adds_and_removes_rules() {
    let mut doc = Doc::parse(SOURCE);
    doc.add("com.tinyspeck.slackmacgap", Place::Workspace(ws("2")));
    doc.remove(0);
    let rules = Doc::parse(&doc.source()).rules();
    assert_eq!(rules.len(), 3);
    assert_eq!(rules[0].bundle_id.as_deref(), Some("com.brave.Browser"));
    assert_eq!(
        rules[2].bundle_id.as_deref(),
        Some("com.tinyspeck.slackmacgap")
    );
    assert_eq!(rules[2].place, Place::Workspace(ws("2")));
}

#[test]
fn adds_to_an_empty_file() {
    let mut doc = Doc::parse(EMPTY);
    doc.add("anomaly.hex", Place::Float);
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
    assert_eq!(doc.rules().len(), 1);
}

#[test]
fn workspace_displays_round_trip() {
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.monitor(ws("5")).as_deref(), Some("main"));
    doc.set_monitor(ws("M"), Some("secondary"));
    doc.set_monitor(ws("5"), None);
    let doc = Doc::parse(&doc.source());
    assert_eq!(doc.monitor(ws("5")), None);
    assert_eq!(doc.monitor(ws("M")).as_deref(), Some("secondary"));
}

#[test]
fn a_broken_file_is_never_saved_over() {
    let mut doc = Doc::parse("version = 1\n[[rules]]\naction = \"route\"\n");
    assert!(doc.error.is_some());
    assert!(doc.save().is_err());
}

#[test]
fn a_tile_rule_reads_back_and_the_hud_float_replaces_it_in_place() {
    let mut doc = Doc::parse(
        "version = 1\n\n[[rules]]\nbundle_id = \"com.apple.systempreferences\"\naction = \"tile\"\n",
    );
    assert!(doc.error.is_none());
    assert_eq!(
        doc.app_place("com.apple.systempreferences"),
        Some(Place::Tile)
    );
    // Floating it from the HUD rewrites the tile rule rather than adding a second
    // rule the first-match tile rule would shadow.
    doc.set_app_place("com.apple.systempreferences", Some(Place::Float));
    assert_eq!(doc.rules().len(), 1);
    assert_eq!(doc.rules()[0].place, Place::Float);
    doc.place(0, Place::Tile);
    assert!(doc.source().contains("action = \"tile\""));
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
}

#[test]
fn set_app_place_updates_bundle_rule_without_touching_title_rules() {
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.app_place("com.brave.Browser"), None);
    doc.set_app_place("com.brave.Browser", Some(Place::Workspace(ws("1"))));
    assert_eq!(
        doc.app_place("com.brave.Browser"),
        Some(Place::Workspace(ws("1")))
    );
    doc.set_app_place("com.brave.Browser", Some(Place::Float));
    assert_eq!(doc.app_place("com.brave.Browser"), Some(Place::Float));
    doc.set_app_place("com.brave.Browser", None);
    assert_eq!(doc.app_place("com.brave.Browser"), None);
    // Title-specific rule on com.brave.Browser stays intact.
    assert!(doc.rules().iter().any(|rule| {
        rule.bundle_id.as_deref() == Some("com.brave.Browser")
            && rule.title.as_deref() == Some("OpenCode Browser agents - Brave")
    }));
}

#[test]
fn hud_setting_round_trips_and_cleans_up_default_table() {
    let mut doc = Doc::parse(SOURCE);
    assert!(doc.hud());
    doc.set_hud(false);
    assert!(!doc.hud());
    let disabled = doc.source();
    assert!(!spaceman::config::Config::parse(&disabled).unwrap().hud());
    assert!(disabled.contains("# OpenCode Browser's agent window."));

    doc.set_hud(true);
    assert!(doc.hud());
    let enabled = doc.source();
    assert!(spaceman::config::Config::parse(&enabled).unwrap().hud());
    assert!(!enabled.contains("[settings]"));
}

#[test]
fn hud_style_round_trips_and_leaves_the_default_out() {
    use spaceman::config::{Config, HudStyle};
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.hud_style(), HudStyle::Icons);
    doc.set_hud_style(HudStyle::Layouts);
    assert_eq!(doc.hud_style(), HudStyle::Layouts);
    let layouts = doc.source();
    assert_eq!(
        Config::parse(&layouts).unwrap().hud_style(),
        HudStyle::Layouts
    );
    assert!(layouts.contains("hud_style = \"layouts\""));

    doc.set_hud(false);
    doc.set_hud_style(HudStyle::Icons);
    let icons = doc.source();
    assert!(!icons.contains("hud_style"));
    assert!(!Config::parse(&icons).unwrap().hud());
    doc.set_hud(true);
    assert!(!doc.source().contains("[settings]"));
}

#[test]
fn hud_position_round_trips_and_leaves_bottom_out() {
    use spaceman::config::{Config, HudPosition, HudStyle};
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.hud_position(), HudPosition::Bottom);
    doc.set_hud_position(HudPosition::Top);
    assert_eq!(doc.hud_position(), HudPosition::Top);
    let top = doc.source();
    assert!(top.contains("# OpenCode Browser's agent window."));
    assert!(top.contains("hud_position = \"top\""));
    assert_eq!(
        Config::parse(&top).unwrap().hud_position(),
        HudPosition::Top
    );

    doc.set_hud(false);
    doc.set_hud_style(HudStyle::Layouts);
    doc.set_hud_position(HudPosition::Bottom);
    let bottom = doc.source();
    assert!(!bottom.contains("hud_position"), "{bottom}");
    assert!(bottom.contains("hud_style = \"layouts\""), "{bottom}");
    assert_eq!(
        Config::parse(&bottom).unwrap().hud_position(),
        HudPosition::Bottom
    );

    doc.set_hud(true);
    doc.set_hud_style(HudStyle::Icons);
    assert!(!doc.source().contains("[settings]"));
}

#[test]
fn update_channel_round_trips_and_leaves_stable_out() {
    use spaceman::config::{Config, UpdateChannel};
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.update_channel(), UpdateChannel::Stable);
    doc.set_update_channel(UpdateChannel::Dev);
    assert_eq!(doc.update_channel(), UpdateChannel::Dev);
    let dev = doc.source();
    assert!(dev.contains("update_channel = \"dev\""));
    assert_eq!(
        Config::parse(&dev).unwrap().update_channel(),
        UpdateChannel::Dev
    );
    doc.set_update_channel(UpdateChannel::Stable);
    assert!(!doc.source().contains("[settings]"));
}

#[test]
fn mouse_follows_focus_round_trips_preserving_comments_and_leaves_off_out() {
    use spaceman::config::{Config, MouseFollowsFocus};
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.mouse_follows_focus(), MouseFollowsFocus::Off);
    doc.set_mouse_follows_focus(MouseFollowsFocus::Display);
    assert_eq!(doc.mouse_follows_focus(), MouseFollowsFocus::Display);
    let display = doc.source();
    assert!(display.contains("# OpenCode Browser's agent window."));
    assert!(display.contains("mouse_follows_focus = \"display\""));
    assert_eq!(
        Config::parse(&display).unwrap().mouse_follows_focus(),
        MouseFollowsFocus::Display
    );

    doc.set_mouse_follows_focus(MouseFollowsFocus::Window);
    assert_eq!(doc.mouse_follows_focus(), MouseFollowsFocus::Window);
    let window = doc.source();
    assert!(window.contains("mouse_follows_focus = \"window\""));
    assert_eq!(
        Config::parse(&window).unwrap().mouse_follows_focus(),
        MouseFollowsFocus::Window
    );

    doc.set_mouse_follows_focus(MouseFollowsFocus::Off);
    assert_eq!(doc.mouse_follows_focus(), MouseFollowsFocus::Off);
    assert!(!doc.source().contains("[settings]"));
    assert!(doc.source().contains("# OpenCode Browser's agent window."));
}

#[test]
fn spacing_round_trips_and_leaves_the_file_as_it_was() {
    use spaceman::{config::Config, spacing::Spacing};
    let mut doc = Doc::parse(SOURCE);
    assert_eq!(doc.spacing(), Spacing::NONE);
    let spacing = Spacing {
        inner: 8,
        single_window_max_width: 1680,
        ..Spacing::NONE.with_edges(12)
    };
    doc.set_spacing(spacing);
    assert_eq!(doc.spacing(), spacing);
    let saved = doc.source();
    assert_eq!(Config::parse(&saved).unwrap().spacing(), spacing);
    assert!(saved.contains("# OpenCode Browser's agent window."));
    assert!(saved.contains("[settings.gaps]\ninner = 8\n"), "{saved}");
    assert!(saved.contains("single_window_max_width = 1680"), "{saved}");
    assert_eq!(Doc::parse(&saved).spacing(), spacing);

    doc.set_spacing(Spacing { top: 30, ..spacing });
    assert_eq!(Config::parse(&doc.source()).unwrap().spacing().top, 30);
    assert_eq!(Config::parse(&doc.source()).unwrap().spacing().left, 12);

    doc.set_spacing(Spacing::NONE);
    assert_eq!(doc.source(), SOURCE);
}

#[test]
fn spacing_lands_beside_existing_settings_and_keeps_their_comments() {
    use spaceman::{config::Config, spacing::Spacing};
    let source = format!(
        "[settings]\n# Quiet.\nhud = false\n\n{}",
        &SOURCE[SOURCE.find("[[rules]]").unwrap()..]
    );
    let source = format!("version = 1\n{source}");
    let mut doc = Doc::parse(&source);
    doc.set_spacing(Spacing {
        inner: 6,
        left: 40,
        ..Spacing::NONE
    });
    let saved = doc.source();
    let config = Config::parse(&saved).unwrap();
    assert!(!config.hud());
    assert_eq!((config.spacing().inner, config.spacing().left), (6, 40));
    assert!(saved.contains("# Quiet.\nhud = false"), "{saved}");
    assert!(
        saved.find("[settings.gaps]").unwrap() < saved.find("[[rules]]").unwrap(),
        "gaps sit with their settings:\n{saved}"
    );
    doc.set_spacing(Spacing::NONE);
    assert_eq!(doc.source(), source);
}

#[test]
fn spacing_ignores_values_the_engine_would_refuse() {
    let doc = Doc::parse("version = 1\n[settings.gaps]\ninner = 999\ntop = 9\n");
    assert!(doc.error.is_some());
    assert_eq!(doc.spacing().inner, 0);
    assert_eq!(doc.spacing().top, 9);
}

#[test]
fn inline_rules_array_reads_adds_moves_and_removes_without_losing_entries() {
    let variants = [
        concat!(
            "version = 1\n",
            "rules = [\n",
            "  { bundle_id = \"com.example.First\", action = \"float\" },\n",
            "  { bundle_id = \"com.example.Second\", action = \"route\", workspace = \"M\" },\n",
            "]\n",
        ),
        concat!(
            "# SpaceFred configuration.\n",
            "version = 1\n",
            "\n",
            "rules = [\n",
            "  # Keep this comment.\n",
            "  { bundle_id = \"com.example.First\", action = \"float\" },\n",
            "  { bundle_id = \"com.example.Second\", action = \"route\", workspace = \"M\" },\n",
            "]\n",
        ),
        "version = 1\nrules = [{ bundle_id = \"com.example.First\", action = \"float\" }, { bundle_id = \"com.example.Second\", action = \"route\", workspace = \"M\" }]\n",
    ];

    for source in variants {
        let mut doc = Doc::parse(source);
        assert_eq!(doc.error, None, "source:\n{source}");
        let initial = doc.rules();
        assert_eq!(initial.len(), 2, "source:\n{source}");
        assert_eq!(initial[0].bundle_id.as_deref(), Some("com.example.First"));
        assert_eq!(initial[0].place, Place::Float);
        assert_eq!(initial[1].bundle_id.as_deref(), Some("com.example.Second"));
        assert_eq!(initial[1].place, Place::Workspace(ws("M")));
        assert_eq!(doc.named_workspaces(), vec![ws("M")]);

        // Adding a third app keeps both existing inline rules and produces valid TOML.
        doc.add("com.example.Third", Place::Float);
        let after_add = doc.source();
        assert!(
            spaceman::config::Config::parse(&after_add).is_ok(),
            "invalid TOML after add:\n{after_add}"
        );
        let rules = Doc::parse(&after_add).rules();
        assert_eq!(rules.len(), 3, "after add:\n{after_add}");
        assert_eq!(rules[0].bundle_id.as_deref(), Some("com.example.First"));
        assert_eq!(rules[1].bundle_id.as_deref(), Some("com.example.Second"));
        assert_eq!(rules[2].bundle_id.as_deref(), Some("com.example.Third"));
        assert_eq!(rules[2].place, Place::Float);

        // Moving rules updates action/workspace in place without losing the other rules.
        doc.place(0, Place::Workspace(ws("3")));
        doc.place(1, Place::Float);
        let after_move = doc.source();
        assert!(
            spaceman::config::Config::parse(&after_move).is_ok(),
            "invalid TOML after move:\n{after_move}"
        );
        let moved = Doc::parse(&after_move).rules();
        assert_eq!(moved.len(), 3);
        assert_eq!(moved[0].place, Place::Workspace(ws("3")));
        assert_eq!(moved[1].place, Place::Float);
        assert_eq!(moved[2].place, Place::Float);

        // Removing every rule empties the key cleanly.
        doc.remove(1);
        assert_eq!(doc.rules().len(), 2);
        assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
        doc.remove(1);
        doc.remove(0);
        let empty = doc.source();
        assert!(doc.rules().is_empty());
        assert!(!empty.contains("rules"), "rules key should drop:\n{empty}");
        assert!(spaceman::config::Config::parse(&empty).is_ok());
    }
}

#[test]
fn empty_inline_rules_array_supports_adding_an_app() {
    let mut doc = Doc::parse("version = 1\nrules = []\n");
    assert_eq!(doc.error, None);
    assert!(doc.rules().is_empty());
    doc.add("com.example.Only", Place::Workspace(ws("2")));
    let saved = doc.source();
    assert!(
        spaceman::config::Config::parse(&saved).is_ok(),
        "invalid TOML:\n{saved}"
    );
    let rules = Doc::parse(&saved).rules();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].bundle_id.as_deref(), Some("com.example.Only"));
    assert_eq!(rules[0].place, Place::Workspace(ws("2")));
}

#[test]
fn inline_workspaces_array_reads_updates_adds_and_clears_assignments() {
    let variants = [
        "version = 1\nworkspaces = [{ workspace = 9, monitor = \"main\" }]\n",
        concat!(
            "# SpaceFred configuration.\n",
            "version = 1\n",
            "\n",
            "workspaces = [\n",
            "  # Keep workspace 9 on main.\n",
            "  { workspace = 9, monitor = \"main\" },\n",
            "]\n",
        ),
    ];

    for source in variants {
        let mut doc = Doc::parse(source);
        assert_eq!(doc.error, None, "source:\n{source}");
        assert_eq!(doc.monitor(ws("9")).as_deref(), Some("main"));
        assert_eq!(doc.monitor(ws("2")), None);

        // Assigning workspace 2 keeps workspace 9 and writes valid TOML.
        doc.set_monitor(ws("2"), Some("secondary"));
        let after_add = doc.source();
        assert!(
            spaceman::config::Config::parse(&after_add).is_ok(),
            "invalid TOML after adding workspace:\n{after_add}"
        );
        let reloaded = Doc::parse(&after_add);
        assert_eq!(reloaded.monitor(ws("9")).as_deref(), Some("main"));
        assert_eq!(reloaded.monitor(ws("2")).as_deref(), Some("secondary"));

        // Updating an existing entry and declaring a named workspace both round-trip.
        doc.set_monitor(ws("9"), Some("Studio Display"));
        doc.set_monitor(ws("D"), Some("secondary"));
        let after_update = doc.source();
        assert!(
            spaceman::config::Config::parse(&after_update).is_ok(),
            "invalid TOML after update:\n{after_update}"
        );
        let reloaded = Doc::parse(&after_update);
        assert_eq!(reloaded.monitor(ws("9")).as_deref(), Some("Studio Display"));
        assert_eq!(reloaded.monitor(ws("D")).as_deref(), Some("secondary"));
        assert_eq!(reloaded.named_workspaces(), vec![ws("D")]);

        // Clearing numbered overrides removes them, while solely declared named
        // workspace D stays enabled on its default display ("main").
        doc.set_monitor(ws("2"), None);
        doc.set_monitor(ws("9"), None);
        doc.set_monitor(ws("D"), None);
        assert_eq!(doc.monitor(ws("9")), None);
        assert_eq!(doc.monitor(ws("D")).as_deref(), Some("main"));
        assert_eq!(doc.named_workspaces(), vec![ws("D")]);
        assert!(spaceman::config::Config::parse(&doc.source()).is_ok());

        // Once a route rule references D, clearing drops the now-redundant entry cleanly.
        doc.add("com.example.App", Place::Workspace(ws("D")));
        doc.set_monitor(ws("D"), None);
        let empty = doc.source();
        assert_eq!(doc.monitor(ws("D")), None);
        assert!(
            !empty.contains("workspaces"),
            "workspaces key should drop:\n{empty}"
        );
        assert!(spaceman::config::Config::parse(&empty).is_ok());
    }
}

#[test]
fn choosing_main_in_settings_retains_solely_declared_named_workspace() {
    let d = ws("D");
    for source in [
        "version = 1\n[[workspaces]]\nworkspace = \"D\"\nmonitor = \"secondary\"\n",
        "version = 1\nworkspaces = [{ workspace = \"D\", monitor = \"secondary\" }]\n",
    ] {
        let mut doc = Doc::parse(source);
        assert_eq!(doc.error, None, "{source}");
        assert_eq!(doc.monitor(d).as_deref(), Some("secondary"));

        // Choosing Main in Settings passes `None` to `set_monitor`.
        doc.set_monitor(d, None);
        let saved = doc.source();
        let config = spaceman::config::Config::parse(&saved)
            .unwrap_or_else(|err| panic!("invalid TOML ({err}):\n{saved}"));
        let mut workspaces = spaceman::Workspaces::default();
        config.configure_workspaces(&mut workspaces);
        assert!(
            workspaces.is_enabled(d),
            "named workspace D must stay enabled:\n{saved}"
        );
        assert_eq!(
            workspaces.assignment(d),
            &spaceman::DisplaySelector::Main,
            "{saved}"
        );
        let reloaded = Doc::parse(&saved);
        assert!(
            reloaded
                .workspaces_with_referenced(WorkspaceId::numbered())
                .contains(&d),
            "Settings row for D must remain visible:\n{saved}"
        );
        assert_eq!(reloaded.monitor(d).as_deref(), Some("main"));

        // Clearing an unconfigured named workspace does not declare it.
        doc.set_monitor(ws("Z"), None);
        assert!(!doc.named_workspaces().contains(&ws("Z")));
    }

    // Control: when a route rule also references D, choosing Main removes the redundant entry
    // while keeping D enabled through the route rule.
    let mut routed = Doc::parse(concat!(
        "version = 1\n",
        "[[workspaces]]\n",
        "workspace = \"D\"\n",
        "monitor = \"secondary\"\n",
        "[[rules]]\n",
        "title = \"Synthetic\"\n",
        "action = \"route\"\n",
        "workspace = \"D\"\n",
    ));
    routed.set_monitor(d, None);
    let saved = routed.source();
    assert!(!saved.contains("[[workspaces]]"), "{saved}");
    let config = spaceman::config::Config::parse(&saved).unwrap();
    let mut workspaces = spaceman::Workspaces::default();
    config.configure_workspaces(&mut workspaces);
    assert!(workspaces.is_enabled(d));
    assert!(
        Doc::parse(&saved)
            .workspaces_with_referenced(WorkspaceId::numbered())
            .contains(&d)
    );
}

#[test]
fn workspace_launch_round_trips_and_coexists_with_monitor_in_tables_and_inline_arrays() {
    for source in [
        "version = 1\n",
        "version = 1\nworkspaces = [{ workspace = 9, monitor = \"main\" }]\n",
    ] {
        let mut doc = Doc::parse(source);
        doc.set_launch(ws("2"), Some("com.tinyspeck.slackmacgap"));
        doc.set_launch(ws("M"), Some("com.apple.Music"));
        let saved = doc.source();
        let parsed = spaceman::config::Config::parse(&saved)
            .unwrap_or_else(|err| panic!("invalid TOML ({err}):\n{saved}"));
        assert_eq!(
            parsed.workspace_launch(ws("2")),
            Some("com.tinyspeck.slackmacgap")
        );
        assert_eq!(parsed.workspace_launch(ws("M")), Some("com.apple.Music"));
        assert!(doc.named_workspaces().contains(&ws("M")));

        // Setting and clearing monitor on workspace 2 preserves launch.
        doc.set_monitor(ws("2"), Some("secondary"));
        doc.set_monitor(ws("2"), None);
        assert_eq!(
            doc.launch(ws("2")).as_deref(),
            Some("com.tinyspeck.slackmacgap")
        );
        assert_eq!(doc.monitor(ws("2")), None);

        // Clearing launch on M keeps solely declared M enabled on main.
        doc.set_launch(ws("M"), None);
        assert_eq!(doc.launch(ws("M")), None);
        assert_eq!(doc.monitor(ws("M")).as_deref(), Some("main"));
        assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
    }
}

#[test]
fn keep_named_on_main_preserves_monitor_comments_in_tables_and_inline_arrays() {
    let table_src = concat!(
        "version = 1\n\n",
        "[[workspaces]]\n",
        "workspace = \"D\"\n",
        "# Docked display note.\n",
        "monitor = \"secondary\" # trailing monitor note\n",
    );
    let mut doc = Doc::parse(table_src);
    doc.set_monitor(ws("D"), None);
    let saved = doc.source();
    assert_eq!(doc.monitor(ws("D")).as_deref(), Some("main"));
    assert!(saved.contains("# Docked display note."), "{saved}");
    assert!(saved.contains("# trailing monitor note"), "{saved}");
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");

    let inline_src = concat!(
        "version = 1\n",
        "workspaces = [\n",
        "  # Keep D enabled.\n",
        "  { workspace = \"D\", monitor = \"secondary\" },\n",
        "]\n",
    );
    let mut inline_doc = Doc::parse(inline_src);
    inline_doc.set_monitor(ws("D"), None);
    let inline_saved = inline_doc.source();
    assert_eq!(inline_doc.monitor(ws("D")).as_deref(), Some("main"));
    assert!(inline_saved.contains("# Keep D enabled."), "{inline_saved}");
    assert!(
        spaceman::config::Config::parse(&inline_saved).is_ok(),
        "{inline_saved}"
    );
}

#[test]
fn dotted_and_inline_subtable_edits_keep_detached_comments_in_section_order() {
    // 1. Dotted bindings under [shortcuts] with [labs] above and [settings] below:
    // clearing the binding must keep "# Custom bindings" after [shortcuts] (onto [settings]),
    // never teleporting it above [labs].
    let dotted_shortcuts = concat!(
        "version = 1\n\n",
        "[labs]\n",
        "activity = true\n\n",
        "[shortcuts]\n",
        "modifier = \"control\"\n\n",
        "# Custom bindings\n\n",
        "bindings.\"alt+b\" = \"balance\"\n\n",
        "[settings]\n",
        "hud = false\n",
    );
    let mut doc = Doc::parse(dotted_shortcuts);
    doc.set_shortcut("balance", None, None);
    let saved = doc.source();
    let labs_pos = saved.find("[labs]").unwrap();
    let shortcuts_pos = saved.find("[shortcuts]").unwrap();
    let note_pos = saved.find("# Custom bindings").unwrap();
    let settings_pos = saved.find("[settings]").unwrap();
    assert!(
        labs_pos < shortcuts_pos && shortcuts_pos < note_pos && note_pos < settings_pos,
        "detached shortcut comment teleported out of order:\n{saved}"
    );
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");

    // 2. Inline subtable inside [settings] with a detached heading above it:
    // clearing spacing removes gaps = { inner = 6 } while keeping "# Gap notes" before [shortcuts].
    let inline_gaps = concat!(
        "version = 1\n\n",
        "[settings]\n",
        "hud = false\n\n",
        "# Gap notes\n\n",
        "gaps = { inner = 6 }\n\n",
        "[shortcuts]\n",
        "modifier = \"control\"\n",
    );
    let mut doc = Doc::parse(inline_gaps);
    doc.set_spacing(spaceman::spacing::Spacing::default());
    let saved = doc.source();
    let settings_pos = saved.find("[settings]").unwrap();
    let note_pos = saved.find("# Gap notes").unwrap();
    let shortcuts_pos = saved.find("[shortcuts]").unwrap();
    assert!(
        settings_pos < note_pos && note_pos < shortcuts_pos,
        "inline subtable comment was lost or misplaced:\n{saved}"
    );
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");

    // 3. Root dotted key settings.gaps.inner = 6 before [shortcuts]:
    // clearing spacing keeps "# Root gap note" above [shortcuts], not at EOF.
    let root_dotted = concat!(
        "version = 1\n\n",
        "# Root gap note\n\n",
        "settings.gaps.inner = 6\n\n",
        "[shortcuts]\n",
        "modifier = \"control\"\n",
    );
    let mut doc = Doc::parse(root_dotted);
    doc.set_spacing(spaceman::spacing::Spacing::default());
    let saved = doc.source();
    let note_pos = saved.find("# Root gap note").unwrap();
    let shortcuts_pos = saved.find("[shortcuts]").unwrap();
    assert!(
        note_pos < shortcuts_pos,
        "root dotted comment teleported past [shortcuts]:\n{saved}"
    );
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");

    // 4. Inline bindings inside [shortcuts] that stays non-empty after set_shortcut:
    // promoting the inline table must emit valid TOML and keep "# Custom bindings" above it.
    let inline_bindings_non_empty = concat!(
        "version = 1\n\n",
        "[shortcuts]\n",
        "modifier = \"control\"\n\n",
        "# Custom bindings\n\n",
        "bindings = { \"alt+b\" = \"balance\", \"alt+x\" = \"float\" }\n\n",
        "[settings]\n",
        "hud = false\n",
    );
    let mut doc = Doc::parse(inline_bindings_non_empty);
    doc.set_shortcut("balance", None, None);
    let saved = doc.source();
    assert!(
        spaceman::config::Config::parse(&saved).is_ok(),
        "promoted inline bindings emitted invalid TOML:\n{saved}"
    );
    assert!(
        saved.find("[shortcuts]") < saved.find("# Custom bindings")
            && saved.find("# Custom bindings") < saved.find("[shortcuts.bindings]")
            && saved.find("[shortcuts.bindings]") < saved.find("[settings]"),
        "promoted inline bindings misplaced comment:\n{saved}"
    );

    // 5. Inline bindings inside [shortcuts] that becomes empty after set_shortcut:
    // detached "# Custom bindings" must survive between [shortcuts] and [settings].
    let inline_bindings_empty = concat!(
        "version = 1\n\n",
        "[labs]\n",
        "activity = true\n\n",
        "[shortcuts]\n",
        "modifier = \"control\"\n\n",
        "# Custom bindings\n\n",
        "bindings = { \"alt+b\" = \"balance\" }\n\n",
        "[settings]\n",
        "hud = false\n",
    );
    let mut doc = Doc::parse(inline_bindings_empty);
    doc.set_shortcut("balance", None, None);
    let saved = doc.source();
    assert!(spaceman::config::Config::parse(&saved).is_ok(), "{saved}");
    assert!(
        saved.find("[labs]") < saved.find("[shortcuts]")
            && saved.find("[shortcuts]") < saved.find("# Custom bindings")
            && saved.find("# Custom bindings") < saved.find("[settings]"),
        "emptied inline bindings lost or teleported comment:\n{saved}"
    );

    // 6. Root inline shortcuts = { modifier = "control" } kept non-empty and emptied:
    let root_inline_shortcuts = concat!(
        "version = 1\n\n",
        "# Shortcut section\n\n",
        "shortcuts = { modifier = \"control\" }\n\n",
        "[settings]\n",
        "hud = false\n",
    );
    let mut doc_non_empty = Doc::parse(root_inline_shortcuts);
    doc_non_empty.set_shortcut(
        "balance",
        None,
        Some(spaceman::shortcuts::parse_chord("alt+b").unwrap()),
    );
    let saved_non_empty = doc_non_empty.source();
    assert!(
        spaceman::config::Config::parse(&saved_non_empty).is_ok(),
        "promoted root inline shortcuts emitted invalid TOML:\n{saved_non_empty}"
    );
    assert!(
        saved_non_empty.find("# Shortcut section") < saved_non_empty.find("[shortcuts]")
            && saved_non_empty.find("[shortcuts]") < saved_non_empty.find("[settings]"),
        "promoted root inline shortcuts misplaced comment:\n{saved_non_empty}"
    );

    let mut doc_empty = Doc::parse(root_inline_shortcuts);
    doc_empty.set_shortcut_modifier(spaceman::shortcuts::Modifiers::OPTION);
    let saved_empty = doc_empty.source();
    assert!(
        spaceman::config::Config::parse(&saved_empty).is_ok(),
        "{saved_empty}"
    );
    assert!(
        saved_empty.find("# Shortcut section") < saved_empty.find("[settings]"),
        "emptied root inline shortcuts lost or teleported comment:\n{saved_empty}"
    );
}

#[test]
fn multi_app_workspace_launch_survives_monitor_edits_in_settings_doc() {
    let source = concat!(
        "version = 1\n\n",
        "[[workspaces]]\n",
        "workspace = 3\n",
        "monitor = \"secondary\"\n",
        "launch = [\"com.mitchellh.ghostty\", \"com.apple.Notes\"]\n",
    );
    let mut doc = Doc::parse(source);
    assert_eq!(
        doc.launches(ws("3")),
        vec![
            "com.mitchellh.ghostty".to_owned(),
            "com.apple.Notes".to_owned()
        ]
    );
    doc.set_monitor(ws("3"), None);
    assert_eq!(doc.monitor(ws("3")), None);
    assert_eq!(
        doc.launches(ws("3")),
        vec![
            "com.mitchellh.ghostty".to_owned(),
            "com.apple.Notes".to_owned()
        ]
    );
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());

    // Dropping back to one app serializes as a plain TOML string; adding a second writes an array.
    doc.set_launches(ws("3"), &["com.apple.Notes".to_owned()]);
    assert!(
        doc.source().contains(r#"launch = "com.apple.Notes""#),
        "{}",
        doc.source()
    );
    doc.set_launches(
        ws("3"),
        &["com.apple.Notes".to_owned(), "com.brave.Browser".to_owned()],
    );
    assert_eq!(
        doc.launches(ws("3")),
        vec!["com.apple.Notes".to_owned(), "com.brave.Browser".to_owned()]
    );
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
    doc.set_launches(ws("3"), &[]);
    assert!(doc.launches(ws("3")).is_empty());
    assert!(spaceman::config::Config::parse(&doc.source()).is_ok());
}
