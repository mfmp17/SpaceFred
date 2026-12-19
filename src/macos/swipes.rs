use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
};

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSEvent, NSEventType, NSTouchPhase};
use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType, CGMouseButton,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, NSUserDefaults};

use crate::swipe::{
    Fingers, MomentumPhase, SCRUB_HOLD_STALE_SECONDS, ScrollEvent, ScrollPhase, ScrollSuppressor,
    ScrubEvent, ScrubTracker, SpaceSlide, Swipe, SwipeThreshold, SwipeTracker, TouchFilter,
    TouchReport,
};

/// A gap this long between gesture frames means the lift was missed (matches
/// `crate::swipe::SwipeTracker`).
const STALE_SECONDS: f64 = 0.5;
/// How often an active horizontal three- or four-finger slide refreshes the
/// Space-gesture hold while fingers remain on the trackpad (avoids 120 Hz
/// cancellations while still keeping long held slides covered).
const SPACE_GESTURE_REFRESH_SECONDS: f64 = 0.5;

/// Gates [`SwipeTracker`] and [`ScrollSuppressor`] so pointer drags (including
/// macOS Accessibility "Three Finger Drag") never trigger workspace swipes or
/// scroll suppression, while recognized workspace swipes drop their scroll and
/// post-lift momentum stream.
///
/// Any mouse button press or drag event while fingers are touching suppresses
/// the current touch sequence until every finger lifts (or the gesture goes
/// stale), even if the mouse button releases before the fingers leave the
/// trackpad.
#[derive(Clone, Copy, Debug, PartialEq)]
enum GateOutput {
    Step(Swipe, Fingers),
    Scrub(ScrubEvent),
}

#[derive(Debug, Default)]
struct SwipeGate {
    touches: TouchFilter,
    tracker: SwipeTracker,
    scrub: ScrubTracker,
    scrub_mode: bool,
    space_slide: SpaceSlide,
    scroll: ScrollSuppressor,
    touching: bool,
    suppressed: bool,
    sliding_spaces: bool,
    last_frame: Option<f64>,
    last_space_note: Option<f64>,
    space_gesture_note_due: bool,
}

impl SwipeGate {
    fn new(fingers: Fingers, threshold: SwipeThreshold, scrub_mode: bool) -> Self {
        Self {
            tracker: SwipeTracker::new(threshold),
            scrub: ScrubTracker::new(fingers, threshold),
            scrub_mode,
            scroll: ScrollSuppressor::new(fingers),
            ..Self::default()
        }
    }

    fn set_threshold(&mut self, threshold: SwipeThreshold) {
        self.tracker.set_threshold(threshold);
        self.scrub.set_threshold(threshold);
    }

    fn set_fingers(&mut self, fingers: Fingers) -> Option<ScrubEvent> {
        self.scroll.set_fingers(fingers);
        self.scrub.set_fingers(fingers)
    }

    fn set_scrub_mode(&mut self, scrub_mode: bool) -> Option<ScrubEvent> {
        if self.scrub_mode != scrub_mode {
            self.scrub_mode = scrub_mode;
            self.tracker.reset();
            self.scroll.reset();
            return self.scrub.reset();
        }
        None
    }

    const fn is_scroll_armed(&self) -> bool {
        self.scroll.is_armed()
    }

    fn should_suppress_scroll(&mut self, at: f64, event: ScrollEvent) -> bool {
        self.scroll.should_suppress_scroll(at, event)
    }

    fn reset(&mut self) -> Option<ScrubEvent> {
        self.touches.reset();
        self.tracker.reset();
        let cancelled = self.scrub.reset();
        self.scroll.reset();
        self.touching = false;
        self.suppressed = false;
        self.sliding_spaces = false;
        self.space_slide.reset();
        self.last_frame = None;
        self.last_space_note = None;
        self.space_gesture_note_due = false;
        cancelled
    }

    fn pointer_pressed(&mut self) -> Option<ScrubEvent> {
        self.scroll.pointer_pressed();
        if self.touching {
            self.suppressed = true;
            self.sliding_spaces = false;
            self.space_slide.reset();
            self.last_space_note = None;
            self.space_gesture_note_due = false;
            self.tracker.reset();
            return self.scrub.cancel();
        }
        self.scrub.reset()
    }

    /// Whether `report` lands fingers on an idle trackpad, after a gap, or as
    /// a fresh set replacing the old fingers: the start of a new touch sequence.
    fn starts_touch_sequence(&self, at: f64, report: TouchReport<'_>) -> bool {
        let stale_limit = if self.scrub_mode && self.scrub.is_scrubbing() {
            SCRUB_HOLD_STALE_SECONDS
        } else {
            STALE_SECONDS
        };
        !report.touching.is_empty()
            && (!self.touching
                || self
                    .last_frame
                    .is_none_or(|last| !(at >= last && at - last <= stale_limit))
                || self.touches.are_all_new(report.identities))
    }

    /// Feeds one gesture event as AppKit reported it. Empty and partial
    /// reports made while the fingers stay down are skipped (#781). While
    /// macOS may be sliding between desktops, a skipped report still refreshes
    /// the Space-gesture hold, as it did when it was read as a lift.
    fn report_event(
        &mut self,
        at: f64,
        report: TouchReport<'_>,
        pointer_down: bool,
    ) -> Option<GateOutput> {
        let all_new = self.touches.are_all_new(report.identities);
        self.scroll.note_raw_report(report, all_new);
        let count = report.touching.len();
        // A fresh multi-finger gesture at a non-configured finger count (e.g. a brand-new
        // two-finger scroll after a lost scrub lift) must cancel the scrub immediately and
        // fail scroll open instead of being held as a partial report or committing as peel-off.
        if self.scrub_mode
            && self.scrub.is_scrubbing()
            && count >= 2
            && (report.began == count || all_new)
            && Fingers::of(count) != Some(self.scrub.fingers())
        {
            let cancelled = self.scrub.reset();
            self.touches.reset();
            self.tracker.reset();
            self.scroll.reset();
            self.suppressed = false;
            self.sliding_spaces = false;
            self.space_slide.reset();
            self.last_space_note = None;
            self.space_gesture_note_due = false;
            let _ = self.touches.report(at, report);
            let _ = self.frame_event_with_lift(at, report.touching, pointer_down, report.lifted);
            return cancelled.map(GateOutput::Scrub);
        }
        let stale_limit = if self.scrub_mode && self.scrub.is_scrubbing() {
            SCRUB_HOLD_STALE_SECONDS
        } else {
            STALE_SECONDS
        };
        let Some(accepted) = self.touches.report_with_stale(at, report, stale_limit) else {
            // Keep the stale timers in step: a skipped report is not a gap.
            self.last_frame = Some(at);
            self.tracker.hold(at);
            self.scrub.hold(at);
            self.scroll.hold(at);
            if self.sliding_spaces {
                self.space_gesture_note_due = true;
            }
            return None;
        };
        let mut cancelled = None;
        if accepted.restart {
            // The old fingers' lift was missed: cancel any stale scrub and end that
            // gesture before starting the fresh touch sequence.
            if self.scrub_mode {
                cancelled = self.scrub.reset();
            }
            let _ = self.frame_event_with_lift(at, &[], pointer_down, false);
        }
        self.frame_event_with_lift(at, &accepted.touches, pointer_down, report.lifted)
            .or_else(|| cancelled.map(GateOutput::Scrub))
    }

    #[cfg(test)]
    fn frame_event(
        &mut self,
        at: f64,
        touches: &[(f64, f64)],
        pointer_down: bool,
    ) -> Option<GateOutput> {
        self.frame_event_with_lift(at, touches, pointer_down, false)
    }

    fn frame_event_with_lift(
        &mut self,
        at: f64,
        touches: &[(f64, f64)],
        pointer_down: bool,
        lifted: bool,
    ) -> Option<GateOutput> {
        let stale_limit = if self.scrub_mode && self.scrub.is_scrubbing() {
            SCRUB_HOLD_STALE_SECONDS
        } else {
            STALE_SECONDS
        };
        if self
            .last_frame
            .is_some_and(|last| !(at >= last && at - last <= stale_limit))
        {
            self.suppressed = false;
            self.touching = false;
            self.sliding_spaces = false;
            self.space_slide.reset();
            self.scroll.reset();
            self.last_space_note = None;
            self.space_gesture_note_due = false;
        }
        self.last_frame = Some(at);
        if touches.is_empty() {
            let was_sliding = self.sliding_spaces;
            self.touching = false;
            self.suppressed = false;
            self.sliding_spaces = false;
            self.space_slide.reset();
            self.last_space_note = None;
            if was_sliding {
                self.space_gesture_note_due = true;
            }
            let (output, scrub_released) = if self.scrub_mode {
                let (event, released) = self.scrub.frame_outcome(at, touches, lifted);
                (event.map(GateOutput::Scrub), released)
            } else {
                (
                    self.tracker
                        .frame(at, touches)
                        .map(|(swipe, fingers)| GateOutput::Step(swipe, fingers)),
                    false,
                )
            };
            self.scroll.on_frame(at, touches, false);
            self.scroll.set_scrub_hold(false);
            if scrub_released {
                self.scroll.note_scrub_committed(at, touches);
            }
            return output;
        }
        self.touching = true;
        if pointer_down {
            self.suppressed = true;
            self.sliding_spaces = false;
            self.space_slide.reset();
            self.scroll.pointer_pressed();
            self.last_space_note = None;
            self.space_gesture_note_due = false;
            self.tracker.reset();
            return self.scrub.cancel().map(GateOutput::Scrub);
        }
        if self.suppressed {
            self.scroll.pointer_pressed();
            return None;
        }
        let (output, recognized, scrub_released) = if self.scrub_mode {
            let (event, released) = self.scrub.frame_outcome(at, touches, lifted);
            let active = self.scrub.is_scrubbing();
            (event.map(GateOutput::Scrub), active, released)
        } else {
            let swipe = self.tracker.frame(at, touches);
            let fired = swipe.is_some_and(|(_, count)| count == self.scroll.fingers());
            (
                swipe.map(|(swipe, fingers)| GateOutput::Step(swipe, fingers)),
                fired,
                false,
            )
        };
        self.scroll.on_frame(at, touches, recognized);
        self.scroll.set_scrub_hold(recognized);
        if scrub_released {
            self.scroll.note_scrub_committed(at, touches);
        } else if self.scrub_mode && matches!(output, Some(GateOutput::Scrub(ScrubEvent::Cancel))) {
            self.scroll.reset();
        }
        // Tracked apart from the workspace swipe, which a finger-count change
        // spends while macOS goes on sliding between desktops (#677).
        let slid = self.space_slide.frame(touches);
        if !self.sliding_spaces && (output.is_some() || slid) {
            self.sliding_spaces = true;
            self.last_space_note = Some(at);
            self.space_gesture_note_due = true;
        } else if self.sliding_spaces
            && self
                .last_space_note
                .is_none_or(|last| at - last >= SPACE_GESTURE_REFRESH_SECONDS)
        {
            self.last_space_note = Some(at);
            self.space_gesture_note_due = true;
        }
        output
    }

    #[cfg(test)]
    fn report(
        &mut self,
        at: f64,
        report: TouchReport<'_>,
        pointer_down: bool,
    ) -> Option<(Swipe, Fingers)> {
        match self.report_event(at, report, pointer_down) {
            Some(GateOutput::Step(swipe, fingers)) => Some((swipe, fingers)),
            _ => None,
        }
    }

    #[cfg(test)]
    fn frame(
        &mut self,
        at: f64,
        touches: &[(f64, f64)],
        pointer_down: bool,
    ) -> Option<(Swipe, Fingers)> {
        match self.frame_event(at, touches, pointer_down) {
            Some(GateOutput::Step(swipe, fingers)) => Some((swipe, fingers)),
            _ => None,
        }
    }

    /// Whether the active touch sequence has moved horizontally with three or
    /// four fingers (and is not a pointer drag), so macOS may be sliding
    /// between desktops (#513). Stationary taps and resting palms do not arm
    /// the hold.
    #[cfg(test)]
    fn may_slide_spaces(&self) -> bool {
        self.sliding_spaces
    }

    /// Whether the frame just processed should publish a Space-gesture hold
    /// (on slide start, periodic refresh while held, and once on lift).
    fn take_space_gesture_note(&mut self) -> bool {
        std::mem::take(&mut self.space_gesture_note_due)
    }
}

/// Extracts timestamp (in seconds) and pure [`ScrollEvent`] fields from a `CGEvent`.
fn scroll_event_from_cg(cg_event: &CGEvent, raw_timestamp: u64) -> (f64, ScrollEvent) {
    let at = raw_timestamp as f64 * 1e-9;
    let is_continuous =
        CGEvent::integer_value_field(Some(cg_event), CGEventField::ScrollWheelEventIsContinuous)
            != 0;
    let phase = ScrollPhase::from_raw(
        u32::try_from(CGEvent::integer_value_field(
            Some(cg_event),
            CGEventField::ScrollWheelEventScrollPhase,
        ))
        .unwrap_or(0),
    );
    let momentum = MomentumPhase::from_raw(
        u32::try_from(CGEvent::integer_value_field(
            Some(cg_event),
            CGEventField::ScrollWheelEventMomentumPhase,
        ))
        .unwrap_or(0),
    );
    let mut delta_x = CGEvent::double_value_field(
        Some(cg_event),
        CGEventField::ScrollWheelEventPointDeltaAxis2,
    );
    let mut delta_y = CGEvent::double_value_field(
        Some(cg_event),
        CGEventField::ScrollWheelEventPointDeltaAxis1,
    );
    if delta_x == 0.0 && delta_y == 0.0 {
        delta_x = CGEvent::double_value_field(
            Some(cg_event),
            CGEventField::ScrollWheelEventFixedPtDeltaAxis2,
        );
        delta_y = CGEvent::double_value_field(
            Some(cg_event),
            CGEventField::ScrollWheelEventFixedPtDeltaAxis1,
        );
    }
    (
        at,
        ScrollEvent {
            is_continuous,
            phase,
            momentum,
            delta_x,
            delta_y,
        },
    )
}

/// Whether any pointer button is down in the login session, including synthetic
/// left-button drags generated by macOS Accessibility "Three Finger Drag".
fn pointer_button_down() -> bool {
    NSEvent::pressedMouseButtons() != 0
        || CGEventSource::button_state(
            CGEventSourceStateID::CombinedSessionState,
            CGMouseButton::Left,
        )
        || CGEventSource::button_state(CGEventSourceStateID::HIDSystemState, CGMouseButton::Left)
}

/// Combines the left-button press cached from tap events with the live session
/// state. At a lift or the start of a new touch sequence, a live "up" clears
/// the cached press, so a release the tap never saw (e.g. across sleep) cannot
/// suppress later swipes (#918). Presses and drags made while fingers touch
/// still suppress the current sequence through [`SwipeGate::pointer_pressed`].
fn pointer_held(cached: &Cell<bool>, live: bool, sequence_boundary: bool) -> bool {
    if sequence_boundary && !live {
        cached.set(false);
    }
    cached.get() || live
}

/// Whether macOS Natural scrolling is on (`com.apple.swipescrolldirection` in the
/// global domain). A missing value is the macOS default, on. Read on every swipe,
/// so toggling the setting applies to the next one.
fn natural_scrolling() -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("com.apple.swipescrolldirection");
    defaults
        .objectForKey(&key)
        .is_none_or(|_| defaults.boolForKey(&key))
}

/// Watches three- and four-finger trackpad swipes while automatic tiling runs and
/// reports each with the pointer's position. Gesture and pointer events are only
/// ever observed, through a `ListenOnly` tap: an active tap on gesture events
/// leaves the Touch Bar unresponsive to touch (#951). When `suppress_scroll` is
/// on, a second, active tap sees only `ScrollWheel` and drops events belonging
/// to recognized workspace swipes and their bounded inertial momentum tail.
pub struct SwipeMonitor {
    taps: Vec<(CFRetained<CFMachPort>, CFRetained<CFRunLoopSource>)>,
    suppress_scroll: bool,
    context: Box<Context>,
}

/// One event emitted by [`SwipeMonitor`], with the pointer's window-server coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SwipeEvent {
    /// Default instant workspace step (`[labs] swipe_scrub` off).
    Step(Swipe, Fingers, (i32, i32)),
    /// Continuous interactive scrub event (`[labs] swipe_scrub` on).
    Scrub(ScrubEvent, (i32, i32)),
}

type SwipeReporter = Box<dyn Fn(SwipeEvent)>;

struct Context {
    report: SwipeReporter,
    gate: RefCell<SwipeGate>,
    left_button_down: Cell<bool>,
    /// Latched macOS Natural scrolling direction for an in-flight scrub gesture.
    scrub_natural: Cell<Option<bool>>,
    suppress_scroll: bool,
    active: Cell<bool>,
    taps: RefCell<Vec<CFRetained<CFMachPort>>>,
}

/// The tap masks [`SwipeMonitor`] installs: a listen-only mask for gesture and
/// pointer events, plus an active mask (only `ScrollWheel`) when it suppresses
/// workspace-swipe scrolling. Gesture events never enter the active mask (#951).
fn tap_masks(suppress_scroll: bool) -> (u64, Option<u64>) {
    let gesture = NSEventType::Gesture.0 as u32;
    let mut listen = (1u64 << gesture)
        | (1u64 << CGEventType::LeftMouseDown.0)
        | (1u64 << CGEventType::LeftMouseDragged.0)
        | (1u64 << CGEventType::LeftMouseUp.0);
    if !suppress_scroll {
        return (listen, None);
    }
    listen |= (1u64 << CGEventType::RightMouseDown.0) | (1u64 << CGEventType::OtherMouseDown.0);
    (listen, Some(1u64 << CGEventType::ScrollWheel.0))
}

impl SwipeMonitor {
    /// Installs on the main run loop. Fails without Accessibility.
    pub fn install(
        fingers: Fingers,
        threshold: SwipeThreshold,
        scrub_mode: bool,
        suppress_scroll: bool,
        report: impl Fn(SwipeEvent) + 'static,
    ) -> Result<Self, String> {
        let context = Box::new(Context {
            report: Box::new(report),
            gate: RefCell::new(SwipeGate::new(fingers, threshold, scrub_mode)),
            left_button_down: Cell::new(false),
            scrub_natural: Cell::new(None),
            suppress_scroll,
            active: Cell::new(true),
            taps: RefCell::default(),
        });
        // Built first so `Drop` tears down any tap already added if a later one fails.
        let mut monitor = Self {
            taps: Vec::new(),
            suppress_scroll,
            context,
        };
        let (listen, filter) = tap_masks(suppress_scroll);
        monitor.add_tap(CGEventTapOptions::ListenOnly, listen)?;
        if let Some(filter) = filter {
            monitor.add_tap(CGEventTapOptions::Default, filter)?;
        }
        Ok(monitor)
    }

    fn add_tap(&mut self, options: CGEventTapOptions, mask: u64) -> Result<(), String> {
        // SAFETY: `tap_callback` matches `CGEventTapCallBack`, and `context` stays
        // heap-pinned in the monitor until `Drop` invalidates the tap.
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                options,
                mask,
                Some(tap_callback),
                (&raw const *self.context).cast_mut().cast(),
            )
        }
        .ok_or("trackpad swipes need Accessibility")?;
        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
            tap.invalidate();
            return Err("could not listen for trackpad swipes".into());
        };
        let Some(main) = CFRunLoop::main() else {
            tap.invalidate();
            return Err("the main run loop is unavailable".into());
        };
        // SAFETY: `kCFRunLoopCommonModes` is a static Core Foundation mode constant.
        main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        self.context.taps.borrow_mut().push(tap.clone());
        CGEvent::tap_enable(&tap, true);
        self.taps.push((tap, source));
        Ok(())
    }

    /// Whether this monitor filters workspace-swipe `ScrollWheel` events.
    #[must_use]
    pub const fn suppresses_scroll(&self) -> bool {
        self.suppress_scroll
    }

    /// Updates the configured workspace-swipe finger count live without reinstalling.
    pub fn set_fingers(&self, fingers: Fingers) {
        let cancelled = self
            .context
            .gate
            .try_borrow_mut()
            .ok()
            .and_then(|mut gate| gate.set_fingers(fingers));
        if let Some(event) = cancelled {
            self.context.scrub_natural.set(None);
            (self.context.report)(SwipeEvent::Scrub(event, (0, 0)));
        }
    }

    /// Updates the horizontal travel threshold live without reinstalling the tap.
    pub fn set_threshold(&self, threshold: SwipeThreshold) {
        if let Ok(mut gate) = self.context.gate.try_borrow_mut() {
            gate.set_threshold(threshold);
        }
    }

    /// Switches between instant swipes and interactive HUD scrubbing live without reinstalling.
    pub fn set_scrub_mode(&self, scrub_mode: bool) {
        let cancelled = self
            .context
            .gate
            .try_borrow_mut()
            .ok()
            .and_then(|mut gate| gate.set_scrub_mode(scrub_mode));
        if let Some(event) = cancelled {
            self.context.scrub_natural.set(None);
            (self.context.report)(SwipeEvent::Scrub(event, (0, 0)));
        }
    }
}

impl Drop for SwipeMonitor {
    fn drop(&mut self) {
        self.context.active.set(false);
        let main = CFRunLoop::main();
        for (tap, source) in &self.taps {
            CGEvent::tap_enable(tap, false);
            if let Some(main) = &main {
                // SAFETY: `kCFRunLoopCommonModes` is a static Core Foundation mode constant.
                main.remove_source(Some(source), unsafe { kCFRunLoopCommonModes });
            }
            tap.invalidate();
        }
        if let Ok(mut taps) = self.context.taps.try_borrow_mut() {
            taps.clear();
        }
    }
}

unsafe extern "C-unwind" fn tap_callback(
    _: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `user_info` points to the `Context` boxed in `SwipeMonitor::install`, which
    // outlives the tap, and the tap calls back only on the main thread.
    let context = unsafe { &*user_info.cast::<Context>() };
    // SAFETY: the tap passes a live event for the duration of the callback.
    let cg_event = unsafe { event.as_ref() };
    match event_type {
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
            if !context.active.get() {
                return event.as_ptr();
            }
            context.left_button_down.set(false);
            let cancelled = context
                .gate
                .try_borrow_mut()
                .ok()
                .and_then(|mut gate| gate.reset());
            if let Some(cancelled) = cancelled {
                context.scrub_natural.set(None);
                (context.report)(SwipeEvent::Scrub(cancelled, (0, 0)));
            }
            if let Ok(taps) = context.taps.try_borrow() {
                for tap in &*taps {
                    CGEvent::tap_enable(tap, true);
                }
            }
            return event.as_ptr();
        }
        CGEventType::LeftMouseDown | CGEventType::LeftMouseDragged => {
            context.left_button_down.set(true);
            let cancelled = context
                .gate
                .try_borrow_mut()
                .ok()
                .and_then(|mut gate| gate.pointer_pressed());
            if let Some(cancelled) = cancelled {
                context.scrub_natural.set(None);
                (context.report)(SwipeEvent::Scrub(cancelled, (0, 0)));
            }
            return event.as_ptr();
        }
        CGEventType::LeftMouseUp => {
            context.left_button_down.set(false);
            return event.as_ptr();
        }
        CGEventType::RightMouseDown | CGEventType::OtherMouseDown => {
            let cancelled = context
                .gate
                .try_borrow_mut()
                .ok()
                .and_then(|mut gate| gate.pointer_pressed());
            if let Some(cancelled) = cancelled {
                context.scrub_natural.set(None);
                (context.report)(SwipeEvent::Scrub(cancelled, (0, 0)));
            }
            return event.as_ptr();
        }
        CGEventType::ScrollWheel => {
            if !context.suppress_scroll || !context.active.get() {
                return event.as_ptr();
            }
            let Ok(mut gate) = context.gate.try_borrow_mut() else {
                return event.as_ptr();
            };
            if !gate.is_scroll_armed() {
                return event.as_ptr();
            }
            let raw_timestamp = CGEvent::timestamp(Some(cg_event));
            if raw_timestamp == 0 {
                return event.as_ptr();
            }
            let (at, scroll) = scroll_event_from_cg(cg_event, raw_timestamp);
            return if gate.should_suppress_scroll(at, scroll) {
                std::ptr::null_mut()
            } else {
                event.as_ptr()
            };
        }
        _ => {}
    }
    autoreleasepool(|_| {
        let Some(ns_event) = NSEvent::eventWithCGEvent(cg_event) else {
            return;
        };
        let at = ns_event.timestamp();
        let mut touching = Vec::new();
        let mut identities = Vec::new();
        let mut identified = true;
        let mut began = 0;
        let mut lifted = false;
        for touch in ns_event.allTouches().iter() {
            let phase = touch.phase();
            if phase.intersects(NSTouchPhase::Ended | NSTouchPhase::Cancelled) {
                lifted = true;
            } else if phase.intersects(NSTouchPhase::Touching) {
                if phase.intersects(NSTouchPhase::Began) {
                    began += 1;
                }
                let point = touch.normalizedPosition();
                touching.push((point.x, point.y));
                // AppKit compares touch identities with `isEqual:`, so equal
                // identities share a hash (#820).
                match touch.identity().downcast_ref::<NSObject>() {
                    Some(identity) => identities.push(identity.hash()),
                    None => identified = false,
                }
            }
        }
        if !identified {
            identities.clear();
        }
        let live_button_down = pointer_button_down();
        let Ok(mut gate) = context.gate.try_borrow_mut() else {
            return;
        };
        let report = TouchReport {
            touching: &touching,
            began,
            lifted,
            identities: &identities,
        };
        // Self-heal in case a LeftMouseUp was missed outside the tap.
        let boundary = touching.is_empty() || gate.starts_touch_sequence(at, report);
        let button_down = pointer_held(&context.left_button_down, live_button_down, boundary);
        let output = gate.report_event(at, report, button_down);
        let note_space_gesture = gate.take_space_gesture_note();
        drop(gate);
        if note_space_gesture {
            super::spaces::note_space_gesture();
        }
        if let Some(output) = output {
            let point = CGEvent::location(Some(cg_event));
            let point = (point.x.round() as i32, point.y.round() as i32);
            match output {
                GateOutput::Step(swipe, fingers) => {
                    (context.report)(SwipeEvent::Step(
                        swipe.for_scroll_direction(natural_scrolling()),
                        fingers,
                        point,
                    ));
                }
                GateOutput::Scrub(scrub) => {
                    let natural = match scrub {
                        ScrubEvent::Update { .. } => {
                            if let Some(latched) = context.scrub_natural.get() {
                                latched
                            } else {
                                let latched = natural_scrolling();
                                context.scrub_natural.set(Some(latched));
                                latched
                            }
                        }
                        ScrubEvent::Commit { .. } | ScrubEvent::Cancel => context
                            .scrub_natural
                            .take()
                            .unwrap_or_else(natural_scrolling),
                    };
                    (context.report)(SwipeEvent::Scrub(
                        scrub.for_scroll_direction(natural),
                        point,
                    ));
                }
            }
        }
    });
    event.as_ptr()
}

#[cfg(test)]
mod tests {
    use objc2_core_graphics::{CGMomentumScrollPhase, CGScrollEventUnit, CGScrollPhase};

    use super::*;

    fn fingers(x: f64, y: f64, count: usize) -> Vec<(f64, f64)> {
        (0..count)
            .map(|finger| (x + finger as f64 * 0.05, y))
            .collect()
    }

    #[test]
    fn gesture_events_only_ever_reach_a_listen_only_tap() {
        let gesture = 1u64 << NSEventType::Gesture.0;
        let scroll = 1u64 << CGEventType::ScrollWheel.0;
        for suppress_scroll in [false, true] {
            let (listen, filter) = tap_masks(suppress_scroll);
            assert_ne!(listen & gesture, 0);
            assert_eq!(listen & scroll, 0);
            assert_eq!(filter.is_some(), suppress_scroll);
            assert!(filter.is_none_or(|filter| filter == scroll));
        }
    }

    fn sweep(
        gate: &mut SwipeGate,
        start: f64,
        from: (f64, f64),
        to: (f64, f64),
        pointer_down: impl Fn(u32) -> bool,
    ) -> Vec<(Swipe, Fingers)> {
        (0..=20)
            .filter_map(|step| {
                let t = f64::from(step) / 20.0;
                let x = from.0 + (to.0 - from.0) * t;
                let y = from.1 + (to.1 - from.1) * t;
                gate.frame(
                    start + f64::from(step) * 0.01,
                    &fingers(x, y, 3),
                    pointer_down(step),
                )
            })
            .collect()
    }

    #[test]
    fn three_finger_drag_with_left_button_down_never_fires_a_swipe() {
        let mut gate = SwipeGate::default();
        // macOS Three Finger Drag starts with 3 touching fingers and posts
        // LeftMouseDown / LeftMouseDragged once horizontal motion begins.
        let swipes = sweep(&mut gate, 0.0, (0.2, 0.5), (0.6, 0.5), |step| step >= 2);
        assert!(swipes.is_empty());
        assert!(!gate.is_scroll_armed());

        // Lifting during macOS's drag-lock window, then continuing the drag,
        // still suppresses workspace swipes.
        assert_eq!(gate.frame(0.25, &[], true), None);
        let continued = sweep(&mut gate, 0.30, (0.2, 0.5), (0.6, 0.5), |_| true);
        assert!(continued.is_empty());
        assert!(!gate.is_scroll_armed());

        // Once the drag ends and fingers lift, normal three-finger swipes work.
        assert_eq!(gate.frame(0.55, &[], false), None);
        assert_eq!(
            sweep(&mut gate, 0.65, (0.2, 0.5), (0.6, 0.5), |_| false),
            [(Swipe::Right, Fingers::Three)]
        );
    }

    #[test]
    fn mouse_release_before_fingers_lift_keeps_current_gesture_suppressed() {
        let mut gate = SwipeGate::default();
        assert_eq!(gate.frame(0.0, &fingers(0.2, 0.5, 3), false), None);
        gate.pointer_pressed();
        assert!(!gate.is_scroll_armed());
        // Button released while the same three fingers keep sliding.
        let swipes = sweep(&mut gate, 0.02, (0.25, 0.5), (0.7, 0.5), |_| false);
        assert!(swipes.is_empty());
        assert!(!gate.is_scroll_armed());

        // Lifting all fingers re-arms the next normal swipe.
        assert_eq!(gate.frame(0.3, &[], false), None);
        assert_eq!(
            sweep(&mut gate, 0.4, (0.6, 0.5), (0.2, 0.5), |_| false),
            [(Swipe::Left, Fingers::Three)]
        );
    }

    #[test]
    fn an_ordinary_click_before_a_swipe_does_not_suppress_the_swipe() {
        let mut gate = SwipeGate::default();
        // Click with no trackpad fingers touching.
        gate.pointer_pressed();
        assert_eq!(
            sweep(&mut gate, 0.1, (0.6, 0.5), (0.2, 0.5), |_| false),
            [(Swipe::Left, Fingers::Three)]
        );
    }

    /// #513: macOS shows the arriving desktop once three or four fingers move
    /// horizontally, so horizontal slides arm the hold (and stay latched until
    /// lift), while a pointer drag, a two-finger scroll, a vertical swipe and
    /// lifted fingers do not.
    #[test]
    fn horizontal_three_or_four_finger_slides_arm_space_hold_until_lift() {
        let mut gate = SwipeGate::default();
        gate.frame(0.0, &fingers(0.3, 0.5, 3), false);
        assert!(!gate.may_slide_spaces());
        assert!(!gate.take_space_gesture_note());

        // Horizontal movement >= 0.015 latches sliding_spaces and notes once.
        gate.frame(0.01, &fingers(0.32, 0.5, 3), false);
        assert!(gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());

        // Subsequent 120 Hz frames stay latched without re-emitting every frame.
        gate.frame(0.02, &fingers(0.34, 0.5, 3), false);
        assert!(gate.may_slide_spaces());
        assert!(!gate.take_space_gesture_note());

        // Refresh fires only after SPACE_GESTURE_REFRESH_SECONDS.
        gate.frame(0.52, &fingers(0.35, 0.5, 3), false);
        assert!(gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());

        // Lifting emits one final note to anchor the post-lift settle and clears.
        gate.frame(0.55, &[], false);
        assert!(!gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());

        // Four-finger horizontal slide works the same way.
        gate.frame(1.0, &fingers(0.3, 0.5, 4), false);
        assert!(!gate.may_slide_spaces());
        gate.frame(1.01, &fingers(0.28, 0.5, 4), false);
        assert!(gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());
        gate.frame(1.02, &[], false);
        assert!(!gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());

        // Two-finger scroll and pointer drag never arm the hold.
        gate.frame(1.1, &fingers(0.3, 0.5, 2), false);
        gate.frame(1.11, &fingers(0.4, 0.5, 2), false);
        assert!(!gate.may_slide_spaces());
        assert!(!gate.take_space_gesture_note());

        gate.frame(1.2, &[], false);
        gate.frame(1.3, &fingers(0.3, 0.5, 3), true);
        gate.frame(1.31, &fingers(0.4, 0.5, 3), false);
        assert!(!gate.may_slide_spaces());
        assert!(!gate.take_space_gesture_note());
    }

    #[test]
    fn stationary_three_finger_touch_and_vertical_swipe_never_freeze_layout() {
        let mut gate = SwipeGate::default();
        // Resting three fingers or palm with small jitter for 120 frames (~1 s).
        for step in 0..120 {
            let jitter = if step % 2 == 0 { 0.0 } else { 0.004 };
            let touches = fingers(0.4 + jitter, 0.5 + jitter, 3);
            assert_eq!(gate.frame(f64::from(step) * 0.008, &touches, false), None);
            assert!(!gate.may_slide_spaces());
            assert!(!gate.take_space_gesture_note());
        }
        gate.frame(1.0, &[], false);
        assert!(!gate.take_space_gesture_note());

        // Upward three-finger Mission Control swipe with small horizontal drift.
        gate.frame(1.5, &fingers(0.5, 0.3, 3), false);
        for step in 1..=20 {
            let t = f64::from(step) / 20.0;
            let touches = fingers(0.5 + 0.02 * t, 0.3 + 0.3 * t, 3);
            assert_eq!(
                gate.frame(1.5 + f64::from(step) * 0.01, &touches, false),
                None
            );
            assert!(!gate.may_slide_spaces());
            assert!(!gate.take_space_gesture_note());
        }
        gate.frame(1.75, &[], false);
        assert!(!gate.take_space_gesture_note());
    }

    /// #677: a resting thumb that lifts mid-swipe (four fingers to three)
    /// spends the workspace swipe, but macOS still slides between desktops,
    /// so the remaining three fingers' horizontal slide arms the hold.
    #[test]
    fn a_thumb_lifting_mid_swipe_still_arms_space_hold() {
        let mut gate = SwipeGate::default();
        gate.frame(0.0, &fingers(0.5, 0.5, 4), false);
        gate.frame(0.01, &fingers(0.5, 0.5, 3), false);
        assert!(!gate.may_slide_spaces());
        assert!(!gate.take_space_gesture_note());

        gate.frame(0.02, &fingers(0.47, 0.5, 3), false);
        assert!(gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());

        gate.frame(0.03, &[], false);
        assert!(gate.take_space_gesture_note());
    }

    fn touching(touches: &[(f64, f64)], began: usize) -> TouchReport<'_> {
        TouchReport {
            touching: touches,
            began,
            lifted: false,
            identities: &[],
        }
    }

    /// Feeds a three-finger slide through the same cached/live button merge as
    /// the tap callback, with the live button state fixed for the whole slide.
    fn tap_sweep(
        gate: &mut SwipeGate,
        cached: &Cell<bool>,
        live: bool,
        start: f64,
    ) -> Vec<(Swipe, Fingers)> {
        (0..=20)
            .filter_map(|step| {
                let x = 0.2 + 0.4 * f64::from(step) / 20.0;
                let touches = fingers(x, 0.5, 3);
                let at = start + f64::from(step) * 0.01;
                let report = touching(&touches, if step == 0 { 3 } else { 0 });
                let boundary = gate.starts_touch_sequence(at, report);
                let held = pointer_held(cached, live, boundary);
                gate.report(at, report, held)
            })
            .collect()
    }

    /// #918: a left release the tap never saw (e.g. across sleep) must not
    /// suppress the next swipe once the live button state reads up, even when
    /// its first report already has fingers down. A real hold still suppresses.
    #[test]
    fn a_missed_mouse_release_does_not_suppress_the_first_swipe_after_a_gap() {
        let mut gate = SwipeGate::default();
        let cached = Cell::new(false);
        // LeftMouseDown with no fingers touching; its LeftMouseUp is lost.
        cached.set(true);
        gate.pointer_pressed();

        // A held button (live down) still suppresses a fresh swipe.
        assert!(tap_sweep(&mut gate, &cached, true, 1.0).is_empty());
        assert!(cached.get());

        // After a gap the live state reads up: the next swipe fires exactly once.
        assert_eq!(
            tap_sweep(&mut gate, &cached, false, 30.0),
            [(Swipe::Right, Fingers::Three)]
        );
        assert!(!cached.get());

        // A press made mid-sequence still suppresses that sequence even if the
        // live state reads up, until the fingers lift.
        let landed = fingers(0.2, 0.5, 3);
        let report = touching(&landed, 3);
        let held = pointer_held(&cached, false, gate.starts_touch_sequence(60.0, report));
        assert_eq!(gate.report(60.0, report, held), None);
        cached.set(true);
        gate.pointer_pressed();
        let moved = fingers(0.7, 0.5, 3);
        let report = touching(&moved, 0);
        assert!(!gate.starts_touch_sequence(60.01, report));
        let held = pointer_held(&cached, false, false);
        assert!(held);
        assert_eq!(gate.report(60.01, report, held), None);
    }

    /// #781: an empty report mid-swipe is not a lift, but it keeps a desktop
    /// slide's hold fresh the way the lift it used to be read as did.
    #[test]
    fn an_empty_report_mid_slide_refreshes_the_space_hold_without_lifting() {
        let mut gate = SwipeGate::default();
        let landed = fingers(0.3, 0.5, 3);
        assert_eq!(gate.report(0.0, touching(&landed, 3), false), None);
        let moved = fingers(0.33, 0.5, 3);
        assert_eq!(gate.report(0.01, touching(&moved, 0), false), None);
        assert!(gate.take_space_gesture_note());

        assert_eq!(gate.report(0.02, touching(&[], 0), false), None);
        assert!(gate.may_slide_spaces());
        assert!(gate.take_space_gesture_note());
    }

    #[test]
    fn custom_threshold_survives_drag_suppression_tap_reset_and_live_reload() {
        let mut gate = SwipeGate::new(Fingers::Three, SwipeThreshold::MIN, false);

        // At 3%, pointer drags remain suppressed throughout the touch sequence.
        assert!(
            sweep(&mut gate, 0.0, (0.5, 0.5), (0.58, 0.5), |step| step >= 1).is_empty(),
            "pointer drag must stay suppressed even at 3% threshold"
        );
        assert_eq!(gate.frame(0.25, &[], false), None);

        // A 4% swipe still fires after pointer suppression and after tap reset().
        assert_eq!(
            sweep(&mut gate, 0.35, (0.5, 0.5), (0.46, 0.5), |_| false),
            [(Swipe::Left, Fingers::Three)]
        );
        gate.reset();
        assert_eq!(
            sweep(&mut gate, 0.65, (0.5, 0.5), (0.54, 0.5), |_| false),
            [(Swipe::Right, Fingers::Three)]
        );
        assert_eq!(gate.frame(0.9, &[], false), None);

        // Live threshold update to Long (25%) requires 25% travel immediately.
        gate.set_threshold(SwipeThreshold::LONG);
        assert!(sweep(&mut gate, 1.0, (0.5, 0.5), (0.35, 0.5), |_| false).is_empty());
        assert_eq!(gate.frame(1.25, &[], false), None);
        assert_eq!(
            sweep(&mut gate, 1.35, (0.6, 0.5), (0.3, 0.5), |_| false),
            [(Swipe::Left, Fingers::Three)]
        );
    }

    #[test]
    fn cg_scroll_event_fields_and_phase_constants_map_accurately() {
        assert_eq!(ScrollPhase::from_raw(0), ScrollPhase::None);
        assert_eq!(
            ScrollPhase::from_raw(CGScrollPhase::Began.0),
            ScrollPhase::Began
        );
        assert_eq!(
            ScrollPhase::from_raw(CGScrollPhase::Changed.0),
            ScrollPhase::Changed
        );
        assert_eq!(
            ScrollPhase::from_raw(CGScrollPhase::Ended.0),
            ScrollPhase::Ended
        );
        assert_eq!(
            ScrollPhase::from_raw(CGScrollPhase::Cancelled.0),
            ScrollPhase::Cancelled
        );
        assert_eq!(
            ScrollPhase::from_raw(CGScrollPhase::MayBegin.0),
            ScrollPhase::MayBegin
        );

        assert_eq!(
            MomentumPhase::from_raw(CGMomentumScrollPhase::None.0),
            MomentumPhase::None
        );
        assert_eq!(
            MomentumPhase::from_raw(CGMomentumScrollPhase::Begin.0),
            MomentumPhase::Begin
        );
        assert_eq!(
            MomentumPhase::from_raw(CGMomentumScrollPhase::Continue.0),
            MomentumPhase::Continue
        );
        assert_eq!(
            MomentumPhase::from_raw(CGMomentumScrollPhase::End.0),
            MomentumPhase::End
        );

        let pixel = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, 10, -24, 0)
            .unwrap();
        CGEvent::set_integer_value_field(
            Some(&pixel),
            CGEventField::ScrollWheelEventScrollPhase,
            i64::from(CGScrollPhase::Changed.0),
        );
        CGEvent::set_integer_value_field(
            Some(&pixel),
            CGEventField::ScrollWheelEventMomentumPhase,
            i64::from(CGMomentumScrollPhase::Begin.0),
        );
        let (at, extracted) = scroll_event_from_cg(&pixel, 2_500_000_000);
        assert!((at - 2.5).abs() < 1e-9);
        assert_eq!(
            extracted,
            ScrollEvent {
                is_continuous: true,
                phase: ScrollPhase::Changed,
                momentum: MomentumPhase::Begin,
                delta_x: -24.0,
                delta_y: 10.0,
            }
        );

        let discrete =
            CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Line, 1, -3, 0, 0).unwrap();
        let (_, discrete_event) = scroll_event_from_cg(&discrete, 3_000_000_000);
        assert!(!discrete_event.is_continuous);
    }

    #[test]
    fn swipe_gate_suppresses_filtered_swipe_and_momentum_and_respects_live_finger_switch() {
        let mut gate = SwipeGate::new(Fingers::Three, SwipeThreshold::NORMAL, false);
        assert!(!gate.is_scroll_armed());

        let landed = fingers(0.6, 0.5, 3);
        assert_eq!(gate.report(0.0, touching(&landed, 3), false), None);
        let partial_slide = fingers(0.56, 0.5, 3);
        assert_eq!(gate.report(0.01, touching(&partial_slide, 0), false), None);
        assert!(gate.should_suppress_scroll(
            0.012,
            ScrollEvent {
                is_continuous: true,
                phase: ScrollPhase::Began,
                momentum: MomentumPhase::None,
                delta_x: -14.0,
                delta_y: 1.0,
            }
        ));

        // Partial empty report mid-swipe (#781) preserves scroll suppression!
        assert_eq!(gate.report(0.02, touching(&[], 0), false), None);
        assert!(gate.should_suppress_scroll(
            0.025,
            ScrollEvent {
                is_continuous: true,
                phase: ScrollPhase::Changed,
                momentum: MomentumPhase::None,
                delta_x: -18.0,
                delta_y: 2.0,
            }
        ));

        // Crossing 15% fires swipe, lifting arms momentum, and MomentumPhase::End clears it.
        let crossed = fingers(0.42, 0.5, 3);
        assert_eq!(
            gate.report(0.04, touching(&crossed, 0), false),
            Some((Swipe::Left, Fingers::Three))
        );
        assert_eq!(
            gate.report(
                0.06,
                TouchReport {
                    touching: &[],
                    began: 0,
                    lifted: true,
                    identities: &[],
                },
                false,
            ),
            None
        );
        assert!(gate.should_suppress_scroll(
            0.10,
            ScrollEvent {
                is_continuous: true,
                phase: ScrollPhase::None,
                momentum: MomentumPhase::Continue,
                delta_x: -9.0,
                delta_y: 0.0,
            }
        ));
        assert!(gate.should_suppress_scroll(
            0.30,
            ScrollEvent {
                is_continuous: true,
                phase: ScrollPhase::None,
                momentum: MomentumPhase::End,
                delta_x: 0.0,
                delta_y: 0.0,
            }
        ));
        assert!(!gate.is_scroll_armed());

        // All-new two-finger identities after a missed lift & landing disarm at 0 ms.
        assert_eq!(
            gate.report(
                0.50,
                TouchReport {
                    touching: &fingers(0.6, 0.5, 3),
                    began: 3,
                    lifted: false,
                    identities: &[1, 2, 3],
                },
                false,
            ),
            None
        );
        assert_eq!(
            gate.report(
                0.53,
                TouchReport {
                    touching: &fingers(0.4, 0.5, 3),
                    began: 0,
                    lifted: false,
                    identities: &[1, 2, 3],
                },
                false,
            ),
            Some((Swipe::Left, Fingers::Three))
        );
        assert!(gate.is_scroll_armed());
        assert_eq!(
            gate.report(
                0.56,
                TouchReport {
                    touching: &fingers(0.5, 0.5, 2),
                    began: 0,
                    lifted: false,
                    identities: &[4, 5],
                },
                false,
            ),
            None
        );
        assert!(!gate.is_scroll_armed());

        // Switching live to four-finger mode disarms three-finger scroll suppression.
        gate.set_fingers(Fingers::Four);
        assert_eq!(
            sweep(&mut gate, 1.2, (0.6, 0.5), (0.3, 0.5), |_| false),
            [(Swipe::Left, Fingers::Three)]
        );
        assert!(!gate.is_scroll_armed());
    }

    #[test]
    fn scrub_mode_keeps_scroll_suppressed_across_long_scrub_reversals_peel_off_and_momentum() {
        let mut gate = SwipeGate::new(Fingers::Three, SwipeThreshold::NORMAL, true);
        let horiz = |phase, dx| ScrollEvent {
            is_continuous: true,
            phase,
            momentum: MomentumPhase::None,
            delta_x: dx,
            delta_y: 0.0,
        };
        let coast = |momentum| ScrollEvent {
            is_continuous: true,
            phase: ScrollPhase::None,
            momentum,
            delta_x: -6.0,
            delta_y: 0.0,
        };

        // Land 3 fingers and move horizontally past engage threshold.
        assert_eq!(gate.frame_event(0.0, &fingers(0.70, 0.5, 3), false), None);
        assert!(matches!(
            gate.frame_event(0.02, &fingers(0.55, 0.5, 3), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 1,
                ..
            }))
        ));
        assert!(gate.is_scroll_armed());
        assert!(gate.should_suppress_scroll(0.025, horiz(ScrollPhase::Began, -10.0)));

        // Scrub further right and then reverse ALL the way back through dx == 0:
        // ScrollSuppressor must stay armed throughout!
        assert!(matches!(
            gate.frame_event(0.10, &fingers(0.40, 0.5, 3), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 1,
                ..
            }))
        ));
        assert!(gate.should_suppress_scroll(0.105, horiz(ScrollPhase::Changed, -8.0)));

        // Reverse right back onto the starting x (dx == 0): must NOT disarm!
        assert!(matches!(
            gate.frame_event(0.20, &fingers(0.70, 0.5, 3), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 0,
                ..
            }))
        ));
        assert!(gate.is_scroll_armed());
        assert!(gate.should_suppress_scroll(0.205, horiz(ScrollPhase::Changed, 4.0)));

        // Move to +2 and peel off 3 -> 2 -> 0: commits +2 on 3 -> 2, suppresses peel-off
        // and post-lift momentum, then disarms on MomentumPhase::End!
        assert!(matches!(
            gate.frame_event(0.30, &fingers(0.10, 0.5, 3), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 2,
                ..
            }))
        ));
        assert_eq!(
            gate.frame_event(0.32, &fingers(0.10, 0.5, 2), false),
            Some(GateOutput::Scrub(ScrubEvent::Commit { steps: 2 }))
        );
        assert!(gate.is_scroll_armed());
        assert!(gate.should_suppress_scroll(0.33, horiz(ScrollPhase::Changed, -3.0)));

        assert_eq!(gate.frame_event(0.34, &[], false), None);
        assert!(gate.is_scroll_armed());
        assert!(gate.should_suppress_scroll(0.36, coast(MomentumPhase::Begin)));
        assert!(gate.should_suppress_scroll(0.40, coast(MomentumPhase::Continue)));
        assert!(gate.should_suppress_scroll(0.44, coast(MomentumPhase::End)));
        assert!(!gate.is_scroll_armed());
    }

    #[test]
    fn scrub_mode_fails_open_on_cancel_pointer_drag_fresh_two_finger_scroll_and_missed_lift() {
        let mut gate = SwipeGate::new(Fingers::Three, SwipeThreshold::NORMAL, true);

        // 1. Returning to 0 and lifting cancels the scrub, suppresses residual momentum,
        //    and a fresh 2-finger scroll immediately disarms momentum!
        assert_eq!(gate.frame_event(0.0, &fingers(0.60, 0.5, 3), false), None);
        assert!(
            gate.frame_event(0.02, &fingers(0.42, 0.5, 3), false)
                .is_some()
        );
        assert!(matches!(
            gate.frame_event(0.06, &fingers(0.58, 0.5, 3), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 0,
                ..
            }))
        ));
        assert_eq!(
            gate.frame_event(0.08, &[], false),
            Some(GateOutput::Scrub(ScrubEvent::Cancel))
        );
        assert!(gate.is_scroll_armed());
        // Fresh 2-finger scroll MayBegin immediately interrupts momentum and passes through.
        let fresh = ScrollEvent {
            is_continuous: true,
            phase: ScrollPhase::MayBegin,
            momentum: MomentumPhase::None,
            delta_x: 0.0,
            delta_y: 0.0,
        };
        assert!(!gate.should_suppress_scroll(0.10, fresh));
        assert!(!gate.is_scroll_armed());

        // 2. Pointer press (Three Finger Drag) mid-scrub cancels immediately and fails open.
        assert_eq!(gate.frame_event(1.0, &fingers(0.60, 0.5, 3), false), None);
        assert!(
            gate.frame_event(1.02, &fingers(0.42, 0.5, 3), false)
                .is_some()
        );
        assert_eq!(gate.pointer_pressed(), Some(ScrubEvent::Cancel));
        assert!(!gate.is_scroll_armed());
        assert_eq!(gate.frame_event(1.05, &fingers(0.20, 0.5, 3), false), None);
        assert_eq!(gate.frame_event(1.08, &[], false), None);

        // 3. Missed lift followed by a brand-new set of 3 fingers cancels the stale scrub
        //    instead of committing it, and lets the new scrub begin cleanly.
        assert_eq!(
            gate.report_event(
                2.0,
                TouchReport {
                    touching: &fingers(0.70, 0.5, 3),
                    began: 3,
                    lifted: false,
                    identities: &[1, 2, 3],
                },
                false,
            ),
            None
        );
        assert!(matches!(
            gate.report_event(
                2.02,
                TouchReport {
                    touching: &fingers(0.40, 0.5, 3),
                    began: 0,
                    lifted: false,
                    identities: &[1, 2, 3],
                },
                false,
            ),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 1,
                ..
            }))
        ));
        // Fresh contacts land without lift of [1, 2, 3] ever arriving: must Cancel, not Commit!
        assert_eq!(
            gate.report_event(
                2.10,
                TouchReport {
                    touching: &fingers(0.70, 0.5, 3),
                    began: 3,
                    lifted: false,
                    identities: &[4, 5, 6],
                },
                false,
            ),
            Some(GateOutput::Scrub(ScrubEvent::Cancel))
        );
    }

    #[test]
    fn scrub_motionless_pause_then_peel_off_commits_while_fresh_two_finger_landing_cancels() {
        let mut gate = SwipeGate::new(Fingers::Three, SwipeThreshold::NORMAL, true);
        let horiz = |phase, dx| ScrollEvent {
            is_continuous: true,
            phase,
            momentum: MomentumPhase::None,
            delta_x: dx,
            delta_y: 0.0,
        };
        let coast = |momentum| ScrollEvent {
            is_continuous: true,
            phase: ScrollPhase::None,
            momentum,
            delta_x: -4.0,
            delta_y: 0.0,
        };

        // (a) Scrub -> 0.8s motionless pause -> natural 3 -> 2 peel-off (lifted: true) commits
        //     and suppresses the peel-off and post-lift momentum tail!
        assert_eq!(
            gate.report_event(
                0.0,
                TouchReport {
                    touching: &fingers(0.75, 0.5, 3),
                    began: 3,
                    lifted: false,
                    identities: &[1, 2, 3],
                },
                false,
            ),
            None
        );
        assert!(matches!(
            gate.report_event(
                0.02,
                TouchReport {
                    touching: &fingers(0.45, 0.5, 3),
                    began: 0,
                    lifted: false,
                    identities: &[1, 2, 3],
                },
                false,
            ),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 1,
                ..
            }))
        ));
        // 0.8s motionless pause, then ring finger lifts (3 -> 2 with lifted: true).
        assert_eq!(
            gate.report_event(
                0.82,
                TouchReport {
                    touching: &fingers(0.45, 0.5, 2),
                    began: 0,
                    lifted: true,
                    identities: &[1, 2],
                },
                false,
            ),
            Some(GateOutput::Scrub(ScrubEvent::Commit { steps: 1 }))
        );
        assert!(gate.is_scroll_armed());
        assert!(gate.should_suppress_scroll(0.83, horiz(ScrollPhase::Changed, -3.0)));
        // Final lift to 0 contacts arms post-lift momentum suppression until MomentumPhase::End.
        assert_eq!(
            gate.report_event(
                0.85,
                TouchReport {
                    touching: &[],
                    began: 0,
                    lifted: true,
                    identities: &[],
                },
                false,
            ),
            None
        );
        assert!(gate.should_suppress_scroll(0.87, coast(MomentumPhase::Begin)));
        assert!(gate.should_suppress_scroll(0.90, coast(MomentumPhase::End)));
        assert!(!gate.is_scroll_armed());

        // (b) Scrub -> missed lift -> fresh 2-finger scroll at both 0.2s and 0.8s later
        //     (lifted: false, began: 2, all_new) immediately cancels scrub and fails scroll open.
        for (start, delay) in [(2.0, 0.2), (5.0, 0.8)] {
            assert_eq!(
                gate.report_event(
                    start,
                    TouchReport {
                        touching: &fingers(0.75, 0.5, 3),
                        began: 3,
                        lifted: false,
                        identities: &[10, 11, 12],
                    },
                    false,
                ),
                None
            );
            assert!(matches!(
                gate.report_event(
                    start + 0.02,
                    TouchReport {
                        touching: &fingers(0.45, 0.5, 3),
                        began: 0,
                        lifted: false,
                        identities: &[10, 11, 12],
                    },
                    false,
                ),
                Some(GateOutput::Scrub(ScrubEvent::Update {
                    target_offset: 1,
                    ..
                }))
            ));
            let at = start + 0.02 + delay;
            assert_eq!(
                gate.report_event(
                    at,
                    TouchReport {
                        touching: &fingers(0.50, 0.5, 2),
                        began: 2,
                        lifted: false,
                        identities: &[20, 21],
                    },
                    false,
                ),
                Some(GateOutput::Scrub(ScrubEvent::Cancel)),
                "delay={delay}"
            );
            assert!(
                !gate.is_scroll_armed(),
                "delay={delay} must fail scroll open"
            );
            assert!(!gate.should_suppress_scroll(at + 0.01, horiz(ScrollPhase::Began, -8.0)));
            // Clear the 2-finger touch before the next iteration.
            assert_eq!(
                gate.report_event(
                    at + 0.05,
                    TouchReport {
                        touching: &[],
                        began: 0,
                        lifted: true,
                        identities: &[],
                    },
                    false,
                ),
                None
            );
        }
    }

    #[test]
    fn scrub_hold_keeps_scroll_suppressed_across_long_picker_pauses_and_zero_offset_release() {
        let mut gate = SwipeGate::new(Fingers::Three, SwipeThreshold::NORMAL, true);
        let horiz = |phase, dx| ScrollEvent {
            is_continuous: true,
            phase,
            momentum: MomentumPhase::None,
            delta_x: dx,
            delta_y: 0.0,
        };
        let coast = |momentum| ScrollEvent {
            is_continuous: true,
            phase: ScrollPhase::None,
            momentum,
            delta_x: -6.0,
            delta_y: 0.0,
        };

        // 1. Hold fingers motionless on the HUD picker across 0.5s..4.0s (1.5s and 3.5s),
        //    including a partial-report hold(), then resume scrubbing and commit cleanly!
        assert_eq!(
            gate.report_event(0.0, touching(&fingers(0.70, 0.5, 3), 3), false),
            None
        );
        assert!(matches!(
            gate.report_event(0.02, touching(&fingers(0.45, 0.5, 3), 0), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 1,
                ..
            }))
        ));
        assert!(gate.should_suppress_scroll(0.025, horiz(ScrollPhase::Began, -12.0)));
        // Partial report at 1.6s (> 0.5s STALE_SECONDS, <= 4.0s SCRUB_HOLD_STALE_SECONDS):
        assert_eq!(gate.report_event(1.60, touching(&[], 0), false), None);
        assert!(gate.is_scroll_armed());
        // Another 2.0s pause (3.6s since last full frame, 2.0s since hold) -> Changed still suppressed!
        assert!(gate.should_suppress_scroll(3.60, horiz(ScrollPhase::Changed, -8.0)));
        assert!(matches!(
            gate.report_event(3.62, touching(&fingers(0.15, 0.5, 3), 0), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 2,
                ..
            }))
        ));
        assert_eq!(
            gate.report_event(
                3.65,
                TouchReport {
                    touching: &[],
                    began: 0,
                    lifted: true,
                    identities: &[],
                },
                false,
            ),
            Some(GateOutput::Scrub(ScrubEvent::Commit { steps: 2 }))
        );
        assert!(gate.should_suppress_scroll(3.70, coast(MomentumPhase::Begin)));
        assert!(gate.should_suppress_scroll(3.80, coast(MomentumPhase::End)));
        assert!(!gate.is_scroll_armed());

        // 2. Sliding back to workspace 1 (target_offset == 0) after a 1.2s pause and finishing
        //    via peel-off (3 -> 2 -> 0) OR direct lift suppresses residual coasting momentum!
        assert_eq!(
            gate.report_event(5.0, touching(&fingers(0.70, 0.5, 3), 3), false),
            None
        );
        assert!(
            gate.report_event(5.02, touching(&fingers(0.45, 0.5, 3), 0), false)
                .is_some()
        );
        assert!(matches!(
            gate.report_event(6.20, touching(&fingers(0.70, 0.5, 3), 0), false),
            Some(GateOutput::Scrub(ScrubEvent::Update {
                target_offset: 0,
                ..
            }))
        ));
        assert_eq!(
            gate.report_event(
                6.25,
                TouchReport {
                    touching: &fingers(0.70, 0.5, 2),
                    began: 0,
                    lifted: true,
                    identities: &[],
                },
                false,
            ),
            Some(GateOutput::Scrub(ScrubEvent::Cancel))
        );
        assert!(gate.is_scroll_armed());
        assert!(gate.should_suppress_scroll(6.26, horiz(ScrollPhase::Changed, 4.0)));
        assert_eq!(
            gate.report_event(
                6.29,
                TouchReport {
                    touching: &[],
                    began: 0,
                    lifted: true,
                    identities: &[],
                },
                false,
            ),
            None
        );
        assert!(gate.should_suppress_scroll(6.30, coast(MomentumPhase::Begin)));
        assert!(gate.should_suppress_scroll(6.35, coast(MomentumPhase::Continue)));
        assert!(gate.should_suppress_scroll(6.40, coast(MomentumPhase::End)));
        assert!(!gate.is_scroll_armed());

        // 3. Mode-reset cancellation and > 4.0s stale timeout both fail scroll open immediately!
        assert_eq!(
            gate.report_event(8.0, touching(&fingers(0.70, 0.5, 3), 3), false),
            None
        );
        assert!(
            gate.report_event(8.02, touching(&fingers(0.45, 0.5, 3), 0), false)
                .is_some()
        );
        assert!(gate.is_scroll_armed());
        assert_eq!(gate.set_scrub_mode(false), Some(ScrubEvent::Cancel));
        assert!(!gate.is_scroll_armed());
        assert_eq!(gate.set_scrub_mode(true), None);

        assert_eq!(
            gate.report_event(10.0, touching(&fingers(0.70, 0.5, 3), 3), false),
            None
        );
        assert!(
            gate.report_event(10.02, touching(&fingers(0.45, 0.5, 3), 0), false)
                .is_some()
        );
        assert!(gate.is_scroll_armed());
        assert!(!gate.should_suppress_scroll(14.10, horiz(ScrollPhase::Changed, -8.0)));
        assert!(!gate.is_scroll_armed());
    }
}
