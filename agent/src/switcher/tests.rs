use std::collections::HashMap;

use spaceman::{
    Rect, SlotId, WorkspaceId,
    app::{
        HUD_PREVIEW_RECT, UiHudTile, UiSwitcherApp, UiSwitcherDisplay, UiSwitcherFloat,
        UiSwitcherSelection, UiSwitcherSnapshot, UiSwitcherState, UiSwitcherTile, UiSwitcherWindow,
        UiSwitcherWorkspace,
    },
    window_mru::SwitchWindowTarget,
};

use super::{
    PANEL_SIZE,
    drag::{DragSource, DragState},
    layout::{CanvasLayout, CardContent, DropTarget, PORTRAIT_W},
    look,
    pill::{PillLayout, StageLayout},
    target_display, tiles,
};

fn ws(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap()
}

fn sample_tile(key: u64, x: i32, y: i32, width: i32, height: i32) -> UiSwitcherTile {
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
        window: u32::try_from(key).ok(),
        rank: None,
        active: false,
    }
}

fn float(window_id: u32) -> UiSwitcherFloat {
    UiSwitcherFloat {
        window_id,
        bundle: Some("com.apple.calculator".into()),
        rank: None,
        active: false,
    }
}

fn desk(
    number: u8,
    tiles: Vec<UiSwitcherTile>,
    floating: Vec<UiSwitcherFloat>,
) -> UiSwitcherWorkspace {
    UiSwitcherWorkspace {
        workspace: ws(number),
        fullscreen: false,
        front_tile: None,
        tiles,
        floating,
        rank: None,
    }
}

fn display(id: &str, portrait: bool, workspaces: Vec<UiSwitcherWorkspace>) -> UiSwitcherDisplay {
    UiSwitcherDisplay {
        id: id.into(),
        visible: workspaces.first().map(|ws| ws.workspace),
        portrait,
        order: Vec::new(),
        workspaces,
    }
}

fn snapshot(displays: Vec<UiSwitcherDisplay>) -> UiSwitcherSnapshot {
    UiSwitcherSnapshot {
        displays,
        ..UiSwitcherSnapshot::default()
    }
}

fn halves() -> Vec<UiSwitcherTile> {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    vec![
        sample_tile(10, 0, 0, w / 2, h),
        sample_tile(20, w / 2, 0, w / 2, h),
    ]
}

fn build(displays: Vec<UiSwitcherDisplay>) -> CanvasLayout {
    CanvasLayout::build(&snapshot(displays), false)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn tiles_sit_straight_on_the_glass_concentric_with_their_desk_under_a_concentric_badge() {
    let layout = build(vec![display(
        "d1",
        false,
        vec![
            desk(1, halves(), Vec::new()),
            desk(2, Vec::new(), Vec::new()),
        ],
    )]);
    let card = &layout.cards[0];
    let [sx, sy, sw, sh] = card.screen;
    assert_eq!((sw, sh), (look::LANDSCAPE_W, look::SCREEN_H));
    let CardContent::Split(tiles) = &card.content else {
        panic!("expected split content");
    };
    let [ax, ay, aw, ah] = tiles[0].rect;
    let [bx, by, bw, bh] = tiles[1].rect;
    // Every outer edge sits exactly the inset in, so 15 + 7 lands on the desk's 22 pt arc.
    assert!(close(ax, sx + look::DESK_INSET) && close(ay, sy + look::DESK_INSET));
    assert!(close(ay + ah, sy + sh - look::DESK_INSET));
    assert!(close(bx + bw, sx + sw - look::DESK_INSET));
    assert!(close(by, ay) && close(bh, ah));
    assert!(
        close(bx - (ax + aw), look::TILE_GAP),
        "neighbours one gap apart"
    );
    assert_eq!(tiles[1].window, Some(20), "tiles keep their window number");

    let ring = |workspace, target| {
        layout
            .focus_ring_for(UiSwitcherSelection { workspace, target })
            .unwrap()
    };
    let slot = ring(ws(1), Some(SwitchWindowTarget::Slot(SlotId(20))));
    assert_eq!(slot.radius, look::TILE_RADIUS);
    let whole = ring(ws(2), None);
    assert_eq!((whole.radius, whole.h), (look::DESK_RADIUS, look::SCREEN_H));

    // The badge circle is centred on the corner arcs' shared centre, (22, 22) into the desk.
    let (bx, by) = card.badge_origin();
    let centre = (bx + look::BADGE_R, by + look::BADGE_R);
    assert_eq!(centre, (sx + look::DESK_RADIUS, sy + look::DESK_RADIUS));
    assert_eq!(centre, (ax + look::TILE_RADIUS, ay + look::TILE_RADIUS));
    assert_eq!((bx - sx, by - sy), (12.0, 12.0));
    assert_eq!(layout.height, look::SCREEN_H, "no header row");
}

#[test]
fn a_tile_icon_steps_out_from_under_the_corner_badge_on_a_narrow_portrait_desk() {
    let (w, h) = (
        spaceman::app::HUD_PORTRAIT_PREVIEW_RECT.width,
        spaceman::app::HUD_PORTRAIT_PREVIEW_RECT.height,
    );
    let stacked = vec![
        sample_tile(10, 0, 0, w, h / 2),
        sample_tile(20, 0, h / 2, w, h / 2),
    ];
    let wide = build(vec![display(
        "d1",
        false,
        vec![desk(1, halves(), Vec::new())],
    )]);
    let narrow = build(vec![display(
        "d2",
        true,
        vec![desk(4, stacked, Vec::new())],
    )]);
    let clear = |layout: &CanvasLayout| {
        let card = &layout.cards[0];
        let CardContent::Split(tiles) = &card.content else {
            panic!("expected split content");
        };
        let [tx, ty, ..] = tiles[0].rect;
        let [ix, iy, size] = tiles::icon_spot(tiles[0].rect, 19.0, card);
        let (bx, by) = card.badge_origin();
        let apart = tx + ix >= bx + look::BADGE_D
            || ty + iy >= by + look::BADGE_D
            || tx + ix + size <= bx
            || ty + iy + size <= by;
        (apart, size)
    };
    assert!(
        clear(&wide).0,
        "a roomy tile keeps its icon centred, clear of the badge"
    );
    let (apart, size) = clear(&narrow);
    assert!(apart, "a portrait tile's icon steps clear of the badge");
    assert!(size >= 12.0, "and stays legible");
}

#[test]
fn one_float_is_one_orb_a_breath_past_the_desks_centred_on_the_row() {
    let layout = build(vec![display(
        "d1",
        false,
        vec![
            desk(1, halves(), vec![float(99)]),
            desk(2, Vec::new(), Vec::new()),
        ],
    )]);
    let floats = layout.floats.as_ref().expect("a float opens the orbs");
    assert!(!floats.is_pocket());
    assert_eq!(floats.more, None);
    let last = &layout.cards[1];
    let [ox, oy, ow, oh] = floats.orbs[0].rect;
    assert_eq!((ow, oh), (look::ORB_SIZE, look::ORB_SIZE));
    assert!(close(
        ox,
        last.screen[0] + last.screen[2] + look::FLOAT_BREATH
    ));
    assert!(
        close(oy + oh / 2.0, look::SCREEN_H / 2.0),
        "level with the desks"
    );
    let ring = layout
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(1),
            target: Some(SwitchWindowTarget::Window(99)),
        })
        .expect("float 99 ring");
    assert_eq!(ring.radius, look::ORB_RADIUS);
    assert_eq!(ring.radius, look::DESK_RADIUS);
    assert_eq!(floats.orbs[0].workspace, ws(1));
    assert!(close(layout.width, ox + ow));
    assert_eq!(layout.pocket_w, 0.0);
}

#[test]
fn three_floats_keep_one_row_four_wrap_into_two_and_a_crowd_ends_in_plus_n() {
    let with = |count: u32| {
        build(vec![display(
            "d1",
            false,
            vec![
                desk(1, halves(), vec![float(1)]),
                desk(2, Vec::new(), (2..=count).map(float).collect()),
            ],
        )])
    };
    let rows = |layout: &CanvasLayout| {
        let floats = layout.floats.as_ref().unwrap();
        floats
            .orbs
            .iter()
            .map(|orb| orb.rect[1] as i32)
            .chain(floats.more.map(|(rect, _)| rect[1] as i32))
            .collect::<std::collections::BTreeSet<i32>>()
            .len()
    };
    assert_eq!(rows(&with(3)), 1);
    let four = with(4);
    assert_eq!(rows(&four), 2);
    let orbs = &four.floats.as_ref().unwrap().orbs;
    assert_eq!(orbs[2].workspace, ws(2));
    let top = orbs[0].rect[1];
    let bottom = orbs[3].rect[1] + look::ORB_SIZE;
    assert!(close(bottom - top, 2.0 * look::ORB_SIZE + look::ORB_GAP));
    assert!(
        top >= 0.0 && bottom <= look::SCREEN_H,
        "no taller than a desk"
    );
    assert!(close(
        orbs[1].rect[0] - orbs[0].rect[0],
        look::ORB_SIZE + look::ORB_GAP
    ));

    let crowd = with(14);
    let floats = crowd.floats.as_ref().unwrap();
    let capacity = 2 * look::ORB_MAX_COLS;
    assert_eq!(floats.orbs.len(), capacity - 1);
    let (more, hidden) = floats.more.expect("a +N orb");
    assert_eq!(hidden, 14 - (capacity - 1));
    assert_eq!(rows(&crowd), 2);
    // A float behind the +N still has somewhere to ring.
    let ring = crowd
        .focus_ring_for(UiSwitcherSelection {
            workspace: ws(2),
            target: Some(SwitchWindowTarget::Window(14)),
        })
        .unwrap();
    assert_eq!([ring.x, ring.y, ring.w, ring.h], more);
}

#[test]
fn a_drag_opens_an_empty_drop_orb_that_only_widens_the_row() {
    let displays = vec![display(
        "d1",
        false,
        vec![
            desk(1, halves(), Vec::new()),
            desk(2, Vec::new(), Vec::new()),
        ],
    )];
    let rest = build(displays.clone());
    assert_eq!(rest.floats, None, "no floats, no orbs");
    let dragging = CanvasLayout::build(&snapshot(displays), true);
    let floats = dragging.floats.as_ref().expect("the drop orb opens");
    let [x, y, w, h] = floats.pocket.expect("a drop orb");
    assert_eq!((w, h), (look::ORB_SIZE, look::ORB_SIZE));
    assert!(close(y + h / 2.0, look::SCREEN_H / 2.0));
    assert_eq!(dragging.cards, rest.cards, "the desks never move");
    assert!(close(dragging.width - dragging.pocket_w, rest.width));
    assert!(close(
        dragging.pocket_w,
        look::FLOAT_BREATH + look::ORB_SIZE
    ));
    assert_eq!(
        dragging.drop_at(x + w / 2.0, y + h / 2.0),
        Some(DropTarget::Float)
    );
}

#[test]
fn fullscreen_deck_gives_every_stacked_window_a_distinct_ring_target() {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let mut deck = desk(
        3,
        vec![
            sample_tile(1, 0, 0, w, h),
            sample_tile(2, 0, 0, w, h),
            sample_tile(3, 0, 0, w, h),
        ],
        Vec::new(),
    );
    deck.fullscreen = true;
    deck.front_tile = Some(2);
    let layout = build(vec![display("d1", false, vec![deck])]);
    match &layout.cards[0].content {
        super::layout::CardContent::FullscreenDeck {
            front_slot, chips, ..
        } => {
            assert_eq!(*front_slot, Some(2));
            assert_eq!(
                chips.iter().map(|chip| chip.slot).collect::<Vec<_>>(),
                vec![1, 2, 3]
            );
        }
        other => panic!("expected FullscreenDeck, got {other:?}"),
    }
    let ring = |slot| {
        layout
            .focus_ring_for(UiSwitcherSelection {
                workspace: ws(3),
                target: Some(SwitchWindowTarget::Slot(SlotId(slot))),
            })
            .unwrap()
    };
    let (r1, r2, r3) = (ring(1), ring(2), ring(3));
    assert!(r1.x + r1.w < r2.x, "stack chips never overlap");
    assert!(r2.x + r2.w < r3.x, "stack chips never overlap");
    assert!(close(r1.y + r1.h, look::SCREEN_H - look::DESK_INSET));
}

#[test]
fn two_displays_sit_side_by_side_a_wider_gap_apart_and_portrait_desks_are_narrow() {
    let landscape = display(
        "d1",
        false,
        (1..=3).map(|n| desk(n, Vec::new(), Vec::new())).collect(),
    );
    let portrait = display(
        "d2",
        true,
        (4..=5).map(|n| desk(n, Vec::new(), Vec::new())).collect(),
    );
    let layout = build(vec![landscape, portrait]);
    let cards = &layout.cards;
    assert_eq!(cards.len(), 5);
    assert_eq!(cards[3].screen[1], 0.0, "side by side");
    let gap = cards[3].screen[0] - (cards[2].screen[0] + look::LANDSCAPE_W);
    assert_eq!(gap, look::DISPLAY_GAP);
    assert_eq!(
        cards[1].screen[0] - (cards[0].screen[0] + look::LANDSCAPE_W),
        look::CARD_GAP
    );
    assert_eq!(cards[3].screen[2], PORTRAIT_W);
    assert_eq!(cards[3].screen[3], look::SCREEN_H);
}

#[test]
fn wide_displays_stack_and_rows_wrap_beyond_five_desks() {
    let first = display(
        "d1",
        false,
        (1..=6).map(|n| desk(n, Vec::new(), Vec::new())).collect(),
    );
    let second = display(
        "d2",
        false,
        (7..=9).map(|n| desk(n, Vec::new(), Vec::new())).collect(),
    );
    let layout = build(vec![first, second]);
    let cards = &layout.cards;
    assert!(
        cards[5].screen[1] > cards[0].screen[1],
        "the sixth desk wraps"
    );
    assert_eq!(cards[5].screen[0], 0.0);
    assert_eq!(
        cards[6].screen[0], 0.0,
        "too wide to sit side by side: stacked"
    );
    assert!(cards[6].screen[1] > cards[5].screen[1]);
    assert!(layout.width <= look::DOCK_MAX_W);
}

#[test]
fn the_widest_row_with_a_full_set_of_orbs_fits_the_panel_with_its_shadows() {
    let first = display(
        "d1",
        false,
        vec![
            desk(1, halves(), (1..=20).map(float).collect()),
            desk(2, Vec::new(), Vec::new()),
            desk(3, Vec::new(), Vec::new()),
            desk(4, Vec::new(), Vec::new()),
            desk(5, Vec::new(), Vec::new()),
        ],
    );
    let layout = build(vec![first]);
    assert!(layout.width + 2.0 * super::SHADOW_REACH <= PANEL_SIZE.0);
}

#[test]
fn drops_aim_at_the_float_orbs_and_desks() {
    let layout = build(vec![display(
        "d1",
        false,
        vec![
            desk(1, halves(), vec![float(99)]),
            desk(2, Vec::new(), Vec::new()),
        ],
    )]);
    let one = &layout.cards[0];
    let two = &layout.cards[1];
    let centre = |[x, y, w, h]: [f32; 4]| (x + w / 2.0, y + h / 2.0);
    let (x, y) = centre(one.screen);
    assert_eq!(layout.drop_at(x, y), Some(DropTarget::Desk(ws(1))));
    let floats = layout.floats.as_ref().unwrap();
    let (x, y) = centre(floats.orbs[0].rect);
    assert_eq!(layout.drop_at(x, y), Some(DropTarget::Float));
    // Above or below a lone orb, the row's whole height still floats it.
    assert_eq!(layout.drop_at(x, 2.0), Some(DropTarget::Float));
    // The badge corner of a desk still lands on the desk.
    let (bx, by) = two.badge_origin();
    assert_eq!(layout.drop_at(bx, by), Some(DropTarget::Desk(ws(2))));
    assert_eq!(layout.drop_at(-40.0, -40.0), None);
}

#[test]
fn the_pill_matches_tahoe_cmd_tab_geometry_narrows_for_many_apps_and_centres_its_label() {
    let few = PillLayout::build(3);
    assert_eq!(few.icon, 128.0);
    assert_eq!(few.width, 24.0 + 3.0 * 128.0 + 2.0 * 6.0 + 24.0);
    assert_eq!(
        few.height, 176.0,
        "24 pt on all four sides, no bottom porch"
    );
    assert_eq!((few.radius(), few.select_radius()), (58.0, 33.28));
    // The selection square: the icon's rect inset 4 pt, so 120 pt, 28 pt from every edge.
    let [sx, sy, side, side_h] = few.square(0);
    assert_eq!((sx, sy, side, side_h), (28.0, 28.0, 120.0, 120.0));
    assert_eq!(few.height - (sy + side_h), 28.0);
    let [lx, ..] = few.square(1);
    assert_eq!(lx, 24.0 + 128.0 + 6.0 + 4.0);
    // The dots sit inside the square's bottom, clear of the icon's artwork.
    assert_eq!(few.pip_top() + look::PIP, 128.0 - 4.0 - 3.0);
    assert!(few.pip_top() >= few.icon * look::ICON_ART_BOTTOM);
    // The name's line ends 8 pt above the pill's bottom, inside its padding.
    assert_eq!(few.label_top(), 176.0 - 8.0 - 16.0);
    assert!(few.label_top() >= look::PILL_PAD + few.icon);
    let [x, w] = few.label(Some(1), 60.0);
    assert!(
        (x + w / 2.0 - (few.cell_x(1) + few.icon / 2.0)).abs() < 0.01,
        "centred under its icon"
    );
    let [x, w] = few.label(Some(0), 160.0);
    assert!(x >= look::PILL_PAD && x + w <= few.width - look::PILL_PAD + 0.01);
    let nine = PillLayout::build(9);
    assert_eq!(nine.icon, 128.0, "nine apps keep full size");
    assert!(
        PillLayout::build(10).icon < 128.0,
        "ten would pass 1,280 pt"
    );
    assert!(nine.width <= PANEL_SIZE.0);
    let many = PillLayout::build(40);
    assert!(many.width <= look::ROW_MAX_W + 2.0 * look::PILL_PAD + 0.01);
    assert!(many.icon < look::ICON);
    assert!((many.radius() / many.select_radius() - 58.0 / 33.28).abs() < 1e-4);
    let [px, pw, ..] = many.square(39);
    assert!(px + pw <= many.width - look::PILL_PAD + 0.01);
}

fn state() -> UiSwitcherState {
    let selection = |key: u64| UiSwitcherSelection {
        workspace: ws(1),
        target: Some(SwitchWindowTarget::Slot(SlotId(key))),
    };
    UiSwitcherState {
        open: true,
        selected: Some(selection(10)),
        current_only: false,
        in_desks: false,
        apps: vec![UiSwitcherApp {
            bundle: Some("com.example.app10".into()),
            windows: vec![selection(10), selection(20)],
        }],
        snapshot: UiSwitcherSnapshot {
            recent: vec![UiSwitcherWindow {
                workspace: ws(1),
                target: SwitchWindowTarget::Slot(SlotId(10)),
                bundle: Some("com.example.app10".into()),
                window: 10,
            }],
            ..snapshot(vec![display(
                "d1",
                false,
                vec![
                    desk(1, halves(), Vec::new()),
                    desk(2, Vec::new(), Vec::new()),
                ],
            )])
        },
    }
}

#[test]
fn the_desks_float_a_gap_below_the_pill_both_centred() {
    let stage = StageLayout::build(&state(), false);
    let [dx, dy, dw, dh] = stage.dock;
    assert_eq!(dy, stage.pill.height + look::PILL_GAP);
    assert_eq!(dh, look::SCREEN_H);
    assert!((stage.pill_x + stage.pill.width / 2.0 - (dx + dw / 2.0)).abs() < 0.01);
    assert!(stage.width <= PANEL_SIZE.0 && stage.height <= PANEL_SIZE.1);
    // Centred in the panel, the pill lands at its exact vertical centre, the desks below.
    let room = PANEL_SIZE.1 - 2.0 * super::SHADOW_REACH;
    let lift = stage.centring_lift(room);
    let top = (PANEL_SIZE.1 - (lift + stage.height)) / 2.0 + lift;
    assert!((top + stage.pill.height / 2.0 - PANEL_SIZE.1 / 2.0).abs() < 0.01);
    // Short of room, it rises only as far as keeps the desks inside.
    assert_eq!(stage.centring_lift(stage.height), 0.0);
    // A drag's drop orb grows the row rightward only: nothing on screen moves.
    let dragging = StageLayout::build(&state(), true);
    assert_eq!(dragging.canvas_origin, stage.canvas_origin);
    assert_eq!(
        (dragging.width, dragging.pill_x),
        (stage.width, stage.pill_x)
    );
    assert_eq!(dragging.dock[0], dx);
    assert!(dragging.dock[2] > dw);
}

#[test]
fn a_drop_says_where_it_lands_and_skips_what_changes_nothing() {
    let state = state();
    let tile = UiSwitcherSelection {
        workspace: ws(1),
        target: Some(SwitchWindowTarget::Slot(SlotId(20))),
    };
    let source = DragSource::of(&state, tile, None);
    let at = |target| DragState::fixture(source.clone(), (0.0, 0.0), target);
    assert_eq!(at(None).label(), "Drop on a workspace");
    assert_eq!(at(None).drop(), None);
    let home = at(Some(DropTarget::Desk(ws(1))));
    assert_eq!(home.label(), "Already on Workspace 1");
    assert_eq!(home.drop(), None, "its own desk changes nothing");
    let moved = at(Some(DropTarget::Desk(ws(2))));
    assert_eq!(moved.label(), "Move to Workspace 2");
    let drop = moved.drop().unwrap();
    assert_eq!((drop.to, drop.float), (ws(2), Some(false)));
    let floated = at(Some(DropTarget::Float));
    assert_eq!(floated.label(), "Float on Workspace 1");
    let drop = floated.drop().unwrap();
    assert_eq!(
        (drop.to, drop.float),
        (ws(1), Some(true)),
        "floats in place"
    );

    let chip = UiSwitcherSelection {
        workspace: ws(1),
        target: Some(SwitchWindowTarget::Window(99)),
    };
    let float = |target| DragState::fixture(DragSource::of(&state, chip, None), (0.0, 0.0), target);
    assert_eq!(float(Some(DropTarget::Float)).drop(), None);
    assert_eq!(float(Some(DropTarget::Float)).label(), "Already floating");
    assert_eq!(
        float(Some(DropTarget::Desk(ws(1)))).label(),
        "Tile on Workspace 1"
    );
}

#[test]
fn target_display_centers_panel_on_the_active_windows_display() {
    let snapshot = UiSwitcherSnapshot {
        active: Some(UiSwitcherWindow {
            workspace: ws(4),
            target: SwitchWindowTarget::Slot(SlotId(1)),
            bundle: None,
            window: 1,
        }),
        displays: vec![
            UiSwitcherDisplay {
                id: "d1".into(),
                visible: Some(ws(1)),
                portrait: false,
                order: Vec::new(),
                workspaces: Vec::new(),
            },
            UiSwitcherDisplay {
                id: "d2".into(),
                visible: Some(ws(4)),
                portrait: false,
                order: Vec::new(),
                workspaces: Vec::new(),
            },
        ],
        ..UiSwitcherSnapshot::default()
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

#[test]
fn per_display_workspaces_keep_unique_rune_keys_across_both_displays() {
    let p0 = |n| WorkspaceId::for_pool(0, n).unwrap();
    let p1 = |n| WorkspaceId::for_pool(1, n).unwrap();
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let mk_desk = |workspace: WorkspaceId, fullscreen: bool, tiles: Vec<UiSwitcherTile>| {
        let front_tile = fullscreen
            .then(|| tiles.first().map(|tile| tile.tile.key))
            .flatten();
        UiSwitcherWorkspace {
            workspace,
            fullscreen,
            front_tile,
            tiles,
            floating: Vec::new(),
            rank: None,
        }
    };
    let unresolved_tile = UiSwitcherTile {
        tile: UiHudTile {
            key: 1,
            rect: Rect {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
            bundle: Some("com.example.app".into()),
        },
        window: None,
        rank: None,
        active: false,
    };
    let stacked = vec![sample_tile(1, 0, 0, w, h), sample_tile(2, 0, 0, w, h)];
    let d1 = display(
        "d1",
        false,
        vec![
            mk_desk(p0(1), false, vec![unresolved_tile.clone()]),
            mk_desk(p0(2), false, Vec::new()),
            mk_desk(p0(3), true, stacked.clone()),
        ],
    );
    let mut stacked_d2 = stacked;
    stacked_d2[0].window = Some(201);
    stacked_d2[1].window = Some(202);
    let d2 = display(
        "d2",
        false,
        vec![
            mk_desk(p1(1), false, vec![unresolved_tile]),
            mk_desk(p1(2), false, Vec::new()),
            mk_desk(p1(3), true, stacked_d2),
        ],
    );
    let selected = UiSwitcherSelection {
        workspace: p1(1),
        target: Some(SwitchWindowTarget::Slot(SlotId(1))),
    };
    let st = UiSwitcherState {
        open: true,
        selected: Some(selected),
        current_only: false,
        in_desks: true,
        apps: Vec::new(),
        snapshot: snapshot(vec![d1, d2]),
    };
    let icons = crate::hud::Icons::default();
    let names: HashMap<String, String> = HashMap::new();
    // Stepping a Rune Runtime panics or collapses tracks if any sibling shares a key.
    let rt = rune::Runtime::new(
        (st, icons, names),
        |(st, icons, names), _| {
            let view = super::cards::StageView {
                state: st,
                selected: st.selected,
                shown: true,
                fresh: false,
                still: true,
                icons,
                pill_icons: icons,
                names,
                hair: 0.5,
                pal: look::Palette::new(true),
                live: false,
                dock_hovered: true,
                drag: None,
                room: PANEL_SIZE.1,
            };
            super::cards::render_stage(&view)
        },
        PANEL_SIZE,
        rune::Env::new(true, 2.0),
    );
    let mut run = rune::motion_gate::Run::new(rt, 120.0);
    run.step();
    let paths: std::collections::HashSet<&str> = run
        .rec
        .tracks
        .iter()
        .map(|track| track.path.as_str())
        .collect();
    assert_eq!(
        paths.len(),
        run.rec.tracks.len(),
        "every track path is unique"
    );
    for expected in [
        "desk-1",
        "desk-37",
        "desk-empty-2",
        "desk-empty-38",
        "desk-badge-1",
        "desk-badge-37",
        "tile-1-1",
        "tile-37-1",
        "fs-hero-3",
        "fs-hero-39",
    ] {
        assert!(
            paths.iter().any(|path| path.ends_with(expected)),
            "missing expected unique element key {expected} in {paths:?}"
        );
    }
}

#[test]
fn switcher_disconnect_cancels_session_and_forces_retarget_on_reopen_or_margin_change() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let open = Arc::new(AtomicBool::new(true));
    let actions = Arc::new(Mutex::new(Vec::new()));
    let sink_actions = Arc::clone(&actions);
    let mut overlay = super::SwitcherOverlay::new(
        Arc::clone(&open),
        Arc::new(move |action| sink_actions.lock().unwrap().push(action)),
    );
    overlay.shown = true;
    overlay.display = Some(77);
    overlay.applied_placement = Some((Some(77), 900.0_f32.to_bits()));

    // Same display + same margin skips redundant placement.
    assert!(!overlay.needs_placement_update(Some(77), 900.0));
    // Rotation/resolution change updates top_margin even when native_id is unchanged.
    assert!(overlay.needs_placement_update(Some(77), 140.0));

    // Display disconnects: hides state, clears open_flag + applied_placement, sends Cancel.
    overlay.handle_display_disconnected();
    assert!(!overlay.shown);
    assert_eq!(overlay.display, None);
    assert_eq!(overlay.applied_placement, None);
    assert!(!open.load(Ordering::Acquire));
    assert_eq!(
        *actions.lock().unwrap(),
        vec![super::SwitcherAction::Cancel]
    );

    // Reopening with Primary fallback (native_id = None, margin = 140.0) MUST retarget.
    assert!(overlay.needs_placement_update(None, 140.0));
}
