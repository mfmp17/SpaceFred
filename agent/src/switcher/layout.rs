//! Pure 2D geometry for the Desk Switcher's desk row: maps a `UiSwitcherSnapshot` into
//! deterministic canvas rectangles for every workspace desk capsule (side by side per display,
//! displays a wider gap apart), each tiled window straight on the glass (via
//! `hud::grow::scale_tile_in`, [`DESK_INSET`] from every edge and [`TILE_GAP`] apart) and
//! Fullscreen stack chip, and, [`FLOAT_BREATH`] past the last desk, one round orb per floating
//! window (one row up to three, then two rows, the last orb a `+N` past [`ORB_MAX_COLS`]
//! columns), plus exact targets for the springing focus ring and the drop targets a drag aims at.
//! Every rectangle is in one canvas space, so a window that moves desks, or floats, flies there.

use spaceman::{
    SlotId, WorkspaceId,
    app::{
        UiSwitcherDisplay, UiSwitcherSelection, UiSwitcherSnapshot, UiSwitcherTile,
        UiSwitcherWorkspace, hud_preview_rect,
    },
    window_mru::SwitchWindowTarget,
};

use super::look::{
    BADGE_AT, BADGE_D, CARD_GAP, DESK_INSET, DESK_RADIUS, DISPLAY_GAP, DOCK_MAX_W, FLOAT_BREATH,
    LANDSCAPE_W, MAX_CARDS_PER_ROW, ORB_GAP, ORB_MAX_COLS, ORB_ONE_ROW, ORB_RADIUS, ORB_SIZE,
    ROW_GAP, SCREEN_H, STACK_CHIP_GAP, STACK_CHIP_H, STACK_CHIP_RADIUS, STACK_CHIP_W, TILE_GAP,
    TILE_RADIUS,
};
use crate::hud::grow;

/// A portrait display's desk: the landscape one turned on its side at the same height.
pub const PORTRAIT_W: f32 = SCREEN_H * SCREEN_H / LANDSCAPE_W;
/// Even a portrait desk holds its corner badge as far from its far edge as from its near one.
const _: () = assert!(BADGE_AT + BADGE_D <= PORTRAIT_W - BADGE_AT);

/// Exact canvas rectangle and corner radius for the springing selection focus ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingTarget {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

/// One miniature window (a split tile, or a Fullscreen stack chip) in canvas space.
#[derive(Clone, Debug, PartialEq)]
pub struct TileBox {
    pub slot: u64,
    /// Its window number: the tile's identity across desks, so a moved window flies.
    pub window: Option<u32>,
    pub bundle: Option<String>,
    pub rect: [f32; 4],
}

/// What sits inside a workspace desk capsule.
#[derive(Clone, Debug, PartialEq)]
pub enum CardContent {
    Split(Vec<TileBox>),
    FullscreenSingle(TileBox),
    FullscreenDeck {
        hero_rect: [f32; 4],
        front_slot: Option<u64>,
        chips: Vec<TileBox>,
    },
    Empty,
}

/// One workspace desk: its Liquid Glass capsule and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct CardLayout {
    pub workspace: WorkspaceId,
    /// The capsule, `[x, y, w, h]`.
    pub screen: [f32; 4],
    pub content: CardContent,
}

impl CardLayout {
    /// Where its corner badge's top-left sits: centred on the capsule's corner arc centre.
    #[must_use]
    pub fn badge_origin(&self) -> (f32, f32) {
        let [x, y, ..] = self.screen;
        (x + super::look::BADGE_AT, y + super::look::BADGE_AT)
    }
}

/// One floating or Scratchpad window's orb, in canvas space.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatBox {
    pub window_id: u32,
    pub workspace: WorkspaceId,
    pub bundle: Option<String>,
    pub rect: [f32; 4],
}

/// The float orbs past the last desk. With nothing floating it exists only while dragging, as
/// one empty drop orb.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatSection {
    /// Where a drop floats a window: from halfway across the breath to the last orb, the row's
    /// whole height.
    pub zone: [f32; 4],
    pub orbs: Vec<FloatBox>,
    /// The `+N` orb standing for floats past the last column, and how many it holds.
    pub more: Option<([f32; 4], usize)>,
    /// The empty drop orb a drag opens when nothing floats.
    pub pocket: Option<[f32; 4]>,
}

impl FloatSection {
    /// No windows float: this is the drag's drop orb.
    #[must_use]
    pub fn is_pocket(&self) -> bool {
        self.pocket.is_some()
    }
}

/// The laid-out desk row for a switcher snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasLayout {
    pub width: f32,
    pub height: f32,
    pub cards: Vec<CardLayout>,
    pub floats: Option<FloatSection>,
    /// How much of `width` is a drag's drop orb, so the row grows only rightward for it.
    pub pocket_w: f32,
    ring_targets: Vec<(UiSwitcherSelection, RingTarget)>,
}

/// Where a dragged window would land.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DropTarget {
    /// The workspace's desk: tiled there.
    Desk(WorkspaceId),
    /// The float orbs: floating, on its own workspace.
    Float,
}

impl CanvasLayout {
    /// Builds the desk row for `snapshot`; `pocket` opens an empty drop orb (while dragging)
    /// when no window floats.
    #[must_use]
    pub fn build(snapshot: &UiSwitcherSnapshot, pocket: bool) -> Self {
        let shown: Vec<&UiSwitcherDisplay> = snapshot
            .displays
            .iter()
            .filter(|display| !display.workspaces.is_empty())
            .collect();
        let sizes: Vec<(f32, f32)> = shown.iter().map(|display| block_size(display)).collect();
        let side_by_side = sizes.iter().map(|(w, _)| w).sum::<f32>()
            + DISPLAY_GAP * sizes.len().saturating_sub(1) as f32
            <= DOCK_MAX_W;

        let mut layout = Self {
            width: 0.0,
            height: 0.0,
            cards: Vec::new(),
            floats: None,
            pocket_w: 0.0,
            ring_targets: Vec::new(),
        };
        let (mut x, mut y) = (0.0_f32, 0.0_f32);
        for (index, (display, (block_w, block_h))) in shown.iter().zip(&sizes).enumerate() {
            if index > 0 {
                if side_by_side {
                    x += DISPLAY_GAP;
                } else {
                    y += DISPLAY_GAP;
                }
            }
            layout.place_cards(display, x, y);
            if side_by_side {
                x += block_w;
                layout.height = layout.height.max(*block_h);
                layout.width = x;
            } else {
                y += block_h;
                layout.width = layout.width.max(*block_w);
                layout.height = y;
            }
        }
        layout.width = layout.width.max(LANDSCAPE_W);
        layout.height = layout.height.max(SCREEN_H);

        let floating: Vec<FloatBox> = shown
            .iter()
            .flat_map(|display| &display.workspaces)
            .flat_map(|ws| {
                ws.floating.iter().map(|float| FloatBox {
                    window_id: float.window_id,
                    workspace: ws.workspace,
                    bundle: float.bundle.clone(),
                    rect: [0.0; 4],
                })
            })
            .collect();
        if !floating.is_empty() || pocket {
            let before = layout.width;
            layout.float_section(floating);
            if layout.floats.as_ref().is_some_and(FloatSection::is_pocket) {
                layout.pocket_w = layout.width - before;
            }
        }
        layout
    }

    fn place_cards(&mut self, display: &UiSwitcherDisplay, x0: f32, y0: f32) {
        let width = screen_width(display.portrait);
        let mut y = y0;
        for (row, chunk) in display.workspaces.chunks(MAX_CARDS_PER_ROW).enumerate() {
            if row > 0 {
                y += SCREEN_H + ROW_GAP;
            }
            let mut x = x0;
            for workspace in chunk {
                let card = self.layout_card(workspace, display.portrait, x, y, width);
                x += width + CARD_GAP;
                self.cards.push(card);
            }
        }
    }

    /// One orb per float, centred on the row's height: one row of up to [`ORB_ONE_ROW`], else a
    /// two-row grid, its last orb a `+N` once more would pass [`ORB_MAX_COLS`] columns. With
    /// nothing floating, one empty drop orb.
    fn float_section(&mut self, mut orbs: Vec<FloatBox>) {
        let x0 = self.width + FLOAT_BREATH;
        let cell = ORB_SIZE + ORB_GAP;
        let capacity = 2 * ORB_MAX_COLS;
        let hidden = if orbs.len() > capacity {
            orbs.split_off(capacity - 1)
        } else {
            Vec::new()
        };
        let slots = (orbs.len() + usize::from(!hidden.is_empty())).max(1);
        let rows = if slots <= ORB_ONE_ROW { 1 } else { 2 };
        let cols = slots.div_ceil(rows);
        let block_h = rows as f32 * ORB_SIZE + (rows - 1) as f32 * ORB_GAP;
        let top = (self.height - block_h) / 2.0;
        let at = |index: usize| {
            [
                x0 + (index % cols) as f32 * cell,
                top + (index / cols) as f32 * cell,
                ORB_SIZE,
                ORB_SIZE,
            ]
        };
        for (index, orb) in orbs.iter_mut().enumerate() {
            orb.rect = at(index);
            self.ring(
                orb.workspace,
                Some(SwitchWindowTarget::Window(orb.window_id)),
                ring_of(orb.rect, ORB_RADIUS),
            );
        }
        let more = (!hidden.is_empty()).then(|| (at(orbs.len()), hidden.len()));
        if let Some((rect, _)) = more {
            for orb in &hidden {
                self.ring(
                    orb.workspace,
                    Some(SwitchWindowTarget::Window(orb.window_id)),
                    ring_of(rect, ORB_RADIUS),
                );
            }
        }
        let pocket = orbs.is_empty().then(|| at(0));
        let right = x0 + cols as f32 * ORB_SIZE + (cols - 1) as f32 * ORB_GAP;
        let left = x0 - FLOAT_BREATH / 2.0;
        self.floats = Some(FloatSection {
            zone: [left, 0.0, right - left, self.height],
            orbs,
            more,
            pocket,
        });
        self.width = right;
    }

    /// Exact canvas rectangle and corner radius for `selection`, if present.
    #[must_use]
    pub fn focus_ring_for(&self, selection: UiSwitcherSelection) -> Option<RingTarget> {
        self.ring_targets
            .iter()
            .find(|(candidate, _)| *candidate == selection)
            .map(|(_, rect)| *rect)
    }

    /// The workspace's whole desk, for a selection with no window of its own listed.
    #[must_use]
    pub fn screen_ring_for(&self, workspace: WorkspaceId) -> Option<RingTarget> {
        self.focus_ring_for(UiSwitcherSelection {
            workspace,
            target: None,
        })
    }

    /// What a drag at canvas point `(x, y)` aims at: the float orbs float the window, a desk
    /// tiles it there. A miss by a few points still counts, so a drop on an edge isn't lost.
    #[must_use]
    pub fn drop_at(&self, x: f32, y: f32) -> Option<DropTarget> {
        const SLACK: f32 = 5.0;
        let inside = |[rx, ry, rw, rh]: [f32; 4]| {
            x >= rx - SLACK && x <= rx + rw + SLACK && y >= ry - SLACK && y <= ry + rh + SLACK
        };
        if self
            .floats
            .as_ref()
            .is_some_and(|floats| inside(floats.zone))
        {
            return Some(DropTarget::Float);
        }
        self.cards
            .iter()
            .find(|card| inside(card.screen))
            .map(|card| DropTarget::Desk(card.workspace))
    }

    fn layout_card(
        &mut self,
        ws: &UiSwitcherWorkspace,
        portrait: bool,
        x: f32,
        y: f32,
        width: f32,
    ) -> CardLayout {
        let screen = [x, y, width, SCREEN_H];
        let inner_w = width - 2.0 * DESK_INSET;
        let inner_h = SCREEN_H - 2.0 * DESK_INSET;
        let preview = hud_preview_rect(portrait);
        let workspace = ws.workspace;
        self.ring(workspace, None, ring_of(screen, DESK_RADIUS));

        let content = if ws.tiles.is_empty() {
            CardContent::Empty
        } else if ws.fullscreen && ws.tiles.len() == 1 {
            let rect = [x + DESK_INSET, y + DESK_INSET, inner_w, inner_h];
            CardContent::FullscreenSingle(self.tile(workspace, &ws.tiles[0], rect, TILE_RADIUS))
        } else if ws.fullscreen {
            self.fullscreen_deck(ws, x, y, inner_w, inner_h)
        } else {
            // `scale_tile_in` pads every tile by its gap on all four sides: widen the area by
            // half a gap all round so tiles on an edge sit exactly `DESK_INSET` in, concentric
            // with the capsule, and neighbours exactly `TILE_GAP` apart.
            let half = TILE_GAP / 2.0;
            CardContent::Split(
                ws.tiles
                    .iter()
                    .map(|tile| {
                        let (tx, ty, tw, th) = grow::scale_tile_in(
                            tile.tile.rect,
                            preview,
                            DESK_INSET - half,
                            inner_w + TILE_GAP,
                            inner_h + TILE_GAP,
                            half,
                            12.0,
                        );
                        let rect = [x + tx, y + ty, tw, th];
                        self.tile(workspace, tile, rect, TILE_RADIUS)
                    })
                    .collect(),
            )
        };
        CardLayout {
            workspace,
            screen,
            content,
        }
    }

    fn fullscreen_deck(
        &mut self,
        ws: &UiSwitcherWorkspace,
        card_x: f32,
        card_y: f32,
        inner_w: f32,
        inner_h: f32,
    ) -> CardContent {
        let hero_x = card_x + DESK_INSET;
        let hero_y = card_y + DESK_INSET;
        let hero_w = inner_w;
        let hero_h = (inner_h - TILE_GAP - STACK_CHIP_H).max(24.0);
        let chips_y = hero_y + hero_h + TILE_GAP;
        let count = ws.tiles.len();
        let gaps = count.saturating_sub(1) as f32 * STACK_CHIP_GAP;
        let natural = count as f32 * STACK_CHIP_W + gaps;
        let chip_w = if natural <= hero_w {
            STACK_CHIP_W
        } else {
            ((hero_w - gaps) / count.max(1) as f32).max(12.0)
        };
        let row_w = count as f32 * chip_w + gaps;
        let start_x = hero_x + ((hero_w - row_w) / 2.0).max(0.0);
        let chips = ws
            .tiles
            .iter()
            .enumerate()
            .map(|(index, tile)| {
                let rect = [
                    start_x + index as f32 * (chip_w + STACK_CHIP_GAP),
                    chips_y,
                    chip_w,
                    STACK_CHIP_H,
                ];
                self.tile(ws.workspace, tile, rect, STACK_CHIP_RADIUS)
            })
            .collect();
        CardContent::FullscreenDeck {
            hero_rect: [hero_x, hero_y, hero_w, hero_h],
            front_slot: ws.front_tile,
            chips,
        }
    }

    fn tile(
        &mut self,
        workspace: WorkspaceId,
        tile: &UiSwitcherTile,
        rect: [f32; 4],
        radius: f32,
    ) -> TileBox {
        self.ring(
            workspace,
            Some(SwitchWindowTarget::Slot(SlotId(tile.tile.key))),
            ring_of(rect, radius),
        );
        TileBox {
            slot: tile.tile.key,
            window: tile.window,
            bundle: tile.tile.bundle.clone(),
            rect,
        }
    }

    fn ring(
        &mut self,
        workspace: WorkspaceId,
        target: Option<SwitchWindowTarget>,
        ring: RingTarget,
    ) {
        self.ring_targets
            .push((UiSwitcherSelection { workspace, target }, ring));
    }
}

const fn ring_of([x, y, w, h]: [f32; 4], radius: f32) -> RingTarget {
    RingTarget { x, y, w, h, radius }
}

#[must_use]
pub const fn screen_width(portrait: bool) -> f32 {
    if portrait { PORTRAIT_W } else { LANDSCAPE_W }
}

/// A display's desks, rows of at most [`MAX_CARDS_PER_ROW`], as one block.
fn block_size(display: &UiSwitcherDisplay) -> (f32, f32) {
    let width = screen_width(display.portrait);
    let rows = display.workspaces.len().div_ceil(MAX_CARDS_PER_ROW).max(1);
    let per_row = display.workspaces.len().min(MAX_CARDS_PER_ROW);
    let block_w = per_row as f32 * width + per_row.saturating_sub(1) as f32 * CARD_GAP;
    let block_h = rows as f32 * SCREEN_H + (rows - 1) as f32 * ROW_GAP;
    (block_w, block_h)
}
