//! Structural and weight edits on an [`Engine`]'s layout tree.

use crate::{
    PhysicalWindowId, Settings,
    layout_tree::{LayoutTree, Minimums},
};

use super::{Engine, WindowMinimums};

impl Engine {
    pub(crate) fn toggle_axis(&mut self) {
        if let Some(mut layout) = self.ghost_stage.as_ref().map(|stage| stage.layout.clone()) {
            layout.toggle_root_axis();
            self.commit_ghost_stage_layout(layout);
            return;
        }
        self.layout.toggle_root_axis();
        self.commit_layout();
    }

    pub(crate) fn swap_windows(
        &mut self,
        first: &PhysicalWindowId,
        second: &PhysicalWindowId,
    ) -> bool {
        let Some(second) = self.slot_for_window(second) else {
            return false;
        };
        self.edit_requested(first, |layout, first| layout.swap(first, second))
    }

    /// Reads a window the user resized to `current` as the split boundaries it moved.
    pub(crate) fn resize_window(
        &mut self,
        window: &PhysicalWindowId,
        current: crate::Rect,
        settings: &Settings,
        minimums: &WindowMinimums,
    ) -> bool {
        let canvas = settings.canvas();
        let current = settings.spacing.untile(current);
        self.edit_weights(window, settings, minimums, |layout, slot, floors| {
            layout.resize_within(slot, current, canvas, floors)
        })
    }

    pub(crate) fn resize_focused_tile(
        &mut self,
        window: &PhysicalWindowId,
        direction: crate::ResizeDirection,
        amount: i32,
        settings: &Settings,
        minimums: &WindowMinimums,
    ) -> bool {
        let canvas = settings.canvas();
        self.edit_weights(window, settings, minimums, |layout, slot, floors| {
            layout.resize_by_within(slot, direction, amount, canvas, floors)
        })
    }

    pub(crate) fn balance_focused_parent(
        &mut self,
        window: &PhysicalWindowId,
        settings: &Settings,
        minimums: &WindowMinimums,
    ) -> bool {
        let canvas = settings.canvas();
        self.edit_weights(window, settings, minimums, |layout, slot, floors| {
            layout.balance_within(slot, canvas, floors)
        })
    }

    /// Resize the focused window so its frame is `points` along `axis`: the tile's cell is the
    /// window plus the inner gap.
    pub(crate) fn resize_focused_tile_to(
        &mut self,
        window: &PhysicalWindowId,
        axis: crate::Axis,
        points: i32,
        settings: &Settings,
        minimums: &WindowMinimums,
    ) -> bool {
        let canvas = settings.canvas();
        let cell = settings.spacing.untile(crate::Rect {
            x: 0,
            y: 0,
            width: points,
            height: points,
        });
        let target = match axis {
            crate::Axis::Horizontal => cell.width,
            crate::Axis::Vertical => cell.height,
        };
        self.edit_weights(window, settings, minimums, |layout, slot, floors| {
            layout.resize_to_within(slot, axis, target, canvas, floors)
        })
    }

    /// Splits or re-orients the requested layout along `direction` only when
    /// doing so changes its split structure. A temporary minimum-width fit can
    /// make an outward directional move look perpendicular while recreating the
    /// same saved shape; returning `false` lets `reorder_focused` cross displays.
    pub(crate) fn create_implicit_split(
        &mut self,
        window: &PhysicalWindowId,
        direction: crate::Direction,
    ) -> bool {
        let Some(slot) = self.slot_for_window(window) else {
            return false;
        };
        if let Some(base) = self.ghost_stage.as_ref().map(|stage| stage.layout.clone()) {
            let mut layout = base.clone();
            if !layout.create_implicit_split(slot, direction) || !layout.regroups(&base) {
                return false;
            }
            self.commit_ghost_stage_layout(layout);
            return true;
        }
        let mut layout = self.layout.clone();
        if !layout.create_implicit_split(slot, direction) || !layout.regroups(&self.layout) {
            return false;
        }
        self.layout = layout;
        self.commit_layout();
        true
    }

    /// Docks `window` into a full-span half-size column or row along `direction`.
    pub(crate) fn dock_window_at_edge(
        &mut self,
        window: &PhysicalWindowId,
        direction: crate::Direction,
    ) -> bool {
        self.edit_requested(window, |layout, slot| {
            layout.create_implicit_split(slot, direction)
        })
    }

    pub(crate) fn move_window_relative(
        &mut self,
        moved: &PhysicalWindowId,
        target: &PhysicalWindowId,
        direction: crate::Direction,
    ) -> bool {
        let Some(target) = self.slot_for_window(target) else {
            return false;
        };
        self.edit_requested(moved, |layout, moved| {
            layout.move_relative(moved, target, direction)
        })
    }

    /// Edits the layout on display, a fit included, and saves it. Only for
    /// size edits through a fit that keeps the requested grouping (see
    /// `edit_weights`); structural edits go through `edit_requested`.
    fn edit_shown(
        &mut self,
        slot: crate::SlotId,
        op: impl FnOnce(&mut LayoutTree, crate::SlotId) -> bool,
    ) -> bool {
        let mut layout = self.display_layout().clone();
        if !op(&mut layout, slot) {
            return false;
        }
        if self.ghost_stage.is_some() {
            self.commit_ghost_stage_layout(layout);
            return true;
        }
        self.layout = layout;
        self.commit_layout();
        true
    }

    /// Edits the requested layout, never the temporary fit on display, so a
    /// structural edit made while a fit stacks tiles does not save the stack.
    fn edit_requested(
        &mut self,
        window: &PhysicalWindowId,
        op: impl FnOnce(&mut LayoutTree, crate::SlotId) -> bool,
    ) -> bool {
        let Some(slot) = self.slot_for_window(window) else {
            return false;
        };
        if let Some(mut layout) = self.ghost_stage.as_ref().map(|stage| stage.layout.clone()) {
            if !op(&mut layout, slot) {
                return false;
            }
            self.commit_ghost_stage_layout(layout);
            return true;
        }
        let mut layout = self.layout.clone();
        if !op(&mut layout, slot) {
            return false;
        }
        self.layout = layout;
        self.commit_layout();
        true
    }

    /// Edits tile sizes. While the display shows an automatic grouping the
    /// requested layout lacks, the edit changes only that temporary fit:
    /// saving it would make the grouping permanent.
    ///
    /// Every tile keeps its window's known minimum size and, past the inner
    /// gap, at least `MIN_TILE_EXTENT` of its own frame (#407, #408, #409).
    fn edit_weights(
        &mut self,
        window: &PhysicalWindowId,
        settings: &Settings,
        minimums: &WindowMinimums,
        op: impl FnOnce(&mut LayoutTree, crate::SlotId, Minimums<'_>) -> bool,
    ) -> bool {
        let Some(slot) = self.slot_for_window(window) else {
            return false;
        };
        let known = self.slot_minimums(settings, minimums);
        let floors = Minimums {
            known: Some(&known),
            floor: crate::layout_tree::MIN_TILE_EXTENT + settings.spacing.inner.max(0),
        };
        if let Some(stage) = &mut self.ghost_stage {
            if let Some(tree) = stage
                .fit
                .as_mut()
                .and_then(|fit| fit.tree.as_mut())
                .filter(|tree| tree.regroups(&stage.layout))
            {
                let mut edited = tree.clone();
                if !op(&mut edited, slot, floors) {
                    return false;
                }
                *tree = edited;
                self.invalidate();
                return true;
            }
            return self.edit_shown(slot, |layout, slot| op(layout, slot, floors));
        }
        let requested = &self.layout;
        let Some(tree) = self
            .fit
            .as_mut()
            .and_then(|fit| fit.tree.as_mut())
            .filter(|tree| tree.regroups(requested))
        else {
            return self.edit_shown(slot, |layout, slot| op(layout, slot, floors));
        };
        let mut edited = tree.clone();
        if !op(&mut edited, slot, floors) {
            return false;
        }
        *tree = edited;
        self.invalidate();
        true
    }
}
