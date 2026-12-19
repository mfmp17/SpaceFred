//! Focus intent as one automaton. Accessibility reports focus asynchronously:
//! after Spaceman asks for a window it can keep reporting the window focus
//! left (or nothing) for a few cycles, and a hidden window can keep focus
//! after its workspace is switched away. Every reader asks the tracker what
//! focus *effectively* is, so commands, focus follow, history and diagnostics
//! never disagree about which window a lagging report stands for.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::workspace::WorkspaceId;
use crate::{AppInstanceId, PhysicalWindowId};

mod chosen;
mod cues;
mod hover;
mod recent;
mod requests;
mod target;

pub(super) use chosen::EmptyChoice;

/// How long Accessibility may keep reporting the previously focused window
/// after a focus command. App activation is asynchronous, so a second ⌥L
/// pressed in that window would otherwise step from the stale window and land
/// on the same target again.
pub(super) const FOCUS_SETTLE: Duration = Duration::from_millis(250);

/// How long after Spaceman focuses a window its app may still hand focus to
/// another of its windows on a different workspace without any user input.
/// Activation can lag well past [FOCUS_SETTLE] (#737).
pub(super) const SIBLING_HANDOFF: Duration = Duration::from_millis(1500);

/// How long after a failed focus follow a macOS Space change may still explain it.
pub(super) const FAILED_FOLLOW_RETRY_WINDOW: Duration = Duration::from_secs(3);

/// Focus Spaceman just requested, until Accessibility reports it.
#[derive(Clone, Debug)]
pub(super) struct FocusRequest {
    pub(super) target: PhysicalWindowId,
    /// Reports Accessibility may still give while the target takes focus: the
    /// window focus left and earlier targets in a run of quick presses.
    pub(super) stale: Vec<Option<PhysicalWindowId>>,
    pub(super) issued_at: Instant,
}

/// The last window Spaceman focused, kept after its request settles: an app
/// that activates late can still hand focus to a sibling (#737).
#[derive(Clone, Debug)]
struct Handoff {
    target: PhysicalWindowId,
    issued_at: Instant,
    /// Siblings already refocused away from, once each.
    reclaimed: Vec<PhysicalWindowId>,
}

/// Focus left behind by a workspace switch, a move or a rollback. Focus follow
/// ignores it until Accessibility reports a different focus, so a hidden window
/// that keeps (or has not yet lost) focus cannot pull its workspace back.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct DepartureGuard {
    pub(super) window: Option<PhysicalWindowId>,
    /// The frontmost application then, for when Accessibility reports no
    /// focused window for it (or one that is not frontmost).
    pub(super) app: Option<AppInstanceId>,
    /// Keeps rescuing a guarded off-screen modal whose rescue failed transiently even across an
    /// in-flight focus request or past the 3 s Space-slide window.
    pub(super) modal_rescue_pending: bool,
    /// Window and workspace that departed on a `focused = None` cycle when a fallback
    /// focus replaced `shown_focus`, so a delayed handoff to that app's parked sibling
    /// is still guarded until this departure guard clears (#906).
    pub(super) departed: Option<(PhysicalWindowId, WorkspaceId)>,
}

#[derive(Clone, Debug, Default)]
pub(super) enum FocusPhase {
    /// Accessibility and Spaceman agree; an outside activation is followed.
    #[default]
    Synced,
    /// Spaceman asked for the request's target; reports it explains stand for it.
    InFlight {
        request: FocusRequest,
        departure: Option<DepartureGuard>,
    },
    /// Focus left behind; only a fresh, different report ends the guard.
    GuardedDeparture {
        guard: DepartureGuard,
        /// When a focus follow that failed (not cancelled) began (for the 3 s Space-slide retry).
        failed_follow_at: Option<Instant>,
    },
}

/// The workspace focused now and the one before it, across displays:
/// Option+Tab bounces between them wherever they live.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WorkspaceHistory {
    pub(super) current: Option<WorkspaceId>,
    pub(super) previous: Option<WorkspaceId>,
}

#[derive(Debug, Default)]
pub(super) struct FocusTracker {
    phase: FocusPhase,
    history: WorkspaceHistory,
    /// An empty workspace chosen on another display while a window there kept focus.
    empty_choice: Option<EmptyChoice>,
    /// The last focus Spaceman requested, for a late sibling handoff.
    handoff: Option<Handoff>,
    /// Restored Fullscreen Layout workspaces whose front tile is raised again
    /// on their first cycle after a restart.
    fullscreen_restore: HashSet<WorkspaceId>,
    /// Where mouse follows focus last put the pointer. Focus follows mouse never
    /// counts the pointer resting there as a hover, so the two cannot feed each other.
    last_warp: Option<(i32, i32)>,
    /// Managed windows by accepted focus, across workspaces: the Desk Switcher's order.
    mru: crate::window_mru::WindowMru,
    /// The last accepted focus and the shown workspace it sat on, managed or
    /// not: a floating or ignored window never leads the history above, and a
    /// closed float leaves it at once, yet closing either can hand focus to a
    /// parked sibling (#906).
    shown_focus: Option<(PhysicalWindowId, WorkspaceId)>,
    /// Whether `shown_focus` is currently live (false while retained across a
    /// `focused = None` cycle for the set-aside sibling-focus guard).
    shown_focus_live: bool,
    /// Of `shown_focus` and a guarded departure, those an observation has
    /// listed as windows. A transient popup (an `AXUnknown` menu such as
    /// Chrome's profile menu) is never listed, so its closing is the user
    /// choosing something in it, not macOS handing focus on (#970).
    listed_focus: Vec<PhysicalWindowId>,
    /// When focus (or an explicit workspace choice / consumed desktop click) was last
    /// established, so passive empty-desktop click detection only reacts to newer clicks.
    last_focus_at: Option<Instant>,
}

impl FocusRequest {
    fn live(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.issued_at) < FOCUS_SETTLE
    }

    /// A report that stands for the target while it settles: nothing at all
    /// (Accessibility could not say, #398) or a window this request left behind.
    fn explains(&self, reported: Option<&PhysicalWindowId>) -> bool {
        reported.is_none() || self.stale.iter().any(|entry| entry.as_ref() == reported)
    }
}

impl FocusTracker {
    pub(super) fn with_fullscreen_restore(workspaces: HashSet<WorkspaceId>) -> Self {
        Self {
            fullscreen_restore: workspaces,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) const fn phase(&self) -> &FocusPhase {
        &self.phase
    }

    /// Makes the request in flight look by older (tests only).
    #[cfg(test)]
    pub(super) fn age_request(&mut self, by: Duration) {
        if let FocusPhase::InFlight { request, .. } = &mut self.phase {
            request.issued_at -= by;
        }
    }

    #[cfg(test)]
    pub(super) fn guarded_app(&self) -> Option<&AppInstanceId> {
        self.guard().and_then(|guard| guard.app.as_ref())
    }

    #[cfg(test)]
    pub(super) fn restore_fullscreen_on(&mut self, workspace: WorkspaceId) {
        self.fullscreen_restore.insert(workspace);
    }

    #[cfg(test)]
    pub(super) fn restores_any_fullscreen(&self) -> bool {
        !self.fullscreen_restore.is_empty()
    }

    /// Mouse follows focus just moved the pointer to `point`.
    pub(super) const fn note_warp(&mut self, point: (i32, i32)) {
        self.last_warp = Some(point);
    }

    /// The pointer is at `point` now. Once it has left the last warp point, a
    /// later return there is the user's own movement, not a warp (#522).
    pub(super) fn note_pointer(&mut self, point: Option<(i32, i32)>) {
        if point.is_some() && self.last_warp != point {
            self.last_warp = None;
        }
    }

    /// Whether the pointer resting at `point` is where Spaceman last warped it,
    /// and if so forgets that warp. The main thread reports a rest only once
    /// and only after the pointer moved, so the first hover at the warp point is
    /// the warp's own and any later one there is the user coming back (#522).
    pub(super) fn take_warp(&mut self, point: (i32, i32)) -> bool {
        self.last_warp.take_if(|warp| *warp == point).is_some()
    }

    /// The request still settling at now.
    pub(super) fn in_flight(&self, now: Instant) -> Option<&FocusRequest> {
        match &self.phase {
            FocusPhase::InFlight { request, .. } if request.live(now) => Some(request),
            _ => None,
        }
    }

    /// The window focus effectively is: the in-flight target while
    /// Accessibility gives a report the request explains, else the report.
    pub(super) fn effective(
        &self,
        now: Instant,
        reported: Option<PhysicalWindowId>,
    ) -> Option<PhysicalWindowId> {
        match self.in_flight(now) {
            Some(request) if request.explains(reported.as_ref()) => Some(request.target.clone()),
            _ => reported,
        }
    }

    /// Whether the report is one the in-flight request explains, so it says
    /// nothing about where the user put focus.
    pub(super) fn explains(&self, now: Instant, reported: Option<&PhysicalWindowId>) -> bool {
        self.in_flight(now)
            .is_some_and(|request| request.explains(reported))
    }

    /// [Self::effective], then settles the request: it ends once
    /// Accessibility reports its target, a focus it does not explain, or it
    /// times out. A departure guard it carried stays.
    pub(super) fn resolve(
        &mut self,
        now: Instant,
        reported: Option<PhysicalWindowId>,
    ) -> Option<PhysicalWindowId> {
        let effective = self.effective(now, reported.clone());
        if let FocusPhase::InFlight { request, .. } = &self.phase
            && !(request.live(now) && request.explains(reported.as_ref()))
        {
            self.end_request();
        }
        if effective.is_none() {
            self.shown_focus_live = false;
        }
        effective
    }

    /// Records that Spaceman focused the target, superseding any request still
    /// settling: its target and stale reports become stale for this one, along
    /// with what Accessibility may keep reporting (left).
    pub(super) fn request(
        &mut self,
        now: Instant,
        target: PhysicalWindowId,
        left: impl IntoIterator<Item = Option<PhysicalWindowId>>,
    ) {
        let mut stale = Vec::new();
        let departure = match std::mem::take(&mut self.phase) {
            FocusPhase::Synced => None,
            FocusPhase::GuardedDeparture { guard, .. } => Some(guard),
            FocusPhase::InFlight { request, departure } => {
                if request.live(now) {
                    stale = request.stale;
                    stale.push(Some(request.target));
                }
                departure
            }
        };
        stale.extend(left);
        // Spaceman focused a window, which ends any choice of an empty workspace.
        self.empty_choice = None;
        self.handoff = Some(Handoff {
            target: target.clone(),
            issued_at: now,
            reclaimed: Vec::new(),
        });
        let mut unique = Vec::with_capacity(stale.len());
        for entry in stale {
            if entry.as_ref() != Some(&target) && !unique.contains(&entry) {
                unique.push(entry);
            }
        }
        self.phase = FocusPhase::InFlight {
            request: FocusRequest {
                target,
                stale: unique,
                issued_at: now,
            },
            departure,
        };
    }

    /// The in-flight target when `reported` is another window of the target's
    /// app: activating an app can make its own last key window focused instead
    /// of the one Spaceman raised (#534).
    pub(super) fn sibling_target(
        &self,
        now: Instant,
        reported: &PhysicalWindowId,
    ) -> Option<PhysicalWindowId> {
        self.in_flight(now)
            .filter(|request| request.target != *reported && request.target.app == reported.app)
            .map(|request| request.target.clone())
    }

    /// With no request in flight, the last target Spaceman focused and when,
    /// while `reported` is another window of its app that has not taken focus
    /// from it yet and the handoff window is open (#737).
    pub(super) fn late_sibling_target(
        &self,
        now: Instant,
        reported: &PhysicalWindowId,
    ) -> Option<(PhysicalWindowId, Instant)> {
        if self.in_flight(now).is_some() {
            return None;
        }
        self.handoff
            .as_ref()
            .filter(|handoff| {
                now.saturating_duration_since(handoff.issued_at) < SIBLING_HANDOFF
                    && handoff.target != *reported
                    && handoff.target.app == reported.app
                    && !handoff.reclaimed.contains(reported)
            })
            .map(|handoff| (handoff.target.clone(), handoff.issued_at))
    }

    /// Lets `reported` stand for the in-flight target until the request
    /// settles at its original deadline. Returns whether it is newly added.
    pub(super) fn explain_as_target(&mut self, reported: &PhysicalWindowId) -> bool {
        let FocusPhase::InFlight { request, .. } = &mut self.phase else {
            return false;
        };
        if request
            .stale
            .iter()
            .any(|entry| entry.as_ref() == Some(reported))
        {
            return false;
        }
        request.stale.push(Some(reported.clone()));
        if let Some(handoff) = &mut self.handoff
            && handoff.target == request.target
            && !handoff.reclaimed.contains(reported)
        {
            handoff.reclaimed.push(reported.clone());
        }
        true
    }

    /// Spaceman focused the handoff's target again after `reported` took
    /// focus from it late: `reported` stands for the target for one more
    /// settle, keeping any departure guard. The handoff window does not move,
    /// and `reported` is not refocused away from again.
    pub(super) fn reclaim_late(&mut self, now: Instant, reported: &PhysicalWindowId) {
        let Some(handoff) = &mut self.handoff else {
            return;
        };
        handoff.reclaimed.push(reported.clone());
        let target = handoff.target.clone();
        let departure = match std::mem::take(&mut self.phase) {
            FocusPhase::Synced => None,
            FocusPhase::GuardedDeparture { guard, .. } => Some(guard),
            FocusPhase::InFlight { departure, .. } => departure,
        };
        self.phase = FocusPhase::InFlight {
            request: FocusRequest {
                target,
                stale: vec![Some(reported.clone())],
                issued_at: now,
            },
            departure,
        };
    }

    /// Forgets the request, keeping any departure guard it carried.
    pub(super) fn end_request(&mut self) {
        self.phase = match std::mem::take(&mut self.phase) {
            FocusPhase::InFlight {
                departure: Some(guard),
                ..
            } => FocusPhase::GuardedDeparture {
                guard,
                failed_follow_at: None,
            },
            FocusPhase::InFlight { .. } => FocusPhase::Synced,
            other => other,
        };
    }

    pub(super) fn guard(&self) -> Option<&DepartureGuard> {
        match &self.phase {
            FocusPhase::Synced => None,
            FocusPhase::InFlight { departure, .. } => departure.as_ref(),
            FocusPhase::GuardedDeparture { guard, .. } => Some(guard),
        }
    }

    /// The window a departure guard holds back, if any.
    pub(super) fn guarded_window(&self) -> Option<&PhysicalWindowId> {
        self.guard().and_then(|guard| guard.window.as_ref())
    }

    /// Guards the focus left behind, keeping any request in flight.
    pub(super) fn guard_departure(&mut self, guard: DepartureGuard) {
        match &mut self.phase {
            FocusPhase::InFlight { departure, .. } => *departure = Some(guard),
            phase => {
                *phase = FocusPhase::GuardedDeparture {
                    guard,
                    failed_follow_at: None,
                };
            }
        }
    }

    /// Attaches the departed `(window, workspace)` to the active departure guard.
    pub(super) fn set_guard_departed(&mut self, departed: (PhysicalWindowId, WorkspaceId)) {
        match &mut self.phase {
            FocusPhase::InFlight {
                departure: Some(guard),
                ..
            }
            | FocusPhase::GuardedDeparture { guard, .. } => guard.departed = Some(departed),
            _ => {}
        }
    }

    /// Drops the departure guard: Accessibility reported a new focus.
    pub(super) fn clear_guard(&mut self) {
        match &mut self.phase {
            FocusPhase::InFlight { departure, .. } => *departure = None,
            phase => *phase = FocusPhase::Synced,
        }
    }

    /// Removes matching windows from an in-flight focus request's `stale` list (used when a
    /// departing app returns onto screen within `FOCUS_SETTLE` so its child modal can rescue).
    pub(super) fn prune_stale_matching(
        &mut self,
        mut drop_window: impl FnMut(&PhysicalWindowId) -> bool,
    ) {
        if let FocusPhase::InFlight { request, .. } = &mut self.phase {
            request
                .stale
                .retain(|entry| entry.as_ref().is_none_or(|window| !drop_window(window)));
        }
    }

    /// Whether this report is still the focus left behind (or one a request in
    /// flight explains), so focus follow must not chase it. When the focused
    /// window is missing or lags the frontmost app, the app is the evidence;
    /// with neither reported nothing has changed.
    pub(super) fn holds_back(
        &self,
        now: Instant,
        focused: Option<&PhysicalWindowId>,
        frontmost: Option<&AppInstanceId>,
        focused_is_frontmost: bool,
    ) -> bool {
        if focused.is_some() && self.explains(now, focused) {
            return true;
        }
        let guard = self.guard().cloned().unwrap_or_default();
        if focused_is_frontmost {
            focused == guard.window.as_ref()
        } else if let Some(frontmost) = frontmost {
            guard.app.as_ref() == Some(frontmost)
        } else {
            true
        }
    }

    /// A focus follow failed; a Space slide may still explain it.
    pub(super) fn follow_failed(&mut self, started: Instant) {
        let guard = self.guard().cloned().unwrap_or_default();
        self.phase = FocusPhase::GuardedDeparture {
            guard,
            failed_follow_at: Some(started),
        };
    }

    /// Marks the guarded window as needing continued off-screen modal rescue retries independently
    /// of the 3 s Space-slide `failed_follow_at` timer.
    pub(super) fn mark_modal_rescue_pending(&mut self) {
        match &mut self.phase {
            FocusPhase::GuardedDeparture { guard, .. } => guard.modal_rescue_pending = true,
            FocusPhase::InFlight {
                departure: Some(guard),
                ..
            } => guard.modal_rescue_pending = true,
            _ => {
                self.phase = FocusPhase::GuardedDeparture {
                    guard: DepartureGuard {
                        modal_rescue_pending: true,
                        ..DepartureGuard::default()
                    },
                    failed_follow_at: None,
                };
            }
        }
    }

    pub(super) fn clear_modal_rescue_pending(&mut self) {
        match &mut self.phase {
            FocusPhase::GuardedDeparture { guard, .. }
            | FocusPhase::InFlight {
                departure: Some(guard),
                ..
            } => guard.modal_rescue_pending = false,
            _ => {}
        }
    }

    pub(super) const fn modal_rescue_pending(&self) -> bool {
        matches!(
            &self.phase,
            FocusPhase::GuardedDeparture {
                guard: DepartureGuard {
                    modal_rescue_pending: true,
                    ..
                },
                ..
            }
        )
    }

    pub(super) const fn allows_modal_rescue_retry(&self) -> bool {
        self.failed_follow_at().is_some() || self.modal_rescue_pending()
    }

    /// Whether `window` is currently held back as a departing focus (either in `DepartureGuard`
    /// or as a stale report of an in-flight focus request) and not awaiting modal rescue retry.
    pub(super) fn guards_departing_window(&self, now: Instant, window: &PhysicalWindowId) -> bool {
        !self.allows_modal_rescue_retry()
            && (self.guard().and_then(|g| g.window.as_ref()) == Some(window)
                || self.explains(now, Some(window)))
    }

    pub(super) const fn failed_follow_at(&self) -> Option<Instant> {
        match &self.phase {
            FocusPhase::GuardedDeparture {
                failed_follow_at, ..
            } => *failed_follow_at,
            _ => None,
        }
    }

    pub(super) fn forget_failed_follow(&mut self) {
        if let FocusPhase::GuardedDeparture {
            failed_follow_at, ..
        } = &mut self.phase
        {
            *failed_follow_at = None;
        }
    }

    pub(super) const fn history(&self) -> WorkspaceHistory {
        self.history
    }

    pub(super) const fn last_focus_at(&self) -> Option<Instant> {
        self.last_focus_at
    }

    pub(super) fn note_focus_at(&mut self, now: Instant) {
        self.last_focus_at = Some(now);
    }

    pub(super) const fn mru(&self) -> &crate::window_mru::WindowMru {
        &self.mru
    }

    pub(super) const fn mru_mut(&mut self) -> &mut crate::window_mru::WindowMru {
        &mut self.mru
    }

    /// The last accepted focus on a shown workspace, and that workspace.
    pub(super) const fn shown_focus(&self) -> Option<&(PhysicalWindowId, WorkspaceId)> {
        self.shown_focus.as_ref()
    }

    /// The accepted focus on a shown workspace while it is still live (not
    /// retained across a `focused = None` cycle for the sibling-focus guard).
    pub(super) fn live_shown_focus(&self) -> Option<&(PhysicalWindowId, WorkspaceId)> {
        self.shown_focus_live
            .then_some(self.shown_focus.as_ref())
            .flatten()
    }

    pub(super) fn note_shown_focus(&mut self, window: PhysicalWindowId, workspace: WorkspaceId) {
        self.shown_focus = Some((window, workspace));
        self.shown_focus_live = true;
    }

    /// Records which of the shown focus and a guarded departure `listed`
    /// reports as observed windows, forgetting any that is neither any more.
    pub(super) fn note_listed_focus(&mut self, listed: impl Fn(&PhysicalWindowId) -> bool) {
        let tracked: Vec<PhysicalWindowId> = self
            .shown_focus
            .iter()
            .chain(self.guard().and_then(|guard| guard.departed.as_ref()))
            .map(|(window, _)| window.clone())
            .collect();
        self.listed_focus.retain(|window| tracked.contains(window));
        for window in tracked {
            if !self.listed_focus.contains(&window) && listed(&window) {
                self.listed_focus.push(window);
            }
        }
    }

    /// Whether an observation listed `window` while it was the shown focus or
    /// a guarded departure.
    pub(super) fn was_listed(&self, window: &PhysicalWindowId) -> bool {
        self.listed_focus.contains(window)
    }

    pub(super) fn clear_live_shown_focus(&mut self) {
        self.shown_focus_live = false;
    }

    pub(super) fn forget_shown_focus(&mut self) {
        self.shown_focus = None;
        self.shown_focus_live = false;
    }

    /// Remembers that the workspace took focus. The first record after a launch
    /// seeds the previous workspace from seed, so Option+Tab works at once.
    pub(super) fn record_workspace(
        &mut self,
        workspace: WorkspaceId,
        seed: impl FnOnce() -> Option<WorkspaceId>,
    ) {
        if self
            .empty_choice
            .as_ref()
            .is_some_and(|choice| choice.workspace != workspace)
        {
            self.empty_choice = None;
        }
        if self.history.current == Some(workspace) {
            return;
        }
        self.history.previous = match self.history.current {
            Some(current) => Some(current),
            None => seed().filter(|previous| *previous != workspace),
        };
        self.history.current = Some(workspace);
    }

    pub(super) fn restores_fullscreen(&self, workspace: WorkspaceId) -> bool {
        self.fullscreen_restore.contains(&workspace)
    }

    pub(in crate::app) fn in_flight_stale(&self) -> Vec<Option<PhysicalWindowId>> {
        match &self.phase {
            FocusPhase::InFlight { request, .. } => {
                let mut stale = request.stale.clone();
                let target = Some(request.target.clone());
                if !stale.contains(&target) {
                    stale.push(target);
                }
                stale
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn settle_fullscreen(&mut self, workspace: WorkspaceId) {
        self.fullscreen_restore.remove(&workspace);
    }

    pub(in crate::app) fn rehome_workspace(&mut self, source: WorkspaceId, target: WorkspaceId) {
        if source == target {
            return;
        }
        if self.history.current == Some(source) {
            self.history.current = Some(target);
        }
        if self.history.previous == Some(source) {
            self.history.previous = Some(target);
        }
        if self.history.current.is_some() && self.history.current == self.history.previous {
            self.history.previous = None;
        }
        if self
            .empty_choice
            .as_ref()
            .is_some_and(|choice| choice.workspace == source)
        {
            self.empty_choice = None;
        }
        if self.fullscreen_restore.remove(&source) {
            self.fullscreen_restore.insert(target);
        }
        if let Some((_, workspace)) = &mut self.shown_focus
            && *workspace == source
        {
            *workspace = target;
        }
        if let FocusPhase::InFlight {
            departure: Some(guard),
            ..
        }
        | FocusPhase::GuardedDeparture { guard, .. } = &mut self.phase
            && let Some((_, workspace)) = &mut guard.departed
            && *workspace == source
        {
            *workspace = target;
        }
    }
}

#[cfg(test)]
mod tests;
