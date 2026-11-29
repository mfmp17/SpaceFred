use std::collections::HashMap;

use spaceman::{
    Rect, SlotId, WorkspaceId,
    app::{
        HUD_PREVIEW_RECT, UiHudTile, UiSwitcherDisplay, UiSwitcherFloat, UiSwitcherSelection,
        UiSwitcherSnapshot, UiSwitcherTile, UiSwitcherWindow, UiSwitcherWorkspace,
    },
    window_mru::SwitchWindowTarget,
};

use super::{
    PANEL_SIZE,
    layout::{CanvasLayout, CardContent},
    look, target_display,
};

fn ws(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap()
}

fn sample_tile(
    key: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    rank: Option<usize>,
) -> UiSwitcherTile {
    UiSwitcherTile {
        tile: UiHudTile {
            key,
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            bundle: Some(format!("com.example.app{key}")),
        },
        rank,
        active: rank == Some(0),
    }
}

#[test]
fn split_tiles_stay_inside_their_desk_screen_and_register_focus_rings() {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let snapshot = UiSwitcherSnapshot {
        active: None,
        recent: Vec::new(),
        displays: vec![UiSwitcherDisplay {
            id: "d1".into(),
            visible: Some(ws(1)),
            portrait: false,
            workspaces: vec![UiSwitcherWorkspace {
                workspace: ws(1),
                fullscreen: false,
                tiles: vec![
                    sample_tile(10, 0, 0, w / 2, h, Some(0)),
                    sample_tile(20, w / 2, 0, w / 2, h, Some(1)),
                ],
                floating: vec![UiSwitcherFloat {
                    window_id: 99,
                    bundle: Some("com.apple.calculator".into()),
                    rank: Some(2),
                    active: false,
                }],
                rank: Some(0),
            }],
        }],
    };

    let layout = CanvasLayout::build(&snapshot, 0.5);
    assert_eq!(layout.displays.len(), 1);
    assert_eq!(
        layout.displays[0].label_y, None,
        "single display has no eyebrow"
    );
    let card = &layout.displays[0].cards[0];
    assert_eq!(card.width, look::CARD_W);
    assert_eq!(card.screen_h, look::CARD_H);

    let CardContent::Split(tiles) = &card.content else {
        panic!("expected split content");
    };
    assert_eq!(tiles.len(), 2);
    for tile in tiles {
        let [tx, ty, tw, th] = tile.rect;
        assert!(tx >= look::SCREEN_INSET);
        assert!(ty >= look::SCREEN_INSET);
        assert!(tx + tw <= card.width - look::SCREEN_INSET + 0.01);
        assert!(ty + th <= card.screen_h - look::SCREEN_INSET + 0.01);
    }

    // Both tiled slots, the floating chip, and the workspace fallback have exact ring targets.
    let slot_ring = layout
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(1),
            target: Some(SwitchWindowTarget::Slot(SlotId(20))),
        })
        .expect("slot 20 ring");
    assert_eq!(slot_ring.radius, look::TILE_RADIUS);

    let float_ring = layout
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(1),
            target: Some(SwitchWindowTarget::Window(99)),
        })
        .expect("float 99 ring");
    assert_eq!(float_ring.radius, look::FLOAT_RADIUS);
    assert!(float_ring.y > card.screen_y + card.screen_h);
}

#[test]
fn fullscreen_deck_gives_every_stacked_window_a_distinct_ring_target() {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let snapshot = UiSwitcherSnapshot {
        active: None,
        recent: Vec::new(),
        displays: vec![UiSwitcherDisplay {
            id: "d1".into(),
            visible: Some(ws(3)),
            portrait: false,
            workspaces: vec![UiSwitcherWorkspace {
                workspace: ws(3),
                fullscreen: true,
                tiles: vec![
                    sample_tile(1, 0, 0, w, h, Some(0)),
                    sample_tile(2, 0, 0, w, h, Some(1)),
                    sample_tile(3, 0, 0, w, h, Some(2)),
                ],
                floating: Vec::new(),
                rank: Some(0),
            }],
        }],
    };
    let layout = CanvasLayout::build(&snapshot, 0.5);
    let r1 = layout
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(3),
            target: Some(SwitchWindowTarget::Slot(SlotId(1))),
        })
        .unwrap();
    let r2 = layout
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(3),
            target: Some(SwitchWindowTarget::Slot(SlotId(2))),
        })
        .unwrap();
    let r3 = layout
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(3),
            target: Some(SwitchWindowTarget::Slot(SlotId(3))),
        })
        .unwrap();
    assert!(r1.x + r1.w < r2.x, "stack chips never overlap");
    assert!(r2.x + r2.w < r3.x, "stack chips never overlap");
}

#[test]
fn multi_display_stacks_rows_with_labels_and_wraps_beyond_five_cards() {
    let make_ws = |n: u8| UiSwitcherWorkspace {
        workspace: ws(n),
        fullscreen: false,
        tiles: Vec::new(),
        floating: Vec::new(),
        rank: None,
    };
    let snapshot = UiSwitcherSnapshot {
        active: None,
        recent: Vec::new(),
        displays: vec![
            UiSwitcherDisplay {
                id: "d1".into(),
                visible: Some(ws(1)),
                portrait: false,
                workspaces: (1..=6).map(make_ws).collect(),
            },
            UiSwitcherDisplay {
                id: "d2".into(),
                visible: Some(ws(7)),
                portrait: true,
                workspaces: vec![make_ws(7)],
            },
        ],
    };

    let layout = CanvasLayout::build(&snapshot, 0.5);
    assert_eq!(layout.displays.len(), 2);
    assert_eq!(layout.displays[0].label_y, Some(0.0));
    assert!(layout.displays[1].label_y.unwrap() > layout.displays[0].cards[5].y);
    // 6th workspace wraps onto a second row below the first 5.
    assert!(layout.displays[0].cards[5].y > layout.displays[0].cards[0].y);
    assert_eq!(layout.displays[0].cards[5].x, 0.0);
    // Portrait display uses narrower card width.
    assert_eq!(layout.displays[1].cards[0].width, look::PORTRAIT_CARD_W);
}

#[test]
fn target_display_centers_panel_on_the_active_windows_display() {
    let snapshot = UiSwitcherSnapshot {
        active: Some(UiSwitcherWindow {
            workspace: ws(4),
            target: SwitchWindowTarget::Slot(SlotId(1)),
            bundle: None,
        }),
        recent: Vec::new(),
        displays: vec![
            UiSwitcherDisplay {
                id: "d1".into(),
                visible: Some(ws(1)),
                portrait: false,
                workspaces: Vec::new(),
            },
            UiSwitcherDisplay {
                id: "d2".into(),
                visible: Some(ws(4)),
                portrait: false,
                workspaces: Vec::new(),
            },
        ],
    };
    let mut sizes = HashMap::new();
    sizes.insert("d1".to_owned(), (10, (1440.0, 900.0)));
    sizes.insert("d2".to_owned(), (20, (2560.0, 1440.0)));

    let placement = target_display(&snapshot, &sizes);
    assert_eq!(placement.id.as_deref(), Some("d2"));
    assert_eq!(
        placement.target,
        rune::DisplayTarget::Native(rune::NativeDisplayId::MacOS(20))
    );
    assert_eq!(placement.top_margin, (1440.0 - PANEL_SIZE.1) / 2.0);
}
