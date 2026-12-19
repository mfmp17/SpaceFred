//! #745: activating an app whose windows sit on another macOS desktop slides
//! that desktop onto the screen ~0.1–0.3 s before `NSWorkspace` posts
//! `NSWorkspaceActiveSpaceDidChangeNotification`. Background cycles must hold
//! layout across that pre-report gap so the departing desktop's tiles never
//! shrink and the arriving desktop's windows are adopted in order once the
//! slide settles, while normal same-Space activations stay immediate.

use super::super::*;

fn app_win(pid: i32, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: 1,
        },
        window_id,
    }
}

fn builtin_display() -> macos::DisplayOutputs {
    macos::DisplayOutputs::new(vec![macos::DisplayOutput {
        id: "builtin".into(),
        name: "Built-in".into(),
        frame: crate::Rect {
            x: 0,
            y: 39,
            width: 2056,
            height: 1290,
        },
        is_main: true,
    }])
    .unwrap()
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

fn applied_writes(
    rt: &WorkspaceRuntime<FakeBackend>,
    window: &crate::PhysicalWindowId,
) -> Vec<crate::Rect> {
    rt.backend
        .calls
        .iter()
        .filter_map(|call| match call {
            BackendCall::Apply(target, rect) if target == window => Some(*rect),
            _ => None,
        })
        .collect()
}

/// #745: Desktop 1 holds A1 full-screen; Desktop 2 holds Columns tiles B1, B2,
/// B3 with B3 focused last. Activating B's app from Desktop 1 slides B3 (then
/// B1, B2) onto the screen ~200 ms before macOS reports the Space change.
/// Neither A1 shrinks nor B3 binds early, Desktop 2 settles in intact order
/// [B1, B2, B3], and activating A's app to return holds the reverse slide too.
#[test]
fn cross_desktop_activation_holds_layout_before_macos_reports_space_change() {
    let displays = builtin_display();
    let full = displays.main().frame;
    let a1 = app_win(1, 10);
    let b1 = app_win(2, 21);
    let b2 = app_win(3, 22);
    let b3 = app_win(2, 23);
    let col = |i: i32| crate::Rect {
        x: i * 685,
        y: 39,
        width: 685,
        height: 1290,
    };

    let config = Config::parse(
        "version = 1
[settings]
layout = 'columns'
",
    )
    .unwrap();
    let mut backend = FakeBackend {
        frames: [
            (a1.clone(), full),
            (b1.clone(), col(0)),
            (b2.clone(), col(1)),
            (b3.clone(), col(2)),
        ]
        .into(),
        ordered_out: [b1.window_id, b2.window_id, b3.window_id].into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![app_obs(
            "com.example.AppA",
            &a1.app,
            Some(&a1),
            &[(&a1, full)],
        )])),
        ..FakeBackend::default()
    };
    let cancelled = AtomicBool::new(false);
    let mut rt = runtime_with_config(std::mem::take(&mut backend), config);
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&a1), Some(WorkspaceId::ONE));
    assert_eq!(rt.backend.frames[&a1], full);

    // +50 ms after `open -a AppB`: AppB is frontmost before Dock begins the slide.
    rt.backend.advance(Duration::from_millis(50));
    rt.backend.frontmost = Some(b3.app.clone());
    rt.backend.focused = None;
    rt.backend.calls.clear();
    let pre_slide = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(pre_slide.space_hold_until.is_some());
    assert!(pre_slide.close_recheck.is_some());

    // +140 ms: Dock is mid-slide; B3 enters on-screen list first alongside A1,
    // still ~180 ms before `NSWorkspaceActiveSpaceDidChangeNotification`.
    rt.backend.advance(Duration::from_millis(90));
    rt.backend.ordered_out.remove(&b3.window_id);
    rt.backend.focused = Some(b3.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppA", &a1.app, None, &[(&a1, full)]),
        app_obs("com.example.AppB", &b3.app, Some(&b3), &[(&b3, col(2))]),
    ]));
    let mid_slide = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(mid_slide.space_hold_until.is_some());
    assert!(applied_writes(&rt, &a1).is_empty(), "A1 shrank mid-slide");
    assert_eq!(rt.backend.frames[&a1], full);
    assert_eq!(rt.workspaces.workspace_of(&b3), None, "B3 bound early");

    // +320 ms: macOS posts `NSWorkspaceActiveSpaceDidChangeNotification`; A1 is
    // ordered out and B1, B2, B3 are on screen on Desktop 2.
    rt.backend.advance(Duration::from_millis(180));
    rt.backend.space_changed_at = Some(rt.backend.now());
    rt.backend.ordered_out.insert(a1.window_id);
    rt.backend.ordered_out.remove(&b1.window_id);
    rt.backend.ordered_out.remove(&b2.window_id);
    rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.AppB",
            &b3.app,
            Some(&b3),
            &[(&b3, col(2)), (&b1, col(0))],
        ),
        app_obs("com.example.AppC", &b2.app, None, &[(&b2, col(1))]),
    ]));
    assert!(
        rt.cycle(displays.clone(), &cancelled)
            .unwrap()
            .space_hold_until
            .is_some()
    );

    // Slide settles: A1 releases cleanly and B1 binds ahead of B3 (rather than
    // B3 grabbing the first slot mid-slide before B1 arrived).
    rt.backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(5));
    let settled = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(settled.space_hold_until.is_none());
    assert_eq!(rt.workspaces.workspace_of(&a1), None);
    assert_eq!(rt.backend.frames[&a1], full);
    assert_eq!(
        rt.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![b1.clone(), b3.clone(), b2.clone()]
    );

    // Reverse activation back to Desktop 1 (`open -a AppA`) also holds before
    // macOS reports the Space change so Desktop 2's tiles never shrink.
    let settled_b1 = rt.backend.frames[&b1];
    rt.backend.advance(Duration::from_millis(130));
    rt.backend.ordered_out.remove(&a1.window_id);
    rt.backend.frontmost = Some(a1.app.clone());
    rt.backend.focused = Some(a1.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppA", &a1.app, Some(&a1), &[(&a1, full)]),
        app_obs(
            "com.example.AppB",
            &b3.app,
            None,
            &[(&b1, settled_b1), (&b3, rt.backend.frames[&b3])],
        ),
        app_obs(
            "com.example.AppC",
            &b2.app,
            None,
            &[(&b2, rt.backend.frames[&b2])],
        ),
    ]));
    rt.backend.calls.clear();
    let reverse_mid = rt.cycle(displays, &cancelled).unwrap();
    assert!(reverse_mid.space_hold_until.is_some());
    assert!(applied_writes(&rt, &b1).is_empty(), "B1 shrank on return");
    assert_eq!(rt.workspaces.workspace_of(&a1), None);
}

/// #745 Events 1/2/4/5/7: focusing another desktop's window of the *same*
/// browser (Event 2) or activating an unmanaged app whose window sits on
/// another desktop (Events 1, 4, 5, 7) holds layout before macOS reports the
/// Space change.
#[test]
fn cross_desktop_same_app_window_and_unmanaged_app_activations_hold_layout() {
    let displays = builtin_display();
    let full = displays.main().frame;
    let a1 = app_win(1, 10);
    let c1 = app_win(1, 11);
    let b1 = app_win(2, 20);
    let own_settings = app_win(99, 90);
    let cancelled = AtomicBool::new(false);

    let mut rt = runtime(FakeBackend {
        frames: [
            (a1.clone(), full),
            (c1.clone(), full),
            (b1.clone(), full),
            (own_settings.clone(), frame(200)),
        ]
        .into(),
        ordered_out: [c1.window_id, b1.window_id, own_settings.window_id].into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![app_obs(
            "com.example.Browser",
            &a1.app,
            Some(&a1),
            &[(&a1, full)],
        )])),
        ..FakeBackend::default()
    });
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // Event 2: notification click focuses C1 (same browser's Desktop 2 window)
    // and begins sliding C1 + B1 onto screen while A1 is still on screen.
    rt.backend.advance(Duration::from_millis(120));
    rt.backend.ordered_out.remove(&c1.window_id);
    rt.backend.ordered_out.remove(&b1.window_id);
    rt.backend.focused = Some(c1.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.Browser",
            &a1.app,
            Some(&c1),
            &[(&a1, full), (&c1, full)],
        ),
        app_obs("com.example.Electron", &b1.app, None, &[(&b1, full)]),
    ]));
    rt.backend.calls.clear();
    let held_same_app = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(held_same_app.space_hold_until.is_some());
    assert!(applied_writes(&rt, &a1).is_empty());
    assert_eq!(rt.workspaces.workspace_of(&c1), None);
    assert_eq!(rt.workspaces.workspace_of(&b1), None);

    // Settle back on Desktop 1 to test Events 1/4/5/7 (unmanaged app activation).
    rt.backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(10));
    rt.backend.ordered_out.insert(c1.window_id);
    rt.backend.ordered_out.insert(b1.window_id);
    rt.backend.focused = Some(a1.clone());
    rt.backend.frontmost = Some(a1.app.clone());
    rt.backend.observation = Some(observe(vec![app_obs(
        "com.example.Browser",
        &a1.app,
        Some(&a1),
        &[(&a1, full)],
    )]));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // Events 1/4/5/7: unmanaged app (`own_settings.app`) becomes frontmost with
    // `focused = None`, sliding Desktop 2's B1 in before `space_changed_at`.
    rt.backend.advance(Duration::from_millis(120));
    rt.backend.frontmost = Some(own_settings.app.clone());
    rt.backend.focused = None;
    rt.backend.ordered_out.remove(&b1.window_id);
    rt.backend.observation = Some(observe(vec![
        app_obs("com.example.Browser", &a1.app, None, &[(&a1, full)]),
        app_obs("com.example.Electron", &b1.app, None, &[(&b1, full)]),
    ]));
    rt.backend.calls.clear();
    let held_own = rt.cycle(displays, &cancelled).unwrap();
    assert!(held_own.space_hold_until.is_some());
    assert!(applied_writes(&rt, &a1).is_empty());
    assert_eq!(rt.workspaces.workspace_of(&b1), None);
}

/// Normal same-desktop activations (`⌘Tab` between visible tiles, focus-follow
/// to a parked workspace, opening a brand-new window, `⌘H` unhide, and clicking
/// an inactive native tab on the current desktop) never arm a Space-slide hold,
/// even when other desktops hold ordered-out windows in WindowServer.
#[test]
fn normal_same_desktop_activations_remain_immediate() {
    let displays = outputs();
    let main_full = displays.main().frame;
    let a1 = app_win(1, 10);
    let d1 = app_win(2, 20);
    let d2_tab = app_win(2, 21);
    let parked = app_win(3, 30);
    let other_desktop = app_win(4, 40);
    let stale_closed = app_win(5, 50);
    let fresh_open = app_win(5, 51);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();
    let cancelled = AtomicBool::new(false);

    let mut backend = FakeBackend {
        frames: [
            (a1.clone(), frame(20)),
            (d1.clone(), frame(500)),
            (d2_tab.clone(), frame(500)),
            (parked.clone(), main_parked_frame(frame(100))),
            (other_desktop.clone(), main_full),
            (stale_closed.clone(), frame(80)),
        ]
        .into(),
        ordered_out: [
            d2_tab.window_id,
            other_desktop.window_id,
            stale_closed.window_id,
        ]
        .into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(observe(vec![
            app_obs("com.example.AppA", &a1.app, Some(&a1), &[(&a1, frame(20))]),
            app_obs("com.example.AppD", &d1.app, None, &[(&d1, frame(500))]),
        ])),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(std::mem::take(&mut backend), [(parked.clone(), frame(100))]);
    bind(&mut rt, ws1, &a1);
    bind(&mut rt, ws1, &d1);
    bind(&mut rt, ws2, &parked);
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // 1. ⌘Tab to visible tile D1 on the same desktop: immediate, zero hold.
    let a1_tiled = rt.backend.frames[&a1];
    let d1_tiled = rt.backend.frames[&d1];
    rt.backend.frontmost = Some(d1.app.clone());
    rt.backend.focused = Some(d1.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppA", &a1.app, None, &[(&a1, a1_tiled)]),
        app_obs("com.example.AppD", &d1.app, Some(&d1), &[(&d1, d1_tiled)]),
    ]));
    let same_space = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(same_space.space_hold_until.is_none());

    // 2. Clicking inactive native tab D2 of visible tile D1 while switching
    // from AppA: D1 orders out and D2 takes its slot immediately with zero hold.
    rt.backend.frontmost = Some(a1.app.clone());
    rt.backend.focused = Some(a1.clone());
    rt.cycle(displays.clone(), &cancelled).unwrap();
    let d1_slot = rt.workspaces.engine(ws1).slot_for_window(&d1);
    rt.backend.frames.remove(&d1);
    rt.backend.server_frames.insert(d1.clone(), d1_tiled);
    rt.backend.ordered_out.insert(d1.window_id);
    rt.backend.ordered_out.remove(&d2_tab.window_id);
    rt.backend.frames.insert(d2_tab.clone(), d1_tiled);
    rt.backend.frontmost = Some(d2_tab.app.clone());
    rt.backend.focused = Some(d2_tab.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppA", &a1.app, None, &[(&a1, a1_tiled)]),
        app_obs(
            "com.example.AppD",
            &d2_tab.app,
            Some(&d2_tab),
            &[(&d2_tab, d1_tiled)],
        ),
    ]));
    let tab_click = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(tab_click.space_hold_until.is_none());
    assert_eq!(rt.workspaces.engine(ws1).slot_for_window(&d2_tab), d1_slot);

    // 3. Brand-new window opened by an activated app on the current desktop
    // (even when that app kept a stale ordered-out surface): tiles immediately.
    rt.backend.frames.insert(fresh_open.clone(), frame(200));
    rt.backend.frontmost = Some(fresh_open.app.clone());
    rt.backend.focused = Some(fresh_open.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs("com.example.AppA", &a1.app, None, &[(&a1, a1_tiled)]),
        app_obs(
            "com.example.AppD",
            &d2_tab.app,
            None,
            &[(&d2_tab, d1_tiled)],
        ),
        app_obs(
            "com.example.AppFresh",
            &fresh_open.app,
            Some(&fresh_open),
            &[(&fresh_open, frame(200))],
        ),
    ]));
    let new_win = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(new_win.space_hold_until.is_none());
    assert_eq!(rt.workspaces.workspace_of(&fresh_open), Some(ws1));

    // 4. ⌘Tab to parked window on hidden workspace 2: focus-follow switches
    // immediately with zero Space-slide hold.
    rt.backend.frontmost = Some(parked.app.clone());
    rt.backend.focused = Some(parked.clone());
    let follow = rt.cycle(displays.clone(), &cancelled).unwrap();
    assert!(follow.space_hold_until.is_none());
    assert!(rt.is_visible(ws2, &displays));

    // 5. Unhiding (`⌘H`) an app hours later on the current desktop via
    // `NSWorkspaceDidUnhideApplicationNotification` (`unhidden_at`): immediate.
    rt.backend.advance(Duration::from_secs(600));
    rt.backend.unhidden_at = Some(rt.backend.now());
    rt.backend.ordered_out.remove(&other_desktop.window_id);
    rt.backend.frontmost = Some(other_desktop.app.clone());
    rt.backend.focused = Some(other_desktop.clone());
    rt.backend.observation = Some(observe(vec![
        app_obs(
            "com.example.Parked",
            &parked.app,
            None,
            &[(&parked, main_full)],
        ),
        app_obs(
            "com.example.Unhidden",
            &other_desktop.app,
            Some(&other_desktop),
            &[(&other_desktop, frame(300))],
        ),
    ]));
    let unhidden = rt.cycle(displays, &cancelled).unwrap();
    assert!(unhidden.space_hold_until.is_none());
    assert_eq!(rt.workspaces.workspace_of(&other_desktop), Some(ws2));
}
