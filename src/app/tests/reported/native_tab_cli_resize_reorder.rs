//! #763: selecting another AppKit native tab after a CLI height resize or directional
//! reorder must preserve the tile's slot, order, and weight even when AX focus lags
//! by a snapshot or briefly lists both tabs while the outgoing tab is ordered out.

use super::super::reconciliation::app_window;
use super::super::*;

const TABS: &str = "com.example.Tabs";
const OTHER: &str = "com.example.Other";

fn portrait_display() -> macos::DisplayOutputs {
    macos::DisplayOutputs::new(vec![macos::DisplayOutput {
        id: "left".into(),
        name: "Left".into(),
        frame: crate::Rect {
            x: -1440,
            y: -583,
            width: 1440,
            height: 2530,
        },
        is_main: true,
    }])
    .unwrap()
}

fn landscape_display() -> macos::DisplayOutputs {
    macos::DisplayOutputs::new(vec![macos::DisplayOutput {
        id: "main".into(),
        name: "Main".into(),
        frame: crate::Rect {
            x: 0,
            y: 30,
            width: 2560,
            height: 1410,
        },
        is_main: true,
    }])
    .unwrap()
}

fn app(
    bundle_id: &str,
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(&crate::PhysicalWindowId, crate::Rect)],
    app: &AppInstanceId,
) -> crate::AppObservation {
    crate::AppObservation::Complete {
        app: crate::ObservedApplication {
            id: app.clone(),
            bundle_id: bundle_id.into(),
        },
        focused: focused.cloned(),
        windows: windows
            .iter()
            .map(|(window, frame)| crate::ObservedWindow {
                id: (*window).clone(),
                frame: *frame,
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

#[test]
fn tab_switch_after_cli_height_resize_with_lagging_focus_preserves_slot_and_weight() {
    let (a1, a2, b1) = (
        app_window(1, 1, 10),
        app_window(1, 1, 11),
        app_window(2, 1, 20),
    );
    let displays = portrait_display();
    let top = crate::Rect {
        x: -1440,
        y: -583,
        width: 1440,
        height: 1000,
    };
    let bottom = crate::Rect {
        x: -1440,
        y: 417,
        width: 1440,
        height: 1530,
    };
    let config = Config::parse("version = 1\n[settings]\nlayout = 'columns'\n").unwrap();
    let mut rt = runtime_with_config(
        FakeBackend {
            frames: [(a1.clone(), top), (b1.clone(), bottom)].into(),
            focused: Some(a1.clone()),
            frontmost: Some(a1.app.clone()),
            observation: Some(observe(vec![
                app(TABS, Some(&a1), &[(&a1, top)], &a1.app),
                app(OTHER, None, &[(&b1, bottom)], &b1.app),
            ])),
            ..FakeBackend::default()
        },
        config,
    );
    bind(&mut rt, WorkspaceId::ONE, &a1);
    bind(&mut rt, WorkspaceId::ONE, &b1);
    let cancelled = AtomicBool::new(false);
    rt.workspaces.engine_mut(WorkspaceId::ONE).toggle_axis();
    rt.cycle(displays.clone(), &cancelled).unwrap();
    let slot = rt.workspaces.engine(WorkspaceId::ONE).slot_for_window(&a1);

    // CLI resize height 1450 on A1.
    rt.resize_focused_to(crate::Axis::Vertical, 1450, displays.clone(), &cancelled)
        .unwrap();
    let resized_a = rt.backend.frames[&a1];
    let resized_b = rt.backend.frames[&b1];
    assert_eq!(resized_a.height, 1450);
    assert_eq!(resized_b.height, 1080);

    // Cycle 1: A1 leaves AXWindows and A2 appears at the exact 1450pt frame,
    // while AXFocusedWindow lags (None). Must hold instead of retiring A1's slot.
    rt.backend.frames.remove(&a1);
    rt.backend.frames.insert(a2.clone(), resized_a);
    rt.backend.focused = None;
    rt.backend.observation = Some(observe(vec![
        app(TABS, None, &[(&a2, resized_a)], &a1.app),
        app(OTHER, None, &[(&b1, resized_b)], &b1.app),
    ]));
    let status = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(status.close_recheck.is_some());
    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).slot_for_window(&a1),
        slot
    );

    // Cycle 2: focus catches up to A2 -> A2 inherits A1's slot, top row, and 1450/1080 split.
    rt.backend.advance(Duration::from_millis(75));
    rt.backend.focused = Some(a2.clone());
    rt.backend.observation = Some(observe(vec![
        app(TABS, Some(&a2), &[(&a2, resized_a)], &a1.app),
        app(OTHER, None, &[(&b1, resized_b)], &b1.app),
    ]));
    rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).slot_for_window(&a2),
        slot
    );
    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![a2.clone(), b1.clone()]
    );
    assert_eq!(rt.backend.frames[&a2].height, 1450);
    assert_eq!(rt.backend.frames[&b1].height, 1080);
}

#[test]
fn tab_switch_after_cli_reorder_with_both_tabs_listed_preserves_slot_and_order() {
    let (a1, a2, b1) = (
        app_window(1, 1, 10),
        app_window(1, 1, 11),
        app_window(2, 1, 20),
    );
    let displays = landscape_display();
    let left = crate::Rect {
        x: 0,
        y: 30,
        width: 960,
        height: 1410,
    };
    let right = crate::Rect {
        x: 960,
        y: 30,
        width: 1600,
        height: 1410,
    };
    let config = Config::parse("version = 1\n[settings]\nlayout = 'columns'\n").unwrap();
    let mut rt = runtime_with_config(
        FakeBackend {
            frames: [(b1.clone(), left), (a1.clone(), right)].into(),
            focused: Some(a1.clone()),
            frontmost: Some(a1.app.clone()),
            observation: Some(observe(vec![
                app(OTHER, None, &[(&b1, left)], &b1.app),
                app(TABS, Some(&a1), &[(&a1, right)], &a1.app),
            ])),
            ..FakeBackend::default()
        },
        config,
    );
    bind(&mut rt, WorkspaceId::ONE, &b1);
    bind(&mut rt, WorkspaceId::ONE, &a1);
    let cancelled = AtomicBool::new(false);
    rt.cycle(displays.clone(), &cancelled).unwrap();
    rt.resize_focused_to(crate::Axis::Horizontal, 1600, displays.clone(), &cancelled)
        .unwrap();
    let slot = rt.workspaces.engine(WorkspaceId::ONE).slot_for_window(&a1);

    // CLI reorder left: A1 moves to the left slot.
    rt.reorder_focused(Direction::Left, displays.clone(), &cancelled)
        .unwrap();
    let left_a = rt.backend.frames[&a1];
    let right_b = rt.backend.frames[&b1];
    assert!(left_a.x < right_b.x);

    // Mid-switch: AX briefly lists both A1 (already ordered out) and A2 at left_a.
    rt.backend.ordered_out.insert(a1.window_id);
    rt.backend.frames.insert(a2.clone(), left_a);
    rt.backend.focused = Some(a2.clone());
    rt.backend.observation = Some(observe(vec![
        app(TABS, Some(&a2), &[(&a1, left_a), (&a2, left_a)], &a1.app),
        app(OTHER, None, &[(&b1, right_b)], &b1.app),
    ]));
    let status = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(status.close_recheck.is_some());
    assert_eq!(rt.workspaces.workspace_of(&a2), None);

    // Next cycle: A1 leaves AXWindows -> A2 replaces A1 in the left slot with its width intact.
    rt.backend.advance(Duration::from_millis(75));
    rt.backend.frames.remove(&a1);
    rt.backend.observation = Some(observe(vec![
        app(TABS, Some(&a2), &[(&a2, left_a)], &a1.app),
        app(OTHER, None, &[(&b1, right_b)], &b1.app),
    ]));
    rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).slot_for_window(&a2),
        slot
    );
    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![a2.clone(), b1.clone()]
    );
    assert_eq!(rt.backend.frames[&a2], left_a);
    assert_eq!(rt.backend.frames[&b1], right_b);
}
