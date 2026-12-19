//! The top pill, at Tahoe `⌘Tab`'s exact geometry: 128 pt icons 6 pt apart in MRU order inside
//! 24 pt of clear Liquid Glass on every side (58 pt continuous corners), one flat selection
//! square inset `ceil(icon / 32)` into the selected icon (33.28 pt corners) that springs between
//! apps, its window dots tucked inside the square's bottom, and the app's name 8 pt above the
//! pill's bottom edge, centred under it (never a window title, nothing else on the line). Also
//! the stage geometry that floats the row of desk capsules and float orbs [`look::PILL_GAP`] below.

use rune::{Cursor, El, el, row, text};
use spaceman::app::{UiSwitcherApp, UiSwitcherSelection, UiSwitcherState};

use super::{
    SwitcherOverlay,
    cards::{StageView, app_icon, app_name},
    drag::{DragSource, wire_drag},
    layout::CanvasLayout,
    look,
};

/// The app row's geometry, in the pill's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillLayout {
    pub width: f32,
    /// The inset before the first icon: [`look::PILL_PAD`].
    pub pad: f32,
    pub height: f32,
    /// One app's icon image, and its column.
    pub icon: f32,
}

impl PillLayout {
    /// The row for `apps` apps: 128 pt icons 6 pt apart inside 24 pt of padding all round,
    /// the icons narrowing only once they and their gaps would pass [`look::ROW_MAX_W`].
    #[must_use]
    pub fn build(apps: usize) -> Self {
        let count = apps.max(1) as f32;
        let gaps = (count - 1.0) * look::ICON_GAP;
        let icon = look::ICON.min(((look::ROW_MAX_W - gaps) / count).floor());
        Self {
            width: 2.0 * look::PILL_PAD + count * icon + gaps,
            pad: look::PILL_PAD,
            height: 2.0 * look::PILL_PAD + icon,
            icon,
        }
    }

    /// How far the icons have narrowed: 1 at a full 128 pt.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.icon / look::ICON
    }

    /// The pill's continuous corner radius: 58 pt at full size.
    #[must_use]
    pub fn radius(&self) -> f32 {
        look::PILL_RADIUS * self.scale()
    }

    /// The selection square's continuous corner radius: 33.28 pt at full size.
    #[must_use]
    pub fn select_radius(&self) -> f32 {
        look::SELECT_RADIUS * self.scale()
    }

    /// How far the selection square sits inside its icon's rect: `ceil(icon / 32)`.
    #[must_use]
    pub fn select_inset(&self) -> f32 {
        (self.icon / look::SELECT_INSET_DIV).ceil()
    }

    /// The left edge of app `index`'s icon.
    #[must_use]
    pub fn cell_x(&self, index: usize) -> f32 {
        self.pad + index as f32 * (self.icon + look::ICON_GAP)
    }

    /// The selection square behind app `index`.
    #[must_use]
    pub fn square(&self, index: usize) -> [f32; 4] {
        let inset = self.select_inset();
        [
            self.cell_x(index) + inset,
            look::PILL_PAD + inset,
            self.icon - 2.0 * inset,
            self.icon - 2.0 * inset,
        ]
    }

    /// The top of the window dots in the icon's own space: inside the bottom of the selection
    /// square, [`look::PIP_ABOVE_SQUARE`] above its edge.
    #[must_use]
    pub fn pip_top(&self) -> f32 {
        self.icon - self.select_inset() - look::PIP_ABOVE_SQUARE - look::PIP
    }

    /// The top of the name's line: [`look::LABEL_BOTTOM`] above the pill's bottom edge.
    #[must_use]
    pub fn label_top(&self) -> f32 {
        self.height - look::LABEL_BOTTOM - look::LABEL_LINE
    }

    /// Where a name `text_w` wide sits when app `index` is selected (`None`: centred in the
    /// pill): centred on the icon, slid only as far as keeps it inside the pill's padding.
    #[must_use]
    pub fn label(&self, index: Option<usize>, text_w: f32) -> [f32; 2] {
        let w = (text_w + 8.0)
            .min(look::LABEL_MAX_W)
            .min(self.width - 2.0 * look::PILL_PAD);
        let centre = index.map_or(self.width / 2.0, |index| {
            self.cell_x(index) + self.icon / 2.0
        });
        let x = (centre - w / 2.0).clamp(look::PILL_PAD, self.width - look::PILL_PAD - w);
        [x, w]
    }
}

/// The app pill on top and the desk row centred under it.
#[derive(Clone, Debug, PartialEq)]
pub struct StageLayout {
    pub width: f32,
    pub height: f32,
    pub pill_x: f32,
    pub pill: PillLayout,
    /// The desk row's box, `[x, y, w, h]`: no glass of its own, only where the pointer wakes it.
    /// While a drag opens its drop orb it grows rightward only, so nothing on screen moves.
    pub dock: [f32; 4],
    /// The desk row canvas's top-left in stage space.
    pub canvas_origin: (f32, f32),
    pub canvas: CanvasLayout,
}

impl StageLayout {
    /// The stage, with the float drop orb open when `dragging`.
    #[must_use]
    pub fn build(state: &UiSwitcherState, dragging: bool) -> Self {
        let pill = PillLayout::build(state.apps.len());
        let canvas = CanvasLayout::build(&state.snapshot, dragging);
        let rest_w = canvas.width - canvas.pocket_w;
        let width = pill.width.max(rest_w);
        let dock_x = (width - rest_w) / 2.0;
        let dock_y = pill.height + look::PILL_GAP;
        Self {
            width,
            height: dock_y + canvas.height,
            pill_x: (width - pill.width) / 2.0,
            pill,
            dock: [dock_x, dock_y, canvas.width, canvas.height],
            canvas_origin: (dock_x, dock_y),
            canvas,
        }
    }
}

impl StageLayout {
    /// How far to drop the stage inside a box `room` tall so that, centred there, the pill
    /// lands at the box's vertical centre (where macOS draws `⌘Tab`) with the desks under it;
    /// short of room it rises only as far as keeps the desks inside.
    #[must_use]
    pub fn centring_lift(&self, room: f32) -> f32 {
        (self.height - self.pill.height)
            .min(room - self.height)
            .max(0.0)
    }
}

/// The app holding the selection, by its place in the row.
#[must_use]
pub fn selected_app(
    state: &UiSwitcherState,
    selected: Option<UiSwitcherSelection>,
) -> Option<usize> {
    let selected = selected?;
    selected.target?;
    state
        .apps
        .iter()
        .position(|app| app.windows.contains(&selected))
}

pub fn render_pill(view: &StageView<'_>, stage: &StageLayout) -> El {
    let layout = stage.pill;
    let selected = selected_app(view.state, view.selected);
    let mut pill = look::glass(
        el().key("switcher-pill")
            .absolute(stage.pill_x, 0.0)
            .size(layout.width, layout.height),
        layout.radius(),
        view.hair,
        view.pal,
        view.live,
    );
    if view.live {
        pill = pill.hit();
    }
    pill = pill.child(square(view, &layout, selected));
    for (index, app) in view.state.apps.iter().enumerate() {
        pill = pill.child(cell(view, stage, index, app, selected == Some(index)));
    }
    pill.child(label(view, &layout, selected))
}

/// The one flat square behind the selected app, as Tahoe draws it: a translucent fill, no
/// colour, rim, glow or light.
fn square(view: &StageView<'_>, layout: &PillLayout, selected: Option<usize>) -> El {
    let [x, y, w, h] = layout.square(selected.unwrap_or(0));
    let mut square = el()
        .key("switcher-select")
        .absolute(x, y)
        .size(w, h)
        .radius(layout.select_radius())
        .continuous_corners()
        .fill(view.pal.select())
        .opacity(match (selected.is_some(), view.drag.is_some()) {
            (false, _) => 0.0,
            (true, true) => 0.4,
            (true, false) => 1.0,
        })
        .opacity_motion(look::HOVER)
        .a11y_hidden();
    if !view.still && !view.fresh {
        square = square.motion(look::SELECT);
    }
    square
}

fn cell(
    view: &StageView<'_>,
    stage: &StageLayout,
    index: usize,
    app: &UiSwitcherApp,
    on: bool,
) -> El {
    let layout = &stage.pill;
    let x = layout.cell_x(index);
    let key = app
        .bundle
        .clone()
        .unwrap_or_else(|| format!("window-{index}"));
    let mut icon = app.bundle.as_deref().map_or_else(
        || el().size(layout.icon, layout.icon),
        |bundle| {
            let icons = if view.pill_icons.contains_key(bundle) {
                view.pill_icons
            } else {
                view.icons
            };
            app_icon(icons, bundle, layout.icon)
        },
    );
    icon = icon.key(format!("app-icon-{key}")).absolute(0.0, 0.0);
    if view.drag.as_ref().is_some_and(|drag| drag.is_from_app(app)) {
        icon = icon.opacity(0.36);
    }
    let mut cell = el()
        .key(format!("app-{key}"))
        .absolute(x, look::PILL_PAD)
        .size(layout.icon, layout.icon)
        .child(icon)
        .children(pips(view, layout, app, on));

    let selection = if on {
        view.selected
            .filter(|selected| app.windows.contains(selected))
    } else {
        None
    }
    .or_else(|| app.windows.first().copied());
    if let Some(selection) = selection {
        let name = app_name(view, app.bundle.as_deref());
        cell = cell
            .role("button")
            .label(format!("Switch to {name}"))
            .a11y_value(format!("{} windows", app.windows.len()));
        if view.live {
            let source = DragSource::of(view.state, selection, app.bundle.clone());
            cell = cell.cursor(Cursor::Grab).on_hover_change(
                move |overlay: &mut SwitcherOverlay, inside, _| {
                    overlay.on_app_hover(index, inside);
                },
            );
            cell = wire_drag(
                cell,
                source,
                (stage.pill_x + x, look::PILL_PAD),
                format!("app-{key}"),
            );
        }
    }
    cell
}

/// Delicate dots for an app with more than one window, tucked inside the bottom of its
/// square clear of the name; the selected window's dot is brighter.
fn pips(view: &StageView<'_>, layout: &PillLayout, app: &UiSwitcherApp, on: bool) -> Vec<El> {
    let count = app.windows.len().min(look::MAX_PIPS);
    if count < 2 {
        return Vec::new();
    }
    let lit = if on {
        view.selected
            .and_then(|selected| app.windows.iter().position(|window| *window == selected))
            .map(|at| at.min(count - 1))
    } else {
        None
    };
    let total = count as f32 * look::PIP + (count - 1) as f32 * look::PIP_GAP;
    let start = (layout.icon - total) / 2.0;
    (0..count)
        .map(|at| {
            let alpha = if lit == Some(at) {
                view.pal.pick(0.95, 0.80)
            } else {
                view.pal.pick(0.42, 0.32)
            };
            el().key(format!("pip-{at}"))
                .absolute(
                    start + at as f32 * (look::PIP + look::PIP_GAP),
                    layout.pip_top(),
                )
                .size(look::PIP, look::PIP)
                .radius(look::PIP / 2.0)
                .fill(view.pal.ink(alpha))
                .a11y_hidden()
        })
        .collect()
}

/// About how wide `text` sets in SF Pro at `size` and `weight`: the label only needs it to
/// centre under its icon, so an estimate a few points off is fine.
#[must_use]
pub fn text_width(text: &str, size: f32, weight: f32) -> f32 {
    let em: f32 = text
        .chars()
        .map(|c| match c {
            'i' | 'l' | 'j' | 't' | 'f' | 'r' | '.' | ',' | '·' | ' ' | '\'' | '|' | 'I' => 0.30,
            'm' | 'w' | 'M' | 'W' => 0.86,
            c if c.is_uppercase() || c.is_ascii_digit() => 0.64,
            _ => 0.54,
        })
        .sum();
    em * size * (1.0 + (weight - 500.0).max(0.0) / 2000.0)
}

/// The selected app's name alone, centred on its icon.
fn label(view: &StageView<'_>, layout: &PillLayout, selected: Option<usize>) -> El {
    let name = label_text(view);
    let [x, w] = layout.label(selected, text_width(&name, 13.0, 600.0));
    let mut line = row()
        .key("switcher-name")
        .absolute(x, layout.label_top())
        .size(w, look::LABEL_LINE)
        .center()
        .child(
            text(name)
                .key("switcher-name-app")
                .font(look::app_label_style())
                .color(view.pal.text())
                .shrink()
                .truncate(),
        );
    if !view.still && !view.fresh {
        line = line.motion(look::SELECT);
    }
    line
}

/// The app's name, or the workspace when the selection is an empty desk.
fn label_text(view: &StageView<'_>) -> String {
    let Some(selection) = view.selected else {
        return "No open windows".to_owned();
    };
    if selection.target.is_none() {
        return format!("Workspace {}", selection.workspace);
    }
    let bundle = view
        .state
        .apps
        .iter()
        .find(|app| app.windows.contains(&selection))
        .and_then(|app| app.bundle.as_deref());
    app_name(view, bundle)
}
