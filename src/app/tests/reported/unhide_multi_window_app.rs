//! #787: unhiding (`⌘H`) a multi-window app brings all of its windows back on screen
//! and macOS clamps parked ones into visible bounds. Hidden-workspace siblings must
//! be re-parked back to their owning workspaces without being re-homed or marked
//! `Exempt` from parking, even when repeated within 5 minutes.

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

/// Case 1 (#787): browser has `win_a` parked on workspace 1 and `win_b` visible
/// beside `other` on workspace 2. Pressing `⌘H` and unhiding twice within 5 minutes
/// keeps `win_a` on workspace 1, re-parks it, and never marks it `Exempt`.
#[test]
fn repeated_cmd_h_unhide_re_parks_hidden_workspace_sibling_without_exemption() {
    let win_a = app_win(1, 10);
    let win_b = app_win(1, 11);
    let other = app_win(2, 20);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();

    let mut backend = FakeBackend {
        frames: [
            (win_a.clone(), frame(50)),
            (win_b.clone(), frame(50)),
            (other.clone(), frame(500)),
        ]
        .into(),
        focused: Some(win_b.clone()),
        frontmost: Some(win_b.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs(
                    "com.example.Browser",
                    Some(&win_b),
                    &[(&win_b, frame(50))],
                    &win_b.app,
                ),
                app_obs(
                    "com.example.Other",
                    None,
                    &[(&other, frame(500))],
                    &other.app,
                ),
            ],
        }),
        ..FakeBackend::default()
    };
    backend
        .frames
        .insert(win_a.clone(), main_parked_frame(frame(50)));
    let mut rt = runtime_with_parked(backend, [(win_a.clone(), frame(50))]);
    bind(&mut rt, ws1, &win_a);
    bind(&mut rt, ws2, &win_b);
    bind(&mut rt, ws2, &other);
    rt.workspaces.show_on("main-id", ws2);
    let cancelled = AtomicBool::new(false);
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&win_a), Some(ws1));
    assert!(rt.parked.contains_key(&win_a));

    for round in 0..2 {
        // 1. User presses ⌘H on workspace 2: browser hides and focus moves to `other`.
        rt.backend.set_aside.insert(win_b.clone());
        rt.backend.set_aside.insert(win_a.clone());
        rt.backend.ordered_out.insert(win_b.window_id);
        rt.backend.focused = Some(other.clone());
        rt.backend.frontmost = Some(other.app.clone());
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs(
                "com.example.Other",
                Some(&other),
                &[(&other, frame(500))],
                &other.app,
            )],
        });
        rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.workspaces.workspace_of(&win_a), Some(ws1));

        // 2. User unhides browser: win_b takes focus on ws 2, and macOS clamps
        // parked win_a onto visible bounds.
        rt.backend.advance(Duration::from_secs(3));
        rt.backend.set_aside.remove(&win_b);
        rt.backend.set_aside.remove(&win_a);
        rt.backend.ordered_out.remove(&win_b.window_id);
        rt.backend.frames.insert(win_a.clone(), frame(120));
        rt.backend.frames.insert(win_b.clone(), frame(50));
        rt.backend.focused = Some(win_b.clone());
        rt.backend.frontmost = Some(win_b.app.clone());
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs(
                    "com.example.Browser",
                    Some(&win_b),
                    &[(&win_b, frame(50)), (&win_a, frame(120))],
                    &win_b.app,
                ),
                app_obs(
                    "com.example.Other",
                    None,
                    &[(&other, frame(500))],
                    &other.app,
                ),
            ],
        });
        rt.cycle(outputs(), &cancelled).unwrap();

        assert_eq!(
            rt.workspaces.workspace_of(&win_a),
            Some(ws1),
            "round {round}: win_a must stay on workspace 1"
        );
        assert!(
            rt.parked.contains_key(&win_a),
            "round {round}: win_a must remain parked with its recovery frame"
        );
        assert!(
            !outputs().union().contains_center(rt.backend.frames[&win_a]),
            "round {round}: win_a must be re-parked off-screen"
        );
        assert!(
            !rt.parked.is_exempt(&win_a),
            "round {round}: win_a must never be marked parking-exempt"
        );
        assert_eq!(rt.workspaces.workspace_of(&win_b), Some(ws2));
    }
}

/// Bulk unhide across 3 workspaces: when >1 parked windows of the same app
/// reappear simultaneously (even without a prior hidden cycle or focused window),
/// none of them are re-homed or marked `Exempt`.
#[test]
fn bulk_unhide_of_multiple_parked_siblings_re_parks_without_exemption() {
    let win_1 = app_win(1, 10);
    let win_3 = app_win(1, 12);
    let other = app_win(2, 20);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();
    let ws3 = WorkspaceId::new(3).unwrap();

    let backend = FakeBackend {
        frames: [
            (win_1.clone(), main_parked_frame(frame(50))),
            (win_3.clone(), main_parked_frame(frame(200))),
            (other.clone(), frame(500)),
        ]
        .into(),
        focused: Some(other.clone()),
        frontmost: Some(other.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs(
                "com.example.Other",
                Some(&other),
                &[(&other, frame(500))],
                &other.app,
            )],
        }),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(
        backend,
        [(win_1.clone(), frame(50)), (win_3.clone(), frame(200))],
    );
    bind(&mut rt, ws1, &win_1);
    bind(&mut rt, ws2, &other);
    bind(&mut rt, ws3, &win_3);
    rt.workspaces.show_on("main-id", ws2);
    let cancelled = AtomicBool::new(false);
    rt.cycle(outputs(), &cancelled).unwrap();

    // Repeat bulk unhide across multiple rounds without waiting for settle.
    for round in 0..4 {
        rt.backend.advance(Duration::from_secs(3));
        rt.backend.frames.insert(win_1.clone(), frame(50));
        rt.backend.frames.insert(win_3.clone(), frame(200));
        rt.backend.focused = None;
        rt.backend.frontmost = Some(win_1.app.clone());
        rt.guard_departure(None, Some(win_1.app.clone()));
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs(
                    "com.example.Browser",
                    None,
                    &[(&win_1, frame(50)), (&win_3, frame(200))],
                    &win_1.app,
                ),
                app_obs(
                    "com.example.Other",
                    None,
                    &[(&other, frame(500))],
                    &other.app,
                ),
            ],
        });
        rt.cycle(outputs(), &cancelled).unwrap();

        for (win, owner) in [(&win_1, ws1), (&win_3, ws3)] {
            assert_eq!(
                rt.workspaces.workspace_of(win),
                Some(owner),
                "round {round}: {win:?} must stay on {owner}"
            );
            assert!(rt.parked.contains_key(win));
            assert!(!outputs().union().contains_center(rt.backend.frames[win]));
            assert!(!rt.parked.is_exempt(win));
            assert_eq!(rt.parked.reparks(win), 0);
        }
    }
}
