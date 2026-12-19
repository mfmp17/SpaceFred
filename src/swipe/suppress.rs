//! Pure, fail-open scroll-wheel suppression for active workspace swipes and their
//! bounded post-lift momentum tail (#832).
//!
//! Ordinary two-finger scrolling, discrete mouse scroll wheels, vertical trackpad
//! gestures, non-configured finger counts, and pointer drags pass through untouched
//! in `O(1)` without allocations or blocking calls.

use super::{DOMINANCE, Fingers, MAX_FINGERS, STALE_SECONDS, TouchReport, centroid};

/// Minimum horizontal travel (as a fraction of trackpad width, `1%`) with horizontal
/// dominance before an unfired candidate touch locks in scroll suppression, ignoring
/// stationary resting contacts and palm jitter.
const SCROLL_LOCK_DISTANCE: f64 = 0.01;

/// Maximum time after a recognized workspace swipe ends during which residual
/// inertial momentum (`MomentumPhase != None`) may be suppressed before failing open.
const MOMENTUM_DEADLINE_SECONDS: f64 = 0.6;

/// Short post-lift tail / cross-stream timestamp skew tolerance (`50 ms`).
const POST_LIFT_TAIL_SECONDS: f64 = 0.05;

/// Maximum duration (`150 ms`) that reduced/changed contacts after a fired swipe can
/// count as release peel-off before disarming so continuous two-finger scrolling runs.
const PEEL_MAX_SECONDS: f64 = 0.15;

/// Direct finger-on-trackpad phase of a continuous `ScrollWheel` event
/// (`CGEventField::ScrollWheelEventScrollPhase` / `CGScrollPhase`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ScrollPhase {
    /// No direct-touch phase (`0`, e.g. inertial momentum or discrete wheels).
    #[default]
    None,
    /// Contacts resting before scroll direction commits (`kCGScrollPhaseMayBegin = 128`).
    MayBegin,
    /// Direct trackpad scroll started (`kCGScrollPhaseBegan = 1`).
    Began,
    /// Direct trackpad scroll continuing (`kCGScrollPhaseChanged = 2`).
    Changed,
    /// Direct trackpad scroll ended as contacts lifted (`kCGScrollPhaseEnded = 4`).
    Ended,
    /// Direct trackpad scroll cancelled by macOS (`kCGScrollPhaseCancelled = 8`).
    Cancelled,
    /// Any other raw `CGScrollPhase` value.
    Other(u32),
}

impl ScrollPhase {
    /// Maps a raw `CGScrollPhase` integer field value to [`ScrollPhase`].
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::Began,
            2 => Self::Changed,
            4 => Self::Ended,
            8 => Self::Cancelled,
            128 => Self::MayBegin,
            other => Self::Other(other),
        }
    }
}

/// Post-lift inertial coasting phase of a continuous `ScrollWheel` event
/// (`CGEventField::ScrollWheelEventMomentumPhase` / `CGMomentumScrollPhase`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MomentumPhase {
    /// Not a momentum event (`kCGMomentumScrollPhaseNone = 0`).
    #[default]
    None,
    /// First inertial frame after contacts lifted (`kCGMomentumScrollPhaseBegin = 1`).
    Begin,
    /// Ongoing inertial coasting (`kCGMomentumScrollPhaseContinue = 2`).
    Continue,
    /// Final inertial frame (`kCGMomentumScrollPhaseEnd = 3`).
    End,
    /// Any other raw `CGMomentumScrollPhase` value.
    Other(u32),
}

impl MomentumPhase {
    /// Maps a raw `CGMomentumScrollPhase` integer field value to [`MomentumPhase`].
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::Begin,
            2 => Self::Continue,
            3 => Self::End,
            other => Self::Other(other),
        }
    }
}

/// Pure summary of one `CGEventType::ScrollWheel` event.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollEvent {
    /// `true` for continuous pixel-scrolling devices (trackpads); `false` for
    /// discrete notched mouse wheels, which always pass through untouched.
    pub is_continuous: bool,
    /// Direct-touch scroll phase.
    pub phase: ScrollPhase,
    /// Post-lift inertial scroll phase.
    pub momentum: MomentumPhase,
    /// Horizontal pixel delta.
    pub delta_x: f64,
    /// Vertical pixel delta.
    pub delta_y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum TouchState {
    #[default]
    Idle,
    Active {
        start_x: f64,
        start_y: f64,
        last_at: f64,
        horizontal: bool,
        vertical: bool,
        fired: bool,
        peeling_since: Option<f64>,
        saw_scroll_began: bool,
    },
    /// Disqualified gesture (e.g. 4->3 drop or 5+ contacts before firing): disarmed
    /// until every finger lifts so remaining fingers never masquerade as a fresh swipe.
    Spent { last_at: f64 },
}

/// Pure, `O(1)`, fail-open gate deciding whether a `ScrollWheel` event belongs to
/// a recognized workspace swipe or its immediate inertial momentum tail.
#[derive(Clone, Debug)]
pub struct ScrollSuppressor {
    fingers: Fingers,
    touch: TouchState,
    /// `true` while an interactive HUD scrub holds fingers active (extending the
    /// motionless touch timeout to `SCRUB_HOLD_STALE_SECONDS`).
    scrub_hold: bool,
    /// `(lifted_at, deadline)` window suppressing inertial momentum and immediate
    /// post-lift tail after a recognized workspace swipe lifts.
    momentum_window: Option<(f64, f64)>,
    /// `true` when an early non-horizontal `ScrollPhase::Began` passed through to
    /// the app during an active touch, so a closing zero-delta `Ended`/`Cancelled`
    /// is allowed through once without leaking inertial momentum.
    unclosed_scroll_began: bool,
}

impl Default for ScrollSuppressor {
    fn default() -> Self {
        Self::new(Fingers::Three)
    }
}

impl ScrollSuppressor {
    /// Creates a suppressor watching swipes with `fingers` contacts.
    #[must_use]
    pub const fn new(fingers: Fingers) -> Self {
        Self {
            fingers,
            touch: TouchState::Idle,
            scrub_hold: false,
            momentum_window: None,
            unclosed_scroll_began: false,
        }
    }

    /// Configured workspace-swipe finger count (`Three` or `Four`).
    #[must_use]
    pub const fn fingers(&self) -> Fingers {
        self.fingers
    }

    /// Updates the configured workspace-swipe finger count; resets any active gate
    /// if the count changed.
    pub fn set_fingers(&mut self, fingers: Fingers) {
        if self.fingers != fingers {
            self.fingers = fingers;
            self.reset();
        }
    }

    /// Marks whether an interactive HUD scrub is actively holding fingers on the trackpad.
    pub fn set_scrub_hold(&mut self, scrub_hold: bool) {
        self.scrub_hold = scrub_hold;
    }

    const fn active_stale_seconds(&self) -> f64 {
        if self.scrub_hold {
            super::SCRUB_HOLD_STALE_SECONDS
        } else {
            STALE_SECONDS
        }
    }

    /// Ultra-fast `O(1)` check: `false` during all idle, two-finger, or disqualified
    /// states so `ScrollWheel` callbacks can return before reading any event fields.
    #[must_use]
    pub const fn is_armed(&self) -> bool {
        matches!(self.touch, TouchState::Active { .. }) || self.momentum_window.is_some()
    }

    /// Immediately fails open, clearing both active touch and momentum suppression.
    pub fn reset(&mut self) {
        self.touch = TouchState::Idle;
        self.scrub_hold = false;
        self.momentum_window = None;
        self.unclosed_scroll_began = false;
    }

    /// Immediately fails open when a pointer button is pressed or dragged.
    pub fn pointer_pressed(&mut self) {
        self.reset();
    }

    /// Inspects the raw `TouchReport` before `TouchFilter`'s partial-report hold:
    /// two or more fresh contacts (by `Began` phase or all-new touch identities) at a
    /// non-configured finger count disarm immediately.
    pub fn note_raw_report(&mut self, report: TouchReport<'_>, all_new: bool) {
        let count = report.touching.len();
        if count >= 2
            && (report.began == count || all_new)
            && Fingers::of(count) != Some(self.fingers)
        {
            self.reset();
        }
    }

    /// Keeps the active touch timestamp fresh when `TouchFilter` skips a partial report,
    /// tolerating minor cross-stream timestamp skew up to `POST_LIFT_TAIL_SECONDS`.
    pub fn hold(&mut self, at: f64) {
        let active_limit = self.active_stale_seconds();
        match &mut self.touch {
            TouchState::Active { last_at, .. }
                if at + POST_LIFT_TAIL_SECONDS >= *last_at && at - *last_at <= active_limit =>
            {
                *last_at = last_at.max(at);
            }
            TouchState::Spent { last_at }
                if at + POST_LIFT_TAIL_SECONDS >= *last_at && at - *last_at <= STALE_SECONDS =>
            {
                *last_at = last_at.max(at);
            }
            TouchState::Active { .. } | TouchState::Spent { .. } => {
                self.reset();
            }
            TouchState::Idle => {}
        }
    }

    fn expire_stale(&mut self, at: f64) {
        let active_limit = self.active_stale_seconds();
        if let TouchState::Active {
            last_at,
            peeling_since,
            ..
        } = self.touch
        {
            let fresh = at + POST_LIFT_TAIL_SECONDS >= last_at && at - last_at <= active_limit;
            let peel_expired = peeling_since.is_some_and(|since| at - since > PEEL_MAX_SECONDS);
            if !fresh || peel_expired {
                self.touch = TouchState::Idle;
                self.scrub_hold = false;
                self.unclosed_scroll_began = false;
                if peel_expired {
                    self.momentum_window = None;
                }
            }
        } else if let TouchState::Spent { last_at } = self.touch
            && !(at + POST_LIFT_TAIL_SECONDS >= last_at && at - last_at <= STALE_SECONDS)
        {
            self.touch = TouchState::Idle;
        }
        if let Some((lifted_at, deadline)) = self.momentum_window
            && !(at + POST_LIFT_TAIL_SECONDS >= lifted_at && at <= deadline)
        {
            self.momentum_window = None;
            if matches!(self.touch, TouchState::Idle) {
                self.unclosed_scroll_began = false;
            }
        }
    }

    /// Arms the bounded peel-off grace or post-lift momentum tail when an interactive
    /// scrub finishes on finger release or peel-off (including after a motionless pause
    /// longer than `STALE_SECONDS` or at `target_offset == 0`).
    pub fn note_scrub_committed(&mut self, at: f64, touches: &[(f64, f64)]) {
        self.scrub_hold = false;
        if touches.is_empty() {
            self.touch = TouchState::Idle;
            self.momentum_window = Some((at, at + MOMENTUM_DEADLINE_SECONDS));
        } else {
            let (x, y) = centroid(touches);
            self.touch = TouchState::Active {
                start_x: x,
                start_y: y,
                last_at: at,
                horizontal: true,
                vertical: false,
                fired: true,
                peeling_since: Some(at),
                saw_scroll_began: false,
            };
        }
    }

    /// Feeds one accepted touch frame at `at` (seconds), with `swipe_fired` true
    /// when `SwipeTracker` fired a workspace step for `self.fingers` on this frame.
    pub fn on_frame(&mut self, at: f64, touches: &[(f64, f64)], swipe_fired: bool) {
        self.expire_stale(at);

        if touches.is_empty() {
            if matches!(self.touch, TouchState::Active { fired: true, .. }) {
                self.momentum_window = Some((at, at + MOMENTUM_DEADLINE_SECONDS));
            } else {
                self.unclosed_scroll_began = false;
            }
            self.touch = TouchState::Idle;
            self.scrub_hold = false;
            return;
        }

        if touches.len() > MAX_FINGERS {
            if let TouchState::Active {
                fired: true,
                last_at,
                peeling_since,
                ..
            } = &mut self.touch
            {
                *last_at = last_at.max(at);
                let since = *peeling_since.get_or_insert(at);
                if at - since > PEEL_MAX_SECONDS {
                    self.reset();
                }
            } else {
                self.touch = TouchState::Spent { last_at: at };
                self.momentum_window = None;
                self.unclosed_scroll_began = false;
            }
            return;
        }

        let Some(fingers) = Fingers::of(touches.len()) else {
            // 1 or 2 contacts: either bounded finger peel-off at the end of a fired swipe,
            // or an ordinary pointer/two-finger gesture that clears momentum.
            if let TouchState::Active {
                fired: true,
                last_at,
                peeling_since,
                ..
            } = &mut self.touch
            {
                *last_at = last_at.max(at);
                let since = *peeling_since.get_or_insert(at);
                if at - since > PEEL_MAX_SECONDS {
                    self.reset();
                }
            } else {
                self.touch = TouchState::Idle;
                self.unclosed_scroll_began = false;
                if touches.len() >= 2 {
                    self.momentum_window = None;
                }
            }
            return;
        };

        if let TouchState::Spent { last_at } = &mut self.touch {
            *last_at = last_at.max(at);
            return;
        }

        if let TouchState::Active {
            fired: true,
            last_at,
            peeling_since,
            ..
        } = &mut self.touch
        {
            *last_at = last_at.max(at);
            if fingers == self.fingers {
                *peeling_since = None;
            } else {
                let since = *peeling_since.get_or_insert(at);
                if at - since > PEEL_MAX_SECONDS {
                    self.reset();
                }
            }
            return;
        }

        if fingers != self.fingers {
            self.momentum_window = None;
            self.unclosed_scroll_began = false;
            match (self.fingers, fingers, self.touch) {
                (Fingers::Three, Fingers::Four, _)
                | (Fingers::Four, Fingers::Three, TouchState::Active { .. }) => {
                    self.touch = TouchState::Spent { last_at: at };
                }
                _ => {
                    self.touch = TouchState::Idle;
                }
            }
            return;
        }

        let (x, y) = centroid(touches);
        match &mut self.touch {
            TouchState::Active {
                start_x,
                start_y,
                last_at,
                horizontal,
                vertical,
                fired,
                peeling_since,
                ..
            } => {
                *last_at = last_at.max(at);
                *peeling_since = None;
                let dx = (x - *start_x).abs();
                let dy = (y - *start_y).abs();
                *fired |= swipe_fired;
                *horizontal = *fired || (dx >= SCROLL_LOCK_DISTANCE && dx >= DOMINANCE * dy);
                *vertical = !*fired && dy >= SCROLL_LOCK_DISTANCE && dy > dx;
            }
            TouchState::Idle | TouchState::Spent { .. } => {
                self.unclosed_scroll_began = false;
                self.touch = TouchState::Active {
                    start_x: x,
                    start_y: y,
                    last_at: at,
                    horizontal: swipe_fired,
                    vertical: false,
                    fired: swipe_fired,
                    peeling_since: None,
                    saw_scroll_began: false,
                };
            }
        }
    }

    /// Returns `true` iff `event` at `at` (seconds) belongs to an active workspace
    /// swipe or its bounded post-lift momentum tail and should be dropped.
    pub fn should_suppress_scroll(&mut self, at: f64, event: ScrollEvent) -> bool {
        if !self.is_armed() || !event.is_continuous {
            return false;
        }
        self.expire_stale(at);

        if event.momentum != MomentumPhase::None {
            if self.momentum_window.is_some() {
                if event.momentum == MomentumPhase::End {
                    self.momentum_window = None;
                    if matches!(self.touch, TouchState::Idle) {
                        self.unclosed_scroll_began = false;
                    }
                }
                return true;
            }
            if matches!(self.touch, TouchState::Active { fired: true, .. }) {
                self.touch = TouchState::Idle;
                if event.momentum == MomentumPhase::End {
                    self.unclosed_scroll_began = false;
                } else {
                    self.momentum_window = Some((at, at + MOMENTUM_DEADLINE_SECONDS));
                }
                return true;
            }
            if matches!(self.touch, TouchState::Active { fired: false, .. }) {
                self.touch = TouchState::Idle;
                self.unclosed_scroll_began = false;
            }
            return false;
        }

        if let TouchState::Active {
            horizontal,
            vertical,
            fired,
            peeling_since,
            saw_scroll_began,
            ..
        } = &mut self.touch
        {
            if !matches!(event.phase, ScrollPhase::None | ScrollPhase::MayBegin) {
                self.momentum_window = None;
            }
            if matches!(event.phase, ScrollPhase::MayBegin | ScrollPhase::Began)
                && (peeling_since.is_some() || *saw_scroll_began)
            {
                self.reset();
                return false;
            }
            let pre_lock_horizontal = !*vertical
                && event.delta_x.abs() > 0.0
                && event.delta_x.abs() >= DOMINANCE * event.delta_y.abs();
            if event.phase == ScrollPhase::Began {
                *saw_scroll_began = true;
                if *fired && !pre_lock_horizontal {
                    self.reset();
                    return false;
                }
            }
            if !*vertical && event.phase == ScrollPhase::MayBegin {
                return true;
            }
            if self.unclosed_scroll_began
                && matches!(event.phase, ScrollPhase::Ended | ScrollPhase::Cancelled)
                && event.delta_x == 0.0
                && event.delta_y == 0.0
            {
                peeling_since.get_or_insert(at);
                self.unclosed_scroll_began = false;
                return false;
            }
            if *fired || *horizontal || pre_lock_horizontal {
                if matches!(event.phase, ScrollPhase::Ended | ScrollPhase::Cancelled) {
                    peeling_since.get_or_insert(at);
                }
                return true;
            }
            if event.phase == ScrollPhase::Began {
                self.unclosed_scroll_began = true;
            } else if matches!(event.phase, ScrollPhase::Ended | ScrollPhase::Cancelled) {
                self.unclosed_scroll_began = false;
            }
            return false;
        }

        if let Some((lifted_at, _)) = self.momentum_window {
            if matches!(event.phase, ScrollPhase::MayBegin | ScrollPhase::Began) {
                self.momentum_window = None;
                self.unclosed_scroll_began = false;
                return false;
            }
            if matches!(event.phase, ScrollPhase::Ended | ScrollPhase::Cancelled) {
                if self.unclosed_scroll_began && event.delta_x == 0.0 && event.delta_y == 0.0 {
                    self.unclosed_scroll_began = false;
                    return false;
                }
                return true;
            }
            if event.phase == ScrollPhase::Changed && at <= lifted_at + POST_LIFT_TAIL_SECONDS {
                return true;
            }
            self.momentum_window = None;
            self.unclosed_scroll_began = false;
            return false;
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swipe::{Swipe, SwipeTracker, TouchFilter};

    fn fingers(x: f64, y: f64, count: usize) -> Vec<(f64, f64)> {
        (0..count)
            .map(|finger| (x + finger as f64 * 0.05, y))
            .collect()
    }

    fn continuous(phase: ScrollPhase, delta_x: f64, delta_y: f64) -> ScrollEvent {
        ScrollEvent {
            is_continuous: true,
            phase,
            momentum: MomentumPhase::None,
            delta_x,
            delta_y,
        }
    }

    fn momentum(phase: MomentumPhase, delta_x: f64, delta_y: f64) -> ScrollEvent {
        ScrollEvent {
            is_continuous: true,
            phase: ScrollPhase::None,
            momentum: phase,
            delta_x,
            delta_y,
        }
    }

    fn step_touch(
        tracker: &mut SwipeTracker,
        suppressor: &mut ScrollSuppressor,
        at: f64,
        touches: &[(f64, f64)],
    ) -> Option<(Swipe, Fingers)> {
        let swipe = tracker.frame(at, touches);
        let fired = swipe.is_some_and(|(_, count)| count == suppressor.fingers());
        suppressor.on_frame(at, touches, fired);
        swipe
    }

    #[test]
    fn ordinary_two_finger_scroll_and_discrete_mouse_wheel_pass_through_untouched() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);
        assert!(!suppressor.is_armed());

        for (step, (dx, dy)) in [(0.0, 12.0), (-18.0, 0.0), (-14.0, 10.0)]
            .into_iter()
            .enumerate()
        {
            let at = step as f64 * 0.1;
            step_touch(&mut tracker, &mut suppressor, at, &fingers(0.4, 0.5, 2));
            assert!(!suppressor.is_armed());
            assert!(
                !suppressor
                    .should_suppress_scroll(at + 0.005, continuous(ScrollPhase::Began, dx, dy))
            );
            step_touch(
                &mut tracker,
                &mut suppressor,
                at + 0.01,
                &fingers(0.45, 0.52, 2),
            );
            assert!(
                !suppressor
                    .should_suppress_scroll(at + 0.015, continuous(ScrollPhase::Changed, dx, dy))
            );
            step_touch(&mut tracker, &mut suppressor, at + 0.02, &[]);
            assert!(
                !suppressor
                    .should_suppress_scroll(at + 0.025, momentum(MomentumPhase::Begin, dx, dy))
            );
            assert!(
                !suppressor
                    .should_suppress_scroll(at + 0.04, momentum(MomentumPhase::End, 0.0, 0.0))
            );
        }

        // Discrete mouse wheel passes through even while a three-finger swipe is active.
        step_touch(&mut tracker, &mut suppressor, 1.0, &fingers(0.6, 0.5, 3));
        step_touch(&mut tracker, &mut suppressor, 1.02, &fingers(0.4, 0.5, 3));
        assert!(suppressor.is_armed());
        assert!(!suppressor.should_suppress_scroll(
            1.025,
            ScrollEvent {
                is_continuous: false,
                phase: ScrollPhase::None,
                momentum: MomentumPhase::None,
                delta_x: 0.0,
                delta_y: -3.0,
            }
        ));
    }

    #[test]
    fn horizontal_three_finger_swipe_suppresses_may_begin_scroll_peel_off_and_momentum() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        // Landing at rest suppresses MayBegin (never leaving an unclosed MayBegin in AppKit)
        // and catches horizontal Began even pre-1%.
        assert_eq!(
            step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.60, 0.50, 3)),
            None
        );
        assert!(
            suppressor.should_suppress_scroll(0.002, continuous(ScrollPhase::MayBegin, 0.0, 0.0))
        );
        assert_eq!(
            step_touch(
                &mut tracker,
                &mut suppressor,
                0.008,
                &fingers(0.594, 0.50, 3)
            ),
            None
        );
        assert!(
            suppressor.should_suppress_scroll(0.009, continuous(ScrollPhase::Began, -6.0, 0.5))
        );

        // Pre-threshold horizontal travel (4% < 15%) suppresses Changed frames, including minor y arc.
        assert_eq!(
            step_touch(
                &mut tracker,
                &mut suppressor,
                0.02,
                &fingers(0.56, 0.505, 3)
            ),
            None
        );
        assert!(
            suppressor.should_suppress_scroll(0.025, continuous(ScrollPhase::Changed, -12.0, 8.0))
        );

        // Crossing 15% fires the workspace swipe and latches suppression for the rest of the touch.
        assert_eq!(
            step_touch(&mut tracker, &mut suppressor, 0.05, &fingers(0.42, 0.51, 3)),
            Some((Swipe::Left, Fingers::Three))
        );
        assert!(
            suppressor.should_suppress_scroll(0.055, continuous(ScrollPhase::Changed, -4.0, 6.0))
        );

        // Brief finger peel-off at release (3 -> 2 -> 0) keeps suppression intact into momentum.
        assert_eq!(
            step_touch(&mut tracker, &mut suppressor, 0.07, &fingers(0.40, 0.51, 2)),
            None
        );
        assert!(
            suppressor.should_suppress_scroll(0.072, continuous(ScrollPhase::Changed, -2.0, 1.0))
        );
        assert_eq!(step_touch(&mut tracker, &mut suppressor, 0.08, &[]), None);

        // Trailing Ended, post-lift Changed tail, and inertial momentum are all suppressed.
        assert!(suppressor.should_suppress_scroll(0.082, continuous(ScrollPhase::Ended, 0.0, 0.0)));
        assert!(
            suppressor.should_suppress_scroll(0.09, continuous(ScrollPhase::Changed, -1.0, 0.0))
        );
        assert!(
            suppressor.should_suppress_scroll(0.10, momentum(MomentumPhase::Begin, -18.0, 1.0))
        );
        assert!(
            suppressor.should_suppress_scroll(0.25, momentum(MomentumPhase::Continue, -8.0, 0.5))
        );
        assert!(suppressor.should_suppress_scroll(0.40, momentum(MomentumPhase::End, 0.0, 0.0)));

        // MomentumPhase::End immediately disarms the gate.
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.42, continuous(ScrollPhase::Began, 0.0, 10.0))
        );
    }

    #[test]
    fn four_finger_mode_suppresses_only_four_finger_swipes_and_ignores_three_finger_gestures() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Four);

        assert_eq!(
            step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.6, 0.5, 3)),
            None
        );
        assert!(!suppressor.is_armed());
        assert_eq!(
            step_touch(&mut tracker, &mut suppressor, 0.03, &fingers(0.4, 0.5, 3)),
            Some((Swipe::Left, Fingers::Three))
        );
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.035, continuous(ScrollPhase::Changed, -20.0, 0.0))
        );
        step_touch(&mut tracker, &mut suppressor, 0.05, &[]);

        // Staggered 3 -> 4 landing followed by a four-finger horizontal swipe suppresses cleanly.
        step_touch(&mut tracker, &mut suppressor, 0.20, &fingers(0.2, 0.5, 3));
        step_touch(&mut tracker, &mut suppressor, 0.21, &fingers(0.2, 0.5, 4));
        step_touch(&mut tracker, &mut suppressor, 0.23, &fingers(0.24, 0.5, 4));
        assert!(
            suppressor.should_suppress_scroll(0.235, continuous(ScrollPhase::Began, 15.0, 1.0))
        );
        assert_eq!(
            step_touch(&mut tracker, &mut suppressor, 0.26, &fingers(0.40, 0.5, 4)),
            Some((Swipe::Right, Fingers::Four))
        );
        step_touch(&mut tracker, &mut suppressor, 0.28, &[]);
        assert!(suppressor.should_suppress_scroll(0.30, momentum(MomentumPhase::Begin, 12.0, 0.0)));
        assert!(suppressor.should_suppress_scroll(0.45, momentum(MomentumPhase::End, 0.0, 0.0)));
        assert!(!suppressor.is_armed());
    }

    #[test]
    fn four_fingers_and_four_to_three_drop_never_suppress_in_three_finger_mode() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.6, 0.5, 4));
        assert!(!suppressor.is_armed());
        step_touch(&mut tracker, &mut suppressor, 0.02, &fingers(0.55, 0.5, 3));
        step_touch(&mut tracker, &mut suppressor, 0.05, &fingers(0.35, 0.5, 3));
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.055, continuous(ScrollPhase::Changed, -20.0, 0.0))
        );
        step_touch(&mut tracker, &mut suppressor, 0.08, &[]);

        step_touch(&mut tracker, &mut suppressor, 0.20, &fingers(0.6, 0.5, 3));
        step_touch(&mut tracker, &mut suppressor, 0.22, &fingers(0.55, 0.5, 5));
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.23, continuous(ScrollPhase::Changed, -20.0, 0.0))
        );
    }

    #[test]
    fn vertical_gestures_and_unfired_nudges_do_not_suppress_scroll_or_post_lift_momentum() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.5, 0.3, 3));
        step_touch(
            &mut tracker,
            &mut suppressor,
            0.02,
            &fingers(0.505, 0.42, 3),
        );
        assert!(
            !suppressor.should_suppress_scroll(0.022, continuous(ScrollPhase::MayBegin, 0.0, 0.0))
        );
        assert!(
            !suppressor.should_suppress_scroll(0.025, continuous(ScrollPhase::Began, 2.0, 24.0))
        );
        assert!(
            !suppressor.should_suppress_scroll(0.04, continuous(ScrollPhase::Changed, 5.0, 1.0))
        );
        step_touch(&mut tracker, &mut suppressor, 0.06, &[]);
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.07, momentum(MomentumPhase::Begin, 1.0, 16.0))
        );

        step_touch(&mut tracker, &mut suppressor, 0.20, &fingers(0.50, 0.50, 3));
        step_touch(&mut tracker, &mut suppressor, 0.22, &fingers(0.47, 0.50, 3));
        assert!(
            suppressor.should_suppress_scroll(0.225, continuous(ScrollPhase::Began, -8.0, 0.0))
        );
        step_touch(&mut tracker, &mut suppressor, 0.25, &[]);
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.26, momentum(MomentumPhase::Begin, -6.0, 0.0))
        );
    }

    #[test]
    fn fresh_two_finger_scroll_immediately_interrupts_post_swipe_momentum() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 0.04, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 0.06, &[]);
        assert!(
            suppressor.should_suppress_scroll(0.08, momentum(MomentumPhase::Begin, -15.0, 0.0))
        );
        assert!(
            !suppressor.should_suppress_scroll(0.12, continuous(ScrollPhase::Began, 0.0, 14.0))
        );
        assert!(!suppressor.is_armed());

        step_touch(&mut tracker, &mut suppressor, 0.30, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 0.34, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 0.36, &[]);
        assert!(suppressor.is_armed());
        step_touch(&mut tracker, &mut suppressor, 0.40, &fingers(0.5, 0.5, 2));
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.405, continuous(ScrollPhase::Changed, 0.0, 12.0))
        );
    }

    #[test]
    fn missed_lift_and_partial_hold_never_trap_fresh_two_finger_scroll_or_stale_input() {
        let mut filter = TouchFilter::default();
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        fn feed_raw(
            filter: &mut TouchFilter,
            tracker: &mut SwipeTracker,
            suppressor: &mut ScrollSuppressor,
            at: f64,
            report: TouchReport<'_>,
        ) {
            let all_new = filter.are_all_new(report.identities);
            suppressor.note_raw_report(report, all_new);
            let Some(accepted) = filter.report(at, report) else {
                tracker.hold(at);
                suppressor.hold(at);
                return;
            };
            if accepted.restart {
                step_touch(tracker, suppressor, at, &[]);
            }
            step_touch(tracker, suppressor, at, &accepted.touches);
        }

        // 1a: 3-finger swipe fires, then BOTH lift and landing phases are lost (began = 0),
        // and 2 new finger identities [4, 5] appear -> disarms immediately at 0 ms!
        feed_raw(
            &mut filter,
            &mut tracker,
            &mut suppressor,
            0.0,
            TouchReport {
                touching: &fingers(0.6, 0.5, 3),
                began: 3,
                lifted: false,
                identities: &[1, 2, 3],
            },
        );
        feed_raw(
            &mut filter,
            &mut tracker,
            &mut suppressor,
            0.03,
            TouchReport {
                touching: &fingers(0.4, 0.5, 3),
                began: 0,
                lifted: false,
                identities: &[1, 2, 3],
            },
        );
        assert!(suppressor.is_armed());
        feed_raw(
            &mut filter,
            &mut tracker,
            &mut suppressor,
            0.07,
            TouchReport {
                touching: &fingers(0.5, 0.5, 2),
                began: 0,
                lifted: false,
                identities: &[4, 5],
            },
        );
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.075, continuous(ScrollPhase::Began, 0.0, 10.0))
        );

        // Stale active swipe (> 0.5 s without frames) fails open automatically.
        step_touch(&mut tracker, &mut suppressor, 1.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 1.03, &fingers(0.4, 0.5, 3)).is_some());
        assert!(
            !suppressor.should_suppress_scroll(1.60, continuous(ScrollPhase::Changed, -10.0, 0.0))
        );
        assert!(!suppressor.is_armed());

        // Missing MomentumPhase::End fails open strictly past MOMENTUM_DEADLINE_SECONDS (600 ms).
        step_touch(&mut tracker, &mut suppressor, 2.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 2.03, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 2.05, &[]);
        assert!(
            suppressor.should_suppress_scroll(2.64, momentum(MomentumPhase::Continue, -3.0, 0.0))
        );
        assert!(
            !suppressor.should_suppress_scroll(2.66, momentum(MomentumPhase::Continue, -2.0, 0.0))
        );
        assert!(!suppressor.is_armed());
    }

    #[test]
    fn continuous_two_finger_scroll_after_fired_swipe_disarms_via_peel_cap_and_began_guards() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        // 1b: 3-finger swipe fires, then user lifts 1 finger (3 -> 2) and keeps scrolling
        // with the remaining 2 fingers: bounded peel expires past 150 ms.
        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 0.03, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 0.05, &fingers(0.39, 0.5, 2));
        assert!(
            suppressor.should_suppress_scroll(0.12, continuous(ScrollPhase::Changed, 0.0, 12.0))
        );
        step_touch(&mut tracker, &mut suppressor, 0.21, &fingers(0.39, 0.55, 2));
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.22, continuous(ScrollPhase::Changed, 0.0, 12.0))
        );

        // 1c (part 1): swipe fires with zero ScrollWheel events (e.g. macOS Spaces ate it),
        // lift is missed, and a vertical ScrollPhase::Began arrives -> disarms immediately.
        step_touch(&mut tracker, &mut suppressor, 1.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 1.03, &fingers(0.4, 0.5, 3)).is_some());
        assert!(
            !suppressor.should_suppress_scroll(1.08, continuous(ScrollPhase::Began, 0.0, 14.0))
        );
        assert!(!suppressor.is_armed());

        // 1c (part 2): swipe emits horizontal Began (saw_scroll_began = true), lift is missed,
        // and a new scroll gesture begins with ScrollPhase::MayBegin -> disarms immediately.
        step_touch(&mut tracker, &mut suppressor, 2.0, &fingers(0.6, 0.5, 3));
        step_touch(&mut tracker, &mut suppressor, 2.01, &fingers(0.57, 0.5, 3));
        assert!(
            suppressor.should_suppress_scroll(2.015, continuous(ScrollPhase::Began, -10.0, 0.5))
        );
        assert!(step_touch(&mut tracker, &mut suppressor, 2.03, &fingers(0.4, 0.5, 3)).is_some());
        assert!(
            !suppressor.should_suppress_scroll(2.08, continuous(ScrollPhase::MayBegin, 0.0, 0.0))
        );
        assert!(!suppressor.is_armed());
    }

    #[test]
    fn cross_stream_timestamp_skew_within_fifty_ms_preserves_active_and_momentum_suppression() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        // Active touch updated at 1.050 s; ScrollWheel arrives with slightly earlier 1.035 s
        // timestamp and hold(1.040) runs -> stays armed and keeps last_at = 1.050.
        step_touch(&mut tracker, &mut suppressor, 1.000, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 1.050, &fingers(0.4, 0.5, 3)).is_some());
        suppressor.hold(1.040);
        assert!(
            suppressor.should_suppress_scroll(1.035, continuous(ScrollPhase::Began, -16.0, 1.0))
        );
        assert!(suppressor.is_armed());

        // Lift at 1.100 s; trailing Changed and MomentumPhase::Begin carry 1.085 s / 1.090 s
        // timestamps (10-15 ms skew) -> momentum_window survives and suppresses full stream.
        step_touch(&mut tracker, &mut suppressor, 1.100, &[]);
        assert!(
            suppressor.should_suppress_scroll(1.085, continuous(ScrollPhase::Changed, -4.0, 0.0))
        );
        assert!(
            suppressor.should_suppress_scroll(1.090, momentum(MomentumPhase::Begin, -12.0, 0.0))
        );
        assert!(
            suppressor.should_suppress_scroll(1.250, momentum(MomentumPhase::Continue, -6.0, 0.0))
        );
        assert!(suppressor.should_suppress_scroll(1.350, momentum(MomentumPhase::End, 0.0, 0.0)));
        assert!(!suppressor.is_armed());

        // Large backward jump (> 50 ms) still fails open cleanly.
        step_touch(&mut tracker, &mut suppressor, 2.000, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 2.040, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 2.060, &[]);
        assert!(
            !suppressor.should_suppress_scroll(1.950, momentum(MomentumPhase::Begin, -8.0, 0.0))
        );
        assert!(!suppressor.is_armed());
    }

    #[test]
    fn new_active_touch_scroll_phases_clear_leftover_zero_inertia_momentum_window() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        // Swipe 1 fires and lifts at 0.06 s with zero inertia (no MomentumPhase::End).
        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 0.04, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 0.06, &[]);
        assert!(suppressor.is_armed());

        // Touch 2 lands at 0.15 s and flicks vertically (Began, Changed, Ended) before 0.66 s.
        step_touch(&mut tracker, &mut suppressor, 0.15, &fingers(0.5, 0.3, 3));
        step_touch(
            &mut tracker,
            &mut suppressor,
            0.17,
            &fingers(0.505, 0.45, 3),
        );
        assert!(
            !suppressor.should_suppress_scroll(0.175, continuous(ScrollPhase::Began, 1.0, 22.0))
        );
        assert!(
            !suppressor.should_suppress_scroll(0.19, continuous(ScrollPhase::Changed, 0.5, 28.0))
        );
        assert!(!suppressor.should_suppress_scroll(0.21, continuous(ScrollPhase::Ended, 0.0, 0.0)));
        step_touch(&mut tracker, &mut suppressor, 0.22, &[]);

        // Touch 2's vertical momentum at 0.23 s passes through untouched!
        assert!(!suppressor.is_armed());
        assert!(
            !suppressor.should_suppress_scroll(0.23, momentum(MomentumPhase::Begin, 0.0, 20.0))
        );
        assert!(
            !suppressor.should_suppress_scroll(0.30, momentum(MomentumPhase::Continue, 0.0, 12.0))
        );
    }

    #[test]
    fn early_diagonal_began_receives_closing_zero_delta_ended_while_momentum_stays_suppressed() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        // Case A: diagonal Began passes through, touch straightens horizontal & fires, lifts,
        // then zero-delta Ended arrives in momentum_window -> passes through once, momentum suppressed!
        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.60, 0.50, 3));
        step_touch(
            &mut tracker,
            &mut suppressor,
            0.008,
            &fingers(0.595, 0.504, 3),
        );
        assert!(
            !suppressor.should_suppress_scroll(0.009, continuous(ScrollPhase::Began, -3.0, 2.0))
        );
        assert_eq!(
            step_touch(
                &mut tracker,
                &mut suppressor,
                0.04,
                &fingers(0.42, 0.508, 3)
            ),
            Some((Swipe::Left, Fingers::Three))
        );
        assert!(
            suppressor.should_suppress_scroll(0.05, continuous(ScrollPhase::Changed, -18.0, 1.0))
        );
        step_touch(&mut tracker, &mut suppressor, 0.06, &[]);
        // Non-zero-delta Ended would still be suppressed:
        assert!(
            suppressor.should_suppress_scroll(0.061, continuous(ScrollPhase::Ended, -2.0, 0.0))
        );
        // Zero-delta Ended passes through to close AppKit/Chromium's scroll phase:
        assert!(
            !suppressor.should_suppress_scroll(0.062, continuous(ScrollPhase::Ended, 0.0, 0.0))
        );
        // Subsequent momentum remains suppressed until MomentumPhase::End:
        assert!(
            suppressor.should_suppress_scroll(0.07, momentum(MomentumPhase::Begin, -14.0, 0.0))
        );
        assert!(suppressor.should_suppress_scroll(0.20, momentum(MomentumPhase::End, 0.0, 0.0)));
        assert!(!suppressor.is_armed());

        // Case B: zero-delta Cancelled arrives BEFORE touch lift (while still in TouchState::Active).
        step_touch(&mut tracker, &mut suppressor, 1.0, &fingers(0.60, 0.50, 3));
        step_touch(
            &mut tracker,
            &mut suppressor,
            1.008,
            &fingers(0.595, 0.504, 3),
        );
        assert!(
            !suppressor.should_suppress_scroll(1.009, continuous(ScrollPhase::Began, -3.0, 2.0))
        );
        assert!(
            step_touch(
                &mut tracker,
                &mut suppressor,
                1.04,
                &fingers(0.42, 0.508, 3)
            )
            .is_some()
        );
        assert!(
            !suppressor.should_suppress_scroll(1.05, continuous(ScrollPhase::Cancelled, 0.0, 0.0))
        );
        step_touch(&mut tracker, &mut suppressor, 1.06, &[]);
        assert!(
            suppressor.should_suppress_scroll(1.07, momentum(MomentumPhase::Begin, -10.0, 0.0))
        );
        assert!(suppressor.should_suppress_scroll(1.15, momentum(MomentumPhase::End, 0.0, 0.0)));
    }

    #[test]
    fn rapid_consecutive_swipes_absorb_prior_momentum_end_without_disarming_next_swipe() {
        let mut tracker = SwipeTracker::default();
        let mut suppressor = ScrollSuppressor::new(Fingers::Three);

        step_touch(&mut tracker, &mut suppressor, 0.0, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 0.04, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 0.06, &[]);
        assert!(
            suppressor.should_suppress_scroll(0.08, momentum(MomentumPhase::Begin, -14.0, 0.0))
        );

        step_touch(&mut tracker, &mut suppressor, 0.15, &fingers(0.6, 0.5, 3));
        assert!(suppressor.should_suppress_scroll(0.152, momentum(MomentumPhase::End, 0.0, 0.0)));

        assert!(suppressor.is_armed());
        step_touch(&mut tracker, &mut suppressor, 0.17, &fingers(0.56, 0.5, 3));
        assert!(
            suppressor.should_suppress_scroll(0.175, continuous(ScrollPhase::Began, -10.0, 0.5))
        );

        suppressor.pointer_pressed();
        assert!(!suppressor.is_armed());

        step_touch(&mut tracker, &mut suppressor, 0.40, &fingers(0.6, 0.5, 3));
        assert!(step_touch(&mut tracker, &mut suppressor, 0.44, &fingers(0.4, 0.5, 3)).is_some());
        step_touch(&mut tracker, &mut suppressor, 0.46, &[]);
        assert!(suppressor.is_armed());
        suppressor.reset();
        assert!(!suppressor.is_armed());
    }
}
