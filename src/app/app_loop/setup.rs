//! The setup tour's requests on the main loop: its inventory of open windows, the arrangement
//! that starts tiling, and its undo.

use crate::onboarding_plan::Arrangement;

use super::*;

/// Whether automatic tiling may start without the user asking for it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum TilingStart {
    /// Start now: Accessibility is granted and nothing is holding tiling.
    Now,
    /// Hold: the first-run setup tour is still open.
    AfterSetup,
    /// Hold: the user skipped setup before arranging, so Spaceman stays paused until resumed.
    PausedAfterSkip,
}

/// Automatic tiling's first start, held while a first-run setup tour is open or while the user
/// chose to skip setup before arranging.
///
/// The tour grants Accessibility while the user is still reading it, and the grant is noticed on
/// the next tick. Starting tiling then rearranges every window behind the setup window, so the
/// tour finishes first; skipping persists a pause until the user explicitly resumes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) struct TilingStartup {
    setup_tour_open: bool,
    paused_after_skip: bool,
}

impl TilingStartup {
    pub(in crate::app) const fn new(setup_tour_open: bool, paused_after_skip: bool) -> Self {
        Self {
            setup_tour_open,
            paused_after_skip,
        }
    }

    /// Accessibility became available, or the loop noticed it now.
    pub(in crate::app) fn accessibility_granted(&mut self) -> TilingStart {
        if self.setup_tour_open {
            TilingStart::AfterSetup
        } else if self.paused_after_skip {
            TilingStart::PausedAfterSkip
        } else {
            TilingStart::Now
        }
    }

    /// Whether an open setup or arrange-preview window currently holds tiling.
    pub(in crate::app) const fn held(&self) -> bool {
        self.setup_tour_open
    }

    /// Whether the user skipped setup before arranging and has not started tiling yet.
    pub(in crate::app) const fn paused_after_skip(&self) -> bool {
        self.paused_after_skip
    }

    /// Whether startup must stay paused rather than starting automatic tiling.
    pub(in crate::app) const fn prevents_startup(&self) -> bool {
        self.setup_tour_open || self.paused_after_skip
    }

    /// Records that the first-run tour ended without arranging, holding future starts paused.
    pub(in crate::app) fn mark_skipped(&mut self) {
        self.setup_tour_open = false;
        self.paused_after_skip = true;
    }

    /// Marks the Arrange preview open when resuming from a post-skip pause.
    pub(in crate::app) fn open_arrange_preview(&mut self) {
        self.setup_tour_open = true;
    }

    /// The first-run tour finished with arrangement, or headless `ctl resume` started tiling.
    pub(in crate::app) fn setup_finished(&mut self) -> TilingStart {
        self.setup_tour_open = false;
        self.paused_after_skip = false;
        TilingStart::Now
    }
}

/// What the setup tour has asked for and the worker has not taken yet.
#[derive(Default)]
pub(in crate::app) struct SetupRequests {
    inventory: bool,
    /// Applied as the first input once automatic tiling is on.
    arrangement: Option<Arrangement>,
    /// Preserves explicit-resume (`manual = true`) intent when `arrange()` or `FinishSetup`
    /// defers startup behind an in-flight restoration (e.g. `Undo & restore` → `Skip`).
    pending_manual_start: bool,
    /// Monotonic count of processed `UiAction::UndoArrangement` actions echoed on snapshots.
    undo_ack: u64,
}

impl SetupRequests {
    pub(super) const fn undo_ack(&self) -> u64 {
        self.undo_ack
    }

    pub(in crate::app) fn consume_manual_start(&mut self, manual: bool) -> bool {
        self.take_pending_manual_start() | manual
    }

    pub(super) fn clear_arrangement(&mut self) {
        self.arrangement = None;
    }

    pub(in crate::app) fn note_pending_manual_start(&mut self, manual: bool) {
        self.pending_manual_start |= manual;
    }

    pub(in crate::app) fn take_pending_manual_start(&mut self) -> bool {
        std::mem::take(&mut self.pending_manual_start)
    }
}

impl MainThreadAgent {
    pub(super) fn want_inventory(&mut self) {
        self.setup.inventory = true;
    }

    /// Asks the worker for the inventory once it is idle and may read windows.
    pub(super) fn send_wanted_inventory(&mut self) {
        if self.setup.inventory
            && self.accessibility
            && self.exit_intent.is_none()
            && !self.worker.is_busy()
            && !self.worker.is_restoring_or_pending()
            && self.worker.send_with_outputs(WorkerCommand::Inventory)
        {
            self.setup.inventory = false;
        }
    }

    /// Ends a first-run tour's hold without starting tiling: windows stay where they are,
    /// persisted across launches until the user resumes and confirms their arrangement.
    pub(super) fn skip_setup(&mut self) {
        self.setup.arrangement = None;
        self.setup.pending_manual_start = false;
        if self.automatic {
            self.startup_tiling.setup_finished();
            crate::config::clear_paused_after_skip();
            self.ui_dirty = true;
            return;
        }
        self.startup_tiling.mark_skipped();
        crate::config::record_paused_after_skip();
        if self.accessibility {
            clear_accessibility_required_error(&mut self.last_error);
        }
        self.awaiting_accessibility = !self.accessibility;
        self.release_hotkeys();
        if !self.accessibility {
            status_item::set_status(&permission_guide::paused_status());
        } else {
            status_item::set_status(self.paused_status());
        }
        self.ui_dirty = true;
    }

    /// Opens the Arrange preview board when the user manually resumes after skipping setup.
    pub(super) fn resume_via_arrange_preview(&mut self) {
        self.accessibility = macos::accessibility_trusted();
        self.awaiting_accessibility = !self.accessibility;
        self.startup_tiling.open_arrange_preview();
        status_item::set_status(self.paused_status());
        self.ui_dirty = false;
        self.publish_ui(false);
        if let Err(error) = (self.callbacks.open_arrange)() {
            self.startup_tiling.mark_skipped();
            status_item::set_status(&format!("Could not open Setup: {error}"));
            self.ui_dirty = true;
        }
    }

    /// Starts tiling, as finishing the tour does, with `arrangement` applied first.
    pub(super) fn arrange(&mut self, arrangement: Arrangement) {
        let manual = self.startup_tiling.paused_after_skip();
        self.setup.arrangement = Some(arrangement);
        self.startup_tiling.setup_finished();
        crate::config::clear_paused_after_skip();
        if self.automatic {
            self.queue_arrangement();
        } else if self.worker.is_restoring_or_pending() {
            // The normal gate starts tiling once restoration ends.
            self.setup.note_pending_manual_start(manual);
            self.awaiting_accessibility = true;
        } else {
            self.start_automatic(manual);
        }
        self.ui_dirty = true;
    }

    /// Queues a waiting arrangement ahead of the first retile. Called whenever tiling starts.
    pub(super) fn queue_arrangement(&mut self) {
        if let Some(arrangement) = self.setup.arrangement.take() {
            self.queue_worker_input(QueuedInput::Action(WorkerAction::Arrange(arrangement)));
        }
    }

    /// Pauses tiling and has the restore put back the frames the arrangement changed.
    pub(super) fn undo_arrangement(&mut self) {
        self.setup.undo_ack = self.setup.undo_ack.wrapping_add(1);
        self.setup.arrangement = None;
        self.setup.pending_manual_start = false;
        self.awaiting_accessibility = false;
        self.stop_automatic_and_restore(RestoreKind::Undo);
        status_item::set_status(if self.worker.is_busy() {
            "Paused"
        } else {
            "Paused · worker unavailable"
        });
    }
}
