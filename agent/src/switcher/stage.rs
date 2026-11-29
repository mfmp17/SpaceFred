//! Playground & headless `--snap` scenes for the Desk Switcher: renders the real switcher stage
//! over a mock desktop of light and dark windows so contrast, glass rim, concentric radii, layout
//! density and focus ring legibility can be verified visually via `scripts/snap-set.sh`.

use std::collections::HashMap;

use rune::{El, col, el, oklch, row};
use spaceman::{
    Rect, SlotId, WorkspaceId,
    app::{
        HUD_PORTRAIT_PREVIEW_RECT, HUD_PREVIEW_RECT, UiHudTile, UiSwitcherDisplay, UiSwitcherFloat,
        UiSwitcherSelection, UiSwitcherSnapshot, UiSwitcherState, UiSwitcherTile, UiSwitcherWindow,
        UiSwitcherWorkspace,
    },
    window_mru::SwitchWindowTarget,
};

use super::{
    cards::{StageView, render_stage},
    look,
};
use crate::{
    Pane, Ui, apps,
    hud::Icons,
    playground::{Scene as PlaygroundScene, reset_fixture},
};

const TERMINAL: &str = "com.apple.Terminal";
const SAFARI: &str = "com.apple.Safari";
const NOTES: &str = "com.apple.Notes";
const MAIL: &str = "com.apple.mail";
const MESSAGES: &str = "com.apple.MobileSMS";
const FINDER: &str = "com.apple.finder";
const MUSIC: &str = "com.apple.Music";
const PREVIEW: &str = "com.apple.Preview";
const CALENDAR: &str = "com.apple.iCal";
const CALCULATOR: &str = "com.apple.calculator";
const SETTINGS: &str = "com.apple.systempreferences";

/// One Playground / headless-snap preview of the Desk Switcher.
#[derive(Clone, Debug)]
pub struct SwitcherPreview {
    state: UiSwitcherState,
    icons: Icons,
    names: HashMap<String, String>,
}

impl SwitcherPreview {
    fn new(state: UiSwitcherState) -> Self {
        let mut catalog = apps::Catalog::default();
        let (icons, names) = catalog.icons_and_names(super::bundles(&state.snapshot));
        Self {
            state,
            icons,
            names,
        }
    }
}

fn ws(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap_or(WorkspaceId::ONE)
}

fn named(letter: char) -> WorkspaceId {
    WorkspaceId::named(letter).unwrap_or(WorkspaceId::ONE)
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn tile(
    key: u64,
    bundle: &str,
    frame: (i32, i32, i32, i32),
    rank: Option<usize>,
    active: bool,
) -> UiSwitcherTile {
    UiSwitcherTile {
        tile: UiHudTile {
            key,
            rect: rect(frame.0, frame.1, frame.2, frame.3),
            bundle: Some(bundle.to_owned()),
        },
        rank,
        active,
    }
}

fn float_win(window_id: u32, bundle: &str, rank: Option<usize>, active: bool) -> UiSwitcherFloat {
    UiSwitcherFloat {
        window_id,
        bundle: Some(bundle.to_owned()),
        rank,
        active,
    }
}

fn recent_slot(workspace: WorkspaceId, slot: u64, bundle: &str) -> UiSwitcherWindow {
    UiSwitcherWindow {
        workspace,
        target: SwitchWindowTarget::Slot(SlotId(slot)),
        bundle: Some(bundle.to_owned()),
    }
}

fn recent_float(workspace: WorkspaceId, window_id: u32, bundle: &str) -> UiSwitcherWindow {
    UiSwitcherWindow {
        workspace,
        target: SwitchWindowTarget::Window(window_id),
        bundle: Some(bundle.to_owned()),
    }
}

/// Single display, four workspaces: Main split (active), Columns (selected), Fullscreen deck of 3
/// windows, and single Calendar tile.
fn basic_preview() -> SwitcherPreview {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let recent = vec![
        recent_slot(ws(1), 101, TERMINAL),
        recent_slot(ws(2), 202, MAIL),
        recent_slot(ws(1), 102, SAFARI),
        recent_slot(ws(3), 301, FINDER),
        recent_slot(ws(2), 201, MESSAGES),
        recent_slot(ws(3), 302, MUSIC),
        recent_slot(ws(1), 103, NOTES),
        recent_slot(ws(3), 303, PREVIEW),
        recent_slot(ws(4), 401, CALENDAR),
    ];
    let snapshot = UiSwitcherSnapshot {
        active: Some(recent[0].clone()),
        recent,
        displays: vec![UiSwitcherDisplay {
            id: "main".to_owned(),
            visible: Some(ws(1)),
            portrait: false,
            workspaces: vec![
                UiSwitcherWorkspace {
                    workspace: ws(1),
                    fullscreen: false,
                    tiles: vec![
                        tile(101, TERMINAL, (0, 0, 860, h), Some(0), true),
                        tile(102, SAFARI, (860, 0, w - 860, h / 2), Some(2), false),
                        tile(103, NOTES, (860, h / 2, w - 860, h / 2), Some(6), false),
                    ],
                    floating: Vec::new(),
                    rank: Some(0),
                },
                UiSwitcherWorkspace {
                    workspace: ws(2),
                    fullscreen: false,
                    tiles: vec![
                        tile(201, MESSAGES, (0, 0, w / 2, h), Some(4), false),
                        tile(202, MAIL, (w / 2, 0, w / 2, h), Some(1), false),
                    ],
                    floating: Vec::new(),
                    rank: Some(1),
                },
                UiSwitcherWorkspace {
                    workspace: ws(3),
                    fullscreen: true,
                    tiles: vec![
                        tile(301, FINDER, (0, 0, w, h), Some(3), false),
                        tile(302, MUSIC, (0, 0, w, h), Some(5), false),
                        tile(303, PREVIEW, (0, 0, w, h), Some(7), false),
                    ],
                    floating: Vec::new(),
                    rank: Some(3),
                },
                UiSwitcherWorkspace {
                    workspace: ws(4),
                    fullscreen: false,
                    tiles: vec![tile(401, CALENDAR, (0, 0, w, h), Some(8), false)],
                    floating: Vec::new(),
                    rank: Some(8),
                },
            ],
        }],
    };
    SwitcherPreview::new(UiSwitcherState {
        open: true,
        selected: Some(UiSwitcherSelection {
            workspace: ws(2),
            target: Some(SwitchWindowTarget::Slot(SlotId(202))),
        }),
        current_only: false,
        snapshot,
    })
}

/// Two displays: landscape primary (workspaces 1, 2, 3) and portrait secondary (4, 5, named A),
/// with focus ring selecting a tile on named workspace A.
fn multi_display_preview() -> SwitcherPreview {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let (pw, ph) = (
        HUD_PORTRAIT_PREVIEW_RECT.width,
        HUD_PORTRAIT_PREVIEW_RECT.height,
    );
    let ws_a = named('A');
    let recent = vec![
        recent_slot(ws(1), 101, TERMINAL),
        recent_slot(ws_a, 601, SAFARI),
        recent_slot(ws(4), 401, NOTES),
        recent_slot(ws(2), 201, MAIL),
        recent_slot(ws_a, 602, MUSIC),
        recent_slot(ws(3), 301, FINDER),
        recent_slot(ws(5), 501, CALENDAR),
    ];
    let snapshot = UiSwitcherSnapshot {
        active: Some(recent[0].clone()),
        recent,
        displays: vec![
            UiSwitcherDisplay {
                id: "display-1".to_owned(),
                visible: Some(ws(1)),
                portrait: false,
                workspaces: vec![
                    UiSwitcherWorkspace {
                        workspace: ws(1),
                        fullscreen: false,
                        tiles: vec![
                            tile(101, TERMINAL, (0, 0, 860, h), Some(0), true),
                            tile(102, PREVIEW, (860, 0, w - 860, h), None, false),
                        ],
                        floating: Vec::new(),
                        rank: Some(0),
                    },
                    UiSwitcherWorkspace {
                        workspace: ws(2),
                        fullscreen: false,
                        tiles: vec![
                            tile(201, MAIL, (0, 0, w / 2, h), Some(3), false),
                            tile(202, MESSAGES, (w / 2, 0, w / 2, h), None, false),
                        ],
                        floating: Vec::new(),
                        rank: Some(3),
                    },
                    UiSwitcherWorkspace {
                        workspace: ws(3),
                        fullscreen: true,
                        tiles: vec![tile(301, FINDER, (0, 0, w, h), Some(5), false)],
                        floating: Vec::new(),
                        rank: Some(5),
                    },
                ],
            },
            UiSwitcherDisplay {
                id: "display-2".to_owned(),
                visible: Some(ws(4)),
                portrait: true,
                workspaces: vec![
                    UiSwitcherWorkspace {
                        workspace: ws(4),
                        fullscreen: false,
                        tiles: vec![
                            tile(401, NOTES, (0, 0, pw, ph / 2), Some(2), false),
                            tile(402, MESSAGES, (0, ph / 2, pw, ph / 2), None, false),
                        ],
                        floating: Vec::new(),
                        rank: Some(2),
                    },
                    UiSwitcherWorkspace {
                        workspace: ws(5),
                        fullscreen: false,
                        tiles: vec![tile(501, CALENDAR, (0, 0, pw, ph), Some(6), false)],
                        floating: Vec::new(),
                        rank: Some(6),
                    },
                    UiSwitcherWorkspace {
                        workspace: ws_a,
                        fullscreen: false,
                        tiles: vec![
                            tile(601, SAFARI, (0, 0, pw, ph / 2), Some(1), false),
                            tile(602, MUSIC, (0, ph / 2, pw, ph / 2), Some(4), false),
                        ],
                        floating: Vec::new(),
                        rank: Some(1),
                    },
                ],
            },
        ],
    };
    SwitcherPreview::new(UiSwitcherState {
        open: true,
        selected: Some(UiSwitcherSelection {
            workspace: ws_a,
            target: Some(SwitchWindowTarget::Slot(SlotId(601))),
        }),
        current_only: false,
        snapshot,
    })
}

/// Workspaces with floating & Scratchpad window chips nestled under their cards, plus an empty
/// workspace: selection ring sits cleanly on a floating chip.
fn floats_preview() -> SwitcherPreview {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let recent = vec![
        recent_slot(ws(1), 101, TERMINAL),
        recent_float(ws(1), 901, CALCULATOR),
        recent_float(ws(2), 902, NOTES),
        recent_slot(ws(2), 201, SAFARI),
        recent_float(ws(2), 903, SETTINGS),
        recent_float(ws(2), 904, MUSIC),
        recent_slot(ws(3), 301, MAIL),
    ];
    let snapshot = UiSwitcherSnapshot {
        active: Some(recent[0].clone()),
        recent,
        displays: vec![UiSwitcherDisplay {
            id: "main".to_owned(),
            visible: Some(ws(1)),
            portrait: false,
            workspaces: vec![
                UiSwitcherWorkspace {
                    workspace: ws(1),
                    fullscreen: false,
                    tiles: vec![
                        tile(101, TERMINAL, (0, 0, w / 2, h), Some(0), true),
                        tile(102, PREVIEW, (w / 2, 0, w / 2, h), None, false),
                    ],
                    floating: vec![float_win(901, CALCULATOR, Some(1), false)],
                    rank: Some(0),
                },
                UiSwitcherWorkspace {
                    workspace: ws(2),
                    fullscreen: false,
                    tiles: vec![tile(201, SAFARI, (0, 0, w, h), Some(3), false)],
                    floating: vec![
                        float_win(902, NOTES, Some(2), false),
                        float_win(903, SETTINGS, Some(4), false),
                        float_win(904, MUSIC, Some(5), false),
                    ],
                    rank: Some(2),
                },
                UiSwitcherWorkspace {
                    workspace: ws(3),
                    fullscreen: false,
                    tiles: vec![
                        tile(301, MAIL, (0, 0, w / 2, h), Some(6), false),
                        tile(302, MESSAGES, (w / 2, 0, w / 2, h), None, false),
                    ],
                    floating: Vec::new(),
                    rank: Some(6),
                },
                UiSwitcherWorkspace {
                    workspace: ws(4),
                    fullscreen: false,
                    tiles: Vec::new(),
                    floating: Vec::new(),
                    rank: None,
                },
            ],
        }],
    };
    SwitcherPreview::new(UiSwitcherState {
        open: true,
        selected: Some(UiSwitcherSelection {
            workspace: ws(1),
            target: Some(SwitchWindowTarget::Window(901)),
        }),
        current_only: false,
        snapshot,
    })
}

/// Same desktop as `basic_preview`, with backtick `current_only` filter active so other
/// workspaces dim quietly and the filter pill shows in the header.
fn current_only_preview() -> SwitcherPreview {
    let mut preview = basic_preview();
    preview.state.current_only = true;
    preview.state.selected = Some(UiSwitcherSelection {
        workspace: ws(1),
        target: Some(SwitchWindowTarget::Slot(SlotId(102))),
    });
    preview
}

/// Full-window Playground stage: mock desktop with dark & light windows behind the centered
/// obsidian glass Desk Switcher stage.
pub fn stage(preview: &SwitcherPreview, hair: f32, reduce_motion: bool) -> El {
    let backdrop = el()
        .key("switcher-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(oklch(0.24, 0.05, 275.0))
        .gradient(oklch(0.30, 0.07, 255.0), oklch(0.17, 0.05, 300.0))
        .child(mock_desktop(hair));

    let view = StageView {
        state: &preview.state,
        selected: preview.state.selected,
        shown: true,
        fresh: false,
        still: reduce_motion,
        icons: &preview.icons,
        names: &preview.names,
        hair,
        live: false,
    };

    el().key("switcher-stage-root")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(backdrop)
        .child(
            row()
                .key("switcher-stage-center")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(render_stage(&view)),
        )
}

/// Two mock windows (one dark, one bright white) behind the switcher so glass rim and shadows are
/// tested against both contrast extremes.
fn mock_desktop(hair: f32) -> El {
    let window = |key: &str, light: bool| {
        let (fill, bar, ink, rim) = if light {
            (
                oklch(0.97, 0.0, 0.0),
                oklch(0.92, 0.004, 262.0),
                oklch(0.26, 0.01, 262.0),
                look::black(0.18),
            )
        } else {
            (
                oklch(0.19, 0.008, 262.0),
                oklch(0.24, 0.008, 262.0),
                oklch(0.88, 0.01, 262.0),
                look::white(0.12),
            )
        };
        let lights = [
            oklch(0.68, 0.19, 25.0),
            oklch(0.82, 0.16, 85.0),
            oklch(0.75, 0.19, 145.0),
        ];
        let title_bar = row()
            .key(format!("{key}-bar"))
            .h(32.0)
            .px(12.0)
            .gap(7.0)
            .center_y()
            .fill(bar)
            .children(lights.into_iter().enumerate().map(|(i, color)| {
                el().key(format!("{key}-l{i}"))
                    .size(10.0, 10.0)
                    .radius(5.0)
                    .fill(color)
            }));
        let lines = (0..18).map(|i| {
            let pct = 0.88 - 0.12 * ((i * 5) % 4) as f32;
            el().key(format!("{key}-line-{i}"))
                .h(7.0)
                .w(pct * 320.0)
                .radius(2.0)
                .fill(ink.alpha(if i % 5 == 0 { 0.8 } else { 0.42 }))
        });
        col()
            .key(key)
            .grow(1.0)
            .h_full()
            .radius(12.0)
            .clip_rounded(12.0)
            .fill(fill)
            .border(hair, rim)
            .a11y_hidden()
            .child(title_bar)
            .child(
                col()
                    .key(format!("{key}-body"))
                    .padding(20.0)
                    .gap(12.0)
                    .children(lines),
            )
    };

    row()
        .key("switcher-mock-desktop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .padding(14.0)
        .gap(12.0)
        .child(window("mock-dark", false))
        .child(window("mock-light", true))
}

fn scene(ui: &mut Ui, preview: SwitcherPreview) {
    reset_fixture(ui, Pane::Labs);
    ui.switcher_preview = Some(preview);
}

pub(crate) const SCENES: &[PlaygroundScene] = &[
    ("switcher-basic", |ui| scene(ui, basic_preview())),
    ("switcher-multi-display", |ui| {
        scene(ui, multi_display_preview());
    }),
    ("switcher-floats", |ui| scene(ui, floats_preview())),
    ("switcher-current-only", |ui| {
        scene(ui, current_only_preview());
    }),
];
