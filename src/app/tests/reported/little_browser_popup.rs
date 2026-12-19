//! #705: Little Ardia (`AXSystemFloatingWindow`) and Little Arc (`AXSystemDialog`)
//! are observed as workspace-owned floats (`resizable = false`) by default — so
//! `ctl debug`, focus cycling, workspace moves, and parking/restoration work —
//! and tile into a layout slot under an explicit `action = "tile"` rule.

use super::super::*;

const ARDIA: &str = "com.ardia.browser";
const ARC: &str = "company.thebrowser.Browser";

fn little_frame() -> crate::Rect {
    crate::Rect {
        x: 50,
        y: 80,
        width: 900,
        height: 640,
    }
}

fn browser_observation(
    bundle_id: &str,
    focused: &crate::PhysicalWindowId,
    main: (crate::PhysicalWindowId, crate::Rect),
    little: (crate::PhysicalWindowId, crate::Rect),
) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: main.0.app.clone(),
                bundle_id: bundle_id.to_owned(),
            },
            focused: Some(focused.clone()),
            windows: vec![
                crate::ObservedWindow {
                    id: main.0,
                    frame: main.1,
                    resizable: true,
                    title: Some("Main".into()),
                    document: None,
                },
                crate::ObservedWindow {
                    id: little.0,
                    frame: little.1,
                    resizable: false,
                    title: Some("Little Ardia".into()),
                    document: None,
                },
            ],
        }],
    }
}

#[test]
fn little_ardia_floats_by_default_shows_in_debug_and_supports_focus_and_moves() {
    let (main, little) = (window(10), window(11));
    let popup = little_frame();
    let backend = FakeBackend {
        frames: HashMap::from([(main.clone(), frame(50)), (little.clone(), popup)]),
        focused: Some(little.clone()),
        frontmost: Some(little.app.clone()),
        observation: Some(browser_observation(
            ARDIA,
            &little,
            (main.clone(), frame(50)),
            (little.clone(), popup),
        )),
        ..FakeBackend::default()
    };
    let mut runtime = runtime(backend);
    let cancelled = AtomicBool::new(false);

    runtime.cycle(outputs(), &cancelled).unwrap();

    // Main window tiles; Little Ardia floats at its native 900x640 size on workspace 1.
    assert_eq!(
        runtime.workspaces.workspace_of(&main),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.workspaces.workspace_of(&little), None);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&little),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.backend.frames[&main], outputs().main().frame);
    assert_eq!(runtime.backend.frames[&little], popup);

    // Appears in `ctl debug` under `floating`.
    let debug = serde_json::to_value(runtime.debug_state(&outputs())).unwrap();
    let little_id = serde_json::to_value(&little).unwrap();
    assert!(
        debug["floating"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["window"] == little_id)
    );

    // Focus cycles between the tiled main window and the floating popup.
    runtime.cycle_focus(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.backend.focused.as_ref(), Some(&main));
    runtime.cycle_focus(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.backend.focused.as_ref(), Some(&little));

    // Moving the focused popup to hidden workspace 2 parks it and hands focus back to `main`.
    runtime
        .move_focused(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&little),
        Some(WorkspaceId::TWO)
    );
    assert!(runtime.parked.contains_key(&little));

    // Switching to workspace 2 restores Little Ardia at its native frame and parks `main`.
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(!runtime.parked.contains_key(&little));
    assert_eq!(runtime.backend.frames[&little], popup);
    assert!(runtime.parked.contains_key(&main));
}

#[test]
fn explicit_tile_rule_tiles_little_ardia_and_constrained_little_arc() {
    for (bundle_id, clamp_width) in [(ARDIA, None), (ARC, Some(490))] {
        let (main, little) = (window(10), window(11));
        let popup = little_frame();
        let mut minimum_widths = HashMap::new();
        if let Some(width) = clamp_width {
            minimum_widths.insert(little.clone(), width);
        }
        let backend = FakeBackend {
            frames: HashMap::from([(main.clone(), frame(50)), (little.clone(), popup)]),
            minimum_widths,
            focused: Some(little.clone()),
            frontmost: Some(little.app.clone()),
            observation: Some(browser_observation(
                bundle_id,
                &little,
                (main.clone(), frame(50)),
                (little.clone(), popup),
            )),
            ..FakeBackend::default()
        };
        let config = Config::parse(&format!(
            "version = 1\n[[rules]]\nbundle_id = '{bundle_id}'\naction = 'tile'"
        ))
        .unwrap();
        let mut runtime = runtime_with_config(backend, config);
        let cancelled = AtomicBool::new(false);

        runtime.cycle(outputs(), &cancelled).unwrap();

        assert_eq!(
            runtime.workspaces.workspace_of(&main),
            Some(WorkspaceId::ONE),
            "{bundle_id}"
        );
        assert_eq!(
            runtime.workspaces.workspace_of(&little),
            Some(WorkspaceId::ONE),
            "{bundle_id}"
        );
        assert_eq!(
            runtime.workspaces.floating_workspace_of(&little),
            None,
            "{bundle_id}"
        );
        assert_eq!(
            runtime.workspaces.engine(WorkspaceId::ONE).bound_windows(),
            vec![main.clone(), little.clone()],
            "{bundle_id}"
        );
        // Placed at its right-half tile's origin rather than stranded at its old spot.
        assert_eq!(runtime.backend.frames[&little].x, 500, "{bundle_id}");
        assert_eq!(runtime.backend.frames[&little].y, 0, "{bundle_id}");
    }
}

#[test]
fn link_opening_little_ardia_from_another_workspace_stays_floating_where_opened() {
    // Main browser window already tiled on hidden workspace 2 under a first-window route;
    // clicking a link in Slack on workspace 1 opens Little Ardia on workspace 1 without
    // yanking workspace 1 to workspace 2.
    let slack = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 2,
        },
        window_id: 20,
    };
    let (main, little) = (window(10), window(11));
    let popup = little_frame();
    let config = Config::parse(&format!(
        "version = 1\n[[rules]]\nbundle_id = '{ARDIA}'\naction = 'route'\nworkspace = 2"
    ))
    .unwrap();
    let backend = FakeBackend {
        frames: HashMap::from([
            (slack.clone(), frame(50)),
            (main.clone(), frame(50)),
            (little.clone(), popup),
        ]),
        focused: Some(main.clone()),
        frontmost: Some(main.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![
                crate::AppObservation::Complete {
                    app: crate::ObservedApplication {
                        id: slack.app.clone(),
                        bundle_id: "com.tinyspeck.slackmacgap".into(),
                    },
                    focused: Some(slack.clone()),
                    windows: vec![crate::ObservedWindow {
                        id: slack.clone(),
                        frame: frame(50),
                        resizable: true,
                        title: Some("Slack".into()),
                        document: None,
                    }],
                },
                crate::AppObservation::Complete {
                    app: crate::ObservedApplication {
                        id: main.app.clone(),
                        bundle_id: ARDIA.into(),
                    },
                    focused: Some(main.clone()),
                    windows: vec![crate::ObservedWindow {
                        id: main.clone(),
                        frame: frame(50),
                        resizable: true,
                        title: Some("Main".into()),
                        document: None,
                    }],
                },
            ],
        }),
        ..FakeBackend::default()
    };
    let mut runtime = runtime_with_config(backend, config);
    let cancelled = AtomicBool::new(false);

    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        runtime.workspaces.workspace_of(&main),
        Some(WorkspaceId::TWO)
    );
    assert!(runtime.parked.contains_key(&main));
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );

    // User clicks a link in Slack on workspace 1 -> Little Ardia opens and takes focus.
    runtime.guard_departure(Some(main.clone()), Some(main.app.clone()));
    runtime.backend.focused = Some(little.clone());
    runtime.backend.frontmost = Some(little.app.clone());
    if let Some(obs) = runtime.backend.observation.as_mut()
        && let crate::AppObservation::Complete {
            focused, windows, ..
        } = &mut obs.applications[1]
    {
        *focused = Some(little.clone());
        windows.push(crate::ObservedWindow {
            id: little.clone(),
            frame: popup,
            resizable: false,
            title: Some("Little Ardia".into()),
            document: None,
        });
    }

    runtime.cycle(outputs(), &cancelled).unwrap();

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&little),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.workspace_of(&main),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(runtime.backend.frames[&little], popup);
}
