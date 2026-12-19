//! Pure, deterministic finger-tracked horizontal scrub state machine
//! (`[labs] swipe_scrub`, #831).
//!
//! Uses `SwipeThreshold` as half a workspace step (`step_distance = 2.0 * threshold`),
//! so a quick flick crossing `threshold` reaches `0.5` step and commits `+1`/`-1` on
//! release, while holding fingers down lets the user glide continuously across multiple
//! workspaces, reverse direction, or return to `0` to cancel.

use super::{DOMINANCE, Fingers, MAX_FINGERS, STALE_SECONDS, SwipeThreshold, centroid};

/// Minimum horizontal travel (as a fraction of trackpad width, `1.5%`) with horizontal
/// dominance before a scrub gesture engages and opens the HUD picker. Ignores resting
/// palms and stationary taps while engaging well before any valid `SwipeThreshold`
/// (`3%..=40%`).
pub const SCRUB_ENGAGE_DISTANCE: f64 = 0.015;

/// Maximum motionless pause while actively scrubbing before treating a missing lift
/// event as stale and failing safe with `ScrubEvent::Cancel`.
pub const SCRUB_HOLD_STALE_SECONDS: f64 = 4.0;

/// Tiny tolerance for IEEE-754 subtraction noise at exact half-step boundaries
/// (e.g. `0.70 - 0.55 = 0.1499999999999999`).
const HALF_STEP_EPSILON: f64 = 1e-9;

/// Output of one frame of `ScrubTracker`.
///
/// Positive values correspond to fingers moving left (next workspace under macOS
/// Natural scrolling); call [`ScrubEvent::for_scroll_direction`] to apply the user's
/// scroll direction setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrubEvent {
    /// Fingers are scrubbing horizontally: `progress` is continuous workspace steps from
    /// the touch-down origin (`signed_travel / (2.0 * threshold)`), and `target_offset`
    /// is the discrete workspace offset that will commit if fingers lift now.
    Update { progress: f32, target_offset: isize },
    /// Fingers lifted while highlighting a non-zero offset: switch straight there.
    Commit { steps: isize },
    /// Gesture ended on the starting workspace (`steps == 0`) or was cancelled (pointer
    /// drag, extra contact, stale timeout, mode change): change nothing.
    Cancel,
}

impl ScrubEvent {
    /// Maps raw trackpad travel to workspace direction the way macOS Spaces does:
    /// with Natural scrolling on, swiping left advances (`+`); with it off, swiping
    /// right advances (`+`).
    #[must_use]
    pub fn for_scroll_direction(self, natural: bool) -> Self {
        if natural {
            return self;
        }
        match self {
            Self::Update {
                progress,
                target_offset,
            } => Self::Update {
                progress: -progress,
                target_offset: -target_offset,
            },
            Self::Commit { steps } => Self::Commit { steps: -steps },
            Self::Cancel => Self::Cancel,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Ready,
    /// Configured finger count is down, awaiting horizontal dominance (engage) or
    /// vertical travel (disqualify for Mission Control / App Exposé).
    Pending { start_x: f64, start_y: f64 },
    /// Horizontal scrub is actively tracking fingers.
    Scrubbing { start_x: f64, target_offset: isize },
    /// Gesture ended or disqualified: ignore remaining touches until all fingers lift.
    Spent,
}

/// Tracks a continuous three- or four-finger horizontal scrub across workspaces.
#[derive(Clone, Debug)]
pub struct ScrubTracker {
    fingers: Fingers,
    threshold: SwipeThreshold,
    state: State,
    last_frame: Option<f64>,
}

impl Default for ScrubTracker {
    fn default() -> Self {
        Self::new(Fingers::Three, SwipeThreshold::default())
    }
}

impl ScrubTracker {
    /// Creates a scrub tracker for `fingers` contacts using `threshold` as half a step.
    #[must_use]
    pub const fn new(fingers: Fingers, threshold: SwipeThreshold) -> Self {
        Self {
            fingers,
            threshold,
            state: State::Ready,
            last_frame: None,
        }
    }

    /// Configured workspace-swipe finger count.
    #[must_use]
    pub const fn fingers(&self) -> Fingers {
        self.fingers
    }

    /// Configured half-step travel threshold.
    #[must_use]
    pub const fn threshold(&self) -> SwipeThreshold {
        self.threshold
    }

    /// Whether a horizontal scrub is currently engaged (HUD picker active).
    #[must_use]
    pub const fn is_scrubbing(&self) -> bool {
        matches!(self.state, State::Scrubbing { .. })
    }

    /// Updates the configured finger count; cancels any active scrub if it changed.
    pub fn set_fingers(&mut self, fingers: Fingers) -> Option<ScrubEvent> {
        if self.fingers != fingers {
            self.fingers = fingers;
            return self.reset();
        }
        None
    }

    /// Updates the half-step travel threshold for subsequent frames.
    pub fn set_threshold(&mut self, threshold: SwipeThreshold) {
        self.threshold = threshold;
    }

    /// Notes a skipped partial report at `at` so the gap is not mistaken for a missed lift.
    pub fn hold(&mut self, at: f64) {
        self.last_frame = Some(at);
    }

    /// Cancels an active scrub while spending the current touch sequence until every
    /// finger lifts (used for pointer drags / Three Finger Drag).
    pub fn cancel(&mut self) -> Option<ScrubEvent> {
        let was_scrubbing = self.is_scrubbing();
        self.state = if was_scrubbing {
            State::Spent
        } else {
            State::Ready
        };
        was_scrubbing.then_some(ScrubEvent::Cancel)
    }

    /// Ends any active or spent gesture completely, returning `Cancel` if one was active.
    pub fn reset(&mut self) -> Option<ScrubEvent> {
        let was_scrubbing = self.is_scrubbing();
        self.state = State::Ready;
        self.last_frame = None;
        was_scrubbing.then_some(ScrubEvent::Cancel)
    }

    const fn expected_count(&self) -> usize {
        match self.fingers {
            Fingers::Three => 3,
            Fingers::Four => 4,
        }
    }

    fn step_distance(&self) -> f64 {
        2.0 * self.threshold.fraction()
    }

    fn nearest_offset(progress: f64) -> isize {
        if progress == 0.0 {
            return 0;
        }
        (progress + progress.signum() * HALF_STEP_EPSILON).round() as isize
    }

    const fn finish(target_offset: isize) -> ScrubEvent {
        if target_offset == 0 {
            ScrubEvent::Cancel
        } else {
            ScrubEvent::Commit {
                steps: target_offset,
            }
        }
    }

    /// Feeds one accepted touch frame at `at` (seconds) without an explicit lift signal.
    pub fn frame(&mut self, at: f64, touches: &[(f64, f64)]) -> Option<ScrubEvent> {
        self.frame_with_lift(at, touches, false)
    }

    /// Feeds one accepted touch frame at `at` (seconds); `touches` are the contacts on
    /// the trackpad, each `(x, y)` normalized in `0..=1`, and `lifted` reports whether
    /// AppKit reported any contact ending or cancelling in this report.
    pub fn frame_with_lift(
        &mut self,
        at: f64,
        touches: &[(f64, f64)],
        lifted: bool,
    ) -> Option<ScrubEvent> {
        self.frame_outcome(at, touches, lifted).0
    }

    /// Like [`Self::frame_with_lift`], also reporting whether an engaged scrub ended via
    /// finger release or peel-off (even when `target_offset == 0`), as opposed to a
    /// stale timeout, extra contact, or lost lift.
    pub(crate) fn frame_outcome(
        &mut self,
        at: f64,
        touches: &[(f64, f64)],
        lifted: bool,
    ) -> (Option<ScrubEvent>, bool) {
        let elapsed = self.last_frame.map(|last| at - last);
        let stale_short = elapsed.is_some_and(|dt| !(0.0..=STALE_SECONDS).contains(&dt));
        let stale_scrub = elapsed.is_some_and(|dt| !(0.0..=SCRUB_HOLD_STALE_SECONDS).contains(&dt));
        self.last_frame = Some(at);

        if let State::Scrubbing {
            start_x,
            target_offset,
        } = self.state
        {
            if stale_scrub {
                self.state = State::Ready;
                return (Some(ScrubEvent::Cancel), false);
            }
            if touches.is_empty() {
                self.state = State::Ready;
                return (Some(Self::finish(target_offset)), true);
            }
            let expected = self.expected_count();
            if touches.len() < expected {
                // Finger peel-off on release: commit the last full-count selection at once
                // without letting the shifting partial centroid jump the marker. If AppKit
                // explicitly reported a lift (even after a motionless pause > 0.5s, bounded
                // by SCRUB_HOLD_STALE_SECONDS), commit; if no lift was reported and the gap
                // exceeded STALE_SECONDS, treat it as a fresh gesture after a lost lift and
                // fail safe with Cancel.
                self.state = State::Spent;
                return if lifted || !stale_short {
                    (Some(Self::finish(target_offset)), true)
                } else {
                    (Some(ScrubEvent::Cancel), false)
                };
            }
            if touches.len() > expected {
                // Extra contact (4th finger in 3-finger mode, or palm): cancel safely.
                self.state = State::Spent;
                return (Some(ScrubEvent::Cancel), false);
            }
            let (x, _) = centroid(touches);
            let progress = -(x - start_x) / self.step_distance();
            let next_offset = Self::nearest_offset(progress);
            self.state = State::Scrubbing {
                start_x,
                target_offset: next_offset,
            };
            return (
                Some(ScrubEvent::Update {
                    progress: progress as f32,
                    target_offset: next_offset,
                }),
                false,
            );
        }

        if stale_short {
            self.state = State::Ready;
        }
        if touches.is_empty() {
            self.state = State::Ready;
            return (None, false);
        }
        if touches.len() > MAX_FINGERS {
            self.state = State::Spent;
            return (None, false);
        }
        if self.state == State::Spent {
            return (None, false);
        }
        let Some(fingers) = Fingers::of(touches.len()) else {
            self.state = State::Ready;
            return (None, false);
        };
        if fingers != self.fingers {
            match (self.fingers, fingers, self.state) {
                (Fingers::Three, Fingers::Four, _)
                | (Fingers::Four, Fingers::Three, State::Pending { .. }) => {
                    self.state = State::Spent;
                }
                _ => {
                    self.state = State::Ready;
                }
            }
            return (None, false);
        }

        let (x, y) = centroid(touches);
        let (start_x, start_y) = match self.state {
            State::Pending { start_x, start_y } => (start_x, start_y),
            _ => {
                self.state = State::Pending {
                    start_x: x,
                    start_y: y,
                };
                return (None, false);
            }
        };
        let dx = x - start_x;
        let dy = y - start_y;
        if dy.abs() >= SCRUB_ENGAGE_DISTANCE && dy.abs() > dx.abs() {
            self.state = State::Spent;
            return (None, false);
        }
        if dx.abs() < SCRUB_ENGAGE_DISTANCE || dx.abs() < DOMINANCE * dy.abs() {
            return (None, false);
        }
        let progress = -dx / self.step_distance();
        let target_offset = Self::nearest_offset(progress);
        self.state = State::Scrubbing {
            start_x,
            target_offset,
        };
        (
            Some(ScrubEvent::Update {
                progress: progress as f32,
                target_offset,
            }),
            false,
        )
    }
}
