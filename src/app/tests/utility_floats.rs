//! Built-in float defaults (Stickies), `title_contains` rules and pinned floats.

use super::*;

const STICKIES: &str = "com.apple.Stickies";
const SAFARI: &str = "com.apple.Safari";

fn sticky(id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 5,
            launched_at: 5,
        },
        window_id: id,
    }
}

fn note(x: i32) -> crate::Rect {
    crate::Rect {
        x,
        y: 100,
        width: 220,
        height: 180,
    }
}

fn stickies_backend(notes: &[(crate::PhysicalWindowId, crate::Rect)]) -> FakeBackend {
    FakeBackend {
        frames: notes.iter().cloned().collect(),
        observation: Some(observation_for_windows(STICKIES, &notes[0].0, notes)),
        ..FakeBackend::default()
    }
}

fn observe_notes(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    notes: &[(crate::PhysicalWindowId, crate::Rect)],
) {
    for (window, frame) in notes {
        runtime
            .backend
            .frames
            .entry(window.clone())
            .or_insert(*frame);
    }
    runtime.backend.observation = Some(observation_for_windows(STICKIES, &notes[0].0, notes));
}

fn active(runtime: &WorkspaceRuntime<FakeBackend>) -> Option<WorkspaceId> {
    runtime.workspaces.active_for(&DisplaySelector::Main)
}

#[test]
fn stickies_float_at_their_own_size_and_live_on_their_own_workspaces() {
    let first = sticky(1);
    let second = sticky(2);
    let mut runtime = runtime(stickies_backend(&[(first.clone(), note(600))]));
    let cancelled = AtomicBool::new(false);

    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&first), None);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&first),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.backend.frames[&first], note(600), "never stretched");

    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(runtime.parked.contains_key(&first));

    observe_notes(
        &mut runtime,
        &[(first.clone(), note(600)), (second.clone(), note(300))],
    );
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&second),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(runtime.backend.frames[&second], note(300));
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&first),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.parked.contains_key(&first));

    runtime
        .switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    assert!(!runtime.parked.contains_key(&first));
    assert_eq!(runtime.backend.frames[&first], note(600));
    assert!(runtime.parked.contains_key(&second));
}

#[test]
fn a_tile_rule_overrides_the_built_in_stickies_default() {
    let window = sticky(1);
    let config = Config::parse(&format!(
        "version = 1\n[[rules]]\nbundle_id = '{STICKIES}'\naction = 'tile'"
    ))
    .unwrap();
    let mut runtime = runtime_with_config(stickies_backend(&[(window.clone(), note(600))]), config);

    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();

    assert_eq!(
        runtime.workspaces.workspace_of(&window),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.workspaces.floating_workspace_of(&window), None);
    assert_eq!(runtime.backend.frames[&window], outputs().main().frame);
}

#[test]
fn title_contains_routes_matching_windows_without_persisting_titles() {
    let work = window(10);
    let personal = window(11);
    let config = Config::parse(&format!(
        "version = 1\n[[rules]]\nbundle_id = '{SAFARI}'\ntitle_contains = 'work'\naction = 'route'\nworkspace = 2"
    ))
    .unwrap();
    let mut observation = observation_for_windows(
        SAFARI,
        &work,
        &[(work.clone(), frame(50)), (personal.clone(), frame(500))],
    );
    let crate::AppObservation::Complete { windows, .. } = &mut observation.applications[0] else {
        unreachable!()
    };
    windows[0].title = Some("WORK — Pull Request #42".into());
    windows[1].title = Some("Weekend plans".into());
    let backend = FakeBackend {
        frames: HashMap::from([(work.clone(), frame(50)), (personal.clone(), frame(500))]),
        observation: Some(observation),
        ..FakeBackend::default()
    };
    let mut runtime = runtime_with_config(backend, config);

    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();

    assert_eq!(
        runtime.workspaces.workspace_of(&work),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        runtime.workspaces.workspace_of(&personal),
        Some(WorkspaceId::ONE)
    );
    let persisted = serde_json::to_string(&runtime.backend.workspace_state).unwrap();
    assert!(!persisted.to_lowercase().contains("work —"), "{persisted}");
    assert!(!persisted.contains("Weekend"), "{persisted}");
}

fn pin_config() -> Config {
    Config::parse(&format!(
        "version = 1\n[[rules]]\nbundle_id = '{STICKIES}'\naction = 'pin'"
    ))
    .unwrap()
}

#[test]
fn a_pinned_float_stays_visible_across_switches_and_never_pulls_focus() {
    let window = sticky(1);
    let mut runtime = runtime_with_config(
        stickies_backend(&[(window.clone(), note(600))]),
        pin_config(),
    );
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&window),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.workspaces.is_pinned(&window));

    for workspace in [WorkspaceId::TWO, WorkspaceId::new(3).unwrap()] {
        runtime.switch(workspace, outputs(), &cancelled).unwrap();
        runtime.cycle(outputs(), &cancelled).unwrap();
        assert!(!runtime.parked.contains_key(&window));
        assert_eq!(runtime.backend.frames[&window], note(600));
        assert!(!runtime.backend.parked_writes.contains(&window));
    }

    // Clicking the note on workspace 3 does not switch back to its owner.
    runtime.backend.focused = Some(window.clone());
    runtime.backend.frontmost = Some(window.app.clone());
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(active(&runtime), WorkspaceId::new(3).ok());

    // Pause and quit restore everything parked; the pinned note never was.
    assert_eq!(runtime.restore_all(), 0);
    assert!(runtime.parked.is_empty());
    assert_eq!(runtime.backend.frames[&window], note(600));
}

#[test]
fn activating_an_app_whose_only_window_is_pinned_never_switches_to_its_owner() {
    let window = sticky(1);
    let mut runtime = runtime_with_config(
        stickies_backend(&[(window.clone(), note(600))]),
        pin_config(),
    );
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&window),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.workspaces.is_pinned(&window));
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    runtime.cycle(outputs(), &cancelled).unwrap();

    // Clicking the app in the Dock (or unminimizing it) makes it frontmost
    // before Accessibility reports its window as focused (#465).
    runtime.backend.focused = None;
    runtime.backend.frontmost = Some(window.app.clone());
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(active(&runtime), Some(WorkspaceId::TWO));
    assert!(!runtime.parked.contains_key(&window));
}

#[test]
fn a_pin_rule_added_while_a_note_is_parked_brings_it_back() {
    let window = sticky(1);
    let mut runtime = runtime(stickies_backend(&[(window.clone(), note(600))]));
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(runtime.parked.contains_key(&window));

    // Some time later (past the restore retry throttle) the user adds a pin rule.
    runtime.backend.advance(Duration::from_secs(3));
    runtime.replace_config(pin_config());
    runtime.cycle(outputs(), &cancelled).unwrap();

    assert!(runtime.workspaces.is_pinned(&window));
    assert!(!runtime.parked.contains_key(&window));
    assert_eq!(runtime.backend.frames[&window], note(600));
    assert_eq!(active(&runtime), Some(WorkspaceId::TWO));
}

/// As after a restart with every Stickies note minimized: no observation lists the app, so
/// neither its bundle nor its notes' titles are known, and only the rule probe can read them.
fn forget_stickies_as_after_a_restart(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    probes: &[(u32, Option<&'static str>, bool)],
) {
    runtime.memory.bundles.clear();
    runtime.memory.identities.clear();
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    runtime.backend.rule_probes = probes
        .iter()
        .map(|&(id, title, resolved)| (id, (STICKIES, title, resolved)))
        .collect();
}

#[test]
fn a_pin_rule_matches_a_parked_window_whose_app_was_never_observed() {
    // After a restart, an app whose every window is minimized is in no observation, so its
    // bundle is not known yet; the pin rule still finds the window by asking its app (#697).
    let window = sticky(1);
    let mut runtime = runtime(stickies_backend(&[(window.clone(), note(600))]));
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(runtime.parked.contains_key(&window));

    forget_stickies_as_after_a_restart(&mut runtime, &[(1, None, true)]);
    runtime.backend.advance(Duration::from_secs(3));
    runtime.replace_config(pin_config());
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime.cycle(outputs(), &cancelled).unwrap();

    assert!(runtime.workspaces.is_pinned(&window));
    assert!(!runtime.parked.contains_key(&window));
    // Read once; the answer is remembered.
    assert_eq!(runtime.backend.rule_probe_calls, vec![1]);
}

#[test]
fn a_never_observed_parked_note_keeps_an_earlier_title_rule_over_a_pin_rule() {
    // The title read from the running app decides as an observed one would (#549, #697); a
    // title it could not read yet waits rather than let the bundle-wide pin win.
    let (quiet, public, unread) = (sticky(1), sticky(2), sticky(3));
    let notes = [
        (quiet.clone(), note(600)),
        (public.clone(), note(300)),
        // Keep the center on main, whose right edge is x=1000.
        (unread.clone(), note(750)),
    ];
    let rules = |action: &str| {
        Config::parse(&format!(
            "version = 1\n[[rules]]\nbundle_id = '{STICKIES}'\ntitle_contains = 'qUiEt'\naction = 'float'\n[[rules]]\nbundle_id = '{STICKIES}'\naction = '{action}'"
        ))
        .unwrap()
    };
    let mut runtime = runtime_with_config(stickies_backend(&notes), rules("float"));
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    for (window, _) in &notes {
        assert_eq!(
            runtime.workspaces.floating_workspace_of(window),
            Some(WorkspaceId::ONE)
        );
    }
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    for (window, _) in &notes {
        assert!(runtime.parked.contains_key(window));
    }

    forget_stickies_as_after_a_restart(
        &mut runtime,
        &[
            (1, Some("C1 Quiet"), true),
            (2, Some("C2 Public"), true),
            (3, None, false),
        ],
    );
    runtime.backend.advance(Duration::from_secs(3));
    runtime.replace_config(rules("pin"));
    for _ in 0..3 {
        runtime.cycle(outputs(), &cancelled).unwrap();
        assert!(runtime.workspaces.is_pinned(&public));
        assert!(!runtime.parked.contains_key(&public));
        for window in [&quiet, &unread] {
            assert!(!runtime.workspaces.is_pinned(window));
            assert!(runtime.parked.contains_key(window));
        }
        runtime.backend.advance(Duration::from_secs(3));
    }
    assert_eq!(active(&runtime), Some(WorkspaceId::TWO));
}

#[test]
fn a_pin_rule_added_while_a_tile_is_parked_floats_and_brings_it_back() {
    let editor = window(10);
    let mut runtime = runtime(FakeBackend {
        frames: HashMap::from([(editor.clone(), frame(50))]),
        observation: Some(observation(&editor, frame(50))),
        ..FakeBackend::default()
    });
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&editor),
        Some(WorkspaceId::ONE)
    );
    let tiled_at = runtime.backend.frames[&editor];
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(runtime.parked.contains_key(&editor));

    runtime.backend.advance(Duration::from_secs(3));
    runtime.replace_config(
        Config::parse("version = 1\n[[rules]]\nbundle_id = 'com.example.Test'\naction = 'pin'")
            .unwrap(),
    );
    runtime.cycle(outputs(), &cancelled).unwrap();

    assert_eq!(runtime.workspaces.workspace_of(&editor), None);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&editor),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.workspaces.is_pinned(&editor));
    assert!(!runtime.parked.contains_key(&editor));
    assert_eq!(runtime.backend.frames[&editor], tiled_at);
    // It came from a tile, so its app's first-window route stays used (#664).
    assert!(runtime.workspaces.app_holds_route(&editor.app));
    assert_eq!(active(&runtime), Some(WorkspaceId::TWO));
}

#[test]
fn ctl_pin_floats_and_pins_the_focused_window_then_unpins_where_it_is_seen() {
    let editor = window(10);
    let mut runtime = runtime(FakeBackend {
        frames: HashMap::from([(editor.clone(), frame(50))]),
        observation: Some(observation(&editor, frame(50))),
        focused: Some(editor.clone()),
        ..FakeBackend::default()
    });
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&editor),
        Some(WorkspaceId::ONE)
    );

    runtime.toggle_pin(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.workspace_of(&editor), None);
    assert!(runtime.workspaces.is_pinned_by_hand(&editor));
    assert!(
        runtime
            .backend
            .workspace_state
            .as_ref()
            .is_some_and(|state| state.validate().is_ok() && state != &Default::default())
    );

    runtime.backend.focused = None;
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(!runtime.parked.contains_key(&editor));

    runtime.backend.focused = Some(editor.clone());
    runtime.toggle_pin(outputs(), &cancelled).unwrap();
    assert!(!runtime.workspaces.is_pinned(&editor));
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&editor),
        Some(WorkspaceId::TWO)
    );
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert!(!runtime.parked.contains_key(&editor));
}

#[test]
fn a_pin_rule_reload_leaves_a_parked_note_an_earlier_title_rule_floats() {
    a_pin_rule_reload_leaves_a_parked_note_titled("B1 Quiet");
}

#[test]
fn a_pin_rule_reload_leaves_a_parked_note_matched_past_the_remembered_title_length() {
    let long = format!(
        "{} Quiet",
        "a".repeat(crate::window_memory::MAX_TITLE_LEN + 8)
    );
    a_pin_rule_reload_leaves_a_parked_note_titled(&long);
}

fn a_pin_rule_reload_leaves_a_parked_note_titled(quiet_title: &str) {
    let quiet = sticky(1);
    let public = sticky(2);
    let notes = [(quiet.clone(), note(600)), (public.clone(), note(300))];
    let rules = |action: &str| {
        Config::parse(&format!(
            "version = 1\n[[rules]]\nbundle_id = '{STICKIES}'\ntitle_contains = 'qUiEt'\naction = 'float'\n[[rules]]\nbundle_id = '{STICKIES}'\naction = '{action}'"
        ))
        .unwrap()
    };
    let mut backend = stickies_backend(&notes);
    let crate::AppObservation::Complete { windows, .. } =
        &mut backend.observation.as_mut().unwrap().applications[0]
    else {
        unreachable!()
    };
    windows[0].title = Some(quiet_title.into());
    windows[1].title = Some("B2 Public".into());
    let mut runtime = runtime_with_config(backend, rules("float"));
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(runtime.parked.contains_key(&quiet));
    assert!(runtime.parked.contains_key(&public));
    let parked_at = runtime.backend.frames[&quiet];

    runtime.backend.advance(Duration::from_secs(3));
    runtime.replace_config(rules("pin"));
    for _ in 0..4 {
        runtime.cycle(outputs(), &cancelled).unwrap();
        assert!(runtime.workspaces.is_pinned(&public));
        assert!(!runtime.parked.contains_key(&public));
        assert!(!runtime.workspaces.is_pinned(&quiet));
        assert!(runtime.parked.contains_key(&quiet));
        assert_eq!(runtime.backend.frames[&quiet], parked_at, "never revealed");
        runtime.backend.advance(Duration::from_secs(3));
    }
    assert_eq!(active(&runtime), Some(WorkspaceId::TWO));
}

#[test]
fn toggle_float_on_focused_pinned_float_tiles_it_onto_shown_workspace() {
    let editor = window(10);
    let mut runtime = runtime(FakeBackend {
        frames: HashMap::from([(editor.clone(), frame(50))]),
        observation: Some(observation(&editor, frame(50))),
        focused: Some(editor.clone()),
        ..FakeBackend::default()
    });
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&editor),
        Some(WorkspaceId::ONE)
    );

    runtime.toggle_pin(outputs(), &cancelled).unwrap();
    assert!(runtime.workspaces.is_pinned_by_hand(&editor));
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&editor),
        Some(WorkspaceId::ONE)
    );

    runtime.backend.focused = None;
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(active(&runtime), Some(WorkspaceId::TWO));
    assert!(!runtime.parked.contains_key(&editor));

    runtime.backend.focused = Some(editor.clone());
    let editor_frame = runtime.backend.frames[&editor];
    runtime.backend.observation = Some(observation(&editor, editor_frame));
    runtime.toggle_float(outputs(), &cancelled).unwrap();

    assert!(!runtime.workspaces.is_pinned(&editor));
    assert_eq!(runtime.workspaces.floating_workspace_of(&editor), None);
    assert_eq!(
        runtime.workspaces.workspace_of(&editor),
        Some(WorkspaceId::TWO)
    );
    assert!(!runtime.parked.contains_key(&editor));

    let tiled_frame = runtime.backend.frames[&editor];
    runtime.backend.observation = Some(observation(&editor, tiled_frame));
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&editor),
        Some(WorkspaceId::TWO)
    );
    assert!(!runtime.parked.contains_key(&editor));
}

#[test]
fn toggle_float_on_rule_pinned_float_away_from_home_reports_stays_floating() {
    let note_win = sticky(10);
    let mut runtime = runtime_with_config(
        stickies_backend(&[(note_win.clone(), note(40))]),
        pin_config(),
    );
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    runtime.backend.focused = Some(note_win.clone());
    let err = runtime
        .toggle_float(outputs(), &cancelled)
        .err()
        .expect("rule-pinned float must refuse to tile");
    assert!(
        err.to_string().contains("stays floating"),
        "expected rule-pin refusal, got: {err}"
    );
    assert!(runtime.workspaces.is_pinned(&note_win));
}

#[test]
fn toggle_float_refuses_to_tile_pinned_float_dragged_onto_unmanaged_display() {
    let editor = window(10);
    let mut runtime = runtime(FakeBackend {
        frames: HashMap::from([(editor.clone(), frame(50))]),
        observation: Some(observation(&editor, frame(50))),
        focused: Some(editor.clone()),
        ..FakeBackend::default()
    });
    runtime.scope = ManagementScope::Main;
    let cancelled = AtomicBool::new(false);
    runtime.cycle(outputs(), &cancelled).unwrap();
    runtime.toggle_pin(outputs(), &cancelled).unwrap();
    assert!(runtime.workspaces.is_pinned_by_hand(&editor));

    let on_secondary = frame(1150);
    runtime.backend.frames.insert(editor.clone(), on_secondary);
    runtime.backend.observation = Some(observation(&editor, on_secondary));
    runtime.backend.focused = Some(editor.clone());
    let err = runtime
        .toggle_float(outputs(), &cancelled)
        .err()
        .expect("pinned float on unmanaged display must refuse to tile");
    assert!(
        err.to_string()
            .contains("outside the managed display scope"),
        "expected scope error, got: {err}"
    );
    assert!(runtime.workspaces.is_pinned_by_hand(&editor));
    assert_eq!(runtime.workspaces.workspace_of(&editor), None);
}

#[test]
fn per_display_status_menu_tracks_pinned_and_ignored_focus_on_secondary() {
    let tile = window(10);
    let pin = sticky(11);
    let ignored = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 9,
            launched_at: 9,
        },
        window_id: 12,
    };
    let on_secondary = note(1150);
    let config = Config::parse(
        "version = 1
[settings]
per_display_workspaces = true
[[rules]]
bundle_id = 'com.apple.Stickies'
action = 'pin'
[[rules]]
bundle_id = 'com.example.Ignored'
action = 'ignore'
",
    )
    .unwrap();
    let observe =
        |tile_frame: crate::Rect, focused: &crate::PhysicalWindowId| crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                crate::AppObservation::Complete {
                    app: crate::ObservedApplication {
                        id: tile.app.clone(),
                        bundle_id: "com.example.Editor".into(),
                    },
                    focused: (focused == &tile).then(|| tile.clone()),
                    windows: vec![crate::ObservedWindow {
                        id: tile.clone(),
                        frame: tile_frame,
                        resizable: true,
                        title: None,
                        document: None,
                    }],
                },
                crate::AppObservation::Complete {
                    app: crate::ObservedApplication {
                        id: pin.app.clone(),
                        bundle_id: STICKIES.into(),
                    },
                    focused: (focused == &pin).then(|| pin.clone()),
                    windows: vec![crate::ObservedWindow {
                        id: pin.clone(),
                        frame: on_secondary,
                        resizable: true,
                        title: None,
                        document: None,
                    }],
                },
                crate::AppObservation::Complete {
                    app: crate::ObservedApplication {
                        id: ignored.app.clone(),
                        bundle_id: "com.example.Ignored".into(),
                    },
                    focused: (focused == &ignored).then(|| ignored.clone()),
                    windows: vec![crate::ObservedWindow {
                        id: ignored.clone(),
                        frame: on_secondary,
                        resizable: true,
                        title: None,
                        document: None,
                    }],
                },
            ],
        };
    let backend = FakeBackend {
        frames: HashMap::from([
            (tile.clone(), frame(50)),
            (pin.clone(), on_secondary),
            (ignored.clone(), on_secondary),
        ]),
        focused: Some(tile.clone()),
        frontmost: Some(tile.app.clone()),
        observation: Some(observe(frame(50), &tile)),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_config(backend, config);
    let cancelled = AtomicBool::new(false);

    rt.cycle(outputs(), &cancelled).unwrap();
    let tile_frame = rt.backend.frames[&tile];
    rt.backend.observation = Some(observe(tile_frame, &tile));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_pinned(&pin));
    assert_eq!(rt.workspaces.workspace_of_any(&ignored), None);
    assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
    assert!(status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts);

    // Focus pinned window on Secondary: history.current stays on Main, but menu shortcuts move.
    rt.backend.focused = Some(pin.clone());
    rt.backend.frontmost = Some(pin.app.clone());
    rt.backend.observation = Some(observe(tile_frame, &pin));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

    // Switching Main to an empty workspace guards the pin and returns shortcuts to Main.
    let status = rt.switch(WorkspaceId::TWO, outputs(), &cancelled).unwrap();
    assert!(status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts);

    // Focusing an ignored window on Secondary moves shortcuts to Secondary too.
    rt.backend.focused = Some(ignored.clone());
    rt.backend.frontmost = Some(ignored.app.clone());
    rt.backend.observation = Some(observe(tile_frame, &ignored));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

    // Switching Main back to its occupied workspace immediately records shown_focus on Main.
    let status = rt.switch(WorkspaceId::ONE, outputs(), &cancelled).unwrap();
    assert!(status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts);
}

fn two_app_obs(
    first: (&crate::PhysicalWindowId, &str, Option<crate::Rect>),
    second: (&crate::PhysicalWindowId, &str, Option<crate::Rect>),
    focused: Option<&crate::PhysicalWindowId>,
) -> crate::NativeObservation {
    let make = |(win, bundle, rect): (&crate::PhysicalWindowId, &str, Option<crate::Rect>)| {
        crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: win.app.clone(),
                bundle_id: bundle.into(),
            },
            focused: (focused == Some(win)).then(|| win.clone()),
            windows: rect
                .map(|frame| crate::ObservedWindow {
                    id: win.clone(),
                    frame,
                    resizable: true,
                    title: None,
                    document: None,
                })
                .into_iter()
                .collect(),
        }
    };
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![make(first), make(second)],
    }
}

#[test]
fn per_display_status_menu_falls_back_to_main_when_secondary_pin_or_ignored_closes() {
    let secondary_ws = WorkspaceId::for_pool(1, 1).unwrap();
    for action in ["pin", "ignore"] {
        let (tile, aux, on_secondary) = (window(10), sticky(11), note(1150));
        let config = Config::parse(&format!(
            "version = 1\n[settings]\nper_display_workspaces = true\n[[rules]]\nbundle_id = '{STICKIES}'\naction = '{action}'\n"
        ))
        .unwrap();
        let backend = FakeBackend {
            frames: HashMap::from([(tile.clone(), frame(50)), (aux.clone(), on_secondary)]),
            focused: Some(tile.clone()),
            frontmost: Some(tile.app.clone()),
            observation: Some(two_app_obs(
                (&tile, "com.example.Editor", Some(frame(50))),
                (&aux, STICKIES, Some(on_secondary)),
                Some(&tile),
            )),
            ..FakeBackend::default()
        };
        let mut rt = runtime_with_config(backend, config);
        let cancelled = AtomicBool::new(false);
        rt.cycle(outputs(), &cancelled).unwrap();
        let tile_frame = rt.backend.frames[&tile];
        rt.backend.observation = Some(two_app_obs(
            (&tile, "com.example.Editor", Some(tile_frame)),
            (&aux, STICKIES, Some(on_secondary)),
            Some(&tile),
        ));
        rt.cycle(outputs(), &cancelled).unwrap();

        rt.backend.focused = Some(aux.clone());
        rt.backend.frontmost = Some(aux.app.clone());
        rt.backend.observation = Some(two_app_obs(
            (&tile, "com.example.Editor", Some(tile_frame)),
            (&aux, STICKIES, Some(on_secondary)),
            Some(&aux),
        ));
        let status = rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
        assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

        // Close aux while its app stays frontmost (focused = None): shown_focus is retained for
        // the sibling-focus guard, but live_shown_focus clears and shortcuts fall back to Main.
        rt.backend.frames.remove(&aux);
        rt.backend.server_frames.remove(&aux);
        rt.backend.focused = None;
        rt.backend.frontmost = Some(aux.app.clone());
        rt.backend.observation = Some(two_app_obs(
            (&tile, "com.example.Editor", Some(tile_frame)),
            (&aux, STICKIES, None),
            None,
        ));
        let status = rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.focus.shown_focus(), Some(&(aux.clone(), secondary_ws)));
        assert_eq!(rt.focus.live_shown_focus(), None);
        assert!(
            status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts,
            "action={action}: closing aux on Secondary must fall back to Main shortcuts"
        );
    }
}

#[test]
fn per_display_unpin_and_toggle_float_on_secondary_keep_menu_shortcuts_on_secondary() {
    let secondary_ws = WorkspaceId::for_pool(1, 1).unwrap();
    for tile_it in [false, true] {
        let main_tile = window(10);
        let pin = crate::PhysicalWindowId {
            app: AppInstanceId {
                pid: 2,
                launched_at: 2,
            },
            window_id: 11,
        };
        let on_secondary = frame(1150);
        let config =
            Config::parse("version = 1\n[settings]\nper_display_workspaces = true\n").unwrap();
        let backend = FakeBackend {
            frames: HashMap::from([(main_tile.clone(), frame(50)), (pin.clone(), on_secondary)]),
            focused: Some(pin.clone()),
            frontmost: Some(pin.app.clone()),
            observation: Some(two_app_obs(
                (&main_tile, "com.example.Editor", Some(frame(50))),
                (&pin, "com.example.Notes", Some(on_secondary)),
                Some(&pin),
            )),
            ..FakeBackend::default()
        };
        let mut rt = runtime_with_config(backend, config);
        let cancelled = AtomicBool::new(false);
        rt.cycle(outputs(), &cancelled).unwrap();
        let main_frame = rt.backend.frames[&main_tile];

        rt.toggle_pin(outputs(), &cancelled).unwrap();
        assert!(rt.workspaces.is_pinned_by_hand(&pin));
        let pin_frame = rt.backend.frames[&pin];

        rt.backend.focused = Some(main_tile.clone());
        rt.backend.frontmost = Some(main_tile.app.clone());
        rt.backend.observation = Some(two_app_obs(
            (&main_tile, "com.example.Editor", Some(main_frame)),
            (&pin, "com.example.Notes", Some(pin_frame)),
            Some(&main_tile),
        ));
        let status = rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
        assert!(status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts);

        rt.backend.focused = Some(pin.clone());
        rt.backend.frontmost = Some(pin.app.clone());
        rt.backend.observation = Some(two_app_obs(
            (&main_tile, "com.example.Editor", Some(main_frame)),
            (&pin, "com.example.Notes", Some(pin_frame)),
            Some(&pin),
        ));
        let status = rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
        assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

        let status = if tile_it {
            rt.toggle_float(outputs(), &cancelled).unwrap()
        } else {
            rt.toggle_pin(outputs(), &cancelled).unwrap()
        };
        assert!(!rt.workspaces.is_pinned(&pin));
        assert_eq!(rt.focus.history().current, Some(secondary_ws));
        assert!(
            !status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts,
            "tile_it={tile_it}: unpinning/tiling focused pin must keep Secondary shortcuts"
        );
    }
}

#[test]
fn request_focus_and_cycle_focus_on_dragged_pin_record_live_display_workspace() {
    let secondary_ws = WorkspaceId::for_pool(1, 1).unwrap();
    let (main_tile, pin, on_main, on_secondary) = (window(10), sticky(11), note(60), note(1150));
    let config = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n[[rules]]\nbundle_id = '{STICKIES}'\naction = 'pin'\n"
    ))
    .unwrap();
    let backend = FakeBackend {
        frames: HashMap::from([(main_tile.clone(), frame(50)), (pin.clone(), on_main)]),
        focused: Some(main_tile.clone()),
        frontmost: Some(main_tile.app.clone()),
        observation: Some(two_app_obs(
            (&main_tile, "com.example.Editor", Some(frame(50))),
            (&pin, STICKIES, Some(on_main)),
            Some(&main_tile),
        )),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_config(backend, config);
    let cancelled = AtomicBool::new(false);
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_pinned(&pin));
    assert_eq!(
        rt.workspaces.floating_workspace_of(&pin),
        Some(WorkspaceId::ONE)
    );

    // Drag the pinned float onto Secondary while its home stays WorkspaceId::ONE.
    rt.backend.frames.insert(pin.clone(), on_secondary);
    rt.backend.server_frames.insert(pin.clone(), on_secondary);

    // Raw request_focus must not blindly record the pin's home workspace on Main.
    rt.focus.forget_shown_focus();
    assert!(rt.request_focus(&pin, [Some(main_tile.clone())]));
    assert_eq!(rt.focus.shown_focus(), None);

    // Cycling focus from main_tile onto the dragged pin records Secondary's visible workspace.
    rt.backend.focused = Some(main_tile.clone());
    rt.backend.frontmost = Some(main_tile.app.clone());
    rt.focus.end_request();
    let status = rt.cycle_focus(outputs(), &cancelled).unwrap();
    assert_eq!(rt.focus.shown_focus(), Some(&(pin.clone(), secondary_ws)));
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

    // Explicit switch_target to the dragged pin on its home workspace also records Secondary.
    rt.backend.focused = Some(main_tile.clone());
    rt.backend.frontmost = Some(main_tile.app.clone());
    rt.focus.end_request();
    let status = rt
        .switch_target(
            WorkspaceId::ONE,
            Some(crate::window_mru::SwitchWindowTarget::Window(pin.window_id)),
            outputs(),
            &cancelled,
            super::commands::CommandOrigin::Explicit,
        )
        .unwrap();
    assert_eq!(rt.focus.shown_focus(), Some(&(pin, secondary_ws)));
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);
}

#[test]
fn shortcut_section_resolves_hidden_home_pin_to_its_visible_display() {
    let config = Config::parse(
        "version = 1
[settings]
per_display_workspaces = true
",
    )
    .unwrap();
    let secondary_shown = WorkspaceId::for_pool(1, 1).unwrap();
    let secondary_hidden_home = WorkspaceId::for_pool(1, 3).unwrap();
    let pin = sticky(99);
    let mut backend = FakeBackend::default();
    backend
        .frames
        .insert(pin.clone(), rect(1100, 120, 320, 220));
    let mut rt = runtime_with_config(backend, config);
    rt.note_outputs(&outputs());
    rt.workspaces
        .own_floating(pin.clone(), secondary_hidden_home);
    assert!(rt.workspaces.pin(pin.clone()));
    rt.workspaces.show_on("secondary-id", secondary_shown);
    // Simulate a pin focused under its hidden home workspace when no live_shown_focus is recorded.
    rt.focus.forget_shown_focus();
    rt.record_focused_workspace(secondary_hidden_home);
    let visible = rt.visible_workspaces(&outputs());
    let menu = rt.workspace_menu(&visible, &outputs());
    assert!(
        !menu[0].bind_number_shortcuts && menu[1].bind_number_shortcuts,
        "hidden home workspace on Secondary must bind number shortcuts to Secondary, not Main"
    );
}
