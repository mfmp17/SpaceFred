//! Miniature desk screens, split tiles, Fullscreen stack decks, floating / Scratchpad window
//! chips and minimal geometric glyphs for the Desk Switcher.

use rune::{El, el, row, text};
use spaceman::{SlotId, WorkspaceId, app::UiSwitcherSelection, window_mru::SwitchWindowTarget};

use super::{
    cards::{StageView, app_icon, tile_a11y_label, wire_target},
    layout::{CardContent, CardLayout, FloatChipBox, StackChipBox, TileBox},
    look,
};
use crate::apps;

/// Minimal geometric icon representing Fullscreen Layout (stacked outer + inner frame).
pub(super) fn fullscreen_glyph(hair: f32, bright: bool) -> El {
    let color = look::white(if bright { 0.72 } else { 0.40 });
    el().key("fs-glyph")
        .size(11.0, 8.0)
        .radius(2.0)
        .border(hair.max(1.0), color)
        .child(
            el().key("fs-glyph-inner")
                .absolute(2.0, 2.0)
                .size(7.0, 4.0)
                .radius(1.0)
                .fill(color.alpha(if bright { 0.45 } else { 0.25 })),
        )
}

pub(super) fn desk_screen(
    view: &StageView<'_>,
    card: &CardLayout,
    selected_here: bool,
    next_rank: Option<usize>,
) -> El {
    let border_alpha = if selected_here {
        0.24
    } else if card.visible {
        0.18
    } else {
        0.12
    };
    let mut screen = el()
        .key(format!("screen-{}", card.workspace))
        .absolute(0.0, look::HEADER_H + look::HEADER_GAP)
        .size(card.width, card.screen_h)
        .radius(look::SCREEN_RADIUS)
        .continuous_corners()
        .fill(look::white(if selected_here { 0.065 } else { 0.042 }))
        .border(view.hair, look::white(border_alpha));

    match &card.content {
        CardContent::Empty => {
            screen = wire_target(
                screen,
                view.live,
                UiSwitcherSelection {
                    workspace: card.workspace,
                    target: None,
                },
                format!("Switch to empty workspace {}", card.workspace),
            );
            screen.child(
                el().key(format!("empty-dot-{}", card.workspace))
                    .absolute(
                        (card.width - 5.0) / 2.0 - view.hair,
                        (card.screen_h - 5.0) / 2.0 - view.hair,
                    )
                    .size(5.0, 5.0)
                    .radius(2.5)
                    .fill(look::white(if selected_here { 0.55 } else { 0.22 })),
            )
        }
        CardContent::Split(tiles) => screen.children(
            tiles
                .iter()
                .map(|tile| render_tile(view, card.workspace, tile, next_rank)),
        ),
        CardContent::FullscreenSingle(tile) => {
            screen.child(render_tile(view, card.workspace, tile, next_rank))
        }
        CardContent::FullscreenDeck { hero_rect, chips } => {
            render_fullscreen_deck(screen, view, card.workspace, *hero_rect, chips, next_rank)
        }
    }
}

fn render_tile(
    view: &StageView<'_>,
    workspace: WorkspaceId,
    tile: &TileBox,
    next_rank: Option<usize>,
) -> El {
    let [x, y, w, h] = tile.rect;
    let selection = UiSwitcherSelection {
        workspace,
        target: Some(SwitchWindowTarget::Slot(SlotId(tile.slot))),
    };
    let is_selected = view.selected == Some(selection);
    let is_next = next_rank.is_some() && tile.rank == next_rank && !tile.active;
    let icon_px = (w.min(h) * 0.56).clamp(14.0, 34.0);

    let fill = if is_selected {
        look::white(0.17)
    } else if tile.active {
        look::white(0.115)
    } else {
        look::white(0.085)
    };
    let border = if is_selected {
        look::white(0.24)
    } else {
        look::white(0.13)
    };

    let mut box_el = el()
        .key(format!("tile-{workspace}-{}", tile.slot))
        .absolute(x, y)
        .size(w, h)
        .radius(look::TILE_RADIUS)
        .fill(fill)
        .border(view.hair, border);

    let label = tile_a11y_label(view, tile.bundle.as_deref(), workspace);
    box_el = wire_target(box_el, view.live, selection, label);

    if let Some(bundle) = tile.bundle.as_deref() {
        box_el = box_el.child(
            row()
                .key(format!("tile-icon-wrap-{workspace}-{}", tile.slot))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .opacity(if is_selected || tile.active {
                    1.0
                } else {
                    0.88
                })
                .child(app_icon(view.icons, bundle, icon_px)),
        );
    }

    if tile.active {
        box_el = box_el.child(
            el().key(format!("tile-active-{workspace}-{}", tile.slot))
                .absolute((w - 4.0) / 2.0, (h - 7.0).max(2.0))
                .size(4.0, 4.0)
                .radius(2.0)
                .fill(look::white(0.65)),
        );
    } else if is_next && !is_selected && w >= 24.0 && h >= 24.0 {
        box_el = box_el.child(
            el().key(format!("tile-next-{workspace}-{}", tile.slot))
                .absolute((w - 9.0).max(3.0), 5.0)
                .size(4.0, 4.0)
                .radius(2.0)
                .fill(look::white(0.42)),
        );
    }

    box_el
}

fn render_fullscreen_deck(
    screen: El,
    view: &StageView<'_>,
    workspace: WorkspaceId,
    hero_rect: [f32; 4],
    chips: &[StackChipBox],
    next_rank: Option<usize>,
) -> El {
    let [hx, hy, hw, hh] = hero_rect;
    // The hero previews whichever stacked window is selected here, else the front window.
    let hero_chip = chips
        .iter()
        .find(|chip| {
            view.selected
                == Some(UiSwitcherSelection {
                    workspace,
                    target: Some(SwitchWindowTarget::Slot(SlotId(chip.slot))),
                })
        })
        .or_else(|| chips.first());

    // Subtle 2 pt stacked-page ledge above the hero card.
    let ledge = el()
        .key(format!("fs-ledge-{workspace}"))
        .absolute(hx + 10.0, (hy - 3.5).max(2.0))
        .size((hw - 20.0).max(16.0), 2.0)
        .radius(1.0)
        .fill(look::white(0.14));

    let hero_selected = hero_chip.is_some_and(|chip| {
        view.selected
            == Some(UiSwitcherSelection {
                workspace,
                target: Some(SwitchWindowTarget::Slot(SlotId(chip.slot))),
            })
    });
    let mut hero = el()
        .key(format!("fs-hero-{workspace}"))
        .absolute(hx, hy)
        .size(hw, hh)
        .radius(look::TILE_RADIUS)
        .fill(look::white(if hero_selected { 0.14 } else { 0.085 }))
        .border(
            view.hair,
            look::white(if hero_selected { 0.22 } else { 0.13 }),
        );
    if let Some(chip) = hero_chip {
        let sel = UiSwitcherSelection {
            workspace,
            target: Some(SwitchWindowTarget::Slot(SlotId(chip.slot))),
        };
        hero = wire_target(
            hero,
            view.live,
            sel,
            tile_a11y_label(view, chip.bundle.as_deref(), workspace),
        );
        if let Some(bundle) = chip.bundle.as_deref() {
            let icon_px = (hh * 0.52).clamp(16.0, 28.0);
            hero = hero.child(
                row()
                    .key(format!("fs-hero-icon-{workspace}"))
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .center()
                    .child(app_icon(view.icons, bundle, icon_px)),
            );
        }
    }

    screen
        .child(ledge)
        .child(hero)
        .children(chips.iter().map(|chip| {
            let [cx, cy, cw, ch] = chip.rect;
            let sel = UiSwitcherSelection {
                workspace,
                target: Some(SwitchWindowTarget::Slot(SlotId(chip.slot))),
            };
            let is_selected = view.selected == Some(sel);
            let is_next = next_rank.is_some() && chip.rank == next_rank && !chip.active;
            let mut item = el()
                .key(format!("fs-chip-{workspace}-{}", chip.slot))
                .absolute(cx, cy)
                .size(cw, ch)
                .radius(look::STACK_CHIP_RADIUS)
                .fill(look::white(if is_selected {
                    0.18
                } else if chip.active {
                    0.12
                } else {
                    0.075
                }))
                .border(
                    view.hair,
                    look::white(if is_selected { 0.24 } else { 0.12 }),
                );
            item = wire_target(
                item,
                view.live,
                sel,
                tile_a11y_label(view, chip.bundle.as_deref(), workspace),
            );
            if let Some(bundle) = chip.bundle.as_deref() {
                let icon_px = (cw.min(ch) * 0.68).clamp(11.0, 15.0);
                item = item.child(
                    row()
                        .key(format!("fs-chip-icon-{workspace}-{}", chip.slot))
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .opacity(if is_selected || chip.active {
                            1.0
                        } else {
                            0.85
                        })
                        .child(app_icon(view.icons, bundle, icon_px)),
                );
            }
            if is_next && !is_selected && cw >= 18.0 {
                item = item.child(
                    el().key(format!("fs-chip-next-{workspace}-{}", chip.slot))
                        .absolute((cw - 5.5).max(2.0), 2.5)
                        .size(3.0, 3.0)
                        .radius(1.5)
                        .fill(look::white(0.45)),
                );
            }
            item
        }))
}

pub(super) fn float_chip(
    view: &StageView<'_>,
    workspace: WorkspaceId,
    float: &FloatChipBox,
    next_rank: Option<usize>,
) -> El {
    let [fx, fy, fw, fh] = float.rect;
    let selection = UiSwitcherSelection {
        workspace,
        target: Some(SwitchWindowTarget::Window(float.window_id)),
    };
    let is_selected = view.selected == Some(selection);
    let is_next = next_rank.is_some() && float.rank == next_rank && !float.active;
    let label = tile_a11y_label(view, float.bundle.as_deref(), workspace);

    let mut chip = row()
        .key(format!("float-{workspace}-{}", float.window_id))
        .absolute(fx, look::HEADER_H + look::HEADER_GAP + fy)
        .size(fw, fh)
        .radius(look::FLOAT_RADIUS)
        .fill(look::white(if is_selected {
            0.16
        } else if float.active {
            0.11
        } else {
            0.065
        }))
        .border(
            view.hair,
            look::white(if is_selected { 0.24 } else { 0.13 }),
        )
        .center_y();

    chip = wire_target(chip, view.live, selection, label);

    if float.labeled {
        let name = float.bundle.as_deref().map_or_else(
            || "Floating".to_owned(),
            |bundle| {
                view.names
                    .get(bundle)
                    .cloned()
                    .unwrap_or_else(|| apps::fallback_name(bundle))
            },
        );
        chip = chip.px(7.0).gap(6.0);
        if let Some(bundle) = float.bundle.as_deref() {
            chip = chip.child(app_icon(view.icons, bundle, 15.0));
        }
        chip = chip
            .child(
                text(name)
                    .key(format!("float-name-{workspace}-{}", float.window_id))
                    .font(look::float_label_style())
                    .color(if is_selected {
                        look::text()
                    } else {
                        look::quiet()
                    })
                    .shrink()
                    .truncate(),
            )
            .child(
                el().key(format!("float-sp-{workspace}-{}", float.window_id))
                    .grow(1.0),
            )
            .child(float_glyph(view.hair, is_selected || float.active));
    } else {
        chip = chip.center();
        if let Some(bundle) = float.bundle.as_deref() {
            chip = chip.child(app_icon(view.icons, bundle, 16.0));
        }
        if float.active || is_next {
            chip = chip.child(
                el().key(format!("float-dot-{workspace}-{}", float.window_id))
                    .absolute(fw - 6.5, 3.5)
                    .size(3.5, 3.5)
                    .radius(1.75)
                    .fill(look::white(if float.active { 0.70 } else { 0.42 })),
            );
        }
    }

    chip
}

/// Tiny geometric floating-window indicator (two overlapping rounded squares).
fn float_glyph(hair: f32, bright: bool) -> El {
    let color = look::white(if bright { 0.65 } else { 0.34 });
    el().key("float-glyph")
        .size(10.0, 9.0)
        .child(
            el().key("float-glyph-back")
                .absolute(0.0, 0.0)
                .size(6.5, 6.0)
                .radius(1.5)
                .border(hair.max(1.0), color.alpha(0.55)),
        )
        .child(
            el().key("float-glyph-front")
                .absolute(3.5, 3.0)
                .size(6.5, 6.0)
                .radius(1.5)
                .fill(color.alpha(0.32))
                .border(hair.max(1.0), color),
        )
}
