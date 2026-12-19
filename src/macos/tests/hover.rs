use super::*;

fn stacked(
    pid: i32,
    id: u32,
    layer: i64,
    alpha: f64,
    frame: Rect,
    owner_name: Option<&'static str>,
) -> StackedWindow<'static> {
    StackedWindow {
        pid,
        id,
        layer,
        alpha,
        frame,
        owner_name,
        owner_bundle: None,
    }
}

#[test]
fn hover_focuses_only_an_ordinary_window_in_front_of_the_pointer() {
    let tile = stacked(
        2,
        20,
        0,
        1.0,
        Rect {
            x: 0,
            y: 30,
            width: 800,
            height: 800,
        },
        Some("Editor"),
    );
    let menu_bar = stacked(
        3,
        30,
        24,
        1.0,
        Rect {
            x: 0,
            y: 0,
            width: 1600,
            height: 30,
        },
        Some("Window Server"),
    );
    let hud = stacked(
        1,
        10,
        0,
        1.0,
        Rect {
            x: 300,
            y: 300,
            width: 200,
            height: 100,
        },
        Some("Spaceman"),
    );
    let own = 1;
    let screen = Rect {
        x: 0,
        y: 0,
        width: 1600,
        height: 830,
    };
    assert_eq!(
        hover_target(
            &[menu_bar.clone(), hud.clone(), tile.clone()],
            &[screen],
            (100, 100),
            own
        ),
        Some(20)
    );
    // The menu bar, and Spaceman's own HUD or Settings, are not hovers.
    assert_eq!(
        hover_target(
            &[menu_bar.clone(), hud.clone(), tile.clone()],
            &[screen],
            (100, 10),
            own
        ),
        None
    );
    assert_eq!(
        hover_target(
            &[menu_bar.clone(), hud, tile.clone()],
            &[screen],
            (350, 350),
            own
        ),
        None
    );
    // Nothing under the pointer.
    assert_eq!(
        hover_target(
            &[menu_bar.clone(), tile.clone()],
            &[screen],
            (1200, 400),
            own
        ),
        None
    );
    // An open menu anywhere holds focus where it is.
    let menu = stacked(
        3,
        40,
        101,
        1.0,
        Rect {
            x: 900,
            y: 30,
            width: 200,
            height: 300,
        },
        Some("Window Server"),
    );
    assert_eq!(
        hover_target(&[menu, menu_bar, tile], &[screen], (100, 100), own),
        None
    );
}

#[test]
fn hover_skips_full_display_dock_backdrop_and_transparent_overlays() {
    let own = 1;
    let display = Rect {
        x: 0,
        y: 0,
        width: 1470,
        height: 956,
    };
    // #729: on macOS 26/27 Dock owns a full-display layer-20 window.
    let dock_backdrop = stacked(4, 41, 20, 1.0, display, Some("Dock"));
    let transparent = stacked(5, 51, 25, 0.0, display, Some("Overlay"));
    let tile_front = stacked(
        2,
        21,
        0,
        1.0,
        Rect {
            x: 0,
            y: 33,
            width: 735,
            height: 850,
        },
        Some("Editor"),
    );
    let tile_back = stacked(
        6,
        22,
        0,
        1.0,
        Rect {
            x: 0,
            y: 33,
            width: 1470,
            height: 850,
        },
        Some("Browser"),
    );

    // (a) Full-display Dock backdrop, transparent overlays, and Spaceman's own click-through
    // focus/dim overlays at CLICK_THROUGH_OVERLAY_LEVEL do not hide the app window (#729, #886).
    let focus_overlay = stacked(
        own,
        99,
        crate::macos::CLICK_THROUGH_OVERLAY_LEVEL,
        1.0,
        display,
        Some("Spaceman"),
    );
    let ghost_overlay = stacked(
        own,
        98,
        crate::macos::GHOST_OVERLAY_LEVEL,
        1.0,
        display,
        Some("Spaceman"),
    );
    assert_eq!(
        hover_target(
            &[
                transparent.clone(),
                focus_overlay,
                ghost_overlay,
                dock_backdrop.clone(),
                tile_front.clone(),
                tile_back.clone(),
            ],
            &[display],
            (200, 200),
            own,
        ),
        Some(21)
    );
    // (c) Multi-window overlap picks the topmost layer-0 window.
    assert_eq!(
        hover_target(
            &[dock_backdrop.clone(), tile_front.clone(), tile_back.clone()],
            &[display],
            (900, 200),
            own,
        ),
        Some(22)
    );

    // (b) Real interactive overlays above layer 0 (popover, Spotlight, narrow Dock strip) still block.
    let popover = stacked(
        2,
        61,
        3,
        1.0,
        Rect {
            x: 150,
            y: 150,
            width: 240,
            height: 180,
        },
        Some("Editor"),
    );
    assert_eq!(
        hover_target(
            &[dock_backdrop.clone(), popover, tile_front.clone()],
            &[display],
            (200, 200),
            own,
        ),
        None
    );

    let spotlight = stacked(
        7,
        71,
        23,
        1.0,
        Rect {
            x: 400,
            y: 180,
            width: 680,
            height: 430,
        },
        Some("Spotlight"),
    );
    assert_eq!(
        hover_target(
            &[dock_backdrop.clone(), spotlight, tile_back.clone()],
            &[display],
            (600, 300),
            own,
        ),
        None
    );

    let dock_strip = stacked(
        4,
        42,
        20,
        1.0,
        Rect {
            x: 300,
            y: 886,
            width: 870,
            height: 70,
        },
        Some("Dock"),
    );
    assert_eq!(
        hover_target(&[dock_strip, tile_back], &[display], (500, 910), own),
        None
    );
}

#[test]
fn expose_overlay_surface_detects_mission_control_app_expose_and_show_desktop_without_false_positives()
 {
    let studio = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let builtin = Rect {
        x: -1512,
        y: 0,
        width: 1512,
        height: 982,
    };
    let screens = [studio, builtin];

    // macOS <=26: Dock owns a screen-sized layer-18 surface (English or localized Dock name).
    assert!(is_expose_overlay_surface(
        EXPOSE_DOCK_LAYER,
        studio,
        &screens,
        Some("com.apple.dock"),
        Some("Dock"),
    ));
    assert!(is_expose_overlay_surface(
        EXPOSE_DOCK_LAYER,
        builtin,
        &screens,
        Some("com.apple.dock"),
        Some("程序坞"),
    ));

    // macOS 27+: WindowManager owns a screen-sized layer-19 shield (Mission Control / App Exposé)
    // or layer-18 overlay (Show Desktop), on any connected display.
    assert!(is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        studio,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));
    assert!(is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        builtin,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));
    assert!(is_expose_overlay_surface(
        EXPOSE_DOCK_LAYER,
        studio,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));

    // Normal Dock bar / macOS 26+ full-display Dock backdrop (#729) at layer 20 is NOT Exposé.
    assert!(!is_expose_overlay_surface(
        20,
        studio,
        &screens,
        Some("com.apple.dock"),
        Some("Dock"),
    ));
    // Stage Manager's small off-strip icon at layer 19 is NOT Exposé.
    let stage_icon = Rect {
        x: 2823,
        y: 771,
        width: 66,
        height: 82,
    };
    assert!(!is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        stage_icon,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));
    // Dock at layer 19, WindowManager at layer 0, or a third-party app named "Dock" is NOT Exposé.
    assert!(!is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        studio,
        &screens,
        Some("com.apple.dock"),
        Some("Dock"),
    ));
    assert!(!is_expose_overlay_surface(
        0,
        studio,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));
    assert!(!is_expose_overlay_surface(
        EXPOSE_DOCK_LAYER,
        studio,
        &screens,
        Some("com.example.FakeDock"),
        Some("Dock"),
    ));
    assert!(!is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        studio,
        &[],
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));

    // A partial overlay on the larger Studio display whose width/height exceed the smaller
    // built-in display still covers NEITHER display geometrically, while 1-pt rounding passes.
    let partial_on_studio = Rect {
        x: 100,
        y: 100,
        width: 1600,
        height: 1000,
    };
    assert!(!is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        partial_on_studio,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));
    let rounded_builtin = Rect {
        x: builtin.x + 1,
        y: builtin.y + 1,
        width: builtin.width - 2,
        height: builtin.height - 2,
    };
    assert!(is_expose_overlay_surface(
        EXPOSE_SHIELD_LAYER,
        rounded_builtin,
        &screens,
        Some("com.apple.WindowManager"),
        Some("WindowManager"),
    ));
}

#[test]
fn hover_suppresses_mission_control_even_with_transparent_shield_and_localized_dock() {
    let own = 1;
    let screen = Rect {
        x: 0,
        y: 0,
        width: 1728,
        height: 1117,
    };
    let tile = stacked(
        2,
        21,
        0,
        1.0,
        Rect {
            x: 0,
            y: 37,
            width: 864,
            height: 1000,
        },
        Some("Editor"),
    );

    // Localized macOS 26+ layer-20 Dock backdrop still lets normal hover through (#729).
    let mut localized_dock_backdrop = stacked(4, 41, 20, 1.0, screen, Some("程序坞"));
    localized_dock_backdrop.owner_bundle = Some("com.apple.dock");
    assert_eq!(
        hover_target(
            &[localized_dock_backdrop.clone(), tile.clone()],
            &[screen],
            (200, 200),
            own,
        ),
        Some(21)
    );

    // macOS 27 transparent (alpha = 0) WindowManager layer-19 Exposé shield blocks hover.
    let mut transparent_mc_shield = stacked(
        5,
        51,
        EXPOSE_SHIELD_LAYER,
        0.0,
        screen,
        Some("WindowManager"),
    );
    transparent_mc_shield.owner_bundle = Some("com.apple.WindowManager");
    assert_eq!(
        hover_target(
            &[
                transparent_mc_shield,
                localized_dock_backdrop.clone(),
                tile.clone()
            ],
            &[screen],
            (200, 200),
            own,
        ),
        None
    );

    // Stage Manager's 66x82 icon at layer 19 does NOT block hover over normal tiles.
    let mut stage_icon = stacked(
        5,
        52,
        EXPOSE_SHIELD_LAYER,
        1.0,
        Rect {
            x: 1650,
            y: 500,
            width: 66,
            height: 82,
        },
        Some("WindowManager"),
    );
    stage_icon.owner_bundle = Some("com.apple.WindowManager");
    assert_eq!(
        hover_target(
            &[stage_icon, localized_dock_backdrop, tile],
            &[screen],
            (200, 200),
            own,
        ),
        Some(21)
    );
}
