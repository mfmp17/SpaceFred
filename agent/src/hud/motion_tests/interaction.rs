use super::*;

#[test]
fn hovering_the_pill_holds_it_open_and_leaving_resumes_a_clean_exit() {
    for style in STYLES {
        let mut hud = Hud::showing(style, row(1, None));
        hud.play(100);
        let (px, py) = hud.center_of("hud-pill");
        hud.run.rt.pointer_move(px, py);
        // Hold well past HOLD_MS while hovering: stays at full opacity.
        hud.play(HOLD_MS + 500);
        let held = *hud.snaps("hud-slot", 0).last().unwrap();
        assert_eq!(held.op, 1.0, "{style:?}: hovered pill should not fade out");

        // Move pointer off the capsule: auto-dismiss resumes and exits cleanly.
        hud.run.rt.pointer_move(2.0, 2.0);
        let left_at = hud.now_ms();
        let left_frame = hud.play_until(HudTick::Leave);
        assert!(
            hud.now_ms() >= left_at + RESUME_HOLD_MS - 20,
            "{style:?}: left too early"
        );
        hud.play_until(HudTick::Gone);
        let exit = hud.snaps("hud-slot", left_frame);
        assert!(exit.last().unwrap().op < UNSEEN, "{style:?}: cut exit");
        hud.play(550);
        assert_eq!(hud.findings(), Vec::<String>::new(), "{style:?}");
    }
}

#[test]
fn clicking_a_workspace_slot_switches_it() {
    for style in STYLES {
        let sink = Arc::new(RecordingSink::new());
        let mut hud = Hud::with_sink(style, row(1, None), false, sink.clone());
        hud.play(200);

        let (wx, wy) = hud.center_of("ws3");
        hud.run.rt.pointer_move(wx, wy);
        hud.step();
        hud.run.rt.pointer_down(wx, wy);
        hud.run.rt.pointer_up(wx, wy);
        hud.step();
        assert_eq!(*sink.switched.lock().unwrap(), vec![id(3)], "{style:?}");
        assert!(
            hud.try_snaps("hud-settings", 0).is_none(),
            "{style:?}: HUD capsule should not render a trailing Settings gear"
        );
        hud.play(200);
        assert_eq!(hud.findings(), Vec::<String>::new(), "{style:?}");
    }
}

#[test]
fn secondary_clicking_an_app_icon_opens_its_rule_menu() {
    let sink = Arc::new(RecordingSink::new());
    let mut hud = Hud::with_sink(HudStyle::Icons, row(1, None), false, sink.clone());
    hud.play(200);

    let (ax, ay) = hud.center_of("ws1/apps/app-com.test.web");
    hud.run.rt.pointer_move(ax, ay);
    hud.step();
    hud.run.rt.secondary_down(ax, ay);
    hud.run.rt.secondary_up(ax, ay);
    hud.step();

    // Opening the popup holds the HUD up even when the pointer moves onto the menu outside the pill.
    hud.run.rt.pointer_move(2.0, 2.0);
    hud.play(HOLD_MS + 300);
    assert_eq!(hud.snaps("hud-slot", 0).last().unwrap().op, 1.0);

    let popup = hud.run.rt.popup_menu().expect("popup should be queued");
    assert_eq!(
        popup.find(menu::ID_TOGGLE_FLOAT).unwrap().title(),
        "Float Web"
    );
    assert_eq!(
        popup.find(menu::ID_TOGGLE_PIN).unwrap().title(),
        "Pin Web on all workspaces"
    );
    assert_eq!(
        popup.find(menu::ID_TOGGLE_ROUTE).unwrap().title(),
        "Always open Web on Workspace 1"
    );

    // Pick Float -> writes float rule through Doc, then HUD resumes dismiss.
    hud.run
        .rt
        .resolve_popup(Some(menu::ID_TOGGLE_FLOAT))
        .unwrap();
    hud.step();
    assert_eq!(sink.doc_place("com.test.web"), Some(Place::Float));
    hud.play_until(HudTick::Leave);
    hud.play_until(HudTick::Gone);
}

#[test]
fn rapid_80ms_switches_across_empty_workspaces_keep_motion_smooth() {
    for style in STYLES {
        let mut hud = Hud::showing(style, row(1, None));
        hud.play(80);
        // Rapid 80 ms keypresses across occupied & empty workspaces (4, 5, 6, then back to 2).
        for (to, from) in [(4, 1), (5, 4), (6, 5), (2, 6), (5, 2)] {
            hud.switch(row(to, Some(from)));
            hud.play(80);
        }
        // Once empty workspaces 4, 5, 6 joined the row, flicking back to 2 and 5 never shrinks
        // the pill underneath the moving marker.
        let back_to_2 = hud.switch(row(2, Some(5)));
        let widths: Vec<f32> = hud
            .snaps("hud-pill", back_to_2)
            .iter()
            .map(|snap| snap.rect[2])
            .collect();
        let min_w = widths.iter().copied().fold(f32::INFINITY, f32::min);
        let max_w = widths.iter().copied().fold(0.0, f32::max);
        assert!(
            max_w - min_w < 2.0,
            "{style:?}: pill width wobbled during rapid empty switches ({min_w}..{max_w})"
        );
        hud.play(400);
        assert_eq!(hud.findings(), Vec::<String>::new(), "{style:?}");
    }
}

#[test]
fn fullscreen_icons_pill_keeps_fixed_positions_and_smooth_dimming_when_front_changes() {
    let make_row = |front_idx: usize| {
        let mut ws4 = workspace(4, &["com.example.Deck", "com.example.Rex"]);
        ws4.fullscreen = true;
        ws4.front_tile = Some(ws4.tiles[front_idx].key);
        UiHudDisplay {
            id: "main".to_owned(),
            visible: Some(id(4)),
            from: None,
            workspaces: vec![workspace(1, &["com.apple.Terminal"]), ws4],
            order: WorkspaceId::all().collect(),
            portrait: false,
        }
    };
    let mut hud = Hud::showing(HudStyle::Icons, make_row(0));
    hud.play(150);
    let before_deck = hud
        .snaps("app-com.example.Deck", 0)
        .last()
        .copied()
        .unwrap();
    let before_rex = hud.snaps("app-com.example.Rex", 0).last().copied().unwrap();
    assert!(before_deck.rect[0] < before_rex.rect[0]);
    assert!((before_deck.op - 1.0).abs() < 0.05, "{before_deck:?}");
    assert!(before_rex.op < 0.5, "{before_rex:?}");

    // Switch front window from Deck (0) to Rex (1): icon X positions never swap, dimming swaps cleanly.
    let switched = hud.switch(make_row(1));
    hud.play(350);
    let after_deck = hud
        .snaps("app-com.example.Deck", switched)
        .last()
        .copied()
        .unwrap();
    let after_rex = hud
        .snaps("app-com.example.Rex", switched)
        .last()
        .copied()
        .unwrap();
    assert!(
        (after_deck.rect[0] - before_deck.rect[0]).abs() < 0.5,
        "Deck icon must not move: {before_deck:?} -> {after_deck:?}"
    );
    assert!(
        (after_rex.rect[0] - before_rex.rect[0]).abs() < 0.5,
        "Rex icon must not move: {before_rex:?} -> {after_rex:?}"
    );
    assert!(after_deck.op < 0.5, "{after_deck:?}");
    assert!((after_rex.op - 1.0).abs() < 0.05, "{after_rex:?}");
    assert_eq!(hud.findings(), Vec::<String>::new());
}

#[test]
#[ignore = "prints the capsule's pose per frame for tuning; asserts nothing"]
fn trace() {
    let mut hud = Hud::showing(HudStyle::default(), row(1, None));
    hud.play(100);
    hud.switch(row(2, Some(1)));
    hud.play(160);
    hud.switch(row(3, Some(2)));
    hud.play_until(HudTick::Gone);
    hud.switch(row(1, Some(3)));
    hud.play(300);
    println!("frame,ms,opacity,scale,y,capsule_x,capsule_width,marker_left,marker_right");
    let (slot, capsule, marker) = (
        hud.snaps("hud-slot", 0),
        hud.snaps("hud-pill", 0),
        hud.marker(0),
    );
    for (frame, ((slot, capsule), (left, right))) in
        slot.iter().zip(&capsule).zip(&marker).enumerate()
    {
        println!(
            "{frame},{:.0},{:.3},{:.3},{:.2},{:.2},{:.2},{left:.2},{right:.2}",
            frame as f64 * 1_000.0 / HZ,
            slot.op,
            slot.scale,
            slot.rect[1],
            capsule.rect[0],
            capsule.rect[2]
        );
    }
    println!("hold {HOLD_MS} ms, leave {LEAVE_MS} ms");
}
