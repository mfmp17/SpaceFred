use super::*;
use displays::{FOURTH_FIXTURE_ID, choices, fixture_long_name, index_of};

#[test]
fn workspace_monitor_defaults_split_main_and_secondary() {
    let doc = Doc::parse("version = 1\n");
    for number in 1..=5 {
        let ws = WorkspaceId::new(number).unwrap();
        assert_eq!(default_monitor(ws), MAIN);
        assert_eq!(effective_monitor(&doc, ws), MAIN);
    }
    for number in 6..=10 {
        let ws = WorkspaceId::new(number).unwrap();
        assert_eq!(default_monitor(ws), SECONDARY);
        assert_eq!(effective_monitor(&doc, ws), SECONDARY);
    }
    let named = WorkspaceId::named('M').unwrap();
    assert_eq!(default_monitor(named), MAIN);
    assert_eq!(effective_monitor(&doc, named), MAIN);

    let mut overridden = doc;
    overridden.set_monitor(WorkspaceId::new(2).unwrap(), Some(SECONDARY));
    overridden.set_monitor(WorkspaceId::new(7).unwrap(), Some(MAIN));
    assert_eq!(
        effective_monitor(&overridden, WorkspaceId::new(2).unwrap()),
        SECONDARY
    );
    assert_eq!(
        effective_monitor(&overridden, WorkspaceId::new(7).unwrap()),
        MAIN
    );
}

#[test]
fn two_displays_keep_the_crisp_main_and_secondary_picker() {
    let choices = choices(&fixture_pair());
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.selector.as_str())
            .collect::<Vec<_>>(),
        [MAIN, SECONDARY]
    );
    assert_eq!(
        picker(&choices, MAIN).0,
        ["Main".to_owned(), "Secondary".to_owned()]
    );
    assert_eq!(picker(&choices, SECONDARY).1, 1);
    assert_eq!(
        choices[0].caption,
        "Built-in Retina Display · Default for 1–5"
    );
    assert_eq!(choices[1].caption, "Studio Display · Default for 6–10");
}

#[test]
fn three_displays_offer_every_display_and_pick_the_third_by_uuid() {
    let choices = choices(&fixture_three());
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.selector.as_str())
            .collect::<Vec<_>>(),
        [MAIN, SECONDARY, THIRD_FIXTURE_ID]
    );
    assert_eq!(
        picker(&choices, THIRD_FIXTURE_ID).0,
        [
            "Main".to_owned(),
            "Studio Display 1".to_owned(),
            "Studio Display 2".to_owned()
        ]
    );
    assert_eq!(picker(&choices, THIRD_FIXTURE_ID).1, 2);
    assert_eq!(choices[1].title, "Studio Display 1");
    assert_eq!(choices[1].caption, "Secondary · Default for 6–10");
    assert_eq!(choices[2].title, "Studio Display 2");
    assert_eq!(choices[2].caption, "Display 3");

    let mut doc = Doc::parse("version = 1\n");
    let chosen = choose(&choices, 2, WorkspaceId::new(9).unwrap());
    doc.set_monitor(WorkspaceId::new(9).unwrap(), chosen.as_deref());
    assert_eq!(
        doc.monitor(WorkspaceId::new(9).unwrap()).as_deref(),
        Some(THIRD_FIXTURE_ID)
    );
    let saved = effective_monitor(&doc, WorkspaceId::new(9).unwrap());
    assert_eq!(saved, THIRD_FIXTURE_ID);
    assert_eq!(index_of(&choices, &saved), Some(2));
    assert_eq!(picker(&choices, &saved).0[2], "Studio Display 2");
}

#[test]
fn four_displays_number_the_picker_and_keep_names_in_the_headings() {
    let choices = choices(&fixture_quad());
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.label.as_str())
            .collect::<Vec<_>>(),
        ["Main", "Display 2", "Display 3", "Display 4"]
    );
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.title.as_str())
            .collect::<Vec<_>>(),
        [
            "Main display",
            "Studio Display 1",
            "Studio Display 2",
            "LG UltraFine 5K"
        ]
    );
    assert_eq!(
        choose(&choices, 3, WorkspaceId::new(9).unwrap()).as_deref(),
        Some(FOURTH_FIXTURE_ID)
    );
    assert_eq!(
        row_description(&choices, WorkspaceId::new(9).unwrap(), MAIN).as_deref(),
        Some("Default: Studio Display 1")
    );
}

#[test]
fn a_saved_uuid_for_the_main_display_resolves_to_main() {
    let choices = choices(&fixture_pair());
    let main_id = choices[0].id.clone().unwrap();
    assert_eq!(index_of(&choices, &main_id), Some(0));
    let secondary_id = choices[1].id.clone().unwrap();
    assert_eq!(index_of(&choices, &secondary_id), Some(1));
}

#[test]
fn unplugged_display_keeps_its_assignment_and_offers_not_connected() {
    let choices = choices(&fixture_pair());
    let saved = THIRD_FIXTURE_ID;
    assert_eq!(index_of(&choices, saved), None);
    let (labels, selected) = picker(&choices, saved);
    assert_eq!(selected, choices.len());
    assert_eq!(labels.last().map(String::as_str), Some(UNPLUGGED));

    let mut doc = Doc::parse("version = 1\n");
    doc.set_monitor(WorkspaceId::new(7).unwrap(), Some(saved));
    assert_eq!(
        effective_monitor(&doc, WorkspaceId::new(7).unwrap()),
        saved,
        "rendering keeps the config.toml entry"
    );
}

#[test]
fn a_workspace_saved_by_the_secondary_displays_uuid_needs_no_default_note() {
    let displays = fixture_three();
    let choices = choices(&displays);
    let six = WorkspaceId::new(6).unwrap();
    let nine = WorkspaceId::new(9).unwrap();
    let mut doc = Doc::parse("version = 1\n");
    doc.set_monitor(six, Some(displays[1].id.as_str()));
    doc.set_monitor(nine, Some(THIRD_FIXTURE_ID));

    let saved = effective_monitor(&doc, six);
    let (labels, selected) = picker(&choices, &saved);
    assert_eq!(selected, 1);
    assert_eq!(labels[selected], "Studio Display 1");
    assert_eq!(row_description(&choices, six, &saved), None);
    assert_eq!(
        sections(&doc, &choices, vec![six, nine])[1].workspaces,
        [six]
    );

    let saved = effective_monitor(&doc, nine);
    let (labels, selected) = picker(&choices, &saved);
    assert_eq!(labels[selected], "Studio Display 2");
    assert_eq!(
        row_description(&choices, nine, &saved).as_deref(),
        Some("Default: Studio Display 1")
    );
}

#[test]
fn a_two_display_secondary_uuid_is_still_just_secondary() {
    let displays = fixture_pair();
    let choices = choices(&displays);
    let seven = WorkspaceId::new(7).unwrap();
    let mut doc = Doc::parse("version = 1\n");
    doc.set_monitor(seven, Some(displays[1].id.as_str()));
    let saved = effective_monitor(&doc, seven);
    assert_eq!(
        picker(&choices, &saved),
        (vec!["Main".to_owned(), "Secondary".to_owned()], 1)
    );
    assert_eq!(row_description(&choices, seven, &saved), None);

    let two = WorkspaceId::new(2).unwrap();
    let mut doc = Doc::parse("version = 1\n");
    doc.set_monitor(two, Some(displays[0].id.as_str()));
    let saved = effective_monitor(&doc, two);
    assert_eq!(row_description(&choices, two, &saved), None);
    doc.set_monitor(two, Some(displays[1].id.as_str()));
    let saved = effective_monitor(&doc, two);
    assert_eq!(
        row_description(&choices, two, &saved).as_deref(),
        Some("Default: Main")
    );
}

#[test]
fn picking_a_built_in_default_clears_the_override() {
    let choices = choices(&fixture_three());
    let seven = WorkspaceId::new(7).unwrap();
    assert_eq!(choose(&choices, 0, seven).as_deref(), Some(MAIN));
    assert_eq!(choose(&choices, 1, seven), None);
    let three = WorkspaceId::new(3).unwrap();
    assert_eq!(choose(&choices, 0, three), None);
    assert_eq!(choose(&choices, 1, three).as_deref(), Some(SECONDARY));
    assert_eq!(choose(&choices, choices.len(), seven), None);
}

#[test]
fn secondary_is_offered_even_when_only_one_display_is_connected() {
    let single = vec![fixture_pair()[0].clone()];
    let choices = choices(&single);
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.selector.as_str())
            .collect::<Vec<_>>(),
        [MAIN, SECONDARY]
    );
    assert!(!choices[1].connected);
    assert_eq!(choices[1].caption, "Default for 6–10 · main when unplugged");
    assert_eq!(
        picker(&choices, SECONDARY).0,
        ["Main".to_owned(), "Secondary".to_owned()]
    );
}

#[test]
fn a_long_display_name_stays_in_its_heading_and_only_its_segment_is_numbered() {
    let displays = fixture_long_name();
    let choices = choices(&displays);
    let seen: Vec<(&str, &str, &str)> = choices
        .iter()
        .map(|choice| {
            (
                choice.title.as_str(),
                choice.label.as_str(),
                choice.caption.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("Main display", "Main", "Studio Display · Default for 1–5"),
            (
                "LG UltraFine 5K",
                "LG UltraFine 5K",
                "Secondary · Default for 6–10"
            ),
            ("Built-in Retina Display", "Display 3", "Display 3"),
        ]
    );
    let mut swapped = displays;
    swapped[1].name = "Built-in Retina Display".to_owned();
    swapped[2].name = "Studio Display".to_owned();
    swapped[0].name = "LG UltraFine 5K".to_owned();
    let choices = super::displays::choices(&swapped);
    assert_eq!(choices[1].title, "Built-in Retina Display");
    assert_eq!(choices[1].label, "Display 2");
    assert_eq!(choices[1].caption, "Display 2 · Default for 6–10");
    assert_eq!(choices[2].title, "Studio Display");
    assert_eq!(choices[2].label, "Studio Display");
    assert_eq!(
        row_description(&choices, WorkspaceId::new(9).unwrap(), MAIN).as_deref(),
        Some("Default: Built-in Retina Display")
    );
    assert_eq!(index_of(&choices, "Built-in Retina Display"), Some(1));
    assert_eq!(picker(&choices, THIRD_FIXTURE_ID).1, 2);
}

#[test]
fn two_long_names_that_macos_suffixed_keep_their_names_and_an_unnamed_display_its_position() {
    let mut displays = fixture_three();
    displays[1].name = "Studio Display (1)".to_owned();
    displays[2].name = "Studio Display (2)".to_owned();
    let suffixed = choices(&displays);
    assert_eq!(suffixed[1].title, "Studio Display (1)");
    assert_eq!(suffixed[2].title, "Studio Display (2)");
    assert_eq!(
        picker(&suffixed, MAIN).0,
        ["Main", "Display 2", "Display 3"].map(str::to_owned)
    );

    displays[2].name = String::new();
    let unnamed = choices(&displays);
    assert_eq!(unnamed[2].title, "Display 3");
    assert_eq!(unnamed[2].label, "Display 3");

    let quad = choices(&fixture_quad());
    assert_eq!(quad[1].caption, "Display 2 · Default for 6–10");
    assert_eq!(quad[3].title, "LG UltraFine 5K");
    assert_eq!(quad[3].label, "Display 4");
}

#[test]
fn workspace_10_names_the_keys_that_really_switch_to_it() {
    let shortcuts = |body: &str| Doc::parse(&format!("version = 1\n{body}")).shortcuts();
    let ten = WorkspaceId::new(10).unwrap();
    assert_eq!(row_title(&shortcuts(""), ten), "Workspace 10 (⌥0)");
    assert_eq!(
        row_title(&shortcuts("[shortcuts]\nmodifier = \"ctrl+alt\"\n"), ten),
        "Workspace 10 (⌃⌥0)"
    );
    assert_eq!(
        row_title(
            &shortcuts(
                "[shortcuts.bindings]\n\"alt+0\" = \"none\"\n\"cmd+alt+0\" = \"switch 10\"\n"
            ),
            ten
        ),
        "Workspace 10 (⌥⌘0)"
    );
    for body in [
        "[shortcuts.bindings]\n\"alt+0\" = \"none\"\n",
        "[shortcuts.bindings]\n\"alt+0\" = \"switch 1\"\n",
        "[shortcuts]\ndefaults = false\n[shortcuts.bindings]\n\"alt+1\" = \"switch 1\"\n",
    ] {
        assert_eq!(row_title(&shortcuts(body), ten), "Workspace 10", "{body}");
    }
    let base = shortcuts("[shortcuts]\nmodifier = \"ctrl+alt\"\n");
    assert_eq!(
        row_title(&base, WorkspaceId::new(9).unwrap()),
        "Workspace 9"
    );
    assert_eq!(
        row_title(&base, WorkspaceId::named('M').unwrap()),
        "Workspace M"
    );
}

fn choose(choices: &[Choice], index: usize, workspace: WorkspaceId) -> Option<String> {
    override_for(workspace, &choices.get(index)?.selector)
}

fn cards(doc: &Doc, displays: Vec<displays::ConnectedDisplay>) -> Vec<Section> {
    let choices = choices(&displays);
    sections(
        doc,
        &choices,
        doc.workspaces_with_referenced(WorkspaceId::numbered()),
    )
}

fn assigned(display: &str) -> Doc {
    let mut doc = Doc::parse("version = 1\n");
    doc.set_monitor(WorkspaceId::new(9).unwrap(), Some(display));
    doc
}

#[test]
fn every_connected_display_gets_its_own_card() {
    let sections = cards(&assigned(THIRD_FIXTURE_ID), fixture_three());
    let titles: Vec<&str> = sections
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Main display", "Studio Display 1", "Studio Display 2"]
    );
    assert_eq!(sections[0].workspaces.len(), 5);
    assert_eq!(sections[1].workspaces.len(), 4);
    assert_eq!(
        sections[2].workspaces,
        [WorkspaceId::new(9).unwrap()],
        "workspace 9 sits on the third display"
    );
    assert_eq!(sections[2].caption, "Display 3");
}

#[test]
fn an_unplugged_display_keeps_its_own_card_and_assignment() {
    let doc = assigned(THIRD_FIXTURE_ID);
    let sections = cards(&doc, fixture_pair());
    let titles: Vec<&str> = sections
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Main display", "Secondary display", "Disconnected displays"]
    );
    assert_eq!(sections[2].workspaces, [WorkspaceId::new(9).unwrap()]);
    assert_eq!(sections[2].caption, "Saved in config.toml");
    assert_eq!(
        doc.monitor(WorkspaceId::new(9).unwrap()).as_deref(),
        Some(THIRD_FIXTURE_ID),
        "the assignment survives rendering"
    );
}

#[test]
fn disconnected_workspace_6_to_10_names_main_as_fallback_and_restores_on_reconnect() {
    let seven = WorkspaceId::new(7).unwrap();
    let mut doc = Doc::parse("version = 1\n");
    doc.set_monitor(seven, Some(THIRD_FIXTURE_ID));

    let pair_choices = choices(&fixture_pair());
    let saved = effective_monitor(&doc, seven);
    let (_, selected) = picker(&pair_choices, &saved);
    assert_eq!(selected, pair_choices.len());
    assert_eq!(
        row_description(&pair_choices, seven, &saved).as_deref(),
        Some("Not connected · uses Main until it returns")
    );
    assert_eq!(doc.monitor(seven).as_deref(), Some(THIRD_FIXTURE_ID));

    let three_choices = choices(&fixture_three());
    let (_, reconnected) = picker(&three_choices, &saved);
    assert_eq!(reconnected, 2);
    assert_eq!(
        row_description(&three_choices, seven, &saved).as_deref(),
        Some("Default: Studio Display 1")
    );

    let default_doc = Doc::parse("version = 1\n");
    let default_effective = effective_monitor(&default_doc, seven);
    let (_, default_selected) = picker(&pair_choices, &default_effective);
    assert_eq!(default_selected, 1);
    assert_eq!(
        row_description(&pair_choices, seven, &default_effective),
        None
    );
}

#[test]
fn every_connected_display_has_a_card_by_default() {
    let doc = Doc::parse("version = 1\n");
    let titles =
        |displays| -> Vec<String> { cards(&doc, displays).into_iter().map(|s| s.title).collect() };
    let labels: Vec<String> = choices(&fixture_quad())
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert_eq!(
        titles(fixture_three()),
        ["Main display", "Studio Display 1", "Studio Display 2"]
    );
    assert_eq!(
        titles(fixture_quad()),
        [
            "Main display",
            "Studio Display 1",
            "Studio Display 2",
            "LG UltraFine 5K"
        ]
    );
    assert_eq!(labels, ["Main", "Display 2", "Display 3", "Display 4"]);

    let three_sections = cards(&doc, fixture_three());
    assert!(three_sections[2].workspaces.is_empty());
    assert_eq!(three_sections[2].caption, "Display 3");

    let nine = WorkspaceId::new(9).unwrap();
    let mut moved = Doc::parse("version = 1\n");
    moved.set_monitor(nine, Some(THIRD_FIXTURE_ID));
    assert_eq!(cards(&moved, fixture_three())[2].workspaces, [nine]);
    moved.set_monitor(nine, None);
    let after_move = cards(&moved, fixture_three());
    assert_eq!(
        after_move
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>(),
        ["Main display", "Studio Display 1", "Studio Display 2"]
    );
    assert!(after_move[2].workspaces.is_empty());

    assert_eq!(
        titles(fixture_pair()),
        ["Main display", "Secondary display"]
    );

    let mut ui = crate::playground::blank_fixture();
    ui.doc = doc;
    ui.displays = fixture_three();
    let p = crate::controls::Paint::new(true, 2.0);
    let mut layer = Vec::new();
    let _ = pane(&ui, p, &mut layer);
}

#[test]
fn a_name_two_extra_displays_share_resolves_where_the_engine_puts_it() {
    use spaceman::macos::{DisplayOutput, DisplayOutputs};
    use spaceman::{DisplaySelector, Rect};
    let display = |id: &str, name: &str, x, is_main| DisplayOutput {
        id: id.into(),
        name: name.into(),
        frame: Rect {
            x,
            y: 0,
            width: 1000,
            height: 800,
        },
        is_main,
    };
    let outputs = DisplayOutputs::new(vec![
        display("center-id", "Main Panel", 0, true),
        display("second-id", "Second Panel", 1000, false),
        display("right-id", "External Panel", 2000, false),
        display("left-id", "External Panel", -1000, false),
    ])
    .unwrap();
    let choices = choices(&displays::connected(&outputs));
    let nine = WorkspaceId::new(9).unwrap();
    for saved in [
        "right-id",
        "left-id",
        "External Panel",
        "Main Panel",
        "main",
    ] {
        let doc = Doc::parse(&format!(
            "version = 1\n[[workspaces]]\nworkspace = 9\nmonitor = '{saved}'\n"
        ));
        let monitor = effective_monitor(&doc, nine);
        let engine = &outputs.resolve(&DisplaySelector::parse(&monitor)).id;
        let (_, checked) = picker(&choices, &monitor);
        assert_eq!(choices[checked].id.as_ref(), Some(engine), "{saved}");
        let cards = sections(&doc, &choices, vec![nine]);
        let card = cards.iter().find(|card| card.workspaces.contains(&nine));
        assert_eq!(card.map(|card| &card.title), Some(&choices[checked].title));
    }
}

#[test]
fn launch_menu_lists_routed_apps_first_and_round_trips_config() {
    let mut ui = crate::playground::blank_fixture();
    crate::playground::reset_fixture(&mut ui, Pane::Workspaces);
    let two = WorkspaceId::TWO;
    ui.open_launch_menu(two);
    assert_eq!(ui.menu, Some(Menu::Launch(two)));
    let candidates = launch_candidates(&ui, two, &[]);
    assert_eq!(
        candidates.first().map(|(id, _)| id.as_str()),
        Some("com.tinyspeck.slackmacgap"),
        "apps already routed to workspace 2 come first"
    );

    ui.set_workspace_launch(two, Some("com.tinyspeck.slackmacgap"));
    assert_eq!(ui.menu, None);
    assert_eq!(
        ui.doc.launch(two).as_deref(),
        Some("com.tinyspeck.slackmacgap")
    );
    let parsed = spaceman::config::Config::parse(&ui.doc.source()).unwrap();
    assert_eq!(
        parsed.workspace_launch(two),
        Some("com.tinyspeck.slackmacgap")
    );

    // Setting and clearing monitor preserves launch, and clearing launch removes empty entry.
    ui.edit(|doc| doc.set_monitor(two, Some(SECONDARY)));
    assert_eq!(ui.doc.monitor(two).as_deref(), Some(SECONDARY));
    assert_eq!(
        ui.doc.launch(two).as_deref(),
        Some("com.tinyspeck.slackmacgap")
    );
    ui.edit(|doc| doc.set_monitor(two, None));
    assert_eq!(ui.doc.monitor(two), None);
    assert_eq!(
        ui.doc.launch(two).as_deref(),
        Some("com.tinyspeck.slackmacgap")
    );
    ui.toggle_workspace_launch(two, "com.apple.Notes");
    assert_eq!(
        ui.doc.launches(two),
        vec![
            "com.tinyspeck.slackmacgap".to_owned(),
            "com.apple.Notes".to_owned()
        ],
        "toggling a second app preserves the first"
    );
    ui.toggle_workspace_launch(two, "com.tinyspeck.slackmacgap");
    assert_eq!(
        ui.doc.launches(two),
        vec!["com.apple.Notes".to_owned()],
        "unchecking an app preserves remaining launches"
    );
    ui.set_workspace_launch(two, None);
    assert_eq!(ui.doc.launch(two), None);
}

#[test]
fn per_display_workspaces_toggle_round_trips_and_composes_with_launch_on_switch() {
    let mut ui = crate::playground::blank_fixture();
    crate::playground::reset_fixture(&mut ui, Pane::Workspaces);
    assert!(!ui.doc.per_display_workspaces());

    ui.edit(|doc| doc.set_per_display_workspaces(true));
    ui.set_workspace_launch(WorkspaceId::ONE, Some("com.brave.Browser"));
    assert!(ui.doc.per_display_workspaces());
    let saved = ui.doc.source();
    assert!(saved.contains("per_display_workspaces = true"), "{saved}");
    let parsed = spaceman::config::Config::parse(&saved).unwrap();
    assert!(parsed.per_display_workspaces());
    assert_eq!(
        parsed.workspace_launch(WorkspaceId::for_pool(1, 1).unwrap()),
        Some("com.brave.Browser"),
        "secondary display pool resolves canonical workspace launch"
    );

    // Renders cleanly in Rune with zero duplicate keys or panics.
    let rt = rune::Runtime::new(
        ui,
        crate::view::view,
        crate::controls::WINDOW.size,
        rune::Env::new(true, 2.0),
    );
    let mut run = rune::motion_gate::Run::new(rt, 120.0);
    run.step();
    assert!(
        run.rec
            .tracks
            .iter()
            .any(|track| track.path.contains("per-display-workspaces-list"))
    );

    run.rt.update_if(|ui, _| {
        ui.edit(|doc| doc.set_per_display_workspaces(false));
        true
    });
    run.step();
    run.rt.update_if(|ui, _| {
        assert!(!ui.doc.source().contains("per_display_workspaces"));
        false
    });
}
