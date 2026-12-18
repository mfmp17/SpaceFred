//! Playground & headless `--snap` scenes for the Desk Switcher: renders the real stage over a
//! dusk wallpaper with a dark editor and a bright white page, where a backdrop blur stands in for
//! Liquid Glass, so contrast, glass, concentric radii and corner badges, proportions, the selection
//! square, focus ring, float orbs and drag feedback can be verified visually in Dark and Light (the
//! `switcher-light*` scenes) via `scripts/snap-set.sh`.

use std::collections::HashMap;

use rune::{El, el, row};
use spaceman::{
    Rect, SlotId, WorkspaceId,
    app::{
        HUD_PORTRAIT_PREVIEW_RECT, HUD_PREVIEW_RECT, UiHudTile, UiSwitcherApp, UiSwitcherDisplay,
        UiSwitcherFloat, UiSwitcherSelection, UiSwitcherSnapshot, UiSwitcherState, UiSwitcherTile,
        UiSwitcherWindow, UiSwitcherWorkspace,
    },
    window_mru::SwitchWindowTarget,
};

use super::{
    backdrop::{mock_desktop, wallpaper},
    cards::{StageView, render_stage},
    drag::{DragSource, DragState},
    layout::DropTarget,
    look,
    pill::StageLayout,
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
    pill_icons: Icons,
    names: HashMap<String, String>,
    drag: Option<DragState>,
    /// Forces Dark (`true`) or Light (`false`) appearance, whatever the window's.
    dark: Option<bool>,
}

impl SwitcherPreview {
    /// The session's app row and the rest of the state, as the agent loop publishes them.
    fn new(snapshot: UiSwitcherSnapshot, selected: UiSwitcherSelection) -> Self {
        let snapshot = with_unvisited(snapshot);
        let state = UiSwitcherState {
            open: true,
            selected: Some(selected),
            current_only: false,
            in_desks: false,
            apps: apps_of(&snapshot, None),
            snapshot,
        };
        let mut catalog = apps::Catalog::default();
        let (icons, names) = catalog.icons_and_names(super::bundles(&state.snapshot));
        let pill_icons = catalog.large_icons(super::pill_bundles(&state));
        Self {
            state,
            icons,
            pill_icons,
            names,
            drag: None,
            dark: None,
        }
    }

    /// Holds a drag of `selection` over `target`: a desk or the float orbs.
    fn dragging(mut self, selection: UiSwitcherSelection, target: DropTarget) -> Self {
        let stage = StageLayout::build(&self.state, true);
        let rect = match target {
            DropTarget::Desk(workspace) => stage
                .canvas
                .cards
                .iter()
                .find(|card| card.workspace == workspace)
                .map(|card| card.screen),
            DropTarget::Float => stage.canvas.floats.as_ref().and_then(|floats| {
                floats
                    .pocket
                    .or_else(|| floats.orbs.first().map(|orb| orb.rect))
            }),
        };
        let point = rect.map_or((0.0, 0.0), |[x, y, w, h]| {
            let (cx, cy) = stage.canvas_origin;
            (cx + x + w * 0.62, cy - look::DOCK_LIFT + y + h * 0.58)
        });
        let bundle = self
            .state
            .apps
            .iter()
            .find(|app| app.windows.contains(&selection))
            .and_then(|app| app.bundle.clone());
        self.drag = Some(DragState::fixture(
            DragSource::of(&self.state, selection, bundle),
            point,
            Some(target),
        ));
        self
    }
}

/// Appends every tile and float the history has no place for, as the worker does.
fn with_unvisited(mut snapshot: UiSwitcherSnapshot) -> UiSwitcherSnapshot {
    for ws in snapshot
        .displays
        .iter()
        .flat_map(|display| &display.workspaces)
    {
        let tiles = ws.unvisited_tiles().map(|tile| {
            (
                SwitchWindowTarget::Slot(SlotId(tile.tile.key)),
                tile.window.unwrap_or_default(),
                tile.tile.bundle.clone(),
            )
        });
        let floats = ws
            .floating
            .iter()
            .filter(|float| float.rank.is_none())
            .map(|float| {
                (
                    SwitchWindowTarget::Window(float.window_id),
                    float.window_id,
                    float.bundle.clone(),
                )
            });
        for (target, window, bundle) in tiles.chain(floats) {
            snapshot.unvisited.push(UiSwitcherWindow {
                workspace: ws.workspace,
                target,
                bundle,
                window,
            });
        }
    }
    snapshot
}

/// The app row the session would show: windows grouped by app in order of their most recent
/// one, only `only`'s when the `D` filter is on.
fn apps_of(snapshot: &UiSwitcherSnapshot, only: Option<WorkspaceId>) -> Vec<UiSwitcherApp> {
    let mut apps: Vec<UiSwitcherApp> = Vec::new();
    let windows = snapshot.recent.iter().chain(&snapshot.unvisited);
    for window in windows.filter(|window| only.is_none_or(|ws| window.workspace == ws)) {
        let selection = UiSwitcherSelection {
            workspace: window.workspace,
            target: Some(window.target),
        };
        match apps
            .iter_mut()
            .find(|app| window.bundle.is_some() && app.bundle == window.bundle)
        {
            Some(app) => app.windows.push(selection),
            None => apps.push(UiSwitcherApp {
                bundle: window.bundle.clone(),
                windows: vec![selection],
            }),
        }
    }
    apps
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

fn slot(workspace: WorkspaceId, key: u64) -> UiSwitcherSelection {
    UiSwitcherSelection {
        workspace,
        target: Some(SwitchWindowTarget::Slot(SlotId(key))),
    }
}

fn floating(workspace: WorkspaceId, window_id: u32) -> UiSwitcherSelection {
    UiSwitcherSelection {
        workspace,
        target: Some(SwitchWindowTarget::Window(window_id)),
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
        window: u32::try_from(key).ok(),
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

fn recent_slot(workspace: WorkspaceId, key: u64, bundle: &str) -> UiSwitcherWindow {
    UiSwitcherWindow {
        workspace,
        target: SwitchWindowTarget::Slot(SlotId(key)),
        bundle: Some(bundle.to_owned()),
        window: u32::try_from(key).unwrap_or_default(),
    }
}

fn recent_float(workspace: WorkspaceId, window_id: u32, bundle: &str) -> UiSwitcherWindow {
    UiSwitcherWindow {
        workspace,
        target: SwitchWindowTarget::Window(window_id),
        bundle: Some(bundle.to_owned()),
        window: window_id,
    }
}

fn workspace(
    number: WorkspaceId,
    fullscreen: bool,
    tiles: Vec<UiSwitcherTile>,
    floating: Vec<UiSwitcherFloat>,
) -> UiSwitcherWorkspace {
    let rank = tiles
        .iter()
        .map(|tile| tile.rank)
        .chain(floating.iter().map(|float| float.rank))
        .flatten()
        .min();
    let front_tile = fullscreen
        .then(|| tiles.first().map(|tile| tile.tile.key))
        .flatten();
    UiSwitcherWorkspace {
        workspace: number,
        fullscreen,
        front_tile,
        tiles,
        floating,
        rank,
    }
}

fn one_display(workspaces: Vec<UiSwitcherWorkspace>) -> Vec<UiSwitcherDisplay> {
    vec![UiSwitcherDisplay {
        id: "main".to_owned(),
        visible: Some(ws(1)),
        portrait: false,
        order: Vec::new(),
        workspaces,
    }]
}

/// Single display, four workspaces: Main split (active), Columns (Mail selected), a Fullscreen
/// deck of three windows, and a single Calendar tile.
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
        focused_visible_workspace: Some(recent[0].workspace),
        recent,
        unvisited: Vec::new(),
        displays: one_display(vec![
            workspace(
                ws(1),
                false,
                vec![
                    tile(101, TERMINAL, (0, 0, 860, h), Some(0), true),
                    tile(102, SAFARI, (860, 0, w - 860, h / 2), Some(2), false),
                    tile(103, NOTES, (860, h / 2, w - 860, h / 2), Some(6), false),
                ],
                Vec::new(),
            ),
            workspace(
                ws(2),
                false,
                vec![
                    tile(201, MESSAGES, (0, 0, w / 2, h), Some(4), false),
                    tile(202, MAIL, (w / 2, 0, w / 2, h), Some(1), false),
                ],
                Vec::new(),
            ),
            workspace(
                ws(3),
                true,
                vec![
                    tile(301, FINDER, (0, 0, w, h), Some(3), false),
                    tile(302, MUSIC, (0, 0, w, h), Some(5), false),
                    tile(303, PREVIEW, (0, 0, w, h), Some(7), false),
                ],
                Vec::new(),
            ),
            workspace(
                ws(4),
                false,
                vec![tile(401, CALENDAR, (0, 0, w, h), Some(8), false)],
                Vec::new(),
            ),
        ]),
    };
    SwitcherPreview::new(snapshot, slot(ws(2), 202))
}

/// Two displays side by side: landscape (workspaces 1, 2, 3) and portrait (4, 5, named A), the
/// ring on a tile of named workspace A.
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
        focused_visible_workspace: Some(recent[0].workspace),
        recent,
        unvisited: Vec::new(),
        displays: vec![
            UiSwitcherDisplay {
                id: "display-1".to_owned(),
                visible: Some(ws(1)),
                portrait: false,
                order: Vec::new(),
                workspaces: vec![
                    workspace(
                        ws(1),
                        false,
                        vec![
                            tile(101, TERMINAL, (0, 0, 860, h), Some(0), true),
                            tile(102, PREVIEW, (860, 0, w - 860, h), None, false),
                        ],
                        Vec::new(),
                    ),
                    workspace(
                        ws(2),
                        false,
                        vec![
                            tile(201, MAIL, (0, 0, w / 2, h), Some(3), false),
                            tile(202, MESSAGES, (w / 2, 0, w / 2, h), None, false),
                        ],
                        Vec::new(),
                    ),
                    workspace(
                        ws(3),
                        true,
                        vec![tile(301, FINDER, (0, 0, w, h), Some(5), false)],
                        Vec::new(),
                    ),
                ],
            },
            UiSwitcherDisplay {
                id: "display-2".to_owned(),
                visible: Some(ws(4)),
                portrait: true,
                order: Vec::new(),
                workspaces: vec![
                    workspace(
                        ws(4),
                        false,
                        vec![
                            tile(401, NOTES, (0, 0, pw, ph / 2), Some(2), false),
                            tile(402, MESSAGES, (0, ph / 2, pw, ph / 2), None, false),
                        ],
                        Vec::new(),
                    ),
                    workspace(
                        ws(5),
                        false,
                        vec![tile(501, CALENDAR, (0, 0, pw, ph), Some(6), false)],
                        Vec::new(),
                    ),
                    workspace(
                        ws_a,
                        false,
                        vec![
                            tile(601, SAFARI, (0, 0, pw, ph / 2), Some(1), false),
                            tile(602, MUSIC, (0, ph / 2, pw, ph / 2), Some(4), false),
                        ],
                        Vec::new(),
                    ),
                ],
            },
        ],
    };
    SwitcherPreview::new(snapshot, slot(ws_a, 601))
}

/// Floating and Scratchpad windows from two desks, one orb each past the desks, an empty
/// workspace, and the ring on a float orb.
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
        focused_visible_workspace: Some(recent[0].workspace),
        recent,
        unvisited: Vec::new(),
        displays: one_display(vec![
            workspace(
                ws(1),
                false,
                vec![
                    tile(101, TERMINAL, (0, 0, w / 2, h), Some(0), true),
                    tile(102, PREVIEW, (w / 2, 0, w / 2, h), None, false),
                ],
                vec![float_win(901, CALCULATOR, Some(1), false)],
            ),
            workspace(
                ws(2),
                false,
                vec![tile(201, SAFARI, (0, 0, w, h), Some(3), false)],
                vec![
                    float_win(902, NOTES, Some(2), false),
                    float_win(903, SETTINGS, Some(4), false),
                    float_win(904, MUSIC, Some(5), false),
                ],
            ),
            workspace(
                ws(3),
                false,
                vec![
                    tile(301, MAIL, (0, 0, w / 2, h), Some(6), false),
                    tile(302, MESSAGES, (w / 2, 0, w / 2, h), None, false),
                ],
                Vec::new(),
            ),
            workspace(ws(4), false, Vec::new(), Vec::new()),
        ]),
    };
    SwitcherPreview::new(snapshot, floating(ws(1), 901))
}

/// `basic_preview` with `D` on: only workspace 1's apps in the row, the other desks dimmed.
fn current_only_preview() -> SwitcherPreview {
    let mut preview = basic_preview();
    preview.state.current_only = true;
    preview.state.apps = apps_of(&preview.state.snapshot, Some(ws(1)));
    preview.state.selected = Some(slot(ws(1), 102));
    preview
}

/// Terminal lives on three desks: `\\`` picked its second window, so its second pip is lit,
/// the ring sits on workspace 2's Terminal and the other two glow.
fn multi_window_preview() -> SwitcherPreview {
    let (w, h) = (HUD_PREVIEW_RECT.width, HUD_PREVIEW_RECT.height);
    let recent = vec![
        recent_slot(ws(1), 101, TERMINAL),
        recent_slot(ws(1), 102, SAFARI),
        recent_slot(ws(2), 201, TERMINAL),
        recent_slot(ws(2), 202, MAIL),
        recent_slot(ws(1), 103, TERMINAL),
        recent_slot(ws(3), 301, NOTES),
        recent_float(ws(3), 901, CALCULATOR),
        recent_slot(ws(4), 401, MESSAGES),
    ];
    let snapshot = UiSwitcherSnapshot {
        active: Some(recent[0].clone()),
        focused_visible_workspace: Some(recent[0].workspace),
        recent,
        unvisited: Vec::new(),
        displays: one_display(vec![
            workspace(
                ws(1),
                false,
                vec![
                    tile(101, TERMINAL, (0, 0, w / 2, h), Some(0), true),
                    tile(102, SAFARI, (w / 2, 0, w / 2, h / 2), Some(1), false),
                    tile(103, TERMINAL, (w / 2, h / 2, w / 2, h / 2), Some(4), false),
                ],
                Vec::new(),
            ),
            workspace(
                ws(2),
                false,
                vec![
                    tile(201, TERMINAL, (0, 0, 820, h), Some(2), false),
                    tile(202, MAIL, (820, 0, w - 820, h), Some(3), false),
                ],
                Vec::new(),
            ),
            workspace(
                ws(3),
                false,
                vec![tile(301, NOTES, (0, 0, w, h), Some(5), false)],
                vec![float_win(901, CALCULATOR, Some(6), false)],
            ),
            workspace(
                ws(4),
                false,
                vec![tile(401, MESSAGES, (0, 0, w, h), Some(7), false)],
                Vec::new(),
            ),
        ]),
    };
    SwitcherPreview::new(snapshot, slot(ws(2), 201))
}

/// `→` walked onto empty workspace 4: the desk row is awake, the selection square steps aside and
/// the name reads the workspace.
fn desks_preview() -> SwitcherPreview {
    let mut preview = floats_preview();
    preview.state.in_desks = true;
    preview.state.selected = Some(UiSwitcherSelection {
        workspace: ws(4),
        target: None,
    });
    preview
}

/// `preview` in Light appearance.
fn light(mut preview: SwitcherPreview) -> SwitcherPreview {
    preview.dark = Some(false);
    preview
}

/// Safari's tile dragged from workspace 1 over workspace 3's desk.
fn dragging_preview() -> SwitcherPreview {
    basic_preview().dragging(slot(ws(1), 102), DropTarget::Desk(ws(3)))
}

/// Messages' window dragged from workspace 4 onto the drop orb past the desks, to float.
fn dragging_float_preview() -> SwitcherPreview {
    multi_window_preview().dragging(slot(ws(4), 401), DropTarget::Float)
}

/// Full-window Playground stage: a dusk wallpaper with a dark editor and a bright white page
/// behind the centred stage, so the glass visibly blurs both and the seam between them.
/// `dark` is the window's appearance, unless the scene forces one.
pub fn stage(preview: &SwitcherPreview, hair: f32, dark: bool, reduce_motion: bool) -> El {
    let view = StageView {
        state: &preview.state,
        selected: preview.state.selected,
        shown: true,
        fresh: false,
        still: reduce_motion,
        icons: &preview.icons,
        pill_icons: &preview.pill_icons,
        names: &preview.names,
        hair,
        pal: look::Palette::new(preview.dark.unwrap_or(dark)),
        live: false,
        dock_hovered: false,
        drag: preview.drag.as_ref(),
        room: f32::INFINITY,
    };

    el().key("switcher-stage-root")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(wallpaper())
        .child(mock_desktop(hair))
        .child(
            row()
                .key("switcher-stage-center")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(render_stage(&view)),
        )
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
    ("switcher-multi-window", |ui| {
        scene(ui, multi_window_preview());
    }),
    ("switcher-desks", |ui| scene(ui, desks_preview())),
    ("switcher-dragging", |ui| scene(ui, dragging_preview())),
    ("switcher-dragging-float", |ui| {
        scene(ui, dragging_float_preview());
    }),
    ("switcher-light", |ui| scene(ui, light(basic_preview()))),
    ("switcher-light-floats", |ui| {
        scene(ui, light(floats_preview()))
    }),
    ("switcher-light-dragging", |ui| {
        scene(ui, light(dragging_preview()));
    }),
];
