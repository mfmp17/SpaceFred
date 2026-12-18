//! `[labs] window_overlay`, the main thread's half: the [`InputSupervisor`] samples the chord
//! each tick from the event system's modifier and button state (no Accessibility) and hides it
//! on any key or hotkey; this asks the worker for what the overlay shows: once ahead of the
//! reveal, so the overlay shows the moment the hold completes, and again whenever a result may
//! have moved its windows.
//!
//! [`InputSupervisor`]: crate::input_supervisor::InputSupervisor

use super::*;
use crate::window_overlay::HoldChange;

#[derive(Default)]
pub(in crate::app) struct WindowOverlay {
    /// A snapshot is queued for the worker and has not come back.
    snapshot_pending: bool,
    /// What the worker read while the chord was held and the overlay had yet to show.
    warm: Option<UiWindowOverlay>,
}

impl MainThreadAgent {
    /// A worker result while tiling: shows what it carries for the overlay (or keeps it for the
    /// reveal while the chord is still being held), or asks for a fresh reading, since the
    /// result may have moved the overlay's windows.
    pub(super) fn window_overlay_result(&mut self, result: Result<Option<&UiWindowOverlay>, ()>) {
        let Ok(overlay) = result else {
            if !self.pending_inputs.has_window_overlay_snapshot() {
                self.window_overlay.snapshot_pending = false;
            }
            return;
        };
        let hold = self.input.overlay_hold();
        match overlay {
            Some(overlay) => {
                self.window_overlay.snapshot_pending = false;
                if hold.is_shown() {
                    let news = UiWindowOverlayNews::Show(overlay.clone());
                    self.bridge.publish_window_overlay(news);
                } else if hold.is_armed() {
                    self.window_overlay.warm = Some(overlay.clone());
                }
            }
            None if hold.is_shown() => self.request_window_overlay(),
            None if self.window_overlay.warm.take().is_some() => self.request_window_overlay(),
            None => {}
        }
    }

    /// What the supervisor's sample or interruption changed.
    pub(super) fn window_overlay_changed(&mut self, change: Option<HoldChange>) {
        match change {
            Some(HoldChange::Warm) => self.request_window_overlay(),
            Some(HoldChange::Show) => match self.window_overlay.warm.take() {
                Some(overlay) => self
                    .bridge
                    .publish_window_overlay(UiWindowOverlayNews::Show(overlay)),
                None => self.request_window_overlay(),
            },
            Some(HoldChange::Hide) => {
                self.window_overlay.snapshot_pending = false;
                self.window_overlay.warm = None;
                self.bridge
                    .publish_window_overlay(UiWindowOverlayNews::Hide);
            }
            None => {}
        }
        let hold = self.input.overlay_hold();
        if !hold.is_armed() && !hold.is_shown() {
            // The hold went to a shortcut or was let go: what was read for it is stale.
            self.window_overlay.snapshot_pending = false;
            self.window_overlay.warm = None;
        }
        self.sync_focus_cues();
    }

    pub(super) fn reset_window_overlay(&mut self) {
        self.window_overlay.snapshot_pending = false;
        self.window_overlay.warm = None;
    }

    fn request_window_overlay(&mut self) {
        if !std::mem::replace(&mut self.window_overlay.snapshot_pending, true) {
            let snapshot = WorkerAction::WindowOverlay(WindowOverlayCommand::Snapshot);
            if self
                .admit_worker_input(QueuedInput::Action(snapshot))
                .is_err()
            {
                self.window_overlay.snapshot_pending = false;
            }
        }
    }
}
