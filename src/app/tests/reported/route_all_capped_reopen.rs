//! #615: closing a standalone window whose size is capped below its tile frame
//! and opening a fresh standalone window of the same app at that exact capped
//! frame must follow the app's `windows = "all"` route instead of inheriting
//! the closed window's tile, while real native tabs (pre-existing in
//! WindowServer's `.optionAll` list, or a multi-tab `⌘T` window) still keep
//! the tile.

use super::super::*;

const RULE: &str = "version = 1\n[settings]\nlayout = 'columns'\n[[rules]]\nbundle_id = 'com.example.AppA'\naction = 'route'\nworkspace = 5\nwindows = 'all'\n[[workspaces]]\nworkspace = 5\nmonitor = 'Left'\n[[workspaces]]\nworkspace = 8\nmonitor = 'Right'\n";

fn three_portrait_landscape_displays() -> macos::DisplayOutputs {
    macos::DisplayOutputs::new(vec![
        macos::DisplayOutput {
            id: "main".into(),
            name: "Main".into(),
            frame: crate::Rect {
                x: 0,
                y: 30,
                width: 2560,
                height: 1410,
            },
            is_main: true,
        },
        macos::DisplayOutput {
            id: "left".into(),
            name: "Left".into(),
            frame: crate::Rect {
                x: -1440,
                y: -583,
                width: 1440,
                height: 2530,
            },
            is_main: false,
        },
        macos::DisplayOutput {
            id: "right".into(),
            name: "Right".into(),
            frame: crate::Rect {
                x: 2560,
                y: -539,
                width: 1440,
                height: 2530,
            },
            is_main: false,
        },
    ])
    .unwrap()
}

fn app_win(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: 1,
        },
        window_id,
    }
}

fn app_obs(
    bundle: &str,
    app: &AppInstanceId,
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(&crate::PhysicalWindowId, crate::Rect)],
) -> crate::AppObservation {
    crate::AppObservation::Complete {
        app: crate::ObservedApplication {
            id: app.clone(),
            bundle_id: bundle.into(),
        },
        focused: focused.cloned(),
        windows: windows
            .iter()
            .map(|(window, rect)| crate::ObservedWindow {
                id: (*window).clone(),
                frame: *rect,
                resizable: true,
                title: None,
                document: None,
            })
            .collect(),
    }
}

fn observe(applications: Vec<crate::AppObservation>) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications,
    }
}

/// Builds the #615 fixture: workspace 5 on Left portrait, workspace 8 on Right
/// portrait holding B1 in the left column `(2560, -539, 720, 2530)` and capped
/// A1 in the right column at actual frame `(3280, -539, 600, 450)`.
fn capped_tile_on_eight(
    inactive_tab: Option<&crate::PhysicalWindowId>,
) -> (
    WorkspaceRuntime<FakeBackend>,
    macos::DisplayOutputs,
    crate::PhysicalWindowId,
    crate::PhysicalWindowId,
    crate::Rect,
) {
    let displays = three_portrait_landscape_displays();
    let ws5 = WorkspaceId::new(5).unwrap();
    let ws8 = WorkspaceId::new(8).unwrap();
    let a1 = app_win(1, 10);
    let b1 = app_win(2, 20);
    let left_spawn = crate::Rect {
        x: -1200,
        y: -400,
        width: 600,
        height: 450,
    };
    let b_initial = crate::Rect {
        x: 2600,
        y: -400,
        width: 720,
        height: 2530,
    };
    let capped_right = crate::Rect {
        x: 3280,
        y: -539,
        width: 600,
        height: 450,
    };

    let mut backend = FakeBackend {
        tracks_all_window_ids: true,
        frames: [(a1.clone(), left_spawn), (b1.clone(), b_initial)].into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![
            app_obs("com.example.AppA", &a1.app, Some(&a1), &[(&a1, left_spawn)]),
            app_obs("com.example.AppB", &b1.app, None, &[(&b1, b_initial)]),
        ])),
        ..FakeBackend::default()
    };
    if let Some(tab) = inactive_tab {
        backend.server_frames.insert(tab.clone(), capped_right);
        backend.ordered_out.insert(tab.window_id);
    }

    let cancelled = AtomicBool::new(false);
    let mut rt = runtime_with_config(backend, Config::parse(RULE).unwrap());
    rt.workspaces.show_on("left", ws5);
    rt.workspaces.show_on("right", ws8);
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&a1), Some(ws5));
    assert_eq!(rt.workspaces.workspace_of(&b1), Some(ws8));

    // Focus A1 and `spaceman ctl move 8`; AppA caps A1's size to 600 x 450.
    rt.backend.focused = Some(a1.clone());
    rt.backend.frontmost = Some(a1.app.clone());
    rt.move_focused(ws8, displays.clone(), &cancelled).unwrap();
    rt.backend.frames.insert(a1.clone(), capped_right);
    let b1_half = rt.backend.frames[&b1];
    assert_eq!(
        b1_half,
        crate::Rect {
            x: 2560,
            y: -539,
            width: 720,
            height: 2530,
        }
    );
    rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppA",
            &a1.app,
            Some(&a1),
            &[(&a1, capped_right)],
        ),
        app_obs("com.example.AppB", &b1.app, None, &[(&b1, b1_half)]),
    ]));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&a1), Some(ws8));

    (rt, displays, a1, b1, capped_right)
}

/// #615: closing standalone A1 and opening fresh standalone A2 at A1's exact
/// capped frame `(3280, -539, 600, 450)` routes A2 to workspace 5 immediately
/// and expands B1 to fill workspace 8, whether A1's closed surface is already
/// gone from WindowServer or still briefly ordered out.
#[test]
fn reopened_standalone_window_at_capped_tile_frame_follows_route_all_rule() {
    let ws5 = WorkspaceId::new(5).unwrap();
    let ws8 = WorkspaceId::new(8).unwrap();
    let full_right = crate::Rect {
        x: 2560,
        y: -539,
        width: 1440,
        height: 2530,
    };

    for old_surface_lingers in [false, true] {
        let (mut rt, displays, a1, b1, capped_right) = capped_tile_on_eight(None);
        let a2 = app_win(1, 11);
        let b1_half = rt.backend.frames[&b1];

        rt.backend.frames.remove(&a1);
        if old_surface_lingers {
            rt.backend.server_frames.insert(a1.clone(), capped_right);
            rt.backend.ordered_out.insert(a1.window_id);
        }
        rt.backend.frames.insert(a2.clone(), capped_right);
        rt.backend.focused = Some(a2.clone());
        rt.backend.frontmost = Some(a2.app.clone());
        rt.backend.observation = Some(observe(vec![
            app_obs(
                "com.example.AppA",
                &a2.app,
                Some(&a2),
                &[(&a2, capped_right)],
            ),
            app_obs("com.example.AppB", &b1.app, None, &[(&b1, b1_half)]),
        ]));

        let status = rt.cycle(displays, &AtomicBool::new(false)).unwrap();
        assert!(
            status.close_recheck.is_none(),
            "standalone A2 must route immediately without a handoff hold"
        );
        assert_eq!(rt.workspaces.workspace_of(&a1), None);
        assert_eq!(rt.workspaces.workspace_of(&a2), Some(ws5));
        assert_eq!(rt.workspaces.workspace_of(&b1), Some(ws8));
        assert_eq!(rt.backend.frames[&b1], full_right);
    }
}

/// #615 / #509 / #718 controls with full `.optionAll` tracking enabled:
/// 1. Selecting an inactive native tab A2 (or closing selected A1 with A2 as
///    the last surviving tab and no remaining tab bar) keeps A1's workspace 8
///    slot because A2 already existed in WindowServer's `.optionAll` list.
/// 2. Pressing `⌘T` (a brand-new tab ID in a multi-tab window) also keeps A1's
///    workspace 8 slot.
#[test]
fn real_native_tabs_at_capped_tile_frame_still_keep_their_slot_under_route_all() {
    let ws8 = WorkspaceId::new(8).unwrap();
    let cancelled = AtomicBool::new(false);

    // 1. Pre-existing inactive tab A2: both tab switch (A1 ordered out) and
    // selected-tab close (A1 destroyed, A2 sole survivor with 1 tab left).
    for selected_tab_closed in [false, true] {
        let a2 = app_win(1, 11);
        let (mut rt, displays, a1, b1, capped_right) = capped_tile_on_eight(Some(&a2));
        let slot = rt.workspaces.engine(ws8).slot_for_window(&a1);
        let b1_half = rt.backend.frames[&b1];

        rt.backend.frames.remove(&a1);
        if !selected_tab_closed {
            rt.backend.server_frames.insert(a1.clone(), capped_right);
            rt.backend.ordered_out.insert(a1.window_id);
        }
        rt.backend.ordered_out.remove(&a2.window_id);
        rt.backend.frames.insert(a2.clone(), capped_right);
        rt.backend.focused = Some(a2.clone());
        rt.backend.observation = Some(observe(vec![
            app_obs(
                "com.example.AppA",
                &a2.app,
                Some(&a2),
                &[(&a2, capped_right)],
            ),
            app_obs("com.example.AppB", &b1.app, None, &[(&b1, b1_half)]),
        ]));

        rt.cycle(displays, &cancelled).unwrap();
        assert_eq!(rt.workspaces.workspace_of(&a2), Some(ws8));
        assert_eq!(rt.workspaces.engine(ws8).slot_for_window(&a2), slot);
        assert_eq!(rt.backend.frames[&b1].width, 720);
    }

    // 2. `⌘T` (New Tab) on single-tab A1: A2 is a brand-new window ID, and the
    // key window now holds multiple native tabs.
    let (mut rt, displays, a1, b1, capped_right) = capped_tile_on_eight(None);
    let slot = rt.workspaces.engine(ws8).slot_for_window(&a1);
    let b1_half = rt.backend.frames[&b1];
    let a2_new_tab = app_win(1, 12);

    rt.backend.frames.remove(&a1);
    rt.backend.server_frames.insert(a1.clone(), capped_right);
    rt.backend.ordered_out.insert(a1.window_id);
    rt.backend.frames.insert(a2_new_tab.clone(), capped_right);
    rt.backend.multi_tab_windows.insert(a2_new_tab.clone());
    rt.backend.focused = Some(a2_new_tab.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppA",
            &a2_new_tab.app,
            Some(&a2_new_tab),
            &[(&a2_new_tab, capped_right)],
        ),
        app_obs("com.example.AppB", &b1.app, None, &[(&b1, b1_half)]),
    ]));

    rt.cycle(displays, &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&a2_new_tab), Some(ws8));
    assert_eq!(rt.workspaces.engine(ws8).slot_for_window(&a2_new_tab), slot);
    assert_eq!(rt.backend.frames[&b1].width, 720);
}
