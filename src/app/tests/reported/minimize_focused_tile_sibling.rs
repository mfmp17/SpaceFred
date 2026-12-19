//! #746: minimizing (`⌘M`) the focused tile of a multi-window app can make macOS
//! hand focus to a parked sibling of the same app on a hidden workspace. Spaceman
//! must keep the display on the current workspace, reflow remaining tiles, and focus
//! a visible neighbor — while still allowing an explicit later activation of the
//! parked sibling to reveal its workspace.

use super::super::*;

fn app_win(pid: i32, id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid,
            launched_at: 1,
        },
        window_id: id,
    }
}

fn app_obs(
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

#[test]
fn minimizing_focused_tile_does_not_switch_to_parked_siblings_workspace() {
    let a1 = app_win(1, 10);
    let a2 = app_win(1, 11);
    let b1 = app_win(2, 20);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();

    let mut backend = FakeBackend {
        frames: [
            (a1.clone(), frame(50)),
            (b1.clone(), frame(500)),
            (a2.clone(), main_parked_frame(frame(50))),
        ]
        .into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs("com.example.AppA", Some(&a1), &[(&a1, frame(50))], &a1.app),
                app_obs("com.example.AppB", None, &[(&b1, frame(500))], &b1.app),
            ],
        }),
        ..FakeBackend::default()
    };
    backend.server_frames.insert(a1.clone(), frame(50));
    let mut rt = runtime_with_parked(backend, [(a2.clone(), frame(50))]);
    bind(&mut rt, ws1, &a1);
    bind(&mut rt, ws1, &b1);
    bind(&mut rt, ws2, &a2);
    let cancelled = AtomicBool::new(false);

    // Steady state on workspace 1 with A1 focused.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));

    // User minimizes A1 (⌘M); macOS immediately shifts app focus to parked sibling A2.
    let a1_frame = rt.backend.frames[&a1];
    let b1_frame = rt.backend.frames[&b1];
    rt.backend.set_aside.insert(a1.clone());
    rt.backend.ordered_out.insert(a1.window_id);
    rt.backend.server_frames.insert(a1.clone(), a1_frame);
    rt.backend.focused = Some(a2.clone());
    rt.backend.frontmost = Some(a2.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_obs(
            "com.example.AppB",
            None,
            &[(&b1, b1_frame)],
            &b1.app,
        )],
    });

    rt.cycle(outputs(), &cancelled).unwrap();

    // Workspace 1 stays visible, A1 is released, B1 fills workspace 1 and takes focus,
    // and A2 stays parked on workspace 2.
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.workspace_of(&a1), None);
    assert_eq!(rt.workspaces.workspace_of(&a2), Some(ws2));
    assert!(rt.parked.contains_key(&a2));
    assert_eq!(rt.backend.frames[&b1], outputs().main().frame);
    assert_eq!(rt.backend.focused.as_ref(), Some(&b1));

    // Next cycle settles focus on B1 and clears the departure guard.
    rt.backend.focused = Some(b1.clone());
    rt.backend.frontmost = Some(b1.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_obs(
            "com.example.AppB",
            Some(&b1),
            &[(&b1, outputs().main().frame)],
            &b1.app,
        )],
    });
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));

    // Later, an explicit activation of A2 still reveals workspace 2.
    rt.backend.focused = Some(a2.clone());
    rt.backend.frontmost = Some(a2.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(!rt.parked.contains_key(&a2));
}

#[test]
fn minimizing_the_lone_tile_still_stays_on_its_workspace() {
    let a1 = app_win(1, 10);
    let a2 = app_win(1, 11);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();

    let mut backend = FakeBackend {
        frames: [
            (a1.clone(), frame(50)),
            (a2.clone(), main_parked_frame(frame(50))),
        ]
        .into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs(
                "com.example.AppA",
                Some(&a1),
                &[(&a1, frame(50))],
                &a1.app,
            )],
        }),
        ..FakeBackend::default()
    };
    backend.server_frames.insert(a1.clone(), frame(50));
    let mut rt = runtime_with_parked(backend, [(a2.clone(), frame(50))]);
    bind(&mut rt, ws1, &a1);
    bind(&mut rt, ws2, &a2);
    let cancelled = AtomicBool::new(false);

    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));

    // Minimize lone tile A1; macOS shifts focus to parked A2 on ws 2.
    rt.backend.set_aside.insert(a1.clone());
    rt.backend.ordered_out.insert(a1.window_id);
    rt.backend.focused = Some(a2.clone());
    rt.backend.frontmost = Some(a2.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![],
    });

    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.workspace_of(&a1), None);
    assert!(rt.parked.contains_key(&a2));

    // Subsequent cycle with A2 still guarded also stays on workspace 1.
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(rt.parked.contains_key(&a2));
}

/// #876: closing the focused tile hands focus to the app's parked sibling the
/// same way; the window server no longer listing it proves the close.
#[test]
fn closing_focused_tile_does_not_switch_to_parked_siblings_workspace() {
    let a1 = app_win(1, 10);
    let a2 = app_win(1, 11);
    let b1 = app_win(2, 20);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();

    let backend = FakeBackend {
        frames: [
            (a1.clone(), frame(50)),
            (b1.clone(), frame(500)),
            (a2.clone(), main_parked_frame(frame(50))),
        ]
        .into(),
        focused: Some(a1.clone()),
        frontmost: Some(a1.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs("com.example.AppA", Some(&a1), &[(&a1, frame(50))], &a1.app),
                app_obs("com.example.AppB", None, &[(&b1, frame(500))], &b1.app),
            ],
        }),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, [(a2.clone(), frame(50))]);
    bind(&mut rt, ws1, &a1);
    bind(&mut rt, ws1, &b1);
    bind(&mut rt, ws2, &a2);
    let cancelled = AtomicBool::new(false);

    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));

    // User closes A1 (⌘W); macOS shifts app focus to parked sibling A2.
    let b1_frame = rt.backend.frames[&b1];
    rt.backend.frames.remove(&a1);
    rt.backend.server_frames.remove(&a1);
    rt.backend.focused = Some(a2.clone());
    rt.backend.frontmost = Some(a2.app.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_obs(
            "com.example.AppB",
            None,
            &[(&b1, b1_frame)],
            &b1.app,
        )],
    });

    rt.cycle(outputs(), &cancelled).unwrap();

    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.workspace_of(&a1), None);
    assert_eq!(rt.workspaces.workspace_of(&a2), Some(ws2));
    assert!(rt.parked.contains_key(&a2));
    assert_eq!(rt.backend.focused.as_ref(), Some(&b1));

    // An explicit later activation of A2 still reveals workspace 2.
    rt.backend.focused = Some(b1.clone());
    rt.backend.frontmost = Some(b1.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws1, &outputs()));
    rt.backend.focused = Some(a2.clone());
    rt.backend.frontmost = Some(a2.app.clone());
    rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws2, &outputs()));
}
