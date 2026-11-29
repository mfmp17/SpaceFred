//! Pure 2D geometry for the Desk Switcher: maps a `UiSwitcherSnapshot` into deterministic
//! canvas-local rectangles for every display section, workspace desk card, tiled window (via
//! `hud::grow::scale_tile_in`), Fullscreen stack chip and floating chip, plus exact target rects
//! for the springing focus ring.

use spaceman::{
    SlotId, WorkspaceId,
    app::{
        UiSwitcherDisplay, UiSwitcherFloat, UiSwitcherSelection, UiSwitcherSnapshot,
        UiSwitcherTile, UiSwitcherWorkspace, hud_preview_rect,
    },
    window_mru::SwitchWindowTarget,
};

use super::look::{
    CARD_GAP, CARD_H, CARD_W, DISPLAY_GAP, DISPLAY_LABEL_GAP, DISPLAY_LABEL_H, FLOAT_CHIP_W,
    FLOAT_GAP, FLOAT_H, FLOAT_RADIUS, FLOAT_TOP_GAP, HEADER_GAP, HEADER_H, MAX_CARDS_PER_ROW,
    PORTRAIT_CARD_W, ROW_GAP, SCREEN_INSET, SCREEN_RADIUS, STACK_CHIP_GAP, STACK_CHIP_H,
    STACK_CHIP_RADIUS, STACK_CHIP_W, TILE_GAP, TILE_RADIUS,
};
use crate::hud::grow;

/// Exact canvas-local rectangle and corner radius for the springing selection focus ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingTarget {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

/// One laid-out split tile inside a desk screen (coordinates relative to the screen's top-left).
#[derive(Clone, Debug, PartialEq)]
pub struct TileBox {
    pub slot: u64,
    pub bundle: Option<String>,
    pub rank: Option<usize>,
    pub active: bool,
    pub rect: [f32; 4],
}

/// One window chip inside a multi-window Fullscreen stack deck (coordinates relative to the
/// screen's top-left).
#[derive(Clone, Debug, PartialEq)]
pub struct StackChipBox {
    pub slot: u64,
    pub bundle: Option<String>,
    pub rank: Option<usize>,
    pub active: bool,
    pub rect: [f32; 4],
}

/// What sits inside a workspace desk screen.
#[derive(Clone, Debug, PartialEq)]
pub enum CardContent {
    Split(Vec<TileBox>),
    FullscreenSingle(TileBox),
    FullscreenDeck {
        hero_rect: [f32; 4],
        chips: Vec<StackChipBox>,
    },
    Empty,
}

/// One floating or Scratchpad window chip nestled under a workspace card (coordinates relative to
/// the card unit's top-left).
#[derive(Clone, Debug, PartialEq)]
pub struct FloatChipBox {
    pub window_id: u32,
    pub bundle: Option<String>,
    pub rank: Option<usize>,
    pub active: bool,
    pub labeled: bool,
    pub rect: [f32; 4],
}

/// One workspace desk card unit (header + miniature screen + optional floating chips).
#[derive(Clone, Debug, PartialEq)]
pub struct CardLayout {
    pub workspace: WorkspaceId,
    pub visible: bool,
    pub fullscreen: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub screen_y: f32,
    pub screen_h: f32,
    pub content: CardContent,
    pub floats: Vec<FloatChipBox>,
    pub total_h: f32,
}

/// One display's section of workspace desk cards.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayLayout {
    /// 1-based display number (`Display 1`, `Display 2`, ...).
    pub number: usize,
    pub label_y: Option<f32>,
    pub visible: Option<WorkspaceId>,
    pub cards: Vec<CardLayout>,
}

/// Complete laid-out cards canvas for a switcher snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasLayout {
    pub width: f32,
    pub height: f32,
    pub displays: Vec<DisplayLayout>,
    ring_targets: Vec<(UiSwitcherSelection, RingTarget)>,
}

impl CanvasLayout {
    /// Builds the complete 2D layout for `snapshot`.
    #[must_use]
    pub fn build(snapshot: &UiSwitcherSnapshot, hair: f32) -> Self {
        let non_empty: Vec<&UiSwitcherDisplay> = snapshot
            .displays
            .iter()
            .filter(|display| !display.workspaces.is_empty())
            .collect();
        let multi_display = non_empty.len() >= 2;
        let mut displays = Vec::with_capacity(non_empty.len());
        let mut ring_targets = Vec::new();
        let mut cursor_y = 0.0_f32;
        let mut max_w = 0.0_f32;

        for (index, display) in non_empty.iter().enumerate() {
            if index > 0 {
                cursor_y += DISPLAY_GAP;
            }
            let label_y = if multi_display {
                let y = cursor_y;
                cursor_y += DISPLAY_LABEL_H + DISPLAY_LABEL_GAP;
                Some(y)
            } else {
                None
            };
            let card_w = if display.portrait {
                PORTRAIT_CARD_W
            } else {
                CARD_W
            };
            let mut cards = Vec::with_capacity(display.workspaces.len());
            for (row_index, chunk) in display.workspaces.chunks(MAX_CARDS_PER_ROW).enumerate() {
                if row_index > 0 {
                    cursor_y += ROW_GAP;
                }
                let mut cursor_x = 0.0_f32;
                let mut row_h = 0.0_f32;
                for (col_index, ws) in chunk.iter().enumerate() {
                    if col_index > 0 {
                        cursor_x += CARD_GAP;
                    }
                    let card = layout_card(
                        ws,
                        display.visible == Some(ws.workspace),
                        display.portrait,
                        cursor_x,
                        cursor_y,
                        card_w,
                        hair,
                        &mut ring_targets,
                    );
                    row_h = row_h.max(card.total_h);
                    cursor_x += card_w;
                    cards.push(card);
                }
                max_w = max_w.max(cursor_x);
                cursor_y += row_h;
            }
            displays.push(DisplayLayout {
                number: index + 1,
                label_y,
                visible: display.visible,
                cards,
            });
        }

        Self {
            width: max_w.max(CARD_W),
            height: cursor_y,
            displays,
            ring_targets,
        }
    }

    /// Exact canvas-local rectangle and corner radius for `selection`, if present.
    #[must_use]
    pub fn focus_ring_for(&self, selection: UiSwitcherSelection) -> Option<RingTarget> {
        self.ring_targets
            .iter()
            .find(|(candidate, _)| *candidate == selection)
            .map(|(_, rect)| *rect)
    }

    /// The workspace-only fallback ring (its miniature desk screen) if a specific target wasn't
    /// listed individually.
    #[must_use]
    pub fn screen_ring_for(&self, workspace: WorkspaceId) -> Option<RingTarget> {
        self.focus_ring_for(UiSwitcherSelection {
            workspace,
            target: None,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_card(
    ws: &UiSwitcherWorkspace,
    visible: bool,
    portrait: bool,
    x: f32,
    y: f32,
    card_w: f32,
    hair: f32,
    ring_targets: &mut Vec<(UiSwitcherSelection, RingTarget)>,
) -> CardLayout {
    let screen_y = y + HEADER_H + HEADER_GAP;
    let screen_h = CARD_H;
    let inner_w = card_w - 2.0 * hair - 2.0 * SCREEN_INSET;
    let inner_h = screen_h - 2.0 * hair - 2.0 * SCREEN_INSET;
    let preview = hud_preview_rect(portrait);

    // Every workspace registers its whole screen as the target for `target: None`.
    ring_targets.push((
        UiSwitcherSelection {
            workspace: ws.workspace,
            target: None,
        },
        RingTarget {
            x,
            y: screen_y,
            w: card_w,
            h: screen_h,
            radius: SCREEN_RADIUS,
        },
    ));

    let content = if ws.tiles.is_empty() {
        CardContent::Empty
    } else if ws.fullscreen && ws.tiles.len() == 1 {
        let tile = &ws.tiles[0];
        let rect = [
            SCREEN_INSET + TILE_GAP,
            SCREEN_INSET + TILE_GAP,
            inner_w - 2.0 * TILE_GAP,
            inner_h - 2.0 * TILE_GAP,
        ];
        register_slot_ring(
            ring_targets,
            ws.workspace,
            tile.tile.key,
            x + rect[0],
            screen_y + rect[1],
            rect[2],
            rect[3],
            TILE_RADIUS,
        );
        CardContent::FullscreenSingle(tile_box(tile, rect))
    } else if ws.fullscreen {
        layout_fullscreen_deck(ws, x, screen_y, inner_w, inner_h, ring_targets)
    } else {
        let boxes = ws
            .tiles
            .iter()
            .map(|tile| {
                let (tx, ty, tw, th) = grow::scale_tile_in(
                    tile.tile.rect,
                    preview,
                    SCREEN_INSET,
                    inner_w,
                    inner_h,
                    TILE_GAP,
                    12.0,
                );
                register_slot_ring(
                    ring_targets,
                    ws.workspace,
                    tile.tile.key,
                    x + tx,
                    screen_y + ty,
                    tw,
                    th,
                    TILE_RADIUS,
                );
                tile_box(tile, [tx, ty, tw, th])
            })
            .collect();
        CardContent::Split(boxes)
    };

    let (floats, floats_h) = layout_floats(
        &ws.floating,
        ws.workspace,
        x,
        screen_y,
        card_w,
        ring_targets,
    );
    let total_h = HEADER_H + HEADER_GAP + screen_h + floats_h;

    CardLayout {
        workspace: ws.workspace,
        visible,
        fullscreen: ws.fullscreen,
        x,
        y,
        width: card_w,
        screen_y,
        screen_h,
        content,
        floats,
        total_h,
    }
}

fn layout_fullscreen_deck(
    ws: &UiSwitcherWorkspace,
    card_x: f32,
    screen_y: f32,
    inner_w: f32,
    inner_h: f32,
    ring_targets: &mut Vec<(UiSwitcherSelection, RingTarget)>,
) -> CardContent {
    const DECK_GAP: f32 = 5.0;
    const TOP_LEDGE: f32 = 3.0;
    let hero_x = SCREEN_INSET + TILE_GAP;
    let hero_y = SCREEN_INSET + TOP_LEDGE + TILE_GAP;
    let hero_w = inner_w - 2.0 * TILE_GAP;
    let hero_h = (inner_h - TOP_LEDGE - 2.0 * TILE_GAP - DECK_GAP - STACK_CHIP_H).max(24.0);
    let chips_y = hero_y + hero_h + DECK_GAP;
    let count = ws.tiles.len();
    let max_total = hero_w;
    let chip_w = if count == 0 {
        STACK_CHIP_W
    } else {
        let natural =
            count as f32 * STACK_CHIP_W + (count.saturating_sub(1)) as f32 * STACK_CHIP_GAP;
        if natural <= max_total {
            STACK_CHIP_W
        } else {
            ((max_total - (count.saturating_sub(1)) as f32 * STACK_CHIP_GAP) / count as f32)
                .max(14.0)
        }
    };
    let row_w = count as f32 * chip_w + (count.saturating_sub(1)) as f32 * STACK_CHIP_GAP;
    let start_x = hero_x + ((hero_w - row_w) / 2.0).max(0.0);

    let chips = ws
        .tiles
        .iter()
        .enumerate()
        .map(|(index, tile)| {
            let cx = start_x + index as f32 * (chip_w + STACK_CHIP_GAP);
            let rect = [cx, chips_y, chip_w, STACK_CHIP_H];
            register_slot_ring(
                ring_targets,
                ws.workspace,
                tile.tile.key,
                card_x + cx,
                screen_y + chips_y,
                chip_w,
                STACK_CHIP_H,
                STACK_CHIP_RADIUS,
            );
            StackChipBox {
                slot: tile.tile.key,
                bundle: tile.tile.bundle.clone(),
                rank: tile.rank,
                active: tile.active,
                rect,
            }
        })
        .collect();

    CardContent::FullscreenDeck {
        hero_rect: [hero_x, hero_y, hero_w, hero_h],
        chips,
    }
}

fn layout_floats(
    floating: &[UiSwitcherFloat],
    workspace: WorkspaceId,
    card_x: f32,
    screen_y: f32,
    card_w: f32,
    ring_targets: &mut Vec<(UiSwitcherSelection, RingTarget)>,
) -> (Vec<FloatChipBox>, f32) {
    if floating.is_empty() {
        return (Vec::new(), 0.0);
    }
    let start_y = CARD_H + FLOAT_TOP_GAP;
    if floating.len() == 1 {
        let float = &floating[0];
        let rect = [0.0, start_y, card_w, FLOAT_H];
        ring_targets.push((
            UiSwitcherSelection {
                workspace,
                target: Some(SwitchWindowTarget::Window(float.window_id)),
            },
            RingTarget {
                x: card_x,
                y: screen_y + start_y,
                w: card_w,
                h: FLOAT_H,
                radius: FLOAT_RADIUS,
            },
        ));
        return (
            vec![FloatChipBox {
                window_id: float.window_id,
                bundle: float.bundle.clone(),
                rank: float.rank,
                active: float.active,
                labeled: true,
                rect,
            }],
            FLOAT_TOP_GAP + FLOAT_H,
        );
    }

    let per_row = (((card_w + FLOAT_GAP) / (FLOAT_CHIP_W + FLOAT_GAP)).floor() as usize).max(1);
    let mut chips = Vec::with_capacity(floating.len());
    let mut max_bottom = start_y;
    for (index, float) in floating.iter().enumerate() {
        let row = index / per_row;
        let col = index % per_row;
        let fx = col as f32 * (FLOAT_CHIP_W + FLOAT_GAP);
        let fy = start_y + row as f32 * (FLOAT_H + FLOAT_GAP);
        let rect = [fx, fy, FLOAT_CHIP_W, FLOAT_H];
        ring_targets.push((
            UiSwitcherSelection {
                workspace,
                target: Some(SwitchWindowTarget::Window(float.window_id)),
            },
            RingTarget {
                x: card_x + fx,
                y: screen_y + fy,
                w: FLOAT_CHIP_W,
                h: FLOAT_H,
                radius: FLOAT_RADIUS,
            },
        ));
        max_bottom = max_bottom.max(fy + FLOAT_H);
        chips.push(FloatChipBox {
            window_id: float.window_id,
            bundle: float.bundle.clone(),
            rank: float.rank,
            active: float.active,
            labeled: false,
            rect,
        });
    }
    (chips, max_bottom - CARD_H)
}

#[allow(clippy::too_many_arguments)]
fn register_slot_ring(
    ring_targets: &mut Vec<(UiSwitcherSelection, RingTarget)>,
    workspace: WorkspaceId,
    slot: u64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
) {
    ring_targets.push((
        UiSwitcherSelection {
            workspace,
            target: Some(SwitchWindowTarget::Slot(SlotId(slot))),
        },
        RingTarget { x, y, w, h, radius },
    ));
}

fn tile_box(tile: &UiSwitcherTile, rect: [f32; 4]) -> TileBox {
    TileBox {
        slot: tile.tile.key,
        bundle: tile.tile.bundle.clone(),
        rank: tile.rank,
        active: tile.active,
        rect,
    }
}
