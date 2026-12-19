//! #906: closing an app's floating (or ignored) auxiliary window on the shown
//! workspace made macOS hand focus to the app's main window parked on a hidden
//! workspace, and focus follow switched there. The #876 guard read the focus
//! history, which never holds an ignored window and drops a float once it
//! closes, so by the time the main window took focus the history pointed at
//! nothing on the shown workspace and the guard let the follow through.
//! Reported by @0froq.

use super::super::*;

/// One worker cycle the way the runtime runs it, focus history reconciled after.
fn retile(rt: &mut WorkspaceRuntime<FakeBackend>, cancelled: &AtomicBool) {
    match rt.execute(
        WorkerCommand::Action(WorkerAction::Retile, outputs()),
        cancelled,
    ) {
        Some(WorkerResult::Status { result: Ok(_), .. }) => {}
        _ => panic!("expected a successful retile"),
    }
}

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
    app: &AppInstanceId,
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(&crate::PhysicalWindowId, crate::Rect, &str)],
) -> crate::AppObservation {
    crate::AppObservation::Complete {
        app: crate::ObservedApplication {
            id: app.clone(),
            bundle_id: bundle_id.into(),
        },
        focused: focused.cloned(),
        windows: windows
            .iter()
            .map(|(window, frame, title)| crate::ObservedWindow {
                id: (*window).clone(),
                frame: *frame,
                resizable: true,
                title: Some((*title).into()),
                document: None,
            })
            .collect(),
    }
}

/// Opens the auxiliary window on workspace 1 under a rule with `action`,
/// closes it while macOS hands focus to the main window parked on workspace 2,
/// and checks the display stays on workspace 1.
fn closing_aux_window_stays_on_its_workspace(action: &str, floats: bool) {
    let aux = app_win(1, 10);
    let main = app_win(1, 11);
    let other = app_win(2, 20);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::new(2).unwrap();
    let observe = |focused: Option<&crate::PhysicalWindowId>,
                   aux_frame: Option<crate::Rect>,
                   other_frame: crate::Rect| {
        // The app stays running once its window closes, listing none.
        let aux_windows: Vec<_> = aux_frame
            .map(|aux_frame| (&aux, aux_frame, "Aux"))
            .into_iter()
            .collect();
        crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs("com.example.AppA", &aux.app, focused, &aux_windows),
                app_obs(
                    "com.example.AppB",
                    &other.app,
                    None,
                    &[(&other, other_frame, "Other")],
                ),
            ],
        }
    };

    let backend = FakeBackend {
        frames: [
            (aux.clone(), frame(50)),
            (other.clone(), frame(500)),
            (main.clone(), main_parked_frame(frame(50))),
        ]
        .into(),
        focused: Some(aux.clone()),
        frontmost: Some(aux.app.clone()),
        observation: Some(observe(Some(&aux), Some(frame(50)), frame(500))),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, [(main.clone(), frame(50))]);
    rt.replace_config(
        Config::parse(&format!(
            "version = 1\n[[rules]]\nbundle_id = 'com.example.AppA'\ntitle = 'Aux'\n\
             action = '{action}'\n"
        ))
        .unwrap(),
    );
    bind(&mut rt, ws1, &other);
    bind(&mut rt, ws2, &main);
    rt.backend
        .rule_probes
        .insert(aux.window_id, ("com.example.AppA", Some("Aux"), true));
    let cancelled = AtomicBool::new(false);

    for _ in 0..2 {
        let aux_frame = rt.backend.frames[&aux];
        let other_frame = rt.backend.frames[&other];
        rt.backend.observation = Some(observe(Some(&aux), Some(aux_frame), other_frame));
        retile(&mut rt, &cancelled);
    }
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.workspace_of(&aux), None);
    let expected_float = floats.then_some(ws1);
    assert_eq!(rt.workspaces.floating_workspace_of(&aux), expected_float);

    // The user closes the auxiliary window: it is gone everywhere while its app
    // stays frontmost with no focused window. A float leaves the focus history here.
    let other_frame = rt.backend.frames[&other];
    rt.backend.frames.remove(&aux);
    rt.backend.server_frames.remove(&aux);
    rt.backend.focused = None;
    rt.backend.frontmost = Some(aux.app.clone());
    rt.backend.observation = Some(observe(None, None, other_frame));
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.floating_workspace_of(&aux), None);

    // Then macOS makes the parked main window key.
    let other_frame = rt.backend.frames[&other];
    rt.backend.focused = Some(main.clone());
    rt.backend.frontmost = Some(main.app.clone());
    rt.backend.observation = Some(observe(None, None, other_frame));
    retile(&mut rt, &cancelled);

    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.workspace_of(&main), Some(ws2));
    assert!(rt.parked.contains_key(&main));
    assert_eq!(rt.backend.focused.as_ref(), Some(&other));

    // An explicit later activation of the main window still reveals workspace 2.
    rt.backend.focused = Some(other.clone());
    rt.backend.frontmost = Some(other.app.clone());
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws1, &outputs()));
    rt.backend.focused = Some(main.clone());
    rt.backend.frontmost = Some(main.app.clone());
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws2, &outputs()));
}

#[test]
fn closing_floating_aux_window_does_not_switch_to_parked_main_windows_workspace() {
    closing_aux_window_stays_on_its_workspace("float", true);
}

#[test]
fn closing_ignored_aux_window_does_not_switch_to_parked_main_windows_workspace() {
    closing_aux_window_stays_on_its_workspace("ignore", false);
}

/// A pinned float owned by workspace 1 is shown and focused on workspace 2;
/// closing or setting it aside while macOS hands focus to a parked sibling on
/// workspace 1 must keep the display on workspace 2 instead of overriding the
/// recorded shown workspace with the pin's hidden home workspace.
fn departing_pinned_float_on_other_workspace_stays_put(close: bool) {
    let pin = app_win(1, 10);
    let sibling = app_win(1, 11);
    let other = app_win(2, 20);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::TWO;
    let observe = |focused: Option<&crate::PhysicalWindowId>,
                   pin_frame: Option<crate::Rect>,
                   sibling_frame: Option<crate::Rect>,
                   other_frame: Option<crate::Rect>| {
        let mut app_a = Vec::new();
        if let Some(pin_frame) = pin_frame {
            app_a.push((&pin, pin_frame, "Pin"));
        }
        if let Some(sibling_frame) = sibling_frame {
            app_a.push((&sibling, sibling_frame, "Main"));
        }
        let app_b: Vec<_> = other_frame
            .map(|other_frame| (&other, other_frame, "Other"))
            .into_iter()
            .collect();
        crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![
                app_obs("com.example.AppA", &pin.app, focused, &app_a),
                app_obs("com.example.AppB", &other.app, None, &app_b),
            ],
        }
    };

    let pin_rect = frame(50);
    let backend = FakeBackend {
        frames: [
            (pin.clone(), pin_rect),
            (sibling.clone(), frame(50)),
            (other.clone(), main_parked_frame(frame(500))),
        ]
        .into(),
        focused: Some(pin.clone()),
        frontmost: Some(pin.app.clone()),
        observation: Some(observe(Some(&pin), Some(pin_rect), Some(frame(50)), None)),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, [(other.clone(), frame(500))]);
    rt.replace_config(
        Config::parse(
            "version = 1
[[rules]]
bundle_id = 'com.example.AppA'
title = 'Pin'
action = 'pin'
",
        )
        .unwrap(),
    );
    bind(&mut rt, ws1, &sibling);
    bind(&mut rt, ws2, &other);
    let cancelled = AtomicBool::new(false);

    retile(&mut rt, &cancelled);
    assert!(rt.workspaces.is_pinned(&pin));
    assert_eq!(rt.workspaces.floating_workspace_of(&pin), Some(ws1));

    // Switch to workspace 2: sibling parks on workspace 1, pin stays visible.
    rt.switch(ws2, outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(!rt.is_visible(ws1, &outputs()));
    assert!(rt.parked.contains_key(&sibling));
    assert!(!rt.parked.contains_key(&pin));

    // Settle workspace 2's focus request on other, then focus the pinned float on ws2.
    let other_rect = rt.backend.frames[&other];
    rt.backend.focused = Some(other.clone());
    rt.backend.frontmost = Some(other.app.clone());
    rt.backend.observation = Some(observe(None, Some(pin_rect), None, Some(other_rect)));
    retile(&mut rt, &cancelled);

    rt.backend.focused = Some(pin.clone());
    rt.backend.frontmost = Some(pin.app.clone());
    rt.backend.observation = Some(observe(Some(&pin), Some(pin_rect), None, Some(other_rect)));
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.workspaces.floating_workspace_of(&pin), Some(ws1));
    assert_eq!(rt.focus.shown_focus(), Some(&(pin.clone(), ws2)));

    // Close or minimize/hide the pin while macOS hands focus to the parked sibling on ws1.
    if close {
        rt.backend.frames.remove(&pin);
        rt.backend.server_frames.remove(&pin);
    } else {
        rt.backend.set_aside.insert(pin.clone());
    }
    rt.backend.focused = Some(sibling.clone());
    rt.backend.frontmost = Some(sibling.app.clone());
    rt.backend.observation = Some(observe(None, None, None, Some(other_rect)));
    retile(&mut rt, &cancelled);

    assert!(rt.is_visible(ws2, &outputs()));
    assert!(!rt.is_visible(ws1, &outputs()));
    assert!(rt.parked.contains_key(&sibling));
    assert_eq!(rt.backend.focused.as_ref(), Some(&other));
}

#[test]
fn closing_pinned_float_on_other_workspace_does_not_switch_to_parked_sibling() {
    departing_pinned_float_on_other_workspace_stays_put(true);
}

#[test]
fn hiding_pinned_float_on_other_workspace_does_not_switch_to_parked_sibling() {
    departing_pinned_float_on_other_workspace_stays_put(false);
}

/// A pinned float (home ws1, parked sibling on ws1) is focused on ws1, then the user switches to
/// empty ws2 so the pin stays focused under `DepartureGuard` and `shown_focus` remains ws1.
/// Closing or hiding the pin while macOS hands focus to the parked sibling must stay on ws2.
fn departing_pinned_float_after_switch_to_empty_workspace(close: bool) {
    let pin = app_win(1, 10);
    let sibling = app_win(1, 11);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::TWO;
    let observe = |focused: Option<&crate::PhysicalWindowId>,
                   pin_frame: Option<crate::Rect>,
                   sibling_frame: Option<crate::Rect>| {
        let mut app_a = Vec::new();
        if let Some(pin_frame) = pin_frame {
            app_a.push((&pin, pin_frame, "Pin"));
        }
        if let Some(sibling_frame) = sibling_frame {
            app_a.push((&sibling, sibling_frame, "Main"));
        }
        crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs("com.example.AppA", &pin.app, focused, &app_a)],
        }
    };

    let pin_rect = frame(50);
    let backend = FakeBackend {
        frames: [(pin.clone(), pin_rect), (sibling.clone(), frame(50))].into(),
        focused: Some(pin.clone()),
        frontmost: Some(pin.app.clone()),
        observation: Some(observe(Some(&pin), Some(pin_rect), Some(frame(50)))),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.replace_config(
        Config::parse(
            "version = 1\n[[rules]]\nbundle_id = 'com.example.AppA'\ntitle = 'Pin'\naction = 'pin'\n",
        )
        .unwrap(),
    );
    bind(&mut rt, ws1, &sibling);
    let cancelled = AtomicBool::new(false);

    retile(&mut rt, &cancelled);
    assert!(rt.workspaces.is_pinned(&pin));
    assert_eq!(rt.focus.shown_focus(), Some(&(pin.clone(), ws1)));

    // Switch to empty ws2: sibling parks on ws1, pin stays focused under DepartureGuard.
    rt.switch(ws2, outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(!rt.is_visible(ws1, &outputs()));
    assert!(rt.parked.contains_key(&sibling));
    assert!(!rt.parked.contains_key(&pin));

    rt.backend.observation = Some(observe(Some(&pin), Some(pin_rect), None));
    retile(&mut rt, &cancelled);
    assert_eq!(rt.focus.shown_focus(), Some(&(pin.clone(), ws1)));

    // Close or hide the pin while macOS hands focus to the parked sibling on ws1.
    if close {
        rt.backend.frames.remove(&pin);
        rt.backend.server_frames.remove(&pin);
        // Transient empty-focus cycle drops the closed pin from workspaces before sibling activates.
        rt.backend.focused = None;
        rt.backend.frontmost = Some(pin.app.clone());
        rt.backend.observation = Some(observe(None, None, None));
        retile(&mut rt, &cancelled);
        assert_eq!(rt.workspaces.workspace_of_any(&pin), None);
    } else {
        rt.backend.set_aside.insert(pin.clone());
    }
    rt.backend.focused = Some(sibling.clone());
    rt.backend.frontmost = Some(sibling.app.clone());
    rt.backend.observation = Some(observe(None, None, None));
    retile(&mut rt, &cancelled);

    assert!(rt.is_visible(ws2, &outputs()));
    assert!(!rt.is_visible(ws1, &outputs()));
    assert!(rt.parked.contains_key(&sibling));
}

#[test]
fn closing_pinned_float_after_switch_to_empty_workspace_stays_put() {
    departing_pinned_float_after_switch_to_empty_workspace(true);
}

#[test]
fn hiding_pinned_float_after_switch_to_empty_workspace_stays_put() {
    departing_pinned_float_after_switch_to_empty_workspace(false);
}

#[test]
fn picking_second_parked_sibling_after_guarding_first_follows_focus() {
    let pin = app_win(1, 10);
    let sibling1 = app_win(1, 11);
    let sibling2 = app_win(1, 12);
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::TWO;
    let pin_rect = frame(50);
    let observe = |focused: Option<&crate::PhysicalWindowId>, show_pin: bool| {
        let windows: Vec<_> = show_pin
            .then_some((&pin, pin_rect, "Pin"))
            .into_iter()
            .collect();
        crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs("com.example.AppA", &pin.app, focused, &windows)],
        }
    };
    let backend = FakeBackend {
        frames: [
            (pin.clone(), pin_rect),
            (sibling1.clone(), frame(50)),
            (sibling2.clone(), frame(500)),
        ]
        .into(),
        focused: Some(pin.clone()),
        frontmost: Some(pin.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs(
                "com.example.AppA",
                &pin.app,
                Some(&pin),
                &[
                    (&pin, pin_rect, "Pin"),
                    (&sibling1, frame(50), "Main 1"),
                    (&sibling2, frame(500), "Main 2"),
                ],
            )],
        }),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.replace_config(
        Config::parse(
            "version = 1\n[[rules]]\nbundle_id = 'com.example.AppA'\ntitle = 'Pin'\naction = 'pin'\n",
        )
        .unwrap(),
    );
    bind(&mut rt, ws1, &sibling1);
    bind(&mut rt, ws1, &sibling2);
    let cancelled = AtomicBool::new(false);

    retile(&mut rt, &cancelled);
    rt.switch(ws2, outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(rt.parked.contains_key(&sibling1));
    assert!(rt.parked.contains_key(&sibling2));

    // Minimize pin: a transient (None, Some(app)) cycle keeps shown_focus intact.
    rt.backend.set_aside.insert(pin.clone());
    rt.backend.focused = None;
    rt.backend.frontmost = Some(pin.app.clone());
    rt.backend.observation = Some(observe(None, false));
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws2, &outputs()));
    assert_eq!(rt.focus.shown_focus(), Some(&(pin.clone(), ws1)));

    // Follow-up handoff to sibling1 is guarded and forgets shown_focus.
    rt.backend.focused = Some(sibling1.clone());
    rt.backend.frontmost = Some(sibling1.app.clone());
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(rt.parked.contains_key(&sibling1));
    assert_eq!(rt.focus.shown_focus(), None);

    // Explicitly picking a second parked sibling follows focus to workspace 1.
    rt.backend.focused = Some(sibling2.clone());
    rt.backend.frontmost = Some(sibling2.app.clone());
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.parked.contains_key(&sibling2));
}

#[test]
fn activating_app_in_dock_after_minimizing_pin_and_clicking_desktop_follows_focus() {
    let pin = app_win(1, 10);
    let sibling = app_win(1, 11);
    let finder = AppInstanceId {
        pid: 99,
        launched_at: 1,
    };
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::TWO;
    let pin_rect = frame(50);
    let backend = FakeBackend {
        frames: [(pin.clone(), pin_rect), (sibling.clone(), frame(50))].into(),
        focused: Some(pin.clone()),
        frontmost: Some(pin.app.clone()),
        observation: Some(crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: vec![app_obs(
                "com.example.AppA",
                &pin.app,
                Some(&pin),
                &[(&pin, pin_rect, "Pin"), (&sibling, frame(50), "Main")],
            )],
        }),
        ..FakeBackend::default()
    };
    let mut rt = runtime(backend);
    rt.replace_config(
        Config::parse(
            "version = 1\n[[rules]]\nbundle_id = 'com.example.AppA'\ntitle = 'Pin'\naction = 'pin'\n",
        )
        .unwrap(),
    );
    bind(&mut rt, ws1, &sibling);
    let cancelled = AtomicBool::new(false);

    for _ in 0..2 {
        retile(&mut rt, &cancelled);
    }
    assert_eq!(
        rt.focus.mru().front().map(|entry| &entry.window),
        Some(&pin)
    );
    rt.switch(ws2, outputs(), &cancelled).unwrap();
    assert!(rt.is_visible(ws2, &outputs()));
    assert!(rt.parked.contains_key(&sibling));

    // Minimize pin and click desktop (Finder frontmost, no focused window): shown_focus clears
    // even though the minimized pinned float remains at the front of MRU.
    rt.backend.set_aside.insert(pin.clone());
    rt.backend.focused = None;
    rt.backend.frontmost = Some(finder);
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![app_obs("com.example.AppA", &pin.app, None, &[])],
    });
    retile(&mut rt, &cancelled);
    assert_eq!(rt.focus.shown_focus(), None);
    assert_eq!(
        rt.focus.mru().front().map(|entry| &entry.window),
        Some(&pin)
    );

    // Activating the app in the Dock follows focus to workspace 1 instead of falling back to MRU.
    rt.backend.focused = None;
    rt.backend.frontmost = Some(pin.app.clone());
    retile(&mut rt, &cancelled);
    assert!(rt.is_visible(ws1, &outputs()));
    assert!(!rt.parked.contains_key(&sibling));
}

#[test]
fn per_display_newly_opened_secondary_window_moves_menu_shortcuts() {
    let sec_ws = WorkspaceId::for_pool(1, 1).unwrap();
    for float_new in [false, true] {
        let (main_tile, new_win, on_sec) = (app_win(1, 10), app_win(2, 11), frame(1150));
        let rule = if float_new {
            "[[rules]]\nbundle_id = 'com.example.AppB'\naction = 'float'\n"
        } else {
            ""
        };
        let config = Config::parse(&format!(
            "version = 1\n[settings]\nper_display_workspaces = true\n{rule}"
        ))
        .unwrap();
        let backend = FakeBackend {
            frames: [(main_tile.clone(), frame(50))].into(),
            focused: Some(main_tile.clone()),
            frontmost: Some(main_tile.app.clone()),
            observation: Some(crate::NativeObservation {
                cycle: 0,
                mouse_down: false,
                applications: vec![app_obs(
                    "com.example.AppA",
                    &main_tile.app,
                    Some(&main_tile),
                    &[(&main_tile, frame(50), "Main")],
                )],
            }),
            ..FakeBackend::default()
        };
        let mut rt = runtime_with_config(backend, config);
        let cancelled = AtomicBool::new(false);
        rt.cycle(outputs(), &cancelled).unwrap();
        let main_rect = rt.backend.frames[&main_tile];
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: 1,
            mouse_down: false,
            applications: vec![app_obs(
                "com.example.AppA",
                &main_tile.app,
                Some(&main_tile),
                &[(&main_tile, main_rect, "Main")],
            )],
        });
        let status = rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
        assert!(status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts);

        // Open a focused tile or unpinned float on Secondary: shortcuts move on the very first cycle.
        rt.backend.frames.insert(new_win.clone(), on_sec);
        rt.backend.focused = Some(new_win.clone());
        rt.backend.frontmost = Some(new_win.app.clone());
        rt.backend.observation = Some(crate::NativeObservation {
            cycle: 2,
            mouse_down: false,
            applications: vec![
                app_obs(
                    "com.example.AppA",
                    &main_tile.app,
                    None,
                    &[(&main_tile, main_rect, "Main")],
                ),
                app_obs(
                    "com.example.AppB",
                    &new_win.app,
                    Some(&new_win),
                    &[(&new_win, on_sec, "New")],
                ),
            ],
        });
        let status = rt.cycle(outputs(), &cancelled).unwrap();
        assert_eq!(rt.workspaces.workspace_of_any(&new_win), Some(sec_ws));
        assert_eq!(
            rt.workspaces.floating_workspace_of(&new_win).is_some(),
            float_new
        );
        assert_eq!(rt.focus.history().current, Some(WorkspaceId::ONE));
        assert!(
            !status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts,
            "float_new={float_new}: newly opened focused Secondary window must own shortcuts"
        );
    }
}

#[test]
fn per_display_fallback_and_in_flight_none_keep_secondary_shortcuts_until_unknown_focus() {
    let sec_ws = WorkspaceId::for_pool(1, 1).unwrap();
    let ws1 = WorkspaceId::ONE;
    let ws2 = WorkspaceId::TWO;
    let (main_tile, pin, sibling, fallback, mystery) = (
        app_win(1, 10),
        app_win(2, 11),
        app_win(2, 12),
        app_win(3, 13),
        app_win(4, 14),
    );
    let on_sec = frame(1150);
    let config = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\
         [[rules]]\nbundle_id = 'com.example.PinApp'\ntitle = 'Pin'\naction = 'pin'\n\
         [[rules]]\nbundle_id = 'com.example.Mystery'\naction = 'ignore'\n",
    )
    .unwrap();
    let observe = |main_r,
                   pin_r: Option<crate::Rect>,
                   fb_r,
                   focused: Option<&crate::PhysicalWindowId>,
                   with_mystery: bool| {
        let pin_wins: Vec<_> = pin_r.map(|r| (&pin, r, "Pin")).into_iter().collect();
        let mut apps = vec![
            app_obs(
                "com.example.Main",
                &main_tile.app,
                (focused == Some(&main_tile)).then_some(&main_tile),
                &[(&main_tile, main_r, "Main")],
            ),
            app_obs(
                "com.example.PinApp",
                &pin.app,
                (focused == Some(&pin)).then_some(&pin),
                &pin_wins,
            ),
            app_obs(
                "com.example.Fallback",
                &fallback.app,
                (focused == Some(&fallback)).then_some(&fallback),
                &[(&fallback, fb_r, "Fallback")],
            ),
        ];
        if with_mystery {
            apps.push(app_obs(
                "com.example.Mystery",
                &mystery.app,
                (focused == Some(&mystery)).then_some(&mystery),
                &[(&mystery, frame(80), "Mystery")],
            ));
        }
        crate::NativeObservation {
            cycle: 0,
            mouse_down: false,
            applications: apps,
        }
    };
    let backend = FakeBackend {
        frames: [
            (main_tile.clone(), frame(50)),
            (pin.clone(), on_sec),
            (sibling.clone(), frame(50)),
            (fallback.clone(), frame(1300)),
        ]
        .into(),
        focused: Some(main_tile.clone()),
        frontmost: Some(main_tile.app.clone()),
        observation: Some(observe(
            frame(50),
            Some(on_sec),
            frame(1300),
            Some(&main_tile),
            false,
        )),
        ..FakeBackend::default()
    };
    let mut rt = runtime_with_parked(backend, [(sibling.clone(), frame(50))]);
    rt.replace_config(config);
    bind(&mut rt, ws2, &sibling);
    let cancelled = AtomicBool::new(false);
    rt.cycle(outputs(), &cancelled).unwrap();
    let main_r = rt.backend.frames[&main_tile];
    let fb_r = rt.backend.frames[&fallback];

    // Establish history on Main, then focus pin on Secondary.
    rt.backend.observation = Some(observe(main_r, Some(on_sec), fb_r, Some(&main_tile), false));
    rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.focus.history().current, Some(ws1));

    rt.backend.focused = Some(pin.clone());
    rt.backend.frontmost = Some(pin.app.clone());
    rt.backend.observation = Some(observe(main_r, Some(on_sec), fb_r, Some(&pin), false));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

    // Minimize pin with focused = None while its app stays frontmost: guard focuses `fallback`
    // on Secondary and keeps `live_shown_focus` on `fallback` instead of restoring `pin`.
    rt.backend.set_aside.insert(pin.clone());
    rt.backend.focused = None;
    rt.backend.frontmost = Some(pin.app.clone());
    rt.backend.observation = Some(observe(main_r, None, fb_r, None, false));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(
        rt.focus.live_shown_focus(),
        Some(&(fallback.clone(), sec_ws))
    );
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

    // A lagging focused = None cycle during FOCUS_SETTLE must not clear shown_focus or shortcuts
    // even when frontmost is an unowned app (so focus_workspace is None and history stays on Main).
    rt.backend.focused = None;
    rt.backend.frontmost = Some(mystery.app.clone());
    rt.backend.observation = Some(observe(main_r, None, fb_r, None, false));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert!(rt.focus.in_flight(rt.backend.now()).is_some());
    assert_eq!(rt.focus.history().current, Some(ws1));
    assert_eq!(
        rt.focus.live_shown_focus(),
        Some(&(fallback.clone(), sec_ws))
    );
    assert!(!status.menu[0].bind_number_shortcuts && status.menu[1].bind_number_shortcuts);

    // Focusing a different unmanaged window absent from server_snapshot clears stale shown_focus.
    rt.backend.server_snapshot_unavailable = true;
    rt.backend.focused = Some(mystery.clone());
    rt.backend.frontmost = Some(mystery.app.clone());
    rt.backend.observation = Some(observe(main_r, None, fb_r, Some(&mystery), true));
    let status = rt.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(rt.focus.shown_focus(), None);
    assert_eq!(rt.focus.live_shown_focus(), None);
    assert!(status.menu[0].bind_number_shortcuts && !status.menu[1].bind_number_shortcuts);
}
