//! Headless `--snap` and Playground desktop compositions (`1280×800`) for Ghost Slots:
//! - `ghost-slots`: Workspace 3 with one live tiled Ghostty/Rust editor window already loaded on
//!   the left (`48.6%` width) beside three Rune ghost slots in a Dwindle split on the right
//!   (`Notes` `50×48%`, `Brave` `24×48%`, `Slack` `24×48%`), top macOS menu bar with Spaceman's
//!   workspace strip (`1  2  [3]  4`), and Spaceman's real bottom Workspace HUD capsule.
//! - `ghost-slots-single`: Workspace 2 (`[[workspaces]] launch = "com.tinyspeck.slackmacgap"`)
//!   right after pressing `⌥2` while Slack is cold-launching: one full-desk centered Rune ghost
//!   slot (`1  [2]  3  4`) with a calm `"Launching…"` presence.

use std::collections::{BTreeSet, HashMap};

use rune::{El, el};
use spaceman::{
    Rect, WorkspaceId,
    app::{UiHudDisplay, UiHudTile, UiHudWorkspace},
    config::{HudPosition, HudStyle},
};

use super::{
    GhostDisplay, GhostSlot, GhostStatus, Palette,
    backdrop::{MENU_BAR_H, live_editor_window, menu_bar, wallpaper},
    ghost_display_el,
};
use crate::{
    Pane, Ui, apps,
    controls::Paint,
    hud::{self, Icons},
    playground::reset_fixture,
};

const SCREEN: Rect = Rect {
    x: 0,
    y: 0,
    width: 1280,
    height: 800,
};
const OUTER_GAP: i32 = 12;
const INNER_GAP: i32 = 10;
const HUD_BOTTOM_INSET: f32 = 24.0;

const GHOSTTY: &str = "com.mitchellh.ghostty";
const NOTES: &str = "com.apple.Notes";
const BRAVE: &str = "com.brave.Browser";
const SLACK: &str = "com.tinyspeck.slackmacgap";
const SAFARI: &str = "com.apple.Safari";
const MESSAGES: &str = "com.apple.MobileSMS";
const MAIL: &str = "com.apple.mail";
const CALENDAR: &str = "com.apple.iCal";

/// Fixture state for the `ghost-slots` and `ghost-slots-single` desktop scenes.
#[derive(Clone, Debug)]
pub struct GhostPreview {
    display: GhostDisplay,
    live_window: Option<Rect>,
    active_workspace: u8,
    focused_menu_app: &'static str,
    menus: &'static [&'static str],
    hud_row: UiHudDisplay,
    slot_icons: Icons,
    hud_icons: Icons,
    names: HashMap<String, String>,
}

fn ws(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap_or(WorkspaceId::ONE)
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn hud_ws(number: u8, bundles: &[&str]) -> UiHudWorkspace {
    let count = bundles.len().max(1) as i32;
    let tiles = bundles
        .iter()
        .enumerate()
        .map(|(index, bundle)| UiHudTile {
            key: u64::from(number) * 100 + index as u64,
            rect: rect((index as i32) * 1500 / count, 0, 1500 / count, 1100),
            bundle: Some((*bundle).to_owned()),
        })
        .collect();
    UiHudWorkspace {
        workspace: ws(number),
        fullscreen: false,
        front_tile: None,
        tiles,
        floating: Vec::new(),
    }
}

impl GhostPreview {
    fn multi() -> Self {
        let top = MENU_BAR_H + OUTER_GAP;
        let usable_h = SCREEN.height - top - OUTER_GAP;
        let left_w = 622;
        let right_x = OUTER_GAP + left_w + INNER_GAP;
        let right_w = SCREEN.width - right_x - OUTER_GAP;
        let top_h = (usable_h - INNER_GAP) / 2;
        let bottom_y = top + top_h + INNER_GAP;
        let bottom_h = usable_h - top_h - INNER_GAP;
        let quarter_w = (right_w - INNER_GAP) / 2;

        let slots = vec![
            GhostSlot {
                key: 301,
                bundle_id: NOTES.to_owned(),
                frame: rect(right_x, top, right_w, top_h),
                status: GhostStatus::Launching,
            },
            GhostSlot {
                key: 302,
                bundle_id: BRAVE.to_owned(),
                frame: rect(right_x, bottom_y, quarter_w, bottom_h),
                status: GhostStatus::Launching,
            },
            GhostSlot {
                key: 303,
                bundle_id: SLACK.to_owned(),
                frame: rect(
                    right_x + quarter_w + INNER_GAP,
                    bottom_y,
                    quarter_w,
                    bottom_h,
                ),
                status: GhostStatus::Launching,
            },
        ];

        let hud_row = UiHudDisplay {
            id: "stage".to_owned(),
            visible: Some(ws(3)),
            from: None,
            workspaces: vec![
                hud_ws(1, &[GHOSTTY, SAFARI]),
                hud_ws(2, &[MESSAGES, MAIL]),
                hud_ws(3, &[GHOSTTY, NOTES, BRAVE, SLACK]),
                hud_ws(4, &[CALENDAR]),
            ],
            order: Vec::new(),
            portrait: false,
        };

        Self::build(
            GhostDisplay {
                display_id: "stage".to_owned(),
                screen: SCREEN,
                workspace: Some(ws(3)),
                slots,
            },
            Some(rect(OUTER_GAP, top, left_w, usable_h)),
            3,
            "Ghostty",
            &["Shell", "Edit", "View", "Window", "Help"],
            hud_row,
        )
    }

    fn single() -> Self {
        let top = MENU_BAR_H + OUTER_GAP;
        let usable_w = SCREEN.width - 2 * OUTER_GAP;
        let usable_h = SCREEN.height - top - OUTER_GAP;

        let slots = vec![GhostSlot {
            key: 201,
            bundle_id: SLACK.to_owned(),
            frame: rect(OUTER_GAP, top, usable_w, usable_h),
            status: GhostStatus::LaunchingWorkspace,
        }];

        let hud_row = UiHudDisplay {
            id: "stage".to_owned(),
            visible: Some(ws(2)),
            from: None,
            workspaces: vec![
                hud_ws(1, &[GHOSTTY, BRAVE]),
                hud_ws(2, &[SLACK]),
                hud_ws(3, &[NOTES, SAFARI]),
                hud_ws(4, &[CALENDAR]),
            ],
            order: Vec::new(),
            portrait: false,
        };

        Self::build(
            GhostDisplay {
                display_id: "stage".to_owned(),
                screen: SCREEN,
                workspace: Some(ws(2)),
                slots,
            },
            None,
            2,
            "Finder",
            &["File", "Edit", "View", "Go", "Window", "Help"],
            hud_row,
        )
    }

    fn build(
        display: GhostDisplay,
        live_window: Option<Rect>,
        active_workspace: u8,
        focused_menu_app: &'static str,
        menus: &'static [&'static str],
        hud_row: UiHudDisplay,
    ) -> Self {
        let all_bundles: Vec<String> = [
            GHOSTTY, NOTES, BRAVE, SLACK, SAFARI, MESSAGES, MAIL, CALENDAR,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let mut catalog = apps::Catalog::default();
        let (hud_icons, names) = catalog.icons_and_names(all_bundles.iter());
        let slot_icons = catalog.large_icons(display.slots.iter().map(|slot| &slot.bundle_id));
        Self {
            display,
            live_window,
            active_workspace,
            focused_menu_app,
            menus,
            hud_row,
            slot_icons,
            hud_icons,
            names,
        }
    }
}

pub fn multi_scene(ui: &mut Ui) {
    reset_fixture(ui, Pane::Workspaces);
    ui.ghost_preview = Some(GhostPreview::multi());
}

pub fn single_scene(ui: &mut Ui) {
    reset_fixture(ui, Pane::Workspaces);
    ui.ghost_preview = Some(GhostPreview::single());
}

/// Full-window desktop composition (`1280×800`) for headless `--snap` and the Playground.
pub fn stage(preview: &GhostPreview, p: Paint, reduce_motion: bool) -> El {
    let dark = p.k.dark;
    let pal = Palette::new(dark);
    let visited_empty = BTreeSet::new();
    let hud_view = hud::HudView {
        row: &preview.hud_row,
        shown: true,
        fresh: false,
        focus: preview.hud_row.visible,
        scrub: None,
        still: reduce_motion,
        visited_empty: &visited_empty,
    };
    let (screen_w, screen_h) = (SCREEN.width as f32, SCREEN.height as f32);

    let mut desktop = el()
        .key("ghost-stage-root")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(wallpaper(dark))
        .child(menu_bar(
            screen_w,
            preview.focused_menu_app,
            preview.menus,
            preview.active_workspace,
            p.hair,
            dark,
        ));

    if let Some(live) = preview.live_window {
        desktop = desktop.child(live_editor_window(live, p.hair, dark));
    }

    desktop
        .child(
            el().key("ghost-layer")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .child(ghost_display_el(
                    &preview.display,
                    &preview.slot_icons,
                    &preview.names,
                    p.hair,
                    pal,
                    reduce_motion,
                )),
        )
        .child(
            el().key("ghost-hud-layer")
                .absolute(0.0, screen_h - HUD_BOTTOM_INSET - hud::PILL_HEIGHT)
                .w(screen_w)
                .child(hud::preview_slot(
                    &hud_view,
                    HudPosition::Bottom,
                    HudStyle::Icons,
                    &preview.hud_icons,
                    screen_w,
                    p,
                )),
        )
}
