//! `[labs] window_overlay`: the card buttons act on their own window, focused or not.

use super::*;

/// Two tiles on workspace 1, the left one (`window(10)`) focused.
fn two_tiles() -> WorkspaceRuntime<FakeBackend> {
    let windows = [(window(10), frame(50)), (window(20), frame(500))];
    let backend = FakeBackend {
        frames: windows.iter().cloned().collect(),
        focused: Some(window(10)),
        frontmost: Some(window(10).app),
        observation: Some(observation_for_windows(
            "com.example.Test",
            &window(10),
            &windows,
        )),
        ..FakeBackend::default()
    };
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &window(10));
    bind(&mut runtime, WorkspaceId::ONE, &window(20));
    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
    runtime.backend.calls.clear();
    runtime
}

fn run(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    command: WindowOverlayCommand,
) -> UiWindowOverlay {
    let status = runtime
        .window_overlay_command(command, outputs(), &AtomicBool::new(false))
        .unwrap();
    status
        .window_overlay
        .expect("every command answers with the overlay")
}

fn card(overlay: &UiWindowOverlay, id: u32) -> &UiWindowOverlayWindow {
    overlay
        .displays
        .iter()
        .flat_map(|display| &display.windows)
        .find(|card| card.window == window(id))
        .expect("the window has a card")
}

#[test]
fn the_snapshot_lists_each_visible_window_title_free_with_its_swaps() {
    let mut runtime = two_tiles();
    let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);

    let main = &overlay.displays[0];
    assert_eq!(main.id, "main-id");
    assert_eq!(main.workspace, WorkspaceId::ONE);
    assert!(!main.fullscreen);
    assert_eq!(main.screen, outputs().main().frame);
    let left = card(&overlay, 10);
    let right = card(&overlay, 20);
    assert_eq!(left.bundle_id.as_deref(), Some("com.example.Test"));
    assert_eq!((left.floating, left.pinned), (false, false));
    assert_eq!(left.swaps, vec![Direction::Right]);
    assert_eq!(right.swaps, vec![Direction::Left]);
    // Every numbered workspace can be sent to; the first five sit on this display.
    let listed: Vec<_> = main
        .workspaces
        .iter()
        .map(|entry| entry.workspace)
        .collect();
    assert_eq!(listed, WorkspaceId::numbered().collect::<Vec<_>>());
    let one = &main.workspaces[0];
    assert!(one.occupied() && one.on_this_display);
    // Workspace 1 is the one the main display (display 1) shows.
    assert_eq!((one.display, one.visible), (1, true));
    assert!(!main.workspaces[1].visible);
    assert_eq!(one.windows, 2);
    // Two windows of one app name it once.
    assert_eq!(one.apps, vec!["com.example.Test".to_owned()]);
    let six = &main.workspaces[5];
    assert!(!six.occupied() && !six.on_this_display);
    // The secondary display is display 2, and shows workspace 6.
    assert_eq!((six.display, six.visible), (2, true));
    assert!(six.apps.is_empty());
    // The card of the window with keyboard focus says so, and only that one.
    assert!(left.focused && !right.focused);
    // Nothing a window shows but its app: the debug form carries no title field at all.
    assert!(!format!("{overlay:?}").contains("title"));
}

#[test]
fn floating_an_unfocused_window_floats_that_window_not_the_focused_one() {
    let mut runtime = two_tiles();
    let overlay = run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));

    assert_eq!(runtime.workspaces.workspace_of(&window(20)), None);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&window(20)),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.workspace_of(&window(10)),
        Some(WorkspaceId::ONE),
        "the focused window stays a tile"
    );
    assert!(card(&overlay, 20).floating);
    assert!(
        card(&overlay, 10).swaps.is_empty(),
        "a lone tile has no swaps"
    );

    // And back: it tiles again.
    let overlay = run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
    assert_eq!(
        runtime.workspaces.workspace_of(&window(20)),
        Some(WorkspaceId::ONE)
    );
    assert!(!card(&overlay, 20).floating);
}

#[test]
fn pinning_an_unfocused_window_pins_that_window() {
    let mut runtime = two_tiles();
    let overlay = run(&mut runtime, WindowOverlayCommand::TogglePin(window(20)));

    assert!(runtime.workspaces.is_pinned(&window(20)));
    assert!(!runtime.workspaces.is_pinned(&window(10)));
    let pinned = card(&overlay, 20);
    assert!(pinned.pinned && pinned.floating);

    run(&mut runtime, WindowOverlayCommand::TogglePin(window(20)));
    assert!(!runtime.workspaces.is_pinned(&window(20)));
}

#[test]
fn sending_an_unfocused_window_moves_it_without_moving_focus_or_the_pointer() {
    let mut runtime = two_tiles();
    let overlay = run(
        &mut runtime,
        WindowOverlayCommand::MoveTo {
            window: window(20),
            workspace: WorkspaceId::TWO,
        },
    );

    assert_eq!(
        runtime.workspaces.workspace_of(&window(20)),
        Some(WorkspaceId::TWO)
    );
    assert_eq!(
        runtime.workspaces.workspace_of(&window(10)),
        Some(WorkspaceId::ONE)
    );
    assert!(
        overlay.displays[0]
            .windows
            .iter()
            .all(|card| card.window != window(20)),
        "a window sent to a hidden workspace leaves the overlay"
    );
    // The chips say where it went: one window left here, one now there.
    let chips = &overlay.displays[0].workspaces;
    assert_eq!((chips[0].windows, chips[1].windows), (1, 1));
    assert_eq!(chips[1].apps, vec!["com.example.Test".to_owned()]);
    assert!(
        !runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::WarpPointer(_) | BackendCall::Focus(_))),
        "a click on the overlay neither warps the pointer nor moves focus: {:?}",
        runtime.backend.calls
    );
}

#[test]
fn swapping_an_unfocused_tile_swaps_it_with_its_neighbour() {
    let mut runtime = two_tiles();
    let before = runtime.workspaces.engine(WorkspaceId::ONE).bound_windows();
    assert_eq!(before, vec![window(10), window(20)]);

    let overlay = run(
        &mut runtime,
        WindowOverlayCommand::Swap(window(20), Direction::Left),
    );

    assert_eq!(
        runtime.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![window(20), window(10)]
    );
    assert_eq!(card(&overlay, 20).swaps, vec![Direction::Right]);
}

#[test]
fn fullscreen_layout_from_a_card_puts_that_window_in_front_and_shows_only_it() {
    let mut runtime = two_tiles();
    let overlay = run(
        &mut runtime,
        WindowOverlayCommand::ToggleFullscreen(window(20)),
    );

    assert!(runtime.workspaces.deck(WorkspaceId::ONE).is_monocle());
    let main = &overlay.displays[0];
    assert!(main.fullscreen);
    let shown: Vec<_> = main
        .windows
        .iter()
        .map(|card| card.window.clone())
        .collect();
    assert_eq!(
        shown,
        vec![window(20)],
        "the stack shows its front window's card"
    );
    assert!(main.windows[0].swaps.is_empty());
}

#[test]
fn hidden_minimized_and_dismissed_windows_have_no_cards_even_with_live_ax_frames() {
    for floating in [false, true] {
        let mut runtime = two_tiles();
        if floating {
            run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
        }
        // A dismissed accessory panel can retain both its AXWindow and its old CG bounds.
        // Cmd+H and minimize likewise remove it only from CG's on-screen list.
        runtime.backend.ordered_out.insert(20);
        assert!(runtime.backend.window_server_frame(&window(20)).is_some());
        assert!(runtime.backend.frame(&window(20)).is_ok());
        let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
        assert_eq!(overlay.displays[0].windows.len(), 1, "floating={floating}");
        assert_eq!(overlay.displays[0].windows[0].window, window(10));
    }
}

#[test]
fn missing_window_server_evidence_never_falls_back_to_a_layout_frame() {
    for floating in [false, true] {
        for unavailable in [false, true] {
            let mut runtime = two_tiles();
            if floating {
                run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
            }
            runtime.backend.frames.remove(&window(20));
            runtime.backend.server_frames.remove(&window(20));
            runtime.backend.server_snapshot_unavailable = unavailable;
            let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
            assert!(overlay.displays.iter().all(|display| {
                display
                    .windows
                    .iter()
                    .all(|card| card.window != window(20) && !unavailable)
            }));
        }
    }
}

#[test]
fn off_display_empty_and_parking_strip_frames_have_no_cards() {
    let screen = outputs().main().frame;
    let invalid = [
        crate::Rect {
            x: -10000,
            ..frame(0)
        },
        crate::Rect {
            width: 0,
            ..frame(50)
        },
        crate::Rect {
            height: 0,
            ..frame(50)
        },
        crate::Rect {
            width: -10,
            ..frame(50)
        },
        crate::Rect {
            x: screen.x + screen.width - 1,
            ..frame(0)
        },
        outputs().displays()[1].frame,
    ];
    for floating in [false, true] {
        for frame in invalid {
            let mut runtime = two_tiles();
            if floating {
                run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
            }
            runtime.backend.server_frames.insert(window(20), frame);
            let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
            assert!(
                overlay.displays[0]
                    .windows
                    .iter()
                    .all(|card| card.window != window(20)),
                "floating={floating}, frame={frame:?}"
            );
        }
    }
}

#[test]
fn a_visible_float_with_its_center_off_display_still_has_a_card() {
    let mut runtime = two_tiles();
    run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
    let frame = crate::Rect {
        x: -300,
        y: 100,
        width: 400,
        height: 300,
    };
    runtime.backend.server_frames.insert(window(20), frame);
    // AX observations may omit a window temporarily; fresh CG visibility is sufficient.
    runtime.backend.observation = None;
    let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
    assert_eq!(card(&overlay, 20).frame, frame);
}

#[test]
fn fullscreen_layout_skips_an_ordered_out_front_tile_for_the_visible_one() {
    let mut runtime = two_tiles();
    run(
        &mut runtime,
        WindowOverlayCommand::ToggleFullscreen(window(20)),
    );
    runtime.backend.ordered_out.insert(20);

    let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
    let shown: Vec<_> = overlay.displays[0]
        .windows
        .iter()
        .map(|card| card.window.clone())
        .collect();
    assert_eq!(shown, vec![window(10)]);
}

#[test]
fn a_pinned_float_straddling_two_displays_gets_one_card_where_its_center_sits() {
    let mut runtime = two_tiles();
    run(&mut runtime, WindowOverlayCommand::TogglePin(window(20)));
    // Center is at x=1050 (secondary display: 1000..2000), while 150px overlaps main (0..1000).
    let straddling = crate::Rect {
        x: 850,
        y: 100,
        width: 400,
        height: 300,
    };
    runtime.backend.server_frames.insert(window(20), straddling);

    let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
    let cards: Vec<_> = overlay
        .displays
        .iter()
        .filter(|display| display.windows.iter().any(|card| card.window == window(20)))
        .map(|display| display.id.as_str())
        .collect();
    assert_eq!(cards, vec!["secondary-id"]);
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> crate::Rect {
    crate::Rect {
        x,
        y,
        width,
        height,
    }
}

/// The main display's cards, back to front, by window ID.
fn stacked(overlay: &UiWindowOverlay) -> Vec<u32> {
    overlay.displays[0]
        .windows
        .iter()
        .map(|card| card.window.window_id)
        .collect()
}

/// `window(10)` tiled across the main display, `window(20)` floating where `float` puts it.
fn tile_and_float(float: crate::Rect, stacking: Option<Vec<u32>>) -> UiWindowOverlay {
    let mut runtime = two_tiles();
    run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
    let screen = outputs().main().frame;
    runtime.backend.server_frames.insert(window(10), screen);
    runtime.backend.server_frames.insert(window(20), float);
    runtime.backend.stacking = stacking;
    run(&mut runtime, WindowOverlayCommand::Snapshot)
}

#[test]
fn a_float_wholly_behind_a_tile_has_no_card() {
    // System Settings floating behind a tile that fills the display: nothing of it shows, so
    // it can't take the pointer, cut a hole in the tile's dim or push the tile's card aside.
    let overlay = tile_and_float(rect(600, 100, 300, 300), Some(vec![10, 20]));
    assert_eq!(stacked(&overlay), vec![10]);
    // In front of the tile, the same float is listed after it.
    let overlay = tile_and_float(rect(600, 100, 300, 300), Some(vec![20, 10]));
    assert_eq!(stacked(&overlay), vec![10, 20]);
}

#[test]
fn a_float_peeking_out_from_behind_a_tile_is_listed_behind_it() {
    let mut runtime = two_tiles();
    run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
    runtime
        .backend
        .server_frames
        .insert(window(10), rect(0, 20, 700, 780));
    runtime
        .backend
        .server_frames
        .insert(window(20), rect(500, 100, 400, 300));
    runtime.backend.stacking = Some(vec![10, 20]);
    let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
    assert_eq!(stacked(&overlay), vec![20, 10]);
}

#[test]
fn overlapping_floats_follow_the_window_servers_stacking_not_their_ids() {
    let mut runtime = two_tiles();
    run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(10)));
    run(&mut runtime, WindowOverlayCommand::ToggleFloat(window(20)));
    let (first, second) = (rect(100, 100, 400, 300), rect(300, 200, 400, 300));
    runtime.backend.server_frames.insert(window(10), first);
    runtime.backend.server_frames.insert(window(20), second);
    for (stacking, expected) in [(vec![10, 20], vec![20, 10]), (vec![20, 10], vec![10, 20])] {
        runtime.backend.stacking = Some(stacking);
        let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
        assert_eq!(stacked(&overlay), expected);
    }
    // A float in front that hides the other whole leaves it no card.
    runtime
        .backend
        .server_frames
        .insert(window(20), rect(150, 150, 100, 100));
    runtime.backend.stacking = Some(vec![10, 20]);
    let overlay = run(&mut runtime, WindowOverlayCommand::Snapshot);
    assert_eq!(stacked(&overlay), vec![10]);
}

#[test]
fn without_stacking_evidence_every_window_keeps_its_card_tiles_then_floats() {
    // No order from the window server, or one that names neither window: nothing proves the
    // float is behind the tile, so neither is dropped, and the order is the same every time.
    for stacking in [None, Some(vec![]), Some(vec![999])] {
        for _ in 0..2 {
            let overlay = tile_and_float(rect(600, 100, 300, 300), stacking.clone());
            assert_eq!(stacked(&overlay), vec![10, 20], "{stacking:?}");
        }
    }
    // A window the order leaves out sits at the back but hides nothing; one it lists still
    // hides what is behind it.
    let overlay = tile_and_float(rect(600, 100, 300, 300), Some(vec![20]));
    assert_eq!(stacked(&overlay), vec![10, 20]);
    let overlay = tile_and_float(rect(600, 100, 300, 300), Some(vec![10]));
    assert_eq!(stacked(&overlay), vec![10]);
}
