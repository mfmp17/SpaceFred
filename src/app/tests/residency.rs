//! Window residency regressions (#414, #415, #416): a window's workspace and the display it
//! shows on come from one residency, so marking, detaching and recalling never strand it.

use super::*;

const CENTER: crate::Rect = crate::Rect {
    x: 0,
    y: 30,
    width: 2560,
    height: 1410,
};
const LEFT: crate::Rect = crate::Rect {
    x: -1440,
    y: -583,
    width: 1440,
    height: 2530,
};
const RIGHT: crate::Rect = crate::Rect {
    x: 2560,
    y: -539,
    width: 1440,
    height: 2530,
};

fn monitors() -> macos::DisplayOutputs {
    let rows = [
        ("center", CENTER, true),
        ("left", LEFT, false),
        ("right", RIGHT, false),
    ];
    macos::DisplayOutputs::with_bounds(
        rows.iter()
            .map(|(id, frame, is_main)| macos::DisplayOutput {
                id: (*id).into(),
                name: (*id).into(),
                frame: *frame,
                is_main: *is_main,
            })
            .collect(),
        rows.into_iter()
            .map(|(_, frame, _)| crate::Rect {
                y: frame.y - 30,
                height: frame.height + 30,
                ..frame
            })
            .collect(),
    )
    .unwrap()
}

fn id(number: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: number as i32,
            launched_at: 1,
        },
        window_id: number,
    }
}

fn inset(output: crate::Rect) -> crate::Rect {
    crate::Rect {
        x: output.x + 100,
        y: output.y + 100,
        width: 400,
        height: 300,
    }
}

fn open(
    rt: &mut WorkspaceRuntime<FakeBackend>,
    window: &crate::PhysicalWindowId,
    frame: crate::Rect,
) {
    rt.backend.frames.insert(window.clone(), frame);
    rt.backend
        .observation
        .as_mut()
        .unwrap()
        .applications
        .extend(
            observation_for(
                &format!("com.example.Fixture{}", window.app.pid),
                window,
                frame,
            )
            .applications,
        );
}

fn act(rt: &mut WorkspaceRuntime<FakeBackend>, action: WorkerAction) {
    let Some(WorkerResult::Status { result, .. }) = rt.execute(
        WorkerCommand::Action(action, monitors()),
        &AtomicBool::new(false),
    ) else {
        panic!("expected command status");
    };
    assert_eq!(result.unwrap().failed, 0);
}

fn fixture(rules: &str, windows: &[(u32, crate::Rect)]) -> WorkspaceRuntime<FakeBackend> {
    let config = Config::parse(&format!(
        "version = 1\n[settings]\nlayout = 'columns'\nmouse_follows_focus = 'display'\n[labs]\nscratchpad = true\n[[workspaces]]\nworkspace = 9\nmonitor = 'right'\n[[workspaces]]\nworkspace = 10\nmonitor = 'right'\n{rules}"
    ))
    .unwrap();
    let mut rt = runtime_with_config(
        FakeBackend {
            observation: Some(crate::NativeObservation {
                cycle: 0,
                mouse_down: false,
                applications: Vec::new(),
            }),
            ..FakeBackend::default()
        },
        config,
    );
    for (number, output) in windows {
        open(&mut rt, &id(*number), inset(*output));
    }
    act(&mut rt, WorkerAction::Retile);
    rt
}

fn focus(rt: &mut WorkspaceRuntime<FakeBackend>, window: &crate::PhysicalWindowId) {
    rt.backend.focused = Some(window.clone());
    rt.backend.frontmost = Some(window.app.clone());
}

/// #414: Mark on a shown scratchpad window tiles it where it is shown, whatever its route says.
#[test]
fn scratchpad_mark_keeps_current_workspace() {
    use crate::scratchpad::ScratchpadCommand::{Mark, Toggle};
    for routed in [false, true] {
        let rules = if routed {
            "[[rules]]\nbundle_id = 'com.example.Fixture91'\naction = 'route'\nworkspace = 9\n"
        } else {
            ""
        };
        let mut rt = fixture(rules, &[(61, LEFT), (91, RIGHT)]);
        let marked = id(91);
        focus(&mut rt, &marked);
        act(&mut rt, WorkerAction::Scratchpad(Mark));
        focus(&mut rt, &id(61));
        act(&mut rt, WorkerAction::Scratchpad(Toggle));
        assert_eq!(rt.workspaces.floating_workspace_of(&marked), Some(ws(6)));
        assert_eq!(rt.backend.focused.as_ref(), Some(&marked));
        act(&mut rt, WorkerAction::Scratchpad(Mark));
        assert!(!rt.workspaces.scratchpad().contains(&marked));
        assert_eq!(
            rt.workspaces.workspace_of(&marked),
            Some(ws(6)),
            "route={routed}"
        );
        assert!(
            LEFT.contains_center(rt.backend.frames[&marked]),
            "route={routed}"
        );
    }
}

/// #415: a detached floating tab lands on the display of the visible workspace it was sent to.
#[test]
fn detached_floating_tab_reaches_visible_display() {
    for floating in [false, true] {
        let rules = if floating {
            "[[rules]]\nbundle_id = 'com.example.Fixture11'\naction = 'float'\n"
        } else {
            ""
        };
        let mut rt = fixture(rules, &[(11, CENTER), (61, LEFT), (91, RIGHT)]);
        let source = id(11);
        let tab = crate::PhysicalWindowId {
            app: source.app.clone(),
            window_id: 100,
        };
        focus(&mut rt, &source);
        rt.backend.tab_detach = Some(FakeTabDetach::NewWindow(tab.clone(), inset(CENTER)));
        act(
            &mut rt,
            WorkerAction::MoveTab {
                target: ws(9),
                follow: false,
            },
        );
        assert_eq!(rt.workspaces.workspace_of_any(&tab), Some(ws(9)));
        assert_eq!(
            rt.workspaces.floating_workspace_of(&tab),
            floating.then_some(ws(9))
        );
        assert_eq!(rt.backend.focused.as_ref(), Some(&source));
        let immediate = rt.backend.frames[&tab];
        act(&mut rt, WorkerAction::Retile);
        let settled = rt.backend.frames[&tab];
        assert!(
            RIGHT.contains_center(immediate) && RIGHT.contains_center(settled),
            "floating={floating} immediate={immediate:?} settled={settled:?}"
        );
    }
}

/// #416: a recalled float reopens on its remembered workspace's display.
#[test]
fn recalled_float_returns_to_remembered_display() {
    use crate::window_memory::{RememberedWindow, WindowMemory};
    for floating in [false, true] {
        let mut rt = fixture("", &[(61, LEFT), (91, RIGHT)]);
        let reopened = id(51);
        let mut memory = WindowMemory::default();
        assert!(memory.record(
            "com.example.Fixture51",
            vec![RememberedWindow {
                workspace: ws(9),
                frame: inset(RIGHT),
                floating,
                tile: None,
                document: None,
                title: None,
            }],
            1
        ));
        rt.restore_window_memory(memory);
        open(&mut rt, &reopened, inset(CENTER));
        act(&mut rt, WorkerAction::Retile);
        act(&mut rt, WorkerAction::Retile);
        assert_eq!(rt.workspaces.workspace_of_any(&reopened), Some(ws(9)));
        assert_eq!(
            rt.workspaces.floating_workspace_of(&reopened),
            floating.then_some(ws(9))
        );
        let initial = rt.backend.frames[&reopened];
        act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
        assert!(rt.parked.contains_key(&reopened));
        act(&mut rt, WorkerAction::SwitchWorkspace(ws(9)));
        assert!(!rt.parked.contains_key(&reopened));
        let restored = rt.backend.frames[&reopened];
        assert!(
            RIGHT.contains_center(initial) && RIGHT.contains_center(restored),
            "floating={floating} initial={initial:?} restored={restored:?}"
        );
    }
}

/// #560: a float recalled onto a hidden workspace reveals at its remembered position, not at
/// the place it reopened carried over to that workspace's display.
#[test]
fn recalled_float_on_hidden_workspace_reveals_at_remembered_frame() {
    use crate::window_memory::{RememberedWindow, WindowMemory};
    let remembered = crate::Rect {
        x: RIGHT.x + 450,
        y: RIGHT.y + 679,
        width: 610,
        height: 460,
    };
    let reopened_at = crate::Rect {
        x: LEFT.x + 190,
        y: LEFT.y + 173,
        width: 670,
        height: 520,
    };
    let mut rt = fixture("", &[(61, LEFT), (91, RIGHT)]);
    act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
    let reopened = id(51);
    let mut memory = WindowMemory::default();
    assert!(memory.record(
        "com.example.Fixture51",
        vec![RememberedWindow {
            workspace: ws(9),
            frame: remembered,
            floating: true,
            tile: None,
            document: None,
            title: None,
        }],
        1
    ));
    rt.restore_window_memory(memory);
    open(&mut rt, &reopened, reopened_at);
    act(&mut rt, WorkerAction::Retile);
    act(&mut rt, WorkerAction::Retile);
    assert_eq!(rt.workspaces.floating_workspace_of(&reopened), Some(ws(9)));
    assert!(rt.parked.contains_key(&reopened));
    act(&mut rt, WorkerAction::SwitchWorkspace(ws(9)));
    assert!(!rt.parked.contains_key(&reopened));
    let revealed = rt.backend.frames[&reopened];
    assert_eq!(revealed, remembered, "revealed={revealed:?}");
    assert_eq!(rt.workspaces.floating_workspace_of(&reopened), Some(ws(9)));
}

#[test]
fn routed_float_whose_first_park_fails_rolls_back_residency() {
    let rules = r#"
[[rules]]
bundle_id = "com.example.Fixture52"
action = "route"
workspace = 9
"#;
    let mut rt = fixture(rules, &[(61, LEFT), (91, RIGHT)]);
    act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
    let routed = id(52);
    let opened = inset(CENTER);
    rt.backend.frames.insert(routed.clone(), opened);
    rt.backend
        .observation
        .as_mut()
        .unwrap()
        .applications
        .push(crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: routed.app.clone(),
                bundle_id: "com.example.Fixture52".into(),
            },
            focused: Some(routed.clone()),
            windows: vec![crate::ObservedWindow {
                id: routed.clone(),
                frame: opened,
                resizable: false,
                title: None,
                document: None,
            }],
        });
    rt.backend.refuses_position = Some(|rect: crate::Rect| rect.x != CENTER.x + 100);

    let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
    assert!(status.failed > 0);
    assert_eq!(rt.workspaces.floating_workspace_of(&routed), None);
    assert_eq!(rt.workspaces.workspace_of_any(&routed), None);
    assert!(!rt.parked.contains_key(&routed));

    rt.backend.refuses_position = None;
    let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
    assert_eq!(status.failed, 0);
    assert_eq!(rt.workspaces.floating_workspace_of(&routed), Some(ws(9)));
    assert!(rt.parked.contains_key(&routed));
}

#[test]
fn pending_launch_float_retries_on_launch_workspace_when_first_park_fails() {
    let rules = r#"
[[rules]]
bundle_id = "com.example.LaunchFloat"
action = "float"
"#;
    let mut rt = fixture(rules, &[(61, LEFT), (91, RIGHT)]);
    act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
    rt.pending_launches.insert(
        "com.example.launchfloat".into(),
        crate::app::switching::PendingLaunch::unreserved(
            "com.example.LaunchFloat",
            ws(9),
            rt.backend.now(),
        ),
    );
    let launched = id(53);
    let opened = inset(CENTER);
    rt.backend.frames.insert(launched.clone(), opened);
    rt.backend
        .observation
        .as_mut()
        .unwrap()
        .applications
        .push(crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: launched.app.clone(),
                bundle_id: "com.example.LaunchFloat".into(),
            },
            focused: Some(launched.clone()),
            windows: vec![crate::ObservedWindow {
                id: launched.clone(),
                frame: opened,
                resizable: true,
                title: None,
                document: None,
            }],
        });
    rt.backend.refuses_position = Some(|rect: crate::Rect| rect.x != CENTER.x + 100);

    let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
    assert!(status.failed > 0);
    assert_eq!(rt.workspaces.floating_workspace_of(&launched), None);
    assert_eq!(
        rt.pending_launch_workspace("com.example.LaunchFloat"),
        Some(ws(9)),
        "rolled-back float park must not satisfy pending launch"
    );

    rt.backend.refuses_position = None;
    let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
    assert_eq!(status.failed, 0);
    assert_eq!(rt.workspaces.floating_workspace_of(&launched), Some(ws(9)));
    assert!(rt.parked.contains_key(&launched));
    assert_eq!(
        rt.pending_launch_workspace("com.example.LaunchFloat"),
        None,
        "successful float park satisfies pending launch"
    );
}

#[test]
fn pending_launch_two_floats_keeps_pending_when_claimant_park_fails() {
    for (label, rules, float_new) in [
        (
            "float-rule",
            r#"
[[rules]]
bundle_id = "com.example.LaunchFloat"
action = "float"
"#,
            false,
        ),
        ("float-new-windows", "", true),
    ] {
        for reverse_cycle2 in [false, true] {
            let mut rt = fixture(rules, &[(61, LEFT), (91, RIGHT)]);
            if float_new {
                rt.config = Config::parse(
                    "version = 1\n[settings]\nlayout = 'columns'\nmouse_follows_focus = 'display'\nfloat_new_windows = true\n[labs]\nscratchpad = true\n[[workspaces]]\nworkspace = 9\nmonitor = 'right'\n[[workspaces]]\nworkspace = 10\nmonitor = 'right'\n",
                )
                .unwrap();
            }
            act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
            rt.pending_launches.insert(
                "com.example.launchfloat".into(),
                crate::app::switching::PendingLaunch::unreserved(
                    "com.example.LaunchFloat",
                    ws(9),
                    rt.backend.now(),
                ),
            );
            let claimant = id(53);
            let sibling = crate::PhysicalWindowId {
                app: claimant.app.clone(),
                window_id: 54,
            };
            let opened = inset(CENTER);
            let sibling_frame = crate::Rect {
                x: opened.x + 160,
                y: opened.y + 120,
                ..opened
            };
            rt.backend.frames.insert(claimant.clone(), opened);
            rt.backend.frames.insert(sibling.clone(), sibling_frame);
            let obs_claimant = crate::ObservedWindow {
                id: claimant.clone(),
                frame: opened,
                resizable: true,
                title: None,
                document: None,
            };
            let obs_sibling = crate::ObservedWindow {
                id: sibling.clone(),
                frame: sibling_frame,
                resizable: true,
                title: None,
                document: None,
            };
            rt.backend.observation.as_mut().unwrap().applications.push(
                crate::AppObservation::Complete {
                    app: crate::ObservedApplication {
                        id: claimant.app.clone(),
                        bundle_id: "com.example.LaunchFloat".into(),
                    },
                    focused: Some(claimant.clone()),
                    windows: vec![obs_claimant.clone(), obs_sibling.clone()],
                },
            );
            rt.backend.refuses_position = Some(|rect: crate::Rect| rect.x != CENTER.x + 100);

            let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
            assert!(status.failed > 0, "{label} rev={reverse_cycle2}");
            assert_eq!(
                rt.workspaces.floating_workspace_of(&claimant),
                None,
                "{label} rev={reverse_cycle2}"
            );
            let sibling_ws = rt
                .workspaces
                .floating_workspace_of(&sibling)
                .expect("second float should be adopted visibly");
            assert_ne!(sibling_ws, ws(9), "{label} rev={reverse_cycle2}");
            assert_eq!(
                rt.pending_launch_workspace("com.example.LaunchFloat"),
                Some(ws(9)),
                "visible sibling must not satisfy pending launch when claimant park rolled back: {label} rev={reverse_cycle2}"
            );

            // Cycle 2: allow parking again; test both [claimant, sibling] and [sibling, claimant].
            rt.backend.refuses_position = None;
            if reverse_cycle2 {
                let app_obs = rt
                    .backend
                    .observation
                    .as_mut()
                    .unwrap()
                    .applications
                    .iter_mut()
                    .find(|entry| entry.app_id() == &claimant.app)
                    .unwrap();
                if let crate::AppObservation::Complete { windows, .. } = app_obs {
                    *windows = vec![obs_sibling, obs_claimant];
                }
            }
            let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
            assert_eq!(status.failed, 0, "{label} rev={reverse_cycle2}");
            assert_eq!(
                rt.workspaces.floating_workspace_of(&claimant),
                Some(ws(9)),
                "claimant must retry and land on launch target workspace: {label} rev={reverse_cycle2}"
            );
            assert!(
                rt.parked.contains_key(&claimant),
                "claimant must be parked on hidden launch target: {label} rev={reverse_cycle2}"
            );
            assert_eq!(
                rt.workspaces.floating_workspace_of(&sibling),
                Some(sibling_ws),
                "sibling must remain on its visible workspace: {label} rev={reverse_cycle2}"
            );
            assert!(!rt.parked.contains_key(&sibling));
            assert_eq!(
                rt.pending_launch_workspace("com.example.LaunchFloat"),
                None,
                "successful claimant park on cycle 2 must satisfy pending launch: {label} rev={reverse_cycle2}"
            );
        }
    }
}

#[test]
fn detached_tab_float_keeps_target_workspace_when_first_park_fails() {
    let mut rt = fixture("", &[(61, LEFT), (91, RIGHT)]);
    act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
    let source = id(61);
    let detached = crate::PhysicalWindowId {
        app: source.app.clone(),
        window_id: 62,
    };
    let opened = inset(CENTER);
    rt.backend.focused = Some(source.clone());
    rt.backend.frontmost = Some(source.app.clone());
    rt.backend.tab_detach = Some(FakeTabDetach::Silent);
    act(
        &mut rt,
        WorkerAction::MoveTab {
            target: ws(9),
            follow: false,
        },
    );
    assert!(rt.tab_detach.is_some());

    // Add the detached tab as a non-resizable float and make its initial park fail.
    rt.backend.frames.insert(detached.clone(), opened);
    let obs = rt.backend.observation.as_mut().unwrap();
    let app_entry = obs
        .applications
        .iter_mut()
        .find(|entry| entry.app_id() == &source.app)
        .unwrap();
    if let crate::AppObservation::Complete { windows, .. } = app_entry {
        windows.push(crate::ObservedWindow {
            id: detached.clone(),
            frame: opened,
            resizable: false,
            title: None,
            document: None,
        });
    }
    rt.backend.refuses_position = Some(|rect: crate::Rect| rect.x != CENTER.x + 100);

    let status = rt.cycle(monitors(), &AtomicBool::new(false)).unwrap();
    assert!(status.failed > 0);
    assert_eq!(
        rt.workspaces.floating_workspace_of(&detached),
        Some(ws(9)),
        "detached tab float must retain its consumed target workspace on failed park"
    );
}

#[test]
fn residency_mutators_do_not_double_register_already_tiled_window() {
    let mut workspaces = Workspaces::default();
    let tiled = id(77);
    let other_float = id(78);
    workspaces.adopt_tile(
        tiled.clone(),
        WorkspaceId::ONE,
        crate::config::LayoutMode::Columns,
        CENTER,
        None,
    );
    workspaces.float(
        other_float.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );

    workspaces.own_floating(tiled.clone(), WorkspaceId::TWO);
    workspaces.float(
        tiled.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    workspaces.float_former_tile(
        tiled.clone(),
        WorkspaceId::TWO,
        crate::workspace::FloatCause::Manual,
    );
    assert!(!workspaces.hand_float_to(&other_float, &tiled));
    assert!(!workspaces.stash(tiled.clone(), None));

    assert_eq!(workspaces.workspace_of(&tiled), Some(WorkspaceId::ONE));
    assert_eq!(workspaces.floating_workspace_of(&tiled), None);
    assert!(!workspaces.is_former_tile(&tiled));
    assert_eq!(
        workspaces.floating_workspace_of(&other_float),
        Some(WorkspaceId::TWO),
        "failed hand_float_to onto tiled target must keep source float intact"
    );
    assert_eq!(
        workspaces.residency(&tiled),
        Some(crate::workspace::Residency::Tiled {
            workspace: WorkspaceId::ONE,
        })
    );
}

#[test]
fn persist_workspace_state_if_changed_returns_err_and_leaves_disk_untouched() {
    let mut rt = fixture("", &[(61, LEFT)]);
    let before = rt.persisted_workspace_state.clone();
    let disk_before = rt.backend.workspace_state.clone();
    let dup = id(88);
    rt.workspaces
        .engine_mut(WorkspaceId::ONE)
        .insert_slot(crate::Slot {
            id: crate::SlotId(99),
            binding: crate::BindingState::Bound(dup.clone()),
        });
    rt.workspaces
        .engine_mut(WorkspaceId::TWO)
        .insert_slot(crate::Slot {
            id: crate::SlotId(100),
            binding: crate::BindingState::Bound(dup),
        });

    let err = rt.persist_workspace_state_if_changed().unwrap_err();
    assert!(err.contains("owned by multiple workspaces"), "{err}");
    assert_eq!(rt.persisted_workspace_state, before);
    assert_eq!(rt.backend.workspace_state, disk_before);

    // Repeating with the same invalid state still returns Err without touching disk.
    let err2 = rt.persist_workspace_state_if_changed().unwrap_err();
    assert_eq!(err2, err);
    assert_eq!(rt.persisted_workspace_state, before);
    assert_eq!(rt.backend.workspace_state, disk_before);

    // Automatic cycle() logs best-effort without aborting status building, and keeps disk untouched.
    let dup = id(88);
    rt.backend.frames.insert(dup.clone(), inset(CENTER));
    rt.backend.observation.as_mut().unwrap().applications.push(
        crate::AppObservation::Unavailable {
            app: dup.app.clone(),
            error: "busy".into(),
        },
    );
    assert!(rt.cycle(monitors(), &AtomicBool::new(false)).is_ok());
    assert!(rt.workspaces.state().validate().is_err());
    assert_eq!(rt.persisted_workspace_state, before);
    assert_eq!(rt.backend.workspace_state, disk_before);
}

#[test]
fn pending_launch_satisfied_by_claimant_closed_sibling_and_title_route() {
    // Part A: when a rolled-back float claimant closes on cycle 2, its visible sibling
    // satisfies the pending launch immediately (for both action = "float" and float_new_windows).
    for (label, rules, float_new) in [
        (
            "float-rule",
            "[[rules]]\nbundle_id = \"com.example.LaunchFloat\"\naction = \"float\"\n",
            false,
        ),
        ("float-new-windows", "", true),
    ] {
        let mut rt = fixture(rules, &[(61, LEFT), (91, RIGHT)]);
        if float_new {
            rt.config = Config::parse(
                "version = 1\n[settings]\nlayout = 'columns'\nmouse_follows_focus = 'display'\nfloat_new_windows = true\n[labs]\nscratchpad = true\n[[workspaces]]\nworkspace = 9\nmonitor = 'right'\n[[workspaces]]\nworkspace = 10\nmonitor = 'right'\n",
            )
            .unwrap();
        }
        act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
        rt.pending_launches.insert(
            "com.example.launchfloat".into(),
            crate::app::switching::PendingLaunch::unreserved(
                "com.example.LaunchFloat",
                ws(9),
                rt.backend.now(),
            ),
        );
        let claimant = id(53);
        let sibling = crate::PhysicalWindowId {
            app: claimant.app.clone(),
            window_id: 54,
        };
        let opened = inset(CENTER);
        let sibling_frame = crate::Rect {
            x: opened.x + 160,
            ..opened
        };
        rt.backend.frames.insert(claimant.clone(), opened);
        rt.backend.frames.insert(sibling.clone(), sibling_frame);
        let obs_sibling = crate::ObservedWindow {
            id: sibling.clone(),
            frame: sibling_frame,
            resizable: true,
            title: None,
            document: None,
        };
        rt.backend.observation.as_mut().unwrap().applications.push(
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: claimant.app.clone(),
                    bundle_id: "com.example.LaunchFloat".into(),
                },
                focused: Some(claimant.clone()),
                windows: vec![
                    crate::ObservedWindow {
                        id: claimant.clone(),
                        frame: opened,
                        resizable: true,
                        title: None,
                        document: None,
                    },
                    obs_sibling.clone(),
                ],
            },
        );
        rt.backend.refuses_position = Some(|rect: crate::Rect| rect.x != CENTER.x + 100);
        assert!(
            rt.cycle(monitors(), &AtomicBool::new(false))
                .unwrap()
                .failed
                > 0
        );
        assert_eq!(
            rt.pending_launch_workspace("com.example.LaunchFloat"),
            Some(ws(9)),
            "{label}"
        );

        // Claimant closes before cycle 2; only its already-adopted visible sibling remains.
        rt.backend.refuses_position = None;
        rt.backend.frames.remove(&claimant);
        let app_obs = rt
            .backend
            .observation
            .as_mut()
            .unwrap()
            .applications
            .iter_mut()
            .find(|entry| entry.app_id() == &claimant.app)
            .unwrap();
        if let crate::AppObservation::Complete {
            focused, windows, ..
        } = app_obs
        {
            *focused = Some(sibling.clone());
            *windows = vec![obs_sibling];
        }
        assert_eq!(
            rt.cycle(monitors(), &AtomicBool::new(false))
                .unwrap()
                .failed,
            0
        );
        assert_eq!(
            rt.pending_launch_workspace("com.example.LaunchFloat"),
            None,
            "visible sibling must satisfy launch after claimant closes: {label}"
        );
    }

    // Part B: a title-routed default-float window landing on ws(5) != raw_target (ws(9))
    // satisfies the pending launch without getting stuck with claimant_failed = true.
    let mut rt = fixture("", &[(61, LEFT), (91, RIGHT)]);
    rt.config = Config::parse(
        "version = 1\n[settings]\nlayout = 'columns'\nmouse_follows_focus = 'display'\nfloat_new_windows = true\n[labs]\nscratchpad = true\n[[workspaces]]\nworkspace = 9\nmonitor = 'right'\n[[workspaces]]\nworkspace = 10\nmonitor = 'right'\n[[rules]]\nbundle_id = 'com.example.TitleFloat'\ntitle_contains = 'Inspector'\naction = 'route'\nworkspace = 5\n",
    )
    .unwrap();
    act(&mut rt, WorkerAction::SwitchWorkspace(ws(10)));
    rt.pending_launches.insert(
        "com.example.titlefloat".into(),
        crate::app::switching::PendingLaunch::unreserved(
            "com.example.TitleFloat",
            ws(9),
            rt.backend.now(),
        ),
    );
    let win = id(55);
    let opened = inset(CENTER);
    rt.backend.frames.insert(win.clone(), opened);
    rt.backend
        .observation
        .as_mut()
        .unwrap()
        .applications
        .push(crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: win.app.clone(),
                bundle_id: "com.example.TitleFloat".into(),
            },
            focused: Some(win.clone()),
            windows: vec![crate::ObservedWindow {
                id: win.clone(),
                frame: opened,
                resizable: true,
                title: Some("Inspector".into()),
                document: None,
            }],
        });
    assert_eq!(
        rt.cycle(monitors(), &AtomicBool::new(false))
            .unwrap()
            .failed,
        0
    );
    assert_eq!(rt.workspaces.floating_workspace_of(&win), Some(ws(5)));
    assert_eq!(
        rt.pending_launch_workspace("com.example.TitleFloat"),
        None,
        "title-routed float landing on ws(5) must satisfy pending launch targeting ws(9)"
    );
}
