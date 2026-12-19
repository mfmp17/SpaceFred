//! The default Icons style: each workspace as its tabular number and the icons of its apps.
//! Nothing changes size; a concentric pill marker glides to the active group while inactive
//! groups sit calmly dimmed.

use rune::{Cursor, El, Spring, TextStyle, Tx, el, row, text};
use spaceman::{WorkspaceId, app::UiHudWorkspace};

use super::pill::{INNER, Icons, Track, app_icon, presence, rgba, srgb};
use crate::controls::Paint;

/// Inset from the capsule's inside edge to the first group: `EDGE - PAD = 6 pt`, matching the
/// marker's 6 pt vertical inset (`(INNER - MARKER_H) / 2`) for a concentric pill-in-pill.
pub const EDGE: f32 = 15.0;
pub const ICON: f32 = 16.0;
const ICON_GAP: f32 = 4.0;
/// From the number to its first icon.
const NUMBER_GAP: f32 = 6.0;
pub const GROUP_GAP: f32 = 18.0;
/// The marker's horizontal reach past the active group, and its height/radius.
pub const PAD: f32 = 9.0;
pub const MARKER_H: f32 = 30.0;
pub const MARKER_RADIUS: f32 = MARKER_H / 2.0;
/// From the capsule's outside edge to the marker: the capsule's radius less this is the marker's.
pub const MARKER_INSET: f32 = (super::pill::PILL_HEIGHT - MARKER_H) / 2.0;
const NUMBER_MIN_W: f32 = 10.0;
/// Keeps an empty workspace's active marker at least circular (`MARKER_H` wide).
const EMPTY_MIN_W: f32 = MARKER_H - 2.0 * PAD;
const DIM: f32 = 0.42;
const GROUP: Spring = Spring::new(0.095, 0.0);
/// One icon per app, so a workspace full of windows still fits.
const MAX_APPS: usize = 12;

/// Tabular figures, so a group's width doesn't change with its digit.
fn number_style() -> TextStyle {
    TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(13.0, 600.0).lh(16.0)
    }
}

/// Each app once, in stable layout order (tiles, then floating).
#[must_use]
pub fn apps(entry: &UiHudWorkspace) -> Vec<&str> {
    let mut apps: Vec<&str> = Vec::new();
    let tiles = entry.tiles.iter().filter_map(|tile| tile.bundle.as_deref());
    for bundle in tiles.chain(entry.floating.iter().map(String::as_str)) {
        if apps.len() == MAX_APPS {
            break;
        }
        if !apps.contains(&bundle) {
            apps.push(bundle);
        }
    }
    // If Fullscreen Layout has more than MAX_APPS distinct apps and the front window's
    // app was truncated past the cap, replace the final slot so the active pill still
    // shows a bright front icon rather than dimming all 12 visible icons.
    if entry.fullscreen
        && let Some(front_bundle) = entry.front().and_then(|tile| tile.bundle.as_deref())
        && !apps.contains(&front_bundle)
        && let Some(last) = apps.last_mut()
    {
        *last = front_bundle;
    }
    apps
}

/// Whether `bundle` sits behind the front window in an active Fullscreen Layout pill.
/// Inactive pills are already dimmed as a whole, and floating windows sit above the stack,
/// so only non-front tiled-only apps in the active Fullscreen pill dim.
#[must_use]
pub(super) fn is_behind_fullscreen(entry: &UiHudWorkspace, current: bool, bundle: &str) -> bool {
    if !current || !entry.fullscreen || entry.tiles.len() <= 1 {
        return false;
    }
    let Some(front_bundle) = entry.front().and_then(|tile| tile.bundle.as_deref()) else {
        return false;
    };
    bundle != front_bundle && !entry.floating.iter().any(|floating| floating == bundle)
}

fn number_width(label: &str) -> f32 {
    rune::text::advance(label, number_style())
        .ceil()
        .max(NUMBER_MIN_W)
}

fn group_width(number: f32, apps: usize) -> f32 {
    if apps == 0 {
        return number.max(EMPTY_MIN_W);
    }
    number + NUMBER_GAP + apps as f32 * ICON + (apps - 1) as f32 * ICON_GAP
}

#[cfg(test)]
pub fn track(
    entries: &[UiHudWorkspace],
    focus: Option<WorkspaceId>,
    icons: &Icons,
    p: Paint,
) -> Track {
    track_with_mode(entries, focus, None, icons, p, false)
}

pub fn track_with_mode(
    entries: &[UiHudWorkspace],
    focus: Option<WorkspaceId>,
    scrub: Option<(&[UiHudWorkspace], f32)>,
    icons: &Icons,
    _p: Paint,
    interactive: bool,
) -> Track {
    let mut x = EDGE;
    let mut marker = None;
    let mut cell_markers = Vec::with_capacity(entries.len());
    let mut cells = Vec::with_capacity(entries.len());
    for entry in entries {
        let label = entry.workspace.to_string();
        let number = number_width(&label);
        let apps = apps(entry);
        let width = group_width(number, apps.len());
        let cell_marker = [
            x - PAD,
            (INNER - MARKER_H) / 2.0,
            width + 2.0 * PAD,
            MARKER_H,
        ];
        cell_markers.push((entry.workspace, cell_marker));
        let current = Some(entry.workspace) == focus;
        if current {
            marker = Some(cell_marker);
        }
        cells.push(
            group(
                entry,
                &label,
                number,
                width,
                &apps,
                icons,
                current,
                interactive,
            )
            .absolute(x, 0.0)
            .w(width)
            .h(INNER)
            .opacity(if current { 1.0 } else { DIM })
            .opacity_motion(GROUP)
            .motion(GROUP)
            .transition(presence()),
        );
        x += width + GROUP_GAP;
    }
    if let Some((row_workspaces, position)) = scrub
        && let Some(interpolated) = super::pill::scrub_marker(row_workspaces, position, |ws| {
            cell_markers
                .iter()
                .find(|(id, _)| *id == ws)
                .map(|(_, rect)| *rect)
        })
    {
        marker = Some(interpolated);
    }
    let width = if entries.is_empty() {
        2.0 * EDGE
    } else {
        x - GROUP_GAP + EDGE
    };
    Track {
        width,
        marker,
        marker_radius: MARKER_RADIUS,
        cells,
    }
}

#[allow(clippy::too_many_arguments)]
fn group(
    entry: &UiHudWorkspace,
    label: &str,
    number: f32,
    width: f32,
    apps: &[&str],
    icons: &Icons,
    current: bool,
    interactive: bool,
) -> El {
    let workspace = entry.workspace;
    let digit_w = if apps.is_empty() { width } else { number };
    let digits = row().key("number").w(digit_w).h(16.0).center().child(
        text(label.to_owned())
            .font(number_style())
            .color(srgb(0xf4f4f6)),
    );
    let mut group = row().key(format!("ws{workspace}")).center_y();
    if interactive {
        group = group
            .role("button")
            .label(format!("Switch to workspace {workspace}"))
            .cursor(Cursor::Pointer)
            .hover_group()
            .on_hover_change(move |overlay: &mut super::HudOverlay, inside, _| {
                overlay.set_hovered_workspace(workspace, inside);
            })
            .on_press_tx(move |overlay: &mut super::HudOverlay, tx: &mut Tx| {
                overlay.switch_workspace(workspace, tx);
            })
            .child(
                el().key("hover")
                    .absolute(-PAD, (INNER - MARKER_H) / 2.0)
                    .size(width + 2.0 * PAD, MARKER_H)
                    .radius(MARKER_RADIUS)
                    .fill(rgba(0xffffff, 0.08))
                    .group_opacity(0.0, if current { 0.0 } else { 1.0 }),
            );
    }
    group = group.child(digits);
    if !apps.is_empty() {
        group = group.child(
            row()
                .key("apps")
                .pl(NUMBER_GAP)
                .gap(ICON_GAP)
                .center_y()
                .children(apps.iter().map(|bundle| {
                    let dimmed = is_behind_fullscreen(entry, current, bundle);
                    app_icon(icons, workspace, bundle, ICON, interactive)
                        .opacity(if dimmed { DIM } else { 1.0 })
                        .opacity_motion(GROUP)
                })),
        );
    }
    group
}
