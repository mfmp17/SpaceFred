use super::*;

#[test]
fn ambiguous_frame_mismatched_native_tab_reserves_slot_then_replaces_tile() {
    let cancelled = AtomicBool::new(false);
    let tab_a = app_window(34, 340);
    let tab_b = app_window(34, 341);
    let mismatched = rect(220, 180, 620, 420);

    let mut backend = FakeBackend::default();
    backend.frames.insert(tab_a.clone(), frame(1));
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            tab_a.app.clone(),
            "com.mitchellh.ghostty",
            Some(tab_a.clone()),
            vec![obs(&tab_a, frame(1))],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tab_a);
    rt.cycle(outputs(), &cancelled).unwrap();
    let tile_rect = rt.backend.frames[&tab_a];

    // `tab_a` disappears and `tab_b` appears with a temporarily mismatched AX frame.
    // Must NOT float `tab_b`; reconciliation reserves `tab_a`'s slot as `Unresolved`!
    rt.backend.frames.remove(&tab_a);
    rt.backend.frames.insert(tab_b.clone(), mismatched);
    rt.backend.focused = Some(tab_b.clone());
    rt.backend.frontmost = Some(tab_b.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![complete_app(
            tab_b.app.clone(),
            "com.mitchellh.ghostty",
            Some(tab_b.clone()),
            vec![obs(&tab_b, mismatched)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        !rt.workspaces.is_manual_float(&tab_b),
        "temporarily mismatched incoming native tab must not become a permanent manual float"
    );

    // Next cycle: `tab_b`'s frame settles to match the tile -> binds into the tiled slot!
    rt.backend.frames.insert(tab_b.clone(), tile_rect);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            tab_b.app.clone(),
            "com.mitchellh.ghostty",
            Some(tab_b.clone()),
            vec![obs(&tab_b, tile_rect)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&tab_b), Some(WorkspaceId::ONE));
    assert!(!rt.workspaces.is_manual_float(&tab_b));
}

#[test]
fn minimized_tile_returns_tiled_and_resumes_monocle_under_float_new_windows() {
    let cancelled = AtomicBool::new(false);
    let tile = app_window(35, 350);
    let mut backend = FakeBackend::default();
    backend.frames.insert(tile.clone(), frame(1));
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tile);
    rt.workspaces
        .set_deck(WorkspaceId::ONE, crate::workspace::DeckMode::Monocle);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            Some(tile.clone()),
            vec![obs(&tile, frame(1))],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    let tile_rect = rt.backend.frames[&tile];

    // User minimizes `tile` (Cmd+M): slot is released while server frame still lists it.
    rt.backend.set_aside.insert(tile.clone());
    rt.backend.ordered_out.insert(tile.window_id);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            None,
            vec![],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&tile), None);

    // User unminimizes `tile`: returns TILED and resumes Monocle instead of floating!
    rt.backend.set_aside.remove(&tile);
    rt.backend.ordered_out.remove(&tile.window_id);
    rt.backend.focused = Some(tile.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            Some(tile.clone()),
            vec![obs(&tile, tile_rect)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&tile), Some(WorkspaceId::ONE));
    assert!(!rt.workspaces.is_manual_float(&tile));
    assert!(rt.workspaces.deck(WorkspaceId::ONE).is_monocle());
}

#[test]
fn setup_tour_arrange_tiles_previously_default_floated_windows() {
    use crate::onboarding_plan::{ArrangedApp, ArrangedSlot, Arrangement};

    let cancelled = AtomicBool::new(false);
    let win = app_window(36, 360);
    let native = rect(140, 100, 600, 420);
    let mut backend = FakeBackend::default();
    backend.frames.insert(win.clone(), native);
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            win.app.clone(),
            "com.example.Editor",
            Some(win.clone()),
            vec![obs(&win, native)],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    // Initial cycle adopts `win` as a manual float under `float_new_windows = true`.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_manual_float(&win));

    // Setup tour arranges `com.example.Editor` as a tile on Workspace 1.
    let plan = Arrangement {
        apps: vec![ArrangedApp {
            bundle_id: "com.example.Editor".into(),
            slots: vec![ArrangedSlot::Tile(WorkspaceId::ONE)],
        }],
    };
    rt.arrange(&plan, outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&win), Some(WorkspaceId::ONE));
    assert!(!rt.workspaces.is_manual_float(&win));
}

#[test]
fn desktop_space_round_trip_restores_saved_tiles_while_brand_new_window_floats() {
    let cancelled = AtomicBool::new(false);
    let left = app_window(40, 400);
    let right = app_window(41, 401);
    let extra = app_window(42, 402);
    let extra_native = rect(200, 150, 460, 320);

    let mut backend = FakeBackend::default();
    backend.frames.insert(left.clone(), rect(0, 0, 500, 800));
    backend.frames.insert(right.clone(), rect(500, 0, 500, 800));
    backend.focused = Some(left.clone());
    backend.frontmost = Some(left.app.clone());
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &left);
    bind(&mut rt, WorkspaceId::ONE, &right);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![
            complete_app(
                left.app.clone(),
                "com.example.Left",
                Some(left.clone()),
                vec![obs(&left, rect(0, 0, 500, 800))],
            ),
            complete_app(
                right.app.clone(),
                "com.example.Right",
                None,
                vec![obs(&right, rect(500, 0, 500, 800))],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();

    // Swipe away to an empty macOS Desktop Space: both tiles stay in `server_frames` (ordered out)
    // while disappearing from `onscreen_window_frames` and `observation`.
    rt.backend.ordered_out.insert(left.window_id);
    rt.backend.ordered_out.insert(right.window_id);
    rt.backend.focused = None;
    rt.backend.frontmost = None;
    rt.backend.space_changed_at = Some(rt.backend.now());
    rt.backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(20));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![
            complete_app(left.app.clone(), "com.example.Left", None, vec![]),
            complete_app(right.app.clone(), "com.example.Right", None, vec![]),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.space_transition.departed_layouts.contains_window(&left));
    assert!(rt.space_transition.departed_layouts.contains_window(&right));

    // Return to original Desktop Space WITH a brand-new third window arriving alongside them:
    // `left` and `right` MUST restore tiled (not float!), while `extra` floats!
    rt.backend.ordered_out.remove(&left.window_id);
    rt.backend.ordered_out.remove(&right.window_id);
    rt.backend.frames.insert(extra.clone(), extra_native);
    rt.backend.focused = Some(extra.clone());
    rt.backend.frontmost = Some(extra.app.clone());
    rt.backend.space_changed_at = Some(rt.backend.now());
    rt.backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(20));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![
            complete_app(
                left.app.clone(),
                "com.example.Left",
                None,
                vec![obs(&left, rect(0, 0, 500, 800))],
            ),
            complete_app(
                right.app.clone(),
                "com.example.Right",
                None,
                vec![obs(&right, rect(500, 0, 500, 800))],
            ),
            complete_app(
                extra.app.clone(),
                "com.example.Extra",
                Some(extra.clone()),
                vec![obs(&extra, extra_native)],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&left), Some(WorkspaceId::ONE));
    assert_eq!(rt.workspaces.workspace_of(&right), Some(WorkspaceId::ONE));
    assert!(rt.workspaces.is_manual_float(&extra));
    assert_eq!(rt.backend.frames[&extra], extra_native);
}

#[test]
fn unresolved_ghostty_candidate_expiry_floats_at_native_frame() {
    let cancelled = AtomicBool::new(false);
    let tab_a = app_window(43, 430);
    let other = app_window(44, 440);
    let win_b = app_window(43, 431);
    let native = rect(220, 180, 520, 360);

    let mut backend = FakeBackend::default();
    backend.frames.insert(tab_a.clone(), rect(0, 0, 500, 800));
    backend.frames.insert(other.clone(), rect(500, 0, 500, 800));
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![
            complete_app(
                tab_a.app.clone(),
                "com.mitchellh.ghostty",
                Some(tab_a.clone()),
                vec![obs(&tab_a, rect(0, 0, 500, 800))],
            ),
            complete_app(
                other.app.clone(),
                "com.example.Other",
                None,
                vec![obs(&other, rect(500, 0, 500, 800))],
            ),
        ],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tab_a);
    bind(&mut rt, WorkspaceId::ONE, &other);
    rt.cycle(outputs(), &cancelled).unwrap();

    // `tab_a` disappears while genuinely new `win_b` stays at its mismatched native frame past
    // `GHOSTTY_REPLACEMENT_SETTLE_CYCLES` (`3`).
    rt.backend.frames.remove(&tab_a);
    rt.backend.frames.insert(win_b.clone(), native);
    rt.backend.focused = Some(win_b.clone());
    rt.backend.frontmost = Some(win_b.app.clone());
    for cycle in 2..=6 {
        let other_frame = rt.backend.frames[&other];
        rt.backend.observation = Some(crate::NativeObservation {
            cycle,
            mouse_down: false,
            applications: vec![
                complete_app(
                    win_b.app.clone(),
                    "com.mitchellh.ghostty",
                    Some(win_b.clone()),
                    vec![obs(&win_b, native)],
                ),
                complete_app(
                    other.app.clone(),
                    "com.example.Other",
                    None,
                    vec![obs(&other, other_frame)],
                ),
            ],
        });
        rt.cycle(outputs(), &cancelled).unwrap();
    }
    assert!(
        rt.workspaces.is_manual_float(&win_b),
        "expired Unresolved candidate must float"
    );
    assert_eq!(rt.workspaces.workspace_of(&win_b), None);
    assert_eq!(
        rt.backend.frames[&win_b], native,
        "expired candidate must keep its native frame"
    );
    assert_eq!(rt.workspaces.workspace_of(&other), Some(WorkspaceId::ONE));
}

#[test]
fn transient_non_resizable_new_window_stays_floating_while_former_tile_retiles() {
    let cancelled = AtomicBool::new(false);
    let fresh = app_window(45, 450);
    let tiled = app_window(46, 460);
    let native = rect(150, 120, 540, 380);
    let mut fresh_obs = obs(&fresh, native);
    fresh_obs.resizable = false;

    let mut backend = FakeBackend::default();
    backend.frames.insert(fresh.clone(), native);
    backend.frames.insert(tiled.clone(), frame(1));
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tiled);

    // Cycle 1: `fresh` opens non-resizable (modal sheet), `tiled` is tiled.
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![
            complete_app(
                fresh.app.clone(),
                "com.example.Fresh",
                Some(fresh.clone()),
                vec![fresh_obs],
            ),
            complete_app(
                tiled.app.clone(),
                "com.example.Tiled",
                None,
                vec![obs(&tiled, frame(1))],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(!rt.workspaces.is_manual_float(&fresh));
    assert_eq!(
        rt.workspaces.floating_workspace_of(&fresh),
        Some(WorkspaceId::ONE)
    );

    // Cycle 2: `fresh`'s sheet closes -> upgrades to manual float; an explicit float rule floats
    // both existing tile `tiled` (marking `former_tile`) and brand-new `rule_born` (not former).
    let rule_born = app_window(46, 461);
    rt.backend.frames.insert(rule_born.clone(), native);
    rt.config = float_default_config(
        "\n[[rules]]\nbundle_id = \"com.example.Tiled\"\naction = \"float\"\n",
    );
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![
            complete_app(
                fresh.app.clone(),
                "com.example.Fresh",
                Some(fresh.clone()),
                vec![obs(&fresh, native)],
            ),
            complete_app(
                tiled.app.clone(),
                "com.example.Tiled",
                None,
                vec![
                    obs(&tiled, rt.backend.frames[&tiled]),
                    obs(&rule_born, native),
                ],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        rt.workspaces.is_manual_float(&fresh),
        "new auto-float must upgrade to manual when sheet closes"
    );
    assert_eq!(
        rt.workspaces.floating_workspace_of(&tiled),
        Some(WorkspaceId::ONE)
    );
    assert!(!rt.workspaces.is_manual_float(&tiled));
    assert!(rt.workspaces.is_former_tile(&tiled));
    assert_eq!(
        rt.workspaces.floating_workspace_of(&rule_born),
        Some(WorkspaceId::ONE)
    );
    assert!(!rt.workspaces.is_manual_float(&rule_born));
    assert!(!rt.workspaces.is_former_tile(&rule_born));

    // Cycle 3: removing the float rule re-tiles former tile `tiled` while upgrading `rule_born`
    // to a manual float under `float_new_windows = true`.
    rt.config = float_default_config("");
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![
            complete_app(
                fresh.app.clone(),
                "com.example.Fresh",
                None,
                vec![obs(&fresh, native)],
            ),
            complete_app(
                tiled.app.clone(),
                "com.example.Tiled",
                Some(tiled.clone()),
                vec![
                    obs(&tiled, rt.backend.frames[&tiled]),
                    obs(&rule_born, native),
                ],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&tiled), Some(WorkspaceId::ONE));
    assert!(rt.workspaces.is_manual_float(&rule_born));
    assert!(rt.workspaces.is_manual_float(&fresh));
}

#[test]
fn recalled_float_keeps_splash_automatic_and_updates_same_snapshot_route_ownership() {
    let cancelled = AtomicBool::new(false);
    let v1 = app_window(47, 470);
    let v2_splash = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 48,
            launched_at: 2,
        },
        window_id: 471,
    };
    let v2_main = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 48,
            launched_at: 2,
        },
        window_id: 472,
    };
    let v3_recalled = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 49,
            launched_at: 3,
        },
        window_id: 473,
    };
    let v3_extra = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 49,
            launched_at: 3,
        },
        window_id: 474,
    };
    let native = rect(140, 100, 500, 380);

    let mut backend = FakeBackend::default();
    backend.frames.insert(v1.clone(), native);
    backend.running_apps = Some(HashSet::from([v1.app.clone()]));
    let mut rt = runtime(backend);
    rt.restore_window_memory(crate::window_memory::WindowMemory::default());
    rt.config = float_default_config(
        "\n[[rules]]\nbundle_id = \"com.example.Ide\"\naction = \"route\"\nworkspace = 2\n",
    );
    for c in 1..=2 {
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: c,
            mouse_down: false,
            applications: vec![complete_app(
                v1.app.clone(),
                "com.example.Ide",
                Some(v1.clone()),
                vec![obs(&v1, native)],
            )],
        });
        rt.cycle(outputs(), &cancelled).unwrap();
    }
    rt.backend.advance(crate::app::memory::MEMORY_SETTLE);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            v1.app.clone(),
            "com.example.Ide",
            Some(v1.clone()),
            vec![obs(&v1, native)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();

    // Quit v1, relaunch v2 with non-resizable splash first -> stays Automatic, does not consume route.
    rt.backend.running_apps = Some(HashSet::from([v2_splash.app.clone()]));
    rt.backend.frames.clear();
    rt.backend
        .frames
        .insert(v2_splash.clone(), rect(300, 260, 300, 180));
    let mut splash_obs = obs(&v2_splash, rect(300, 260, 300, 180));
    splash_obs.resizable = false;
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 4,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Terminated { app: v1.app },
            complete_app(
                v2_splash.app.clone(),
                "com.example.Ide",
                Some(v2_splash.clone()),
                vec![splash_obs.clone()],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(
        !rt.workspaces.is_manual_float(&v2_splash),
        "non-resizable splash must stay Automatic"
    );
    rt.backend.frames.insert(v2_main.clone(), native);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 5,
        mouse_down: false,
        applications: vec![complete_app(
            v2_splash.app.clone(),
            "com.example.Ide",
            Some(v2_main.clone()),
            vec![splash_obs, obs(&v2_main, native)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.floating_workspace_of(&v2_main),
        Some(WorkspaceId::TWO)
    );

    // Quit v2, relaunch v3 with recalled resizable float + brand-new sibling in the SAME snapshot:
    // sibling stays on active workspace 1 because v3_recalled took manual route ownership.
    rt.backend.running_apps = Some(HashSet::from([v3_recalled.app.clone()]));
    rt.backend.frames.clear();
    rt.backend.frames.insert(v3_recalled.clone(), native);
    rt.backend
        .frames
        .insert(v3_extra.clone(), rect(180, 140, 480, 340));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 6,
        mouse_down: false,
        applications: vec![
            crate::AppObservation::Terminated { app: v2_splash.app },
            complete_app(
                v3_recalled.app.clone(),
                "com.example.Ide",
                Some(v3_extra.clone()),
                vec![
                    obs(&v3_recalled, native),
                    obs(&v3_extra, rect(180, 140, 480, 340)),
                ],
            ),
        ],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.floating_workspace_of(&v3_recalled),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        rt.workspaces.floating_workspace_of(&v3_extra),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn setup_tour_arrange_preserves_manual_float_when_off_and_scratchpad_when_on() {
    use crate::onboarding_plan::{ArrangedApp, ArrangedSlot, Arrangement};

    let cancelled = AtomicBool::new(false);
    let manual = app_window(50, 500);
    let pad = app_window(51, 510);
    let native = rect(140, 100, 600, 420);
    let mut backend = FakeBackend::default();
    backend.frames.insert(manual.clone(), native);
    backend.frames.insert(pad.clone(), native);
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![
            complete_app(
                manual.app.clone(),
                "com.example.Manual",
                Some(manual.clone()),
                vec![obs(&manual, native)],
            ),
            complete_app(
                pad.app.clone(),
                "com.example.Pad",
                None,
                vec![obs(&pad, native)],
            ),
        ],
    });
    let mut rt = runtime(backend);
    rt.workspaces.float(
        manual.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    rt.workspaces.stash(pad.clone(), None);
    rt.workspaces.show_scratchpad(&pad, WorkspaceId::ONE);

    let plan = Arrangement {
        apps: vec![
            ArrangedApp {
                bundle_id: "com.example.Manual".into(),
                slots: vec![ArrangedSlot::Tile(WorkspaceId::ONE)],
            },
            ArrangedApp {
                bundle_id: "com.example.Pad".into(),
                slots: vec![ArrangedSlot::Tile(WorkspaceId::ONE)],
            },
        ],
    };
    rt.arrange(&plan, outputs(), &cancelled).unwrap();
    assert!(
        rt.workspaces.is_manual_float(&manual),
        "manual float must stay floating when float_new_windows = false"
    );
    assert_eq!(rt.workspaces.workspace_of(&manual), None);

    rt.config = float_default_config("");
    rt.arrange(&plan, outputs(), &cancelled).unwrap();
    assert!(
        matches!(
            rt.workspaces.residency(&pad),
            Some(crate::workspace::Residency::Scratchpad { .. })
        ),
        "summoned scratchpad window must not be stripped by arrange()"
    );
}

#[test]
fn minimized_tile_returning_briefly_non_resizable_retiles_and_resumes_monocle() {
    let cancelled = AtomicBool::new(false);
    let tile = app_window(52, 520);
    let mut backend = FakeBackend::default();
    backend.frames.insert(tile.clone(), frame(1));
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    bind(&mut rt, WorkspaceId::ONE, &tile);
    rt.workspaces
        .set_deck(WorkspaceId::ONE, crate::workspace::DeckMode::Monocle);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            Some(tile.clone()),
            vec![obs(&tile, frame(1))],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    let tile_rect = rt.backend.frames[&tile];

    // Minimize `tile` (Cmd+M).
    rt.backend.set_aside.insert(tile.clone());
    rt.backend.ordered_out.insert(tile.window_id);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 2,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            None,
            vec![],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&tile), None);

    // Unminimize with a transient `resizable = false` snapshot (automatic float).
    rt.backend.set_aside.remove(&tile);
    rt.backend.ordered_out.remove(&tile.window_id);
    let mut returning_obs = obs(&tile, tile_rect);
    returning_obs.resizable = false;
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 3,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            Some(tile.clone()),
            vec![returning_obs],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_former_tile(&tile));
    assert!(!rt.workspaces.is_manual_float(&tile));

    // Next cycle: `resizable` settles back to `true` -> must re-tile and resume Monocle!
    rt.backend.focused = Some(tile.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 4,
        mouse_down: false,
        applications: vec![complete_app(
            tile.app.clone(),
            "com.example.Term",
            Some(tile.clone()),
            vec![obs(&tile, tile_rect)],
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&tile), Some(WorkspaceId::ONE));
    assert!(!rt.workspaces.is_manual_float(&tile));
    assert!(rt.workspaces.deck(WorkspaceId::ONE).is_monocle());
}

#[test]
fn detached_tab_floats_on_target_under_float_new_windows_and_respects_tile_rule() {
    let cancelled = AtomicBool::new(false);
    let source = app_window(53, 530);
    let detached = app_window(53, 531);
    let native = rect(160, 120, 560, 400);
    let mut backend = FakeBackend::default();
    backend.frames.insert(source.clone(), native);
    backend.focused = Some(source.clone());
    backend.frontmost = Some(source.app.clone());
    backend.tab_detach = Some(FakeTabDetach::NewWindow(detached.clone(), native));
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            source.app.clone(),
            "com.example.Browser",
            Some(source.clone()),
            vec![obs(&source, native)],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.workspaces.is_manual_float(&source));

    rt.move_tab(WorkspaceId::TWO, false, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt.workspaces.floating_workspace_of(&detached),
        Some(WorkspaceId::TWO)
    );
    assert!(rt.workspaces.is_manual_float(&detached));
    assert!(rt.parked.contains_key(&detached));

    // With an explicit `action = "tile"` rule, a newly detached tab tiles on the target.
    let detached2 = app_window(53, 532);
    rt.config = float_default_config(
        "\n[[rules]]\nbundle_id = \"com.example.Browser\"\naction = \"tile\"\n",
    );
    rt.backend.focused = Some(source.clone());
    rt.backend.tab_detach = Some(FakeTabDetach::NewWindow(detached2.clone(), native));
    rt.move_tab(WorkspaceId::THREE, false, outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt.workspaces.workspace_of(&detached2),
        Some(WorkspaceId::THREE)
    );
}

#[test]
fn setup_tour_arrange_keeps_off_center_float_owned_under_float_new_windows() {
    use crate::onboarding_plan::{ArrangedApp, ArrangedSlot, Arrangement};

    let cancelled = AtomicBool::new(false);
    let win = app_window(54, 540);
    // Center at x = -150 lies outside the managed display [0, 1000).
    let off_center = rect(-400, 100, 500, 360);
    let mut backend = FakeBackend::default();
    backend.frames.insert(win.clone(), off_center);
    backend.observation = Some(crate::NativeObservation {
        cycle: 1,
        mouse_down: false,
        applications: vec![complete_app(
            win.app.clone(),
            "com.example.OffCenter",
            Some(win.clone()),
            vec![obs(&win, off_center)],
        )],
    });
    let mut rt = runtime(backend);
    rt.config = float_default_config("");
    rt.workspaces.float(
        win.clone(),
        WorkspaceId::ONE,
        crate::workspace::FloatCause::Manual,
    );
    let plan = Arrangement {
        apps: vec![ArrangedApp {
            bundle_id: "com.example.OffCenter".into(),
            slots: vec![ArrangedSlot::Tile(WorkspaceId::ONE)],
        }],
    };
    rt.arrange(&plan, outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.workspaces.floating_workspace_of(&win),
        Some(WorkspaceId::ONE),
        "arrange() must not drop residency of a float whose center is off managed displays"
    );
}
