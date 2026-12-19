use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ptr::NonNull,
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSApplicationActivationPolicy;
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CGPoint};
use objc2_core_graphics::CGWindowID;

use crate::{AppInstanceId, PhysicalWindowId, Placement, Rect, Settings};

use super::{
    WindowObservation, application_bundle_id,
    ax::{
        application_element, attribute, cf_array_items, modal_window_server_entry,
        onscreen_windows, optional_bool_attribute, physical_window_id, set_attribute,
        set_ax_timeout, set_position, set_size, window_frame,
    },
    mouse_down,
    observe::{is_rescuable_window_element, is_transient_ax_error},
    observe_window, process_incarnation_matches, running_application,
};

mod focus;
mod frame;

/// Whether `id` is a live, visible-alpha, non-minimized, non-fullscreen, movable,
/// non-ignored `AXWindow` freshly resolved via its app's `AXWindows` (never stale cache).
/// Returns `Err(WindowAccessError::Unavailable)` when the app did not answer Accessibility.
pub fn is_rescuable_offscreen_window(id: &PhysicalWindowId) -> Result<bool, WindowAccessError> {
    autoreleasepool(|_| {
        let Some((_, layer)) = modal_window_server_entry(id) else {
            return Ok(false);
        };
        let Some(application) = running_application(&id.app) else {
            return Ok(false);
        };
        if application.isHidden() {
            return Ok(false);
        }
        let accessory = application.activationPolicy() == NSApplicationActivationPolicy::Accessory;
        let bundle_id = application_bundle_id(&application);
        let app_element = application_element(id.app.pid);
        let focused_started = Instant::now();
        let mut focused_transient_error = false;
        match attribute::<AXUIElement>(&app_element, "AXFocusedWindow") {
            Ok(focused) => {
                set_ax_timeout(&focused);
                if physical_window_id(&id.app, &focused).as_ref() == Some(id) {
                    return is_rescuable_window_element(&bundle_id, accessory, layer, &focused)
                        .map_err(|_| WindowAccessError::Unavailable);
                }
            }
            Err(AXError::APIDisabled) => return Err(WindowAccessError::Unavailable),
            Err(error) if unanswered(error, focused_started) => {
                return Err(WindowAccessError::Unavailable);
            }
            Err(error) if is_transient_ax_error(error) => {
                focused_transient_error = true;
            }
            Err(_) => {}
        }
        let windows = match attribute::<CFArray>(&app_element, "AXWindows") {
            Ok(windows) => windows,
            Err(error) if is_transient_ax_error(error) || focused_transient_error => {
                return Err(WindowAccessError::Unavailable);
            }
            Err(_) => return Ok(false),
        };
        for window in cf_array_items::<AXUIElement>(&windows) {
            set_ax_timeout(window);
            if physical_window_id(&id.app, window).as_ref() == Some(id) {
                return is_rescuable_window_element(&bundle_id, accessory, layer, window)
                    .map_err(|_| WindowAccessError::Unavailable);
            }
        }
        if focused_transient_error {
            return Err(WindowAccessError::Unavailable);
        }
        Ok(false)
    })
}

pub fn frame(id: &PhysicalWindowId) -> Result<Rect, WindowAccessError> {
    with_managed_window_attempt(id, |window| {
        let started = Instant::now();
        window_frame(window).ok_or_else(|| Attempt::failed_read(started))
    })
}
mod managed;
mod single_window;

pub use focus::{focus_window, raise_window};
use frame::apply_element;
pub use managed::apply_managed;
#[cfg(test)]
pub(super) use managed::group_placements_by_app;

#[derive(Debug, serde::Serialize)]
pub struct ApplyResult {
    pub window: PhysicalWindowId,
    pub target: Rect,
    pub actual: Option<Rect>,
    pub outcome: ApplyOutcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyOutcome {
    Applied,
    Constrained,
    Gone,
    Unavailable,
    Deferred,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowAccessError {
    Gone,
    Unavailable,
}

thread_local! {
    static MANAGED_WINDOWS: RefCell<HashMap<PhysicalWindowId, CFRetained<AXUIElement>>> =
        RefCell::new(HashMap::new());
}

pub fn apply(placements: &[Placement], settings: &Settings) -> Vec<ApplyResult> {
    apply_while(placements, settings, || true)
}

pub fn apply_while(
    placements: &[Placement],
    settings: &Settings,
    should_continue: impl FnMut() -> bool,
) -> Vec<ApplyResult> {
    autoreleasepool(|_| {
        apply_with_onscreen(
            placements,
            onscreen_windows().as_ref(),
            mouse_down,
            should_continue,
            |window, frame, onscreen| apply_window(window, frame, settings, onscreen),
        )
    })
}

fn apply_with_onscreen(
    placements: &[Placement],
    onscreen: Option<&HashMap<i32, HashMap<CGWindowID, i64>>>,
    is_mouse_down: impl Fn() -> bool,
    mut should_continue: impl FnMut() -> bool,
    mut apply_one: impl FnMut(
        &PhysicalWindowId,
        Rect,
        &HashMap<i32, HashMap<CGWindowID, i64>>,
    ) -> Option<ApplyResult>,
) -> Vec<ApplyResult> {
    let Some(onscreen) = onscreen else {
        // Without a WindowServer snapshot we cannot tell gone windows from live ones.
        let outcome = if is_mouse_down() {
            ApplyOutcome::Deferred
        } else {
            ApplyOutcome::Unavailable
        };
        return placements
            .iter()
            .take_while(|_| should_continue())
            .filter_map(|placement| {
                placement.window.as_ref().map(|window| ApplyResult {
                    window: window.clone(),
                    target: placement.frame,
                    actual: None,
                    outcome,
                })
            })
            .collect();
    };
    placements
        .iter()
        .take_while(|_| should_continue())
        .filter_map(|placement| {
            placement.window.as_ref().map(|window| {
                apply_one(window, placement.frame, onscreen).unwrap_or_else(|| ApplyResult {
                    window: window.clone(),
                    target: placement.frame,
                    actual: None,
                    outcome: ApplyOutcome::Gone,
                })
            })
        })
        .collect()
}

/// What window rules match on, for a window no observation lists (one an app reopened at a
/// parking spot). Its title stays in memory only; never log it.
pub struct WindowRuleProbe {
    pub bundle_id: String,
    /// The window's title, `None` when it has none or Accessibility could not read it.
    pub title: Option<std::sync::Arc<str>>,
    /// Whether Accessibility resolved the window, so a missing title is an answer.
    pub resolved: bool,
}

/// Reads `id`'s app bundle ID and window title for rule matching.
#[must_use]
pub fn window_rule_probe(id: &PhysicalWindowId) -> Option<WindowRuleProbe> {
    let bundle_id = autoreleasepool(|_| {
        running_application(&id.app)?
            .bundleIdentifier()
            .map(|value| value.to_string())
    })?;
    let read = with_managed_window_result(id, |window| {
        interpret_ax_title(attribute::<CFString>(window, "AXTitle"))
    });
    Some(WindowRuleProbe {
        bundle_id,
        resolved: read.is_ok(),
        title: read.ok().flatten(),
    })
}

fn interpret_ax_title(
    result: Result<CFRetained<CFString>, AXError>,
) -> Result<Option<std::sync::Arc<str>>, WindowAccessError> {
    match result {
        Ok(title) => Ok(Some(std::sync::Arc::from(title.to_string()))),
        Err(AXError::NoValue | AXError::AttributeUnsupported) => Ok(None),
        Err(_) => Err(WindowAccessError::Unavailable),
    }
}

/// How long a failed Accessibility call must have waited before the failure
/// counts as its app not answering: most of the 0.5 s messaging timeout. A
/// quick failure is an answer and keeps every fallback.
const UNANSWERED_AFTER: Duration = Duration::from_millis(350);

/// Why an operation on a window failed. `Unanswered`: the app sat out the
/// messaging timeout, so asking it again (another readback, its `AXWindows`)
/// would only wait out the same timeout once more (#899).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Attempt {
    Gone,
    Unavailable,
    Unanswered,
}

impl Attempt {
    /// A read that returned nothing after `started`.
    fn failed_read(started: Instant) -> Self {
        if started.elapsed() >= UNANSWERED_AFTER {
            Self::Unanswered
        } else {
            Self::Unavailable
        }
    }
}

impl From<WindowAccessError> for Attempt {
    fn from(error: WindowAccessError) -> Self {
        match error {
            WindowAccessError::Gone => Self::Gone,
            WindowAccessError::Unavailable => Self::Unavailable,
        }
    }
}

impl From<Attempt> for WindowAccessError {
    fn from(attempt: Attempt) -> Self {
        match attempt {
            Attempt::Gone => Self::Gone,
            Attempt::Unavailable | Attempt::Unanswered => Self::Unavailable,
        }
    }
}

/// Whether `result`, returned after `started`, is an app sitting out the
/// messaging timeout rather than an answer.
fn unanswered(result: AXError, started: Instant) -> bool {
    result == AXError::CannotComplete && started.elapsed() >= UNANSWERED_AFTER
}

/// What a write did. `Read` carries the frame it already read after its last
/// write, so the confirmation does not read it again; `Unanswered` means the
/// app sat out one of its calls (each timed on its own), so nothing more is
/// asked of it. Writes are always sent: one an app sits out still lands, in
/// order, once it answers (#722), and recovery favors restoration.
enum Write {
    Sent(AXError),
    Read(AXError, Option<Rect>),
    Unanswered,
}

pub fn set_position_only(id: &PhysicalWindowId, target: Rect) -> ApplyOutcome {
    write_position(id, target, position_matches)
}

/// Move a parked window back to its recovery frame `target`: position first,
/// then the recorded size if an app changed it while parked. The size write is
/// best effort (apps may clamp it); arrival is confirmed by position alone.
/// An app that sits out the first write is asked nothing more (#899).
pub fn set_restore_frame(id: &PhysicalWindowId, target: Rect) -> ApplyOutcome {
    write_window(
        id,
        target,
        |window| {
            let started = Instant::now();
            let result = set_position(window, target);
            if unanswered(result, started) {
                return Write::Unanswered;
            }
            let started = Instant::now();
            let Some(actual) = window_frame(window) else {
                return if Attempt::failed_read(started) == Attempt::Unanswered {
                    Write::Unanswered
                } else {
                    Write::Sent(result)
                };
            };
            if actual.width == target.width && actual.height == target.height {
                return Write::Read(result, Some(actual));
            }
            let _: AXError = set_size(window, target);
            let started = Instant::now();
            match window_frame(window) {
                Some(actual) if !actual.position_approximately_equals(target, 1) => {
                    send_position(window, target)
                }
                Some(actual) => Write::Read(result, Some(actual)),
                None if Attempt::failed_read(started) == Attempt::Unanswered => Write::Unanswered,
                None => Write::Sent(result),
            }
        },
        position_matches,
    )
}

/// Park a window at `target`, a [`crate::geometry::parked_frame`] position.
/// macOS may hold it above the requested corner to keep its title bar on
/// screen, which still parks it.
pub fn set_parked_position(id: &PhysicalWindowId, target: Rect) -> ApplyOutcome {
    write_position(id, target, |actual, target| {
        crate::geometry::parked_at(actual, target, POSITION_CONFIRM_TOLERANCE)
    })
}

fn write_position(
    id: &PhysicalWindowId,
    target: Rect,
    confirmed: impl Fn(Rect, Rect) -> bool,
) -> ApplyOutcome {
    write_window(
        id,
        target,
        |window| send_position(window, target),
        confirmed,
    )
}

/// One position write, timed on its own.
fn send_position(window: &AXUIElement, target: Rect) -> Write {
    let started = Instant::now();
    let result = set_position(window, target);
    if unanswered(result, started) {
        Write::Unanswered
    } else {
        Write::Sent(result)
    }
}

/// Write to `id` with window animations off, then confirm the frame it reads
/// back. An app that sits out the messaging timeout is not read back nor
/// looked up again: either would only wait out the same timeout (#899).
fn write_window(
    id: &PhysicalWindowId,
    target: Rect,
    write: impl Fn(&AXUIElement) -> Write,
    confirmed: impl Fn(Rect, Rect) -> bool,
) -> ApplyOutcome {
    match with_managed_window_attempt(id, |window| {
        let application = application_element(id.app.pid);
        let animations = WindowAnimationGuard::new(&id.app, &application);
        let written = write(window);
        drop(animations);
        let (result, actual) = match written {
            Write::Unanswered => return Err(Attempt::Unanswered),
            Write::Sent(result) => (result, window_frame(window)),
            Write::Read(result, actual) => (result, actual),
        };
        if actual.is_some_and(|actual| confirmed(actual, target)) {
            Ok(())
        } else if matches!(result, AXError::InvalidUIElement) {
            Err(Attempt::Gone)
        } else {
            Err(Attempt::Unavailable)
        }
    }) {
        Ok(()) => ApplyOutcome::Applied,
        Err(WindowAccessError::Gone) => ApplyOutcome::Gone,
        Err(WindowAccessError::Unavailable) => ApplyOutcome::Unavailable,
    }
}

pub(super) fn position_matches(actual: Rect, target: Rect) -> bool {
    actual.position_approximately_equals(target, POSITION_CONFIRM_TOLERANCE)
}

const POSITION_CONFIRM_TOLERANCE: i32 = 64;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWarpMouseCursorPosition(new_cursor_position: CGPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: libc::boolean_t) -> i32;
}

/// Move the mouse pointer to `point` in global display coordinates and
/// immediately re-associate mouse movement so macOS does not suppress real
/// input for 250 ms afterwards. Never warps while a mouse button is held.
#[must_use]
pub fn warp_pointer(point: (i32, i32)) -> bool {
    let target = CGPoint::new(f64::from(point.0), f64::from(point.1));
    warp_sequence(
        super::any_mouse_button_down,
        || {
            // SAFETY: `CGWarpMouseCursorPosition` takes a plain `CGPoint` by
            // value and does not retain pointers or require AppKit main-thread state.
            unsafe { CGWarpMouseCursorPosition(target) == 0 }
        },
        || {
            // SAFETY: `CGAssociateMouseAndMouseCursorPosition` takes a plain
            // `boolean_t` (`1` for true) to re-enable mouse-to-cursor coupling.
            let _: i32 = unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
        },
    )
}

fn warp_sequence(
    is_mouse_down: impl FnOnce() -> bool,
    warp: impl FnOnce() -> bool,
    reassociate: impl FnOnce(),
) -> bool {
    if is_mouse_down() {
        return false;
    }
    let warped = warp();
    reassociate();
    warped
}

fn apply_window(
    id: &PhysicalWindowId,
    target: Rect,
    settings: &Settings,
    onscreen: &HashMap<i32, HashMap<CGWindowID, i64>>,
) -> Option<ApplyResult> {
    if mouse_down() {
        return Some(ApplyResult {
            window: id.clone(),
            target,
            actual: None,
            outcome: ApplyOutcome::Deferred,
        });
    }
    let Some(application) = running_application(&id.app) else {
        return Some(ApplyResult {
            window: id.clone(),
            target,
            actual: None,
            outcome: ApplyOutcome::Gone,
        });
    };
    if !onscreen
        .get(&id.app.pid)
        .is_some_and(|windows| windows.contains_key(&id.window_id))
    {
        return Some(ApplyResult {
            window: id.clone(),
            target,
            actual: None,
            outcome: ApplyOutcome::Gone,
        });
    }
    let accessory = application.activationPolicy() == NSApplicationActivationPolicy::Accessory;
    let bundle_id = application_bundle_id(&application);
    let app = application_element(id.app.pid);
    let windows = attribute::<CFArray>(&app, "AXWindows").ok()?;
    for window in cf_array_items::<AXUIElement>(&windows) {
        set_ax_timeout(window);
        if physical_window_id(&id.app, window).as_ref() != Some(id) {
            continue;
        }
        if !matches!(
            observe_window(
                id.clone(),
                &bundle_id,
                false,
                accessory,
                window,
                onscreen.get(&id.app.pid)?,
                settings.output,
            ),
            Ok(WindowObservation::Observed(_))
        ) {
            return Some(ApplyResult {
                window: id.clone(),
                target,
                actual: window_frame(window),
                outcome: ApplyOutcome::Unavailable,
            });
        }

        let _animations = WindowAnimationGuard::new(&id.app, &app);
        return Some(apply_element(id, window, target, settings));
    }
    None
}

/// Apps that answered `AXEnhancedUserInterface` with `AttributeUnsupported`,
/// as the presenter keeps them: asking again on every layout pass is a wasted
/// round trip (#797). Plain app IDs shared by the apply lanes, never a handle.
static ENHANCED_UI_UNSUPPORTED: LazyLock<Mutex<HashSet<AppInstanceId>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn enhanced_ui_unsupported() -> std::sync::MutexGuard<'static, HashSet<AppInstanceId>> {
    ENHANCED_UI_UNSUPPORTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Whether `app`'s enhanced UI is on and must be turned off for a write.
/// `read` asks the app; an app that does not support the attribute is
/// remembered and never asked again.
fn enhanced_ui_on(app: &AppInstanceId, read: impl FnOnce() -> Result<bool, AXError>) -> bool {
    if enhanced_ui_unsupported().contains(app) {
        return false;
    }
    match read() {
        Ok(on) => on,
        Err(AXError::AttributeUnsupported) => {
            enhanced_ui_unsupported().insert(app.clone());
            false
        }
        Err(_) => false,
    }
}

struct WindowAnimationGuard<'a> {
    application: &'a AXUIElement,
    restore_enhanced_ui: bool,
}

impl<'a> WindowAnimationGuard<'a> {
    fn new(app: &AppInstanceId, application: &'a AXUIElement) -> Self {
        let restore_enhanced_ui = enhanced_ui_on(app, || {
            attribute::<CFBoolean>(application, "AXEnhancedUserInterface").map(|on| on.value())
        });
        if restore_enhanced_ui {
            let _: AXError = set_attribute(
                application,
                "AXEnhancedUserInterface",
                CFBoolean::new(false),
            );
        }
        Self {
            application,
            restore_enhanced_ui,
        }
    }
}

impl Drop for WindowAnimationGuard<'_> {
    fn drop(&mut self) {
        if self.restore_enhanced_ui {
            let _: AXError = set_attribute(
                self.application,
                "AXEnhancedUserInterface",
                CFBoolean::new(true),
            );
        }
    }
}

/// How resolving a window afresh through its app's `AXWindows` went, after an
/// operation on its cached handle failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowLookup {
    /// The app did not answer (busy or hung); nothing shows the handle is stale.
    Unanswered,
    /// The app is gone, relaunched, or no longer lists the window.
    Missing,
    /// The app listed the window, so its fresh handle replaces the cached one.
    Found,
}

/// Whether a cached handle whose operation failed stays cached after `lookup`.
/// A handle can go stale while the window lives on (an app rebuilds its
/// accessibility tree), so it is dropped once the app answers. An app that does
/// not answer keeps it: writes sent on it still land, in order, when the app
/// resumes, and without it no later write (a rolled-back switch's park, #722)
/// could reach the app at all until it answers again.
#[must_use]
pub fn keeps_failed_handle(lookup: WindowLookup) -> bool {
    lookup == WindowLookup::Unanswered
}

fn with_managed_window_result<T>(
    id: &PhysicalWindowId,
    mut operation: impl FnMut(&AXUIElement) -> Result<T, WindowAccessError>,
) -> Result<T, WindowAccessError> {
    with_managed_window_attempt(id, |window| operation(window).map_err(Attempt::from))
}

fn with_managed_window_attempt<T>(
    id: &PhysicalWindowId,
    mut operation: impl FnMut(&AXUIElement) -> Result<T, Attempt>,
) -> Result<T, WindowAccessError> {
    let cached = MANAGED_WINDOWS.with(|windows| windows.borrow().get(id).cloned());
    if let Some(window) = &cached {
        match operation(window) {
            Ok(value) => return Ok(value),
            // The app sat out the timeout on its cached handle; its
            // `AXWindows` would too, and an app that does not answer keeps
            // that handle anyway (#722, #899).
            Err(Attempt::Unanswered) => return Err(WindowAccessError::Unavailable),
            Err(Attempt::Gone | Attempt::Unavailable) => {}
        }
    }
    // Resolve the window afresh once before reporting it unavailable or gone.
    let mut access = |window: &AXUIElement| operation(window).map_err(WindowAccessError::from);
    let (lookup, result) = resolve_managed_window(id, &mut access);
    if cached.is_some() && !keeps_failed_handle(lookup) && result.is_err() {
        evict_managed_window(id);
    }
    result
}

fn resolve_managed_window<T>(
    id: &PhysicalWindowId,
    operation: &mut impl FnMut(&AXUIElement) -> Result<T, WindowAccessError>,
) -> (WindowLookup, Result<T, WindowAccessError>) {
    if !process_incarnation_matches(&id.app) {
        evict_managed_app(&id.app);
        return (WindowLookup::Missing, Err(WindowAccessError::Gone));
    }
    let app = application_element(id.app.pid);
    match attribute::<CFArray>(&app, "AXWindows") {
        Ok(windows) => {
            for window in cf_array_items::<AXUIElement>(&windows) {
                set_ax_timeout(window);
                if physical_window_id(&id.app, window).as_ref() == Some(id) {
                    let result = operation(window);
                    if result.is_ok() {
                        cache_managed_window(id, window);
                    }
                    return (WindowLookup::Found, result);
                }
            }
        }
        Err(AXError::InvalidUIElement) => {
            return (WindowLookup::Missing, Err(WindowAccessError::Gone));
        }
        Err(AXError::NoValue | AXError::AttributeUnsupported) => {}
        Err(_) => {
            return (
                WindowLookup::Unanswered,
                Err(WindowAccessError::Unavailable),
            );
        }
    }
    // Modal panels (e.g. AppKit `runModalForWindow:`) can appear in `AXFocusedWindow`
    // while omitted from `AXWindows`. Only treat a transient error as `Unanswered` if AX is
    // disabled, the probe sat out the timeout, or WindowServer still lists `id`.
    let focused_started = Instant::now();
    match attribute::<AXUIElement>(&app, "AXFocusedWindow") {
        Ok(focused) => {
            set_ax_timeout(&focused);
            if physical_window_id(&id.app, &focused).as_ref() == Some(id) {
                let result = operation(&focused);
                if result.is_ok() {
                    cache_managed_window(id, &focused);
                }
                return (WindowLookup::Found, result);
            }
        }
        Err(error)
            if error == AXError::APIDisabled
                || unanswered(error, focused_started)
                || (is_transient_ax_error(error) && modal_window_server_entry(id).is_some()) =>
        {
            return (
                WindowLookup::Unanswered,
                Err(WindowAccessError::Unavailable),
            );
        }
        Err(_) => {}
    }
    (WindowLookup::Missing, Err(WindowAccessError::Gone))
}

/// Reads `AXMinimized` from the cached handle only, with a short timeout, so
/// an unresponsive app cannot hold up the cycle; no handle means no evidence.
pub(super) fn cached_window_is_minimized(id: &PhysicalWindowId) -> bool {
    cached_window_flag(id, "AXMinimized")
}

/// Whether the cached window is in macOS native fullscreen (`AXFullScreen`).
pub(super) fn cached_window_is_fullscreen(id: &PhysicalWindowId) -> bool {
    cached_window_flag(id, "AXFullScreen")
}

fn cached_window_flag(id: &PhysicalWindowId, attribute: &'static str) -> bool {
    let Some(window) = MANAGED_WINDOWS.with(|windows| windows.borrow().get(id).cloned()) else {
        return false;
    };
    // SAFETY: `window` is a live cached `AXUIElement`; the timeout is restored below.
    let _: AXError = unsafe { window.set_messaging_timeout(0.05) };
    let value = optional_bool_attribute(&window, attribute).unwrap_or(false);
    set_ax_timeout(&window);
    value
}

pub(super) fn cache_managed_window(id: &PhysicalWindowId, window: &AXUIElement) {
    // SAFETY: `window` is a valid `AXUIElement` reference backed by Core Foundation refcounting.
    let retained = unsafe { CFRetained::retain(NonNull::from(window)) };
    MANAGED_WINDOWS.with(|windows| {
        windows.borrow_mut().insert(id.clone(), retained);
    });
}

fn evict_managed_window(id: &PhysicalWindowId) {
    MANAGED_WINDOWS.with(|windows| {
        windows.borrow_mut().remove(id);
    });
}

pub(super) fn evict_managed_app(app: &AppInstanceId) {
    MANAGED_WINDOWS.with(|windows| {
        windows.borrow_mut().retain(|window, _| &window.app != app);
    });
    enhanced_ui_unsupported().remove(app);
}

pub(super) fn prune_managed_app(app: &AppInstanceId, current: &HashSet<PhysicalWindowId>) {
    MANAGED_WINDOWS.with(|windows| {
        windows
            .borrow_mut()
            .retain(|window, _| keep_cached_window(window, app, current));
    });
}

fn keep_cached_window(
    window: &PhysicalWindowId,
    app: &AppInstanceId,
    current: &HashSet<PhysicalWindowId>,
) -> bool {
    if window.app == *app {
        current.contains(window)
    } else {
        window.app.pid != app.pid || window.app.launched_at > app.launched_at
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use std::collections::HashSet;

    use objc2_application_services::AXError;
    use objc2_core_foundation::CFString;

    use super::{
        ApplyOutcome, WindowAccessError, WindowLookup, apply_with_onscreen, enhanced_ui_on,
        enhanced_ui_unsupported, evict_managed_app,
        frame::{FrameWrite, WritePlan, arrived_short, frame_outcome, write_frame},
        interpret_ax_title, keep_cached_window, keeps_failed_handle, warp_sequence,
    };
    use crate::{AppInstanceId, PhysicalWindowId, Placement, Rect, Settings};

    /// #722: a busy app keeps its window's handle, so a park written after a
    /// timed-out restore is still sent and lands behind it; once the app
    /// answers, a failed handle is dropped as before.
    #[test]
    fn a_failed_handle_is_kept_only_while_its_app_does_not_answer() {
        assert!(keeps_failed_handle(WindowLookup::Unanswered));
        assert!(!keeps_failed_handle(WindowLookup::Missing));
        assert!(!keeps_failed_handle(WindowLookup::Found));
    }

    #[test]
    fn a_window_from_another_display_that_lands_short_is_sized_again() {
        // #428: center display above, a taller portrait display to its left.
        let center = Rect {
            x: 0,
            y: 30,
            width: 2560,
            height: 1410,
        };
        let portrait = Rect {
            x: -1440,
            y: -583,
            width: 1440,
            height: 2530,
        };
        let settings = Settings {
            output: portrait,
            frame_tolerance: crate::reconcile::DEFAULT_FRAME_TOLERANCE,
            spacing: crate::spacing::Spacing::default(),
            layout: crate::config::LayoutMode::default(),
        };
        let clamped = Rect {
            height: 2023,
            ..portrait
        };
        assert!(arrived_short(
            Some(center),
            portrait,
            Some(clamped),
            &settings
        ));
        // Already on the display: a short frame is the app's own answer.
        assert!(!arrived_short(
            Some(portrait),
            portrait,
            Some(clamped),
            &settings
        ));
        // A full-size landing, or one that did not reach its place, needs nothing.
        assert!(!arrived_short(
            Some(center),
            portrait,
            Some(portrait),
            &settings
        ));
        let elsewhere = Rect { x: 0, ..clamped };
        assert!(!arrived_short(
            Some(center),
            portrait,
            Some(elsewhere),
            &settings
        ));
        assert!(!arrived_short(None, portrait, Some(clamped), &settings));
    }

    #[test]
    fn enhanced_ui_unsupported_is_asked_once_per_app() {
        let app = AppInstanceId {
            pid: 900_001,
            launched_at: 7,
        };
        let asks = RefCell::new(0);
        let ask = || {
            *asks.borrow_mut() += 1;
            Err(AXError::AttributeUnsupported)
        };
        assert!(!enhanced_ui_on(&app, ask));
        assert!(!enhanced_ui_on(&app, ask));
        assert_eq!(*asks.borrow(), 1);
        // A relaunch is a new app and is asked again.
        let relaunched = AppInstanceId {
            launched_at: 8,
            ..app.clone()
        };
        assert!(enhanced_ui_on(&relaunched, || Ok(true)));
        // A transient failure is not remembered.
        let busy = AppInstanceId {
            pid: 900_002,
            launched_at: 1,
        };
        assert!(!enhanced_ui_on(&busy, || Err(AXError::CannotComplete)));
        assert!(enhanced_ui_on(&busy, || Ok(true)));
        evict_managed_app(&app);
        assert!(!enhanced_ui_unsupported().contains(&app));
    }

    #[test]
    fn a_refused_size_before_the_move_still_moves_the_window() {
        let calls = RefCell::new(Vec::new());
        let sizes = RefCell::new(vec![AXError::Success, AXError::CannotComplete]);

        let wrote = write_frame(
            WritePlan::SizeMoveSize,
            || {
                calls.borrow_mut().push("size");
                sizes.borrow_mut().pop().unwrap()
            },
            || {
                calls.borrow_mut().push("position");
                AXError::Success
            },
        );

        assert!(wrote.written());
        assert_eq!(*calls.borrow(), ["size", "position", "size"]);
    }

    #[test]
    fn a_refused_move_or_final_size_is_not_written() {
        let refused_move = write_frame(
            WritePlan::SizeMoveSize,
            || AXError::Success,
            || AXError::CannotComplete,
        );
        assert!(!refused_move.written());
        let sizes = RefCell::new(vec![AXError::CannotComplete, AXError::Success]);
        let write = write_frame(
            WritePlan::SizeMoveSize,
            || sizes.borrow_mut().pop().unwrap(),
            || AXError::Success,
        );
        assert_eq!(
            write,
            FrameWrite {
                moved: true,
                sized: false,
            }
        );
        assert!(!write.written());
    }

    /// #726: a fixed-size window tiled by a `tile` rule refuses every size
    /// write; moved to its tile's corner it keeps its own size there, which
    /// must not block the layout of a workspace it is revealed with.
    #[test]
    fn a_window_that_moves_but_cannot_resize_is_constrained_not_unavailable() {
        let tile = Rect {
            x: 0,
            y: 30,
            width: 1280,
            height: 1410,
        };
        let native = Rect {
            width: 620,
            height: 420,
            ..tile
        };
        let moved_only = FrameWrite {
            moved: true,
            sized: false,
        };
        assert_eq!(
            frame_outcome(moved_only, tile, Some(native), 0),
            ApplyOutcome::Constrained
        );
        let elsewhere = Rect {
            x: 900,
            y: 600,
            ..native
        };
        assert_eq!(
            frame_outcome(moved_only, tile, Some(elsewhere), 0),
            ApplyOutcome::Unavailable
        );
        let refused = FrameWrite {
            moved: false,
            sized: false,
        };
        assert_eq!(
            frame_outcome(refused, tile, Some(native), 0),
            ApplyOutcome::Unavailable
        );
        assert_eq!(
            frame_outcome(refused, tile, Some(tile), 0),
            ApplyOutcome::Applied
        );
        assert_eq!(
            frame_outcome(moved_only, tile, None, 0),
            ApplyOutcome::Unavailable
        );
    }

    #[test]
    fn warp_reassociates_immediately_after_warping_and_skips_while_mouse_is_down() {
        let calls = RefCell::new(Vec::new());
        assert!(!warp_sequence(
            || true,
            || {
                calls.borrow_mut().push("warp");
                true
            },
            || calls.borrow_mut().push("reassociate"),
        ));
        assert!(calls.borrow().is_empty());

        assert!(warp_sequence(
            || false,
            || {
                calls.borrow_mut().push("warp");
                true
            },
            || calls.borrow_mut().push("reassociate"),
        ));
        assert_eq!(*calls.borrow(), ["warp", "reassociate"]);
    }

    #[test]
    fn ax_title_timeout_marks_rule_probe_unresolved_instead_of_untitled() {
        assert_eq!(
            interpret_ax_title(Ok(CFString::from_str("Work")))
                .unwrap()
                .as_deref(),
            Some("Work")
        );
        assert_eq!(interpret_ax_title(Err(AXError::NoValue)), Ok(None));
        assert_eq!(
            interpret_ax_title(Err(AXError::AttributeUnsupported)),
            Ok(None)
        );
        assert_eq!(
            interpret_ax_title(Err(AXError::CannotComplete)),
            Err(WindowAccessError::Unavailable)
        );
        assert_eq!(
            interpret_ax_title(Err(AXError::APIDisabled)),
            Err(WindowAccessError::Unavailable)
        );
    }

    #[test]
    fn prune_managed_app_evicts_older_incarnations_reusing_the_same_pid() {
        let older_app = AppInstanceId {
            pid: 42,
            launched_at: 100,
        };
        let current_app = AppInstanceId {
            pid: 42,
            launched_at: 200,
        };
        let other_app = AppInstanceId {
            pid: 99,
            launched_at: 50,
        };
        let kept_current = PhysicalWindowId {
            app: current_app.clone(),
            window_id: 1,
        };
        let closed_current = PhysicalWindowId {
            app: current_app.clone(),
            window_id: 2,
        };
        let stale_reused_pid = PhysicalWindowId {
            app: older_app,
            window_id: 3,
        };
        let unrelated = PhysicalWindowId {
            app: other_app,
            window_id: 4,
        };
        let current = HashSet::from([kept_current.clone()]);

        assert!(keep_cached_window(&kept_current, &current_app, &current));
        assert!(!keep_cached_window(&closed_current, &current_app, &current));
        assert!(!keep_cached_window(
            &stale_reused_pid,
            &current_app,
            &current
        ));
        assert!(keep_cached_window(&unrelated, &current_app, &current));
    }

    #[test]
    fn apply_with_missing_onscreen_snapshot_reports_unavailable_instead_of_gone() {
        let window = PhysicalWindowId {
            app: AppInstanceId {
                pid: 42,
                launched_at: 100,
            },
            window_id: 7,
        };
        let frame = Rect {
            x: 0,
            y: 0,
            width: 800,
            height: 600,
        };
        let placements = vec![Placement {
            slot: crate::SlotId(1),
            window: Some(window.clone()),
            frame,
        }];
        let unavailable = apply_with_onscreen(
            &placements,
            None,
            || false,
            || true,
            |_, _, _| panic!("must not apply without WindowServer snapshot"),
        );
        assert_eq!(unavailable.len(), 1);
        assert_eq!(unavailable[0].outcome, ApplyOutcome::Unavailable);

        let deferred = apply_with_onscreen(
            &placements,
            None,
            || true,
            || true,
            |_, _, _| panic!("must not apply while mouse is down"),
        );
        assert_eq!(deferred.len(), 1);
        assert_eq!(deferred[0].outcome, ApplyOutcome::Deferred);
    }
}
