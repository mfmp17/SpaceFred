//! Per-workspace frame-application tracking: constrained frames, freshly applied frames
//! awaiting bounce readback, and per-target attempt counts. Keeping all three in one table
//! guarantees every window removal, workspace clear, and slot prune updates them together.

use std::collections::{HashMap, HashSet};

use crate::{PhysicalWindowId, Rect};

use super::cycle::AppliedFrame;

#[derive(Default)]
pub(super) struct WorkspaceFrameState {
    pub(super) constrained: HashMap<PhysicalWindowId, (Rect, Rect)>,
    /// Target frames reported as `Applied` on the latest layout pass, awaiting
    /// observation readback. Electron apps accept `AXSize` writes synchronously
    /// and clamp to their aspect-ratio or size limits asynchronously afterward.
    pub(super) applied: HashMap<PhysicalWindowId, AppliedFrame>,
    /// Consecutive bounced or rejected applications per window for the same
    /// target frame; past `APPLY_ATTEMPT_LIMIT` the target is frozen.
    pub(super) apply_attempts: HashMap<PhysicalWindowId, (Rect, u8)>,
}

impl WorkspaceFrameState {
    pub(super) fn remove_window(&mut self, window: &PhysicalWindowId) {
        self.constrained.remove(window);
        self.applied.remove(window);
        self.apply_attempts.remove(window);
    }

    pub(super) fn retain_windows(&mut self, bound: &HashSet<PhysicalWindowId>) {
        self.constrained.retain(|window, _| bound.contains(window));
        self.applied.retain(|window, _| bound.contains(window));
        self.apply_attempts
            .retain(|window, _| bound.contains(window));
    }

    pub(super) fn clear(&mut self) {
        self.constrained.clear();
        self.applied.clear();
        self.apply_attempts.clear();
    }

    pub(super) fn clear_applied(&mut self) {
        self.applied.clear();
    }
}
