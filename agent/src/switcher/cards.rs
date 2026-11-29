//! Desk Switcher view: obsidian glass stage, selected-window header (app name + workspace,
//! never a window title), miniature workspace desk cards on `hud::grow::scale_tile_in`,
//! critically damped springing focus ring, and a quiet keycap footer. Shared between the live
//! overlay and Playground scenes.

use std::collections::HashMap;

use rune::{Cursor, El, Shadow, Transition, col, el, row, text, tok::motion::pair::SETTLE};
use spaceman::{
    WorkspaceId,
    app::{UiSwitcherSelection, UiSwitcherState},
    window_mru::SwitchWindowTarget,
};

use super::{
    SwitcherOverlay,
    layout::{CanvasLayout, CardLayout, DisplayLayout, RingTarget},
    look, tiles,
};
use crate::{apps, hud::Icons};

/// Inputs to one build of the Desk Switcher stage.
#[derive(Clone, Copy)]
pub struct StageView<'a> {
    pub state: &'a UiSwitcherState,
    /// Effective selection (local pointer hover overrides while hovered, else session selection).
    pub selected: Option<UiSwitcherSelection>,
    /// True while visible; false during exit transition.
    pub shown: bool,
    /// True on the first frame after opening so the focus ring lands immediately where it starts.
    pub fresh: bool,
    /// Reduce Motion: fade in place, cross-fade focus ring without travel.
    pub still: bool,
    pub icons: &'a Icons,
    pub names: &'a HashMap<String, String>,
    pub hair: f32,
    pub live: bool,
}

/// Complete Desk Switcher stage wrapped in its entrance/exit motion.
pub fn render_stage(view: &StageView<'_>) -> El {
    let (spring, opacity) = if view.shown {
        (look::ENTER, 1.0)
    } else {
        (look::EXIT, 0.0)
    };
    let scale = if view.shown || view.still {
        1.0
    } else {
        look::REST_SCALE
    };
    let drop = if view.shown || view.still {
        0.0
    } else {
        look::ENTER_DROP
    };

    let layout = CanvasLayout::build(&view.state.snapshot, view.hair);
    let mut stage = col()
        .key("switcher-stage")
        .padding(look::STAGE_PAD)
        .child(top_bar(view))
        .child(cards_canvas(view, &layout))
        .child(footer(view.hair));

    stage = look::glass(stage, view.hair);
    if view.live {
        stage = stage
            .hit()
            .on_background_press(|_: &mut SwitcherOverlay| {});
    }
    if view.fresh {
        stage = stage.instant_changes();
    }

    row()
        .key("switcher-slot")
        .center()
        .opacity(opacity)
        .opacity_motion(spring)
        .scale(scale)
        .scale_motion(spring)
        .offset(0.0, drop)
        .offset_motion(spring)
        .child(stage)
}

/// Selected app icon + app name + workspace badge (never a window title!), plus the backtick
/// filter pill when `current_only` is active.
fn top_bar(view: &StageView<'_>) -> El {
    let info = selected_summary(view);
    let mut left = row().key("switcher-title").gap(7.0).center_y();
    if let Some(bundle) = &info.bundle {
        left = left.child(app_icon(view.icons, bundle, 18.0));
    }
    let mut labels = row().key("switcher-labels").gap(5.0).center_y().child(
        text(&info.primary)
            .key("switcher-primary")
            .font(look::selected_app_style())
            .color(look::text()),
    );
    if let Some(secondary) = &info.secondary {
        labels = labels
            .child(
                text("·")
                    .key("switcher-sep")
                    .font(look::selected_meta_style())
                    .color(look::faint()),
            )
            .child(
                text(secondary)
                    .key("switcher-secondary")
                    .font(look::selected_meta_style())
                    .color(look::quiet()),
            );
    }
    left = left.child(labels);

    let filter_pill = view.state.current_only.then(|| {
        let label = current_workspace(view).map_or_else(
            || "Current workspace only".to_owned(),
            |ws| format!("Workspace {ws} only"),
        );
        row()
            .key("switcher-filter")
            .h(20.0)
            .px(8.0)
            .radius(6.0)
            .fill(look::white(0.10))
            .border(view.hair, look::white(0.18))
            .center_y()
            .child(
                text(label)
                    .key("switcher-filter-text")
                    .font(look::filter_pill_style())
                    .color(look::text()),
            )
    });

    row()
        .key("switcher-top")
        .w_full()
        .h(22.0)
        .mb(14.0)
        .center_y()
        .child(left)
        .child(el().key("switcher-top-spacer").grow(1.0))
        .children(filter_pill)
}

struct SelectedSummary {
    bundle: Option<String>,
    primary: String,
    secondary: Option<String>,
}

fn selected_summary(view: &StageView<'_>) -> SelectedSummary {
    let Some(selection) = view.selected else {
        return SelectedSummary {
            bundle: None,
            primary: "No open windows".to_owned(),
            secondary: None,
        };
    };
    let ws = selection.workspace;
    let Some(target) = selection.target else {
        return SelectedSummary {
            bundle: None,
            primary: format!("Workspace {ws}"),
            secondary: Some("Empty".to_owned()),
        };
    };

    let (bundle, kind) = find_window_meta(view, ws, target);
    let app_name = bundle.as_deref().map_or_else(
        || format!("Workspace {ws}"),
        |id| {
            view.names
                .get(id)
                .cloned()
                .unwrap_or_else(|| apps::fallback_name(id))
        },
    );
    let secondary = match kind {
        Some(tag) => Some(format!("Workspace {ws} · {tag}")),
        None => Some(format!("Workspace {ws}")),
    };
    SelectedSummary {
        bundle,
        primary: app_name,
        secondary,
    }
}

fn find_window_meta(
    view: &StageView<'_>,
    workspace: WorkspaceId,
    target: SwitchWindowTarget,
) -> (Option<String>, Option<&'static str>) {
    for display in &view.state.snapshot.displays {
        for entry in &display.workspaces {
            if entry.workspace != workspace {
                continue;
            }
            match target {
                SwitchWindowTarget::Slot(slot) => {
                    if let Some(tile) = entry.tiles.iter().find(|t| t.tile.key == slot.0) {
                        let tag = entry.fullscreen.then_some("Fullscreen");
                        return (tile.tile.bundle.clone(), tag);
                    }
                }
                SwitchWindowTarget::Window(window_id) => {
                    if let Some(float) = entry.floating.iter().find(|f| f.window_id == window_id) {
                        return (float.bundle.clone(), Some("Floating"));
                    }
                }
            }
        }
    }
    let from_recent = view
        .state
        .snapshot
        .recent
        .iter()
        .find(|w| w.workspace == workspace && w.target == target)
        .and_then(|w| w.bundle.clone());
    (from_recent, None)
}

fn current_workspace(view: &StageView<'_>) -> Option<WorkspaceId> {
    view.state
        .snapshot
        .active
        .as_ref()
        .map(|w| w.workspace)
        .or_else(|| view.state.snapshot.displays.first().and_then(|d| d.visible))
}

fn next_mru_rank(view: &StageView<'_>) -> Option<usize> {
    let active_rank = view.state.snapshot.active.as_ref().and_then(|active| {
        view.state
            .snapshot
            .recent
            .iter()
            .position(|window| window == active)
    });
    match active_rank {
        Some(0) => (view.state.snapshot.recent.len() > 1).then_some(1),
        _ => (!view.state.snapshot.recent.is_empty()).then_some(0),
    }
}

fn cards_canvas(view: &StageView<'_>, layout: &CanvasLayout) -> El {
    let mut canvas = el()
        .key("switcher-canvas")
        .size(layout.width, layout.height);

    let next_rank = next_mru_rank(view);
    let current_ws = current_workspace(view);
    let active_ws = view.state.snapshot.active.as_ref().map(|w| w.workspace);

    for display in &layout.displays {
        if let Some(label_y) = display.label_y {
            canvas = canvas.child(display_header(display, label_y, active_ws));
        }
        for card in &display.cards {
            let dimmed = view.state.current_only && current_ws != Some(card.workspace);
            canvas = canvas.child(desk_card(view, card, next_rank, dimmed));
        }
    }

    if let Some(selection) = view.selected
        && let Some(ring) = layout
            .focus_ring_for(selection)
            .or_else(|| layout.screen_ring_for(selection.workspace))
    {
        canvas = canvas.child(focus_ring(ring, selection, view.still));
    }

    canvas
}

fn display_header(display: &DisplayLayout, label_y: f32, active_ws: Option<WorkspaceId>) -> El {
    let has_active = active_ws.is_some() && display.visible == active_ws;
    let mut header = row()
        .key(format!("display-label-{}", display.number))
        .absolute(0.0, label_y)
        .h(look::DISPLAY_LABEL_H)
        .gap(6.0)
        .center_y()
        .child(
            text(format!("Display {}", display.number))
                .key(format!("display-name-{}", display.number))
                .font(look::display_label_style())
                .color(if has_active {
                    look::quiet()
                } else {
                    look::faint()
                }),
        );
    if has_active {
        header = header.child(
            el().key(format!("display-dot-{}", display.number))
                .size(4.5, 4.5)
                .radius(2.25)
                .fill(look::white(0.55)),
        );
    }
    header
}

fn desk_card(
    view: &StageView<'_>,
    card: &CardLayout,
    next_rank: Option<usize>,
    dimmed: bool,
) -> El {
    let selected_here = view
        .selected
        .is_some_and(|sel| sel.workspace == card.workspace);

    let mut group = el()
        .key(format!("card-{}", card.workspace))
        .absolute(card.x, card.y)
        .size(card.width, card.total_h)
        .opacity(if dimmed { 0.38 } else { 1.0 })
        .opacity_motion(look::HOVER)
        .child(card_header(view, card, selected_here))
        .child(tiles::desk_screen(view, card, selected_here, next_rank));

    for float in &card.floats {
        group = group.child(tiles::float_chip(view, card.workspace, float, next_rank));
    }

    group
}

fn card_header(view: &StageView<'_>, card: &CardLayout, selected_here: bool) -> El {
    let (badge_fill, badge_ink) = if selected_here {
        (look::text(), look::ink_on_bright())
    } else if card.visible {
        (look::white(0.14), look::text())
    } else {
        (look::white(0.06), look::quiet())
    };
    let badge = row()
        .key(format!("ws-badge-{}", card.workspace))
        .h(18.0)
        .min_w(20.0)
        .px(6.0)
        .radius(5.0)
        .fill(badge_fill)
        .center()
        .child(
            text(card.workspace.to_string())
                .key(format!("ws-num-{}", card.workspace))
                .font(look::ws_badge_style(selected_here))
                .color(badge_ink),
        );

    let mut cues = row()
        .key(format!("ws-cues-{}", card.workspace))
        .gap(5.0)
        .center_y();
    if card.fullscreen {
        cues = cues.child(tiles::fullscreen_glyph(view.hair, selected_here));
    }
    if card.visible {
        cues = cues.child(
            el().key(format!("ws-vis-{}", card.workspace))
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(look::white(if selected_here { 0.85 } else { 0.50 })),
        );
    }

    row()
        .key(format!("ws-head-{}", card.workspace))
        .absolute(0.0, 0.0)
        .size(card.width, look::HEADER_H)
        .px(1.0)
        .center_y()
        .child(badge)
        .child(el().key(format!("ws-sp-{}", card.workspace)).grow(1.0))
        .child(cues)
}

/// The single springing selection focus ring, rendered above tiles with zero pointer capture so
/// clicks and hover pass cleanly to the targets underneath.
fn focus_ring(ring: RingTarget, selection: UiSwitcherSelection, still: bool) -> El {
    let key = if still {
        format!(
            "switcher-ring-{}-{:?}",
            selection.workspace, selection.target
        )
    } else {
        "switcher-focus-ring".to_owned()
    };
    let outset = look::RING_OUTSET;
    let glow = Shadow {
        y: 0.0,
        blur: 10.0,
        spread: 0.0,
        color: look::white(0.18),
        ..Shadow::default()
    };
    let mut el = el()
        .key(key)
        .absolute(ring.x - outset, ring.y - outset)
        .size(ring.w + 2.0 * outset, ring.h + 2.0 * outset)
        .radius(ring.radius + outset)
        .border(look::RING_STROKE, look::ring_stroke())
        .box_shadow(glow)
        .transition(Transition::opacity().springs(SETTLE))
        .a11y_hidden();
    if !still {
        el = el
            .motion(look::RING)
            .lead(look::RING_LEAD, look::RING_TRAIL);
    }
    el
}

fn footer(hair: f32) -> El {
    let hint = |key_id: &str, keycap: &str, label: &str| {
        row()
            .key(key_id)
            .gap(5.0)
            .center_y()
            .child(
                row()
                    .key(format!("{key_id}-cap"))
                    .h(17.0)
                    .min_w(18.0)
                    .px(5.0)
                    .radius(4.0)
                    .fill(look::white(0.075))
                    .border(hair, look::white(0.14))
                    .center()
                    .child(
                        text(keycap)
                            .key(format!("{key_id}-k"))
                            .font(look::keycap_style())
                            .color(look::quiet()),
                    ),
            )
            .child(
                text(label)
                    .key(format!("{key_id}-l"))
                    .font(look::hint_style())
                    .color(look::faint()),
            )
    };

    col()
        .key("switcher-footer-wrap")
        .w_full()
        .mt(14.0)
        .gap(10.0)
        .child(
            el().key("switcher-footer-rule")
                .w_full()
                .h(hair)
                .fill(look::white(0.08)),
        )
        .child(
            row()
                .key("switcher-footer")
                .w_full()
                .gap(14.0)
                .center_y()
                .child(hint("hint-tab", "Tab", "cycle"))
                .child(hint("hint-desk", "←→", "desks"))
                .child(hint("hint-bring", "M", "bring here"))
                .child(hint("hint-filter", "`", "this desk"))
                .child(hint("hint-esc", "Esc", "cancel")),
        )
}

pub(super) fn wire_target(
    element: El,
    live: bool,
    selection: UiSwitcherSelection,
    label: String,
) -> El {
    let element = element.role("button").label(label);
    if !live {
        return element;
    }
    element
        .cursor(Cursor::Pointer)
        .on_hover_change(move |overlay: &mut SwitcherOverlay, inside, _| {
            overlay.on_hover(selection, inside);
        })
        .on_press_tx(move |overlay: &mut SwitcherOverlay, _| {
            overlay.on_click(selection);
        })
}

pub(super) fn tile_a11y_label(
    view: &StageView<'_>,
    bundle: Option<&str>,
    workspace: WorkspaceId,
) -> String {
    match bundle {
        Some(bundle) => {
            let name = view
                .names
                .get(bundle)
                .cloned()
                .unwrap_or_else(|| apps::fallback_name(bundle));
            format!("Switch to {name} on workspace {workspace}")
        }
        None => format!("Switch to workspace {workspace}"),
    }
}

pub(super) fn app_icon(icons: &Icons, bundle: &str, size: f32) -> El {
    let base = el().key(format!("icon-{bundle}")).size(size, size);
    match icons.get(bundle) {
        Some(pixels) => base.pixels(pixels),
        None => {
            let initial = apps::fallback_name(bundle)
                .chars()
                .next()
                .map(String::from)
                .unwrap_or_default();
            base.radius(size * 0.24)
                .fill(look::white(0.16))
                .center()
                .child(
                    text(initial)
                        .font(rune::TextStyle::new((size * 0.58).max(7.0), 600.0))
                        .color(look::text()),
                )
        }
    }
}
