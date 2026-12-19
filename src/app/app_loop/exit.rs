//! Bounded restoration before a quit or an AppKit termination.
//!
//! Quitting (`⌘Q`, `spaceman ctl quit`, a signal) and AppKit termination (logout, restart,
//! shutdown) restore every parked window first. Restoration can stall: while the screen is
//! locked Accessibility reports every window gone, and an app may clamp or refuse the move.
//! Without a bound the 1 s retry runs forever and the Mac can't log out. After
//! [`QUIT_RESTORE_DEADLINE`] Spaceman stops retrying and exits anyway. Nothing is lost: a
//! parked window's record leaves `parked-windows.json` only once its restore succeeds and the
//! removal is on disk, so whatever is still parked restores at the next launch. A worker that
//! is gone can't restore at all, so the exit goes ahead at once on the same terms.
//!
//! `Restart` and `Update` stay running instead (`restart.rs`): they would relaunch into a
//! Mac with windows still off screen.

use std::time::{Duration, Instant};

use super::*;

/// How long a quit or AppKit termination retries restoring parked windows before exiting
/// with the rest left in `parked-windows.json`.
pub(super) const QUIT_RESTORE_DEADLINE: Duration = Duration::from_secs(15);
/// How much longer a restoration already in flight at the deadline may finish.
pub(super) const QUIT_IN_FLIGHT_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PendingQuit {
    deadline: Instant,
}

impl PendingQuit {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            deadline: now + QUIT_RESTORE_DEADLINE,
        }
    }
}

/// Why a quit goes ahead with windows still parked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum QuitExpiry {
    /// The deadline passed with no restoration in flight.
    GaveUp,
    /// A restoration still in flight outlived the grace after the deadline.
    Abandoned,
    /// The worker is gone, so nothing can restore.
    WorkerGone,
}

/// A quit or termination still exits when the worker can't restore: blocking it would leave
/// Spaceman unquittable short of `kill -9`, and `parked-windows.json` is already on disk.
pub(super) fn exits_without_worker(
    exit_intent: Option<ExitIntent>,
    worker: &WorkerDispatch,
) -> bool {
    matches!(exit_intent, Some(ExitIntent::Quit | ExitIntent::Terminate)) && worker.is_gone()
}

/// Ends `pending` and says why once a `Quit` or `Terminate` must exit without every
/// window restored. Any other intent (or none) clears `pending`: it belongs to quits only.
pub(super) fn expire_pending_quit(
    now: Instant,
    pending: &mut Option<PendingQuit>,
    exit_intent: Option<ExitIntent>,
    worker: &WorkerDispatch,
) -> Option<QuitExpiry> {
    let active = (*pending)?;
    let expiry = if !matches!(exit_intent, Some(ExitIntent::Quit | ExitIntent::Terminate)) {
        *pending = None;
        return None;
    } else if worker.is_gone() {
        QuitExpiry::WorkerGone
    } else if now < active.deadline {
        return None;
    } else if !worker.is_busy() {
        QuitExpiry::GaveUp
    } else if now >= active.deadline + QUIT_IN_FLIGHT_GRACE {
        QuitExpiry::Abandoned
    } else {
        return None;
    };
    *pending = None;
    Some(expiry)
}

impl MainThreadAgent {
    /// Exits a quit or termination whose restoration can't finish; see the module docs.
    pub(super) fn check_quit_deadline(&mut self, now: Instant) -> Option<TickOutcome> {
        let expiry =
            expire_pending_quit(now, &mut self.pending_quit, self.exit_intent, &self.worker)?;
        match expiry {
            QuitExpiry::GaveUp | QuitExpiry::Abandoned => log_event!(
                "quitting with windows still parked: restoration did not finish within {}s{}; \
                 parked-windows.json keeps them for the next launch",
                QUIT_RESTORE_DEADLINE.as_secs(),
                if expiry == QuitExpiry::Abandoned {
                    " (a restore was still running)"
                } else {
                    ""
                }
            ),
            QuitExpiry::WorkerGone => log_event!(
                "quitting without restoring: the worker is gone; parked-windows.json is kept on \
                 disk and restores at the next launch"
            ),
        }
        self.next_restore_retry = None;
        if !self.worker.is_gone() {
            // Its state flush follows whatever restore is in flight.
            self.worker.stop();
        }
        Some(if self.exit_intent == Some(ExitIntent::Terminate) {
            TickOutcome::TerminateAppKit
        } else {
            termination::allow_next();
            TickOutcome::Quit
        })
    }

    /// The worker can't take the restoration an exit waits on. A quit or termination still
    /// exits (on the next tick, through [`Self::check_quit_deadline`]) with
    /// `parked-windows.json` untouched; a restart or update stays running.
    pub(super) fn cancel_unavailable_exit(&mut self) {
        if exits_without_worker(self.exit_intent, &self.worker) {
            self.pending_quit
                .get_or_insert_with(|| PendingQuit::new(Instant::now()));
            self.ui_dirty = true;
            status_item::set_status("Quitting · parked windows restore at next launch");
            return;
        }
        self.pending_quit = None;
        self.pending_restart = None;
        self.resume_after_update = false;
        if self.exit_intent.take() == Some(ExitIntent::Terminate) {
            termination::cancel_pending();
        }
        self.last_error = Some("Exit blocked because window restoration is unavailable".into());
        self.ui_dirty = true;
        status_item::set_status("Exit blocked · restoration unavailable");
    }

    /// Quitting with an update ready installs it for the next launch. Called
    /// only once every parked window is restored; a failure never holds the quit.
    pub(super) fn install_update_on_quit(&self) {
        match self.updater.install_on_quit() {
            Some(Ok(version)) => log_event!("update {version} installed; it starts next launch"),
            Some(Err(error)) => log_event!("update install at quit failed: {error}"),
            None => {}
        }
    }

    /// The update couldn't be installed after windows were restored: stay
    /// running and resume tiling as it was.
    pub(super) fn update_failed(&mut self, error: &str) {
        log_event!("update install failed: {error}");
        self.finish_update_without_exit(format!("{UPDATE_FAILED_PREFIX}{error}"), true);
    }
}

#[cfg(test)]
pub(super) fn retrying_worker() -> (WorkerDispatch, std::sync::mpsc::Receiver<WorkerCommand>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut worker = WorkerDispatch::new(tx);
    worker.request_restore(RestoreKind::Restore);
    worker.defer_restore_retry();
    (worker, rx)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_stalled_quit_or_terminate_exits_at_the_deadline() {
        for intent in [ExitIntent::Quit, ExitIntent::Terminate] {
            let (worker, _rx) = retrying_worker();
            let start = Instant::now();
            let mut pending = Some(PendingQuit::new(start));
            let before = start + QUIT_RESTORE_DEADLINE - Duration::from_millis(1);
            assert_eq!(
                expire_pending_quit(before, &mut pending, Some(intent), &worker),
                None
            );
            assert!(pending.is_some());
            assert_eq!(
                expire_pending_quit(
                    start + QUIT_RESTORE_DEADLINE,
                    &mut pending,
                    Some(intent),
                    &worker
                ),
                Some(QuitExpiry::GaveUp)
            );
            assert_eq!(pending, None);
        }
    }

    #[test]
    fn a_restore_in_flight_at_the_deadline_gets_a_bounded_grace() {
        let (tx, _rx) = mpsc::channel();
        let mut worker = WorkerDispatch::new(tx);
        worker.request_restore(RestoreKind::Restore);
        assert!(worker.is_busy());
        let start = Instant::now();
        let mut pending = Some(PendingQuit::new(start));
        let deadline = start + QUIT_RESTORE_DEADLINE;
        let intent = Some(ExitIntent::Quit);
        assert_eq!(
            expire_pending_quit(deadline, &mut pending, intent, &worker),
            None
        );
        let late = deadline + QUIT_IN_FLIGHT_GRACE - Duration::from_millis(1);
        assert_eq!(
            expire_pending_quit(late, &mut pending, intent, &worker),
            None
        );
        // The result arrives with windows still parked: exit now rather than retry.
        let (finished, _finished_rx) = retrying_worker();
        assert_eq!(
            expire_pending_quit(late, &mut pending, intent, &finished),
            Some(QuitExpiry::GaveUp)
        );
        // A restore that never returns is abandoned once the grace ends.
        let mut pending = Some(PendingQuit::new(start));
        assert_eq!(
            expire_pending_quit(
                deadline + QUIT_IN_FLIGHT_GRACE,
                &mut pending,
                intent,
                &worker
            ),
            Some(QuitExpiry::Abandoned)
        );
        assert_eq!(pending, None);
    }

    #[test]
    fn a_gone_worker_lets_quit_and_terminate_exit_immediately() {
        for intent in [ExitIntent::Quit, ExitIntent::Terminate] {
            let (tx, rx) = mpsc::channel();
            drop(rx);
            let mut worker = WorkerDispatch::new(tx);
            worker.request_restore(RestoreKind::Restore);
            assert!(worker.is_gone());
            assert!(!worker.is_busy());
            let start = Instant::now();
            let mut pending = Some(PendingQuit::new(start));
            assert_eq!(
                expire_pending_quit(start, &mut pending, Some(intent), &worker),
                Some(QuitExpiry::WorkerGone)
            );
            assert_eq!(pending, None);
        }
    }

    #[test]
    fn only_quit_and_terminate_exit_past_a_gone_worker() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        let mut gone = WorkerDispatch::new(tx);
        assert!(!gone.send_restore());
        assert!(gone.is_gone());
        let (alive, _rx) = retrying_worker();
        for intent in [ExitIntent::Quit, ExitIntent::Terminate] {
            assert!(exits_without_worker(Some(intent), &gone));
            assert!(!exits_without_worker(Some(intent), &alive));
        }
        // A restart or update would relaunch with windows still parked: it stays blocked.
        for intent in [Some(ExitIntent::Restart), Some(ExitIntent::Update), None] {
            assert!(!exits_without_worker(intent, &gone));
        }
    }

    #[test]
    fn restart_and_update_never_take_the_quit_deadline() {
        for intent in [Some(ExitIntent::Restart), Some(ExitIntent::Update), None] {
            let (worker, _rx) = retrying_worker();
            let start = Instant::now();
            let mut pending = Some(PendingQuit::new(start));
            assert_eq!(
                expire_pending_quit(
                    start + QUIT_RESTORE_DEADLINE + QUIT_IN_FLIGHT_GRACE,
                    &mut pending,
                    intent,
                    &worker
                ),
                None
            );
            assert_eq!(pending, None);
        }
    }

    #[test]
    fn the_quit_deadline_is_well_inside_logouts_patience() {
        // macOS cancels a logout an app holds for long; restart's 45 s is the outer bound.
        assert!(QUIT_RESTORE_DEADLINE + QUIT_IN_FLIGHT_GRACE < restart::RESTART_RESTORE_DEADLINE);
    }
}
