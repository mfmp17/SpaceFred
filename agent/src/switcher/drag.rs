//! Live drag-and-drop inside the open Desk Switcher: any tile, float orb or app icon can be
//! dragged onto another workspace's desk (tiled there) or onto the float orbs (floated on its own
//! workspace), where a round glass drop orb opens while dragging when nothing floats yet. Built on Rune's `on_drag` (Down, Move, Up): a press that
//! travels less than [`look::DRAG_SLOP`] is a click and commits as before; a drag shows a lifted
//! Liquid Glass ghost with the app and where it would land, lights the target, and on release asks
//! the worker to move the window while the switcher stays open on it.

use rune::{Cursor, Drag, El, Phase, col, row, text};
use spaceman::{
    app::{UiSwitcherApp, UiSwitcherDrop, UiSwitcherSelection, UiSwitcherState},
    window_mru::SwitchWindowTarget,
};

use super::{
    SwitcherAction, SwitcherOverlay,
    cards::{StageView, app_icon, app_name},
    layout::DropTarget,
    look,
    pill::StageLayout,
};

/// What a press picked up: a window, and its app for the ghost.
#[derive(Clone, Debug, PartialEq)]
pub struct DragSource {
    pub selection: UiSwitcherSelection,
    pub bundle: Option<String>,
}

impl DragSource {
    #[must_use]
    pub fn of(
        _state: &UiSwitcherState,
        selection: UiSwitcherSelection,
        bundle: Option<String>,
    ) -> Self {
        Self { selection, bundle }
    }

    fn floating(&self) -> bool {
        matches!(self.selection.target, Some(SwitchWindowTarget::Window(_)))
    }
}

/// One press under way, from Down to Up.
#[derive(Clone, Debug, PartialEq)]
pub struct DragState {
    pub source: DragSource,
    /// The pressed element's key, so a stray phase from another element is ignored.
    key: String,
    /// The press in stage space.
    press: (f32, f32),
    delta: (f32, f32),
    /// It travelled past the slop: a drag, not a click.
    pub moved: bool,
    pub target: Option<DropTarget>,
}

impl DragState {
    /// A drag held at stage point `point` over `target`, for Playground stills.
    #[must_use]
    pub fn fixture(source: DragSource, point: (f32, f32), target: Option<DropTarget>) -> Self {
        Self {
            source,
            key: String::new(),
            press: point,
            delta: (0.0, 0.0),
            moved: true,
            target,
        }
    }

    #[must_use]
    pub fn point(&self) -> (f32, f32) {
        (self.press.0 + self.delta.0, self.press.1 + self.delta.1)
    }

    /// `selection` is the window being dragged.
    #[must_use]
    pub fn lifts(&self, selection: UiSwitcherSelection) -> bool {
        self.moved && self.source.selection == selection
    }

    /// The dragged window belongs to `app`.
    #[must_use]
    pub fn is_from_app(&self, app: &UiSwitcherApp) -> bool {
        self.moved && app.windows.contains(&self.source.selection)
    }

    /// What letting go here asks for, or `None` when it would change nothing.
    #[must_use]
    pub fn drop(&self) -> Option<UiSwitcherDrop> {
        let selection = self.source.selection;
        let target = selection.target?;
        let (to, float) = match self.target? {
            DropTarget::Desk(workspace) => (workspace, false),
            DropTarget::Float => (selection.workspace, true),
        };
        let unchanged = to == selection.workspace && float == self.source.floating();
        (!unchanged).then_some(UiSwitcherDrop {
            workspace: selection.workspace,
            target,
            to,
            float: Some(float),
        })
    }

    /// What the ghost says letting go here does.
    #[must_use]
    pub fn label(&self) -> String {
        let floating = self.source.floating();
        let from = self.source.selection.workspace;
        match self.target {
            None => "Drop on a workspace".to_owned(),
            Some(DropTarget::Desk(ws)) if ws == from && !floating => {
                format!("Already on Workspace {ws}")
            }
            Some(DropTarget::Desk(ws)) if floating => format!("Tile on Workspace {ws}"),
            Some(DropTarget::Desk(ws)) => format!("Move to Workspace {ws}"),
            Some(DropTarget::Float) if floating => "Already floating".to_owned(),
            Some(DropTarget::Float) => format!("Float on Workspace {from}"),
        }
    }
}

impl SwitcherOverlay {
    /// One phase of a press on a tile, float orb or app icon whose top-left sits at `origin` in
    /// stage space; `start` is the press in the element's own points.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drag_step(
        &mut self,
        phase: Phase,
        start: (f32, f32),
        delta: (f32, f32),
        cancelled: bool,
        source: &DragSource,
        origin: (f32, f32),
        key: &str,
    ) {
        if !self.shown {
            self.drag = None;
            return;
        }
        match phase {
            Phase::Down => {
                self.drag = Some(DragState {
                    source: source.clone(),
                    key: key.to_owned(),
                    press: (origin.0 + start.0, origin.1 + start.1),
                    delta: (0.0, 0.0),
                    moved: false,
                    target: None,
                });
            }
            Phase::Move => {
                let Some(drag) = self.drag.as_mut().filter(|drag| drag.key == key) else {
                    return;
                };
                drag.delta = delta;
                let travelled = delta.0.abs().max(delta.1.abs()) >= look::DRAG_SLOP;
                drag.moved |= travelled && source.selection.target.is_some();
                if drag.moved {
                    let stage = StageLayout::build(&self.state, true);
                    let (x, y) = drag.point();
                    // The desk row is awake, so lifted, with its drop orb open, while anything
                    // drags.
                    let (cx, cy) = stage.canvas_origin;
                    drag.target = stage.canvas.drop_at(x - cx, y - (cy - look::DOCK_LIFT));
                }
            }
            Phase::Up => {
                let Some(drag) = self.drag.take().filter(|drag| drag.key == key) else {
                    return;
                };
                if cancelled {
                    return;
                }
                if !drag.moved {
                    self.on_click(source.selection);
                } else if let Some(drop) = drag.drop() {
                    (self.send)(SwitcherAction::Drop(drop));
                }
            }
        }
    }
}

/// Makes `element` (drawn with its top-left at `origin` in stage space) a drag source that
/// still commits on a plain click.
pub fn wire_drag(element: El, source: DragSource, origin: (f32, f32), key: String) -> El {
    element.on_drag(move |overlay: &mut SwitcherOverlay, d: &mut Drag, _| {
        overlay.drag_step(
            d.phase,
            (d.start_x, d.start_y),
            (d.dx, d.dy),
            d.cancelled(),
            &source,
            origin,
            &key,
        );
    })
}

/// The lifted glass ghost beside the pointer (below and to the right, or to the left near the
/// stage's right edge), so the target it lights stays in view: the app's icon, its name and
/// where it would land.
pub fn ghost(view: &StageView<'_>, drag: &DragState, stage_w: f32) -> El {
    let (x, y) = drag.point();
    let name = app_name(view, drag.source.bundle.as_deref());
    let label = drag.label();
    let text_w = super::pill::text_width(&name, 13.0, 600.0)
        .max(super::pill::text_width(&label, 11.5, 500.0));
    let width = 8.0 + look::GHOST_ICON + 10.0 + text_w + 16.0;
    let gx = if x + look::GHOST_OFFSET + width > stage_w + look::GHOST_OFFSET * 3.0 {
        x - look::GHOST_OFFSET - width
    } else {
        x + look::GHOST_OFFSET
    };
    let bundle = drag.source.bundle.as_deref();
    let icon = bundle.map_or_else(
        || rune::el().size(look::GHOST_ICON, look::GHOST_ICON),
        |bundle| app_icon(view.icons, bundle, look::GHOST_ICON),
    );
    let hot = drag.target.is_some() && drag.drop().is_some();
    let pal = view.pal;
    let ghost = row()
        .key("switcher-ghost")
        .absolute(gx, y + look::GHOST_OFFSET * 0.6)
        .h(look::GHOST_H)
        .pl(8.0)
        .pr(16.0)
        .gap(10.0)
        .center_y()
        .cursor(Cursor::Grabbing)
        .a11y_hidden()
        .raise();
    look::glass(ghost, look::GHOST_RADIUS, view.hair, pal, view.live)
        .child(icon.key("switcher-ghost-icon"))
        .child(
            col()
                .key("switcher-ghost-text")
                .gap(3.0)
                .child(
                    text(name)
                        .key("switcher-ghost-name")
                        .font(look::ghost_title_style())
                        .color(pal.text()),
                )
                .child(
                    text(label)
                        .key("switcher-ghost-label")
                        .font(look::ghost_meta_style())
                        .color(if hot { pal.text() } else { pal.quiet() }),
                ),
        )
}
