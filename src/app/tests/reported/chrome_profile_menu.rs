//! #970: picking another profile in Chrome's profile menu focused that
//! profile's window, parked on a hidden workspace, yet the display stayed put.
//! The menu is an `AXUnknown` window observation never lists; it took focus
//! while open, so when it closed the closed-window guard (#876, #906) read the
//! user's pick as macOS handing focus on and held the display.
//! Reported by @austeane.

use super::super::*;

fn retile(rt: &mut WorkspaceRuntime<FakeBackend>, cancelled: &AtomicBool) {
    match rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outputs()),
        cancelled,
    ) {
        Some(WorkerResult::Status { result: Ok(_), .. }) => {}
        _ => panic!("expected a successful retile"),
    }
}

fn chrome_win(id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 1,
            launched_at: 1,
        },
        window_id: id,
    }
}

/// Chrome as observation lists it: its profile windows, never the menu.
fn observe(
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(&crate::PhysicalWindowId, crate::Rect)],
) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: chrome_win(0).app,
                bundle_id: "com.google.Chrome".into(),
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
        }],
    }
}

#[test]
fn closing_an_unobserved_popup_follows_the_focus_it_chose() {
    let work = chrome_win(10);
    let personal = chrome_win(11);
    let menu = chrome_win(99);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::TWO;
    let parked = main_parked_frame(frame(50));
    let backend = FakeBackend {
        frames: [(work.clone(), frame(50)), (personal.clone(), parked)].into(),
        focused: Some(work.clone()),
        frontmost: Some(work.app.clone()),
        observation: Some(observe(
            Some(&work),
            &[(&work, frame(50)), (&personal, parked)],
        )),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, [(personal.clone(), frame(50))]);
    bind(&mut rt, ws1, &work);
    bind(&mut rt, ws2, &personal);
    let cancelled = AtomicBool::new(false);
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws1, &outputs()));

    // The profile menu opens and becomes Chrome's focused window; only the
    // window server lists it.
    let work_frame = rt.backend.frames[&work];
    let personal_frame = rt.backend.frames[&personal];
    let windows = [(&work, work_frame), (&personal, personal_frame)];
    rt.backend.server_frames.insert(menu.clone(), frame(60));
    rt.backend.focused = Some(menu.clone());
    rt.backend.observation = Some(observe(None, &windows));
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws1, &outputs()));
    assert_eq!(rt.focus.shown_focus(), Some(&(menu.clone(), ws1)));

    // Picking the other profile closes the menu and Chrome focuses that
    // profile's parked window: the display follows it.
    rt.backend.server_frames.remove(&menu);
    rt.backend.focused = Some(personal.clone());
    rt.backend.observation = Some(observe(Some(&personal), &windows));
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(!rt.parked.contains_key(&personal));
}

/// Chrome's menu can also open over another app's window (`editor`) while
/// Chrome's only managed window, the profile it picks, is parked; and an
/// always-on-top overlay that observation skips closes the same way. When it
/// closes with no focused window there is no destination yet: the display stays
/// and nothing is refocused until Chrome reports its pick, which is followed.
#[test]
fn a_popup_closing_with_no_focused_window_follows_the_pick_reported_later() {
    let editor = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 1,
        },
        window_id: 20,
    };
    let personal = chrome_win(11);
    let menu = chrome_win(99);
    let parked = main_parked_frame(frame(50));
    let windows = [(&personal, parked)];
    let backend = FakeBackend {
        frames: [(editor.clone(), frame(50)), (personal.clone(), parked)].into(),
        server_frames: [(menu.clone(), frame(60))].into(),
        focused: Some(menu.clone()),
        frontmost: Some(menu.app.clone()),
        observation: Some(observe(None, &windows)),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, [(personal.clone(), frame(50))]);
    bind(&mut rt, WorkspaceId::ONE, &editor);
    bind(&mut rt, WorkspaceId::TWO, &personal);
    let cancelled = AtomicBool::new(false);
    retile(&mut rt, &cancelled);
    // SpaceFred follows Chrome to the workspace its parked window already lives
    // on, instead of tiling that activation into the workspace on screen.
    assert!(rt.is_visible(WorkspaceId::TWO, &outputs()));
    assert!(!rt.parked.contains_key(&personal));

    rt.backend.server_frames.remove(&menu);
    rt.backend.focused = None;
    for _ in 0..2 {
        retile(&mut rt, &cancelled);
        assert!(rt.is_visible(WorkspaceId::TWO, &outputs()));
        assert!(!rt.parked.contains_key(&personal));
    }

    rt.backend.focused = Some(personal.clone());
    rt.backend.observation = Some(observe(Some(&personal), &[(&personal, frame(50))]));
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(WorkspaceId::TWO, &outputs()));
    assert!(!rt.parked.contains_key(&personal));
}
