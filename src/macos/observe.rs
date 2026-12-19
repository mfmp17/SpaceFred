//! Reading one running application's Accessibility windows and classifying each
//! normal-level (`kCGNormalWindowLevel`) `AXWindow` as tiled, floating, or ignored.

use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
};

use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFArray, CFString};
use objc2_core_graphics::CGWindowID;

use crate::{AppObservation, ObservedApplication, ObservedWindow, PhysicalWindowId, Rect};

use super::{
    LOCK_SCREEN_BUNDLE_ID, app_instance_with_pid,
    apply::{cache_managed_window, prune_managed_app},
    ax::{
        application_element, attribute, cf_array_items, is_non_standard_window_element,
        optional_bool_attribute, physical_window_id, set_ax_timeout,
    },
    classify::{
        DialogHint, OffscreenDialogTraits, TitleBar, TitleButton, WindowSubrole, is_chromium_popup,
        is_dialog, is_file_panel_identifier, is_ignored, is_rescuable_offscreen_dialog,
        needs_zoom_button,
    },
    is_own_application,
    window_attributes::{WindowAttribute, WindowAttributes},
};

pub(super) enum WindowObservation {
    Observed(ObservedWindow),
    Ignored,
}

const MAX_LOGGED_OBSERVE_DIAGNOSTICS: usize = 256;
const MAX_AX_TOKEN_LOG_LEN: usize = 64;

/// Sanitizes an app-supplied Accessibility token (like `AXRole` or `AXSubrole`) before writing
/// it to `agent.log`, stripping control characters and capping length.
fn sanitize_ax_token(raw: &str) -> String {
    raw.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(MAX_AX_TOKEN_LOG_LEN)
        .collect()
}

#[derive(Default)]
struct ObserveDiagnosticLog {
    seen: HashSet<(crate::AppInstanceId, String)>,
}

impl ObserveDiagnosticLog {
    fn record_once(&mut self, app: &crate::AppInstanceId, kind: &str, detail: &str) -> bool {
        let key = (app.clone(), format!("{kind}:{detail}"));
        if self.seen.contains(&key) {
            return false;
        }
        if self.seen.len() >= MAX_LOGGED_OBSERVE_DIAGNOSTICS {
            self.seen.clear();
        }
        self.seen.insert(key)
    }
}

pub(super) fn is_transient_ax_error(error: AXError) -> bool {
    matches!(error, AXError::CannotComplete | AXError::APIDisabled)
}

/// Aborts before `is_settable("AXPosition")` when reading the frame already hit a transient
/// Accessibility failure (e.g. hung-app `CannotComplete` timeout), avoiding a second timeout.
fn frame_before_settable(result: Result<Option<Rect>, AXError>) -> Result<Option<Rect>, AXError> {
    match result {
        Ok(frame) => Ok(frame),
        Err(error) if is_transient_ax_error(error) => Err(error),
        Err(_) => Ok(None),
    }
}

fn loggable_ignored_frame(attributes: &WindowAttributes<'_>, output: Rect) -> bool {
    if attributes
        .optional_bool(WindowAttribute::Minimized)
        .unwrap_or(false)
        || attributes
            .optional_bool(WindowAttribute::FullScreen)
            .unwrap_or(false)
    {
        return false;
    }
    attributes.frame().is_some_and(|frame| {
        frame.width >= MIN_MANAGEABLE_WINDOW_DIMENSION
            && frame.height >= MIN_MANAGEABLE_WINDOW_DIMENSION
            && output.contains_center(frame)
    })
}

/// Logs a title-free observation skip or failure at most once per `(app_incarnation, detail)`
/// so apps whose windows are skipped or unreadable are diagnosable from `agent.log` without
/// Accessibility tooling (#897).
fn log_observe_once(app: &crate::AppInstanceId, bundle_id: &str, kind: &str, detail: &str) {
    static LOG: LazyLock<Mutex<ObserveDiagnosticLog>> =
        LazyLock::new(|| Mutex::new(ObserveDiagnosticLog::default()));
    let inserted = LOG
        .lock()
        .is_ok_and(|mut log| log.record_once(app, kind, detail));
    if inserted {
        crate::agent_log::write_line(&format!(
            "spaceman: observe {kind}: {bundle_id} (pid={}): {detail}\n",
            app.pid
        ));
    }
}

/// Whether an off-screen unmanaged `AXUIElement` is a genuine movable, visible, non-ignored
/// window (such as a modal exit dialog) rather than a minimized/fullscreen window or buttonless
/// hidden popup (like Emacs `posframe` / `corfu`).
pub(super) fn is_rescuable_window_element(
    bundle_id: &str,
    accessory: bool,
    layer: i64,
    window: &AXUIElement,
) -> Result<bool, AXError> {
    let attributes = WindowAttributes::read(window);
    let role = match attributes.get::<CFString>(WindowAttribute::Role) {
        Ok(role) => role,
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => return Ok(false),
    };
    if *role != *CFString::from_static_str("AXWindow") {
        return Ok(false);
    }
    let subrole = match attributes.get::<CFString>(WindowAttribute::Subrole) {
        Ok(subrole) => match WindowSubrole::parse(&subrole.to_string()) {
            Some(subrole) => subrole,
            None => return Ok(false),
        },
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => return Ok(false),
    };
    let minimized = match attributes.optional_bool(WindowAttribute::Minimized) {
        Ok(value) => value,
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => false,
    };
    let fullscreen_native = match attributes.optional_bool(WindowAttribute::FullScreen) {
        Ok(value) => value,
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => false,
    };
    if minimized || fullscreen_native {
        return Ok(false);
    }
    let frame = match attributes.frame_result() {
        Ok(Some(frame)) => frame,
        Ok(None) => return Ok(false),
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => return Ok(false),
    };
    if frame.width < MIN_MANAGEABLE_WINDOW_DIMENSION
        || frame.height < MIN_MANAGEABLE_WINDOW_DIMENSION
    {
        return Ok(false);
    }
    let position_settable = match attributes.is_settable("AXPosition") {
        Ok(value) => value,
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => return Ok(false),
    };
    if !position_settable {
        return Ok(false);
    }
    let document = optional_attr::<CFString>(&attributes, WindowAttribute::Document)?
        .and_then(|document| crate::window_memory::normalize_document(&document.to_string()))
        .map(std::sync::Arc::from);
    let modal = match attributes.optional_bool(WindowAttribute::Modal) {
        Ok(value) => value,
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => false,
    };
    let hint = DialogHint {
        file_panel: optional_attr::<CFString>(&attributes, WindowAttribute::Identifier)?
            .is_some_and(|id| is_file_panel_identifier(&id.to_string())),
        cancel_button: optional_attr::<AXUIElement>(&attributes, WindowAttribute::CancelButton)?
            .is_some(),
        default_button: optional_attr::<AXUIElement>(&attributes, WindowAttribute::DefaultButton)?
            .is_some(),
        browser_popup: is_chromium_popup(
            bundle_id,
            optional_attr::<AXUIElement>(&attributes, WindowAttribute::TitleUiElement)?.is_some(),
            document.as_deref(),
        ),
    };
    let close_enabled = title_button_result(&attributes, WindowAttribute::CloseButton)?;
    let close = match subrole {
        WindowSubrole::Standard => {
            present_button_result(&attributes, WindowAttribute::CloseButton)?
        }
        WindowSubrole::Dialog | WindowSubrole::Floating => close_enabled,
    };
    let fullscreen = if accessory {
        title_button_result(&attributes, WindowAttribute::FullScreenButton)?
    } else {
        present_button_result(&attributes, WindowAttribute::FullScreenButton)?
    };
    let zoom = if layer == 3 && !accessory && subrole == WindowSubrole::Standard {
        title_button_result(&attributes, WindowAttribute::ZoomButton)?
    } else {
        TitleButton::Absent
    };
    let minimize_enabled = if layer == 3 && !accessory && subrole == WindowSubrole::Standard {
        element_button_result(window, "AXMinimizeButton")?
    } else {
        TitleButton::Absent
    };
    let bar = TitleBar {
        fullscreen,
        zoom,
        close,
    };
    Ok(is_rescuable_offscreen_dialog(OffscreenDialogTraits {
        layer,
        accessory,
        subrole,
        modal,
        bar,
        close_enabled,
        minimize_enabled,
        hint,
    }))
}

// Matches the smallest tile the layout makes (and `resize` accepts), so a tile
// sized down to it stays managed instead of dropping out of its workspace (#702).
const MIN_MANAGEABLE_WINDOW_DIMENSION: i32 = crate::layout_tree::MIN_TILE_EXTENT;

pub(super) fn application_bundle_id(application: &NSRunningApplication) -> String {
    application
        .bundleIdentifier()
        .map_or_else(|| "unknown".into(), |value| value.to_string())
}

pub(super) fn observe_application(
    application: &NSRunningApplication,
    pid: i32,
    onscreen: &HashMap<CGWindowID, i64>,
    output: Rect,
    screen_locked: bool,
) -> Option<AppObservation> {
    if pid <= 0
        || pid == std::process::id() as i32
        || is_own_application(application)
        || application.isHidden()
    {
        return None;
    }

    let id = app_instance_with_pid(application, pid);
    let policy = application.activationPolicy();
    let regular = policy == NSApplicationActivationPolicy::Regular;
    let accessory = policy == NSApplicationActivationPolicy::Accessory;
    let bundle_id = application_bundle_id(application);
    if bundle_id == LOCK_SCREEN_BUNDLE_ID {
        return None;
    }
    if screen_locked {
        return Some(AppObservation::Unavailable {
            app: id,
            error: "screen is locked".into(),
        });
    }
    let app_element = application_element(pid);

    let windows = match attribute::<CFArray>(&app_element, "AXWindows") {
        Ok(windows) => windows,
        Err(error) => {
            let error = format!("AXWindows: {error:?}");
            log_observe_once(&id, &bundle_id, "unavailable", &error);
            return Some(AppObservation::Unavailable { app: id, error });
        }
    };

    let focused_element = match attribute::<AXUIElement>(&app_element, "AXFocusedWindow") {
        Ok(window) => Some(window),
        Err(AXError::NoValue | AXError::AttributeUnsupported) => None,
        Err(error) => {
            let error = format!("AXFocusedWindow: {error:?}");
            log_observe_once(&id, &bundle_id, "unavailable", &error);
            return Some(AppObservation::Unavailable { app: id, error });
        }
    };
    let focused_id = focused_element
        .as_ref()
        .and_then(|window| physical_window_id(&id, window));
    let focused = focused_id
        .clone()
        .filter(|window| onscreen.contains_key(&window.window_id));
    let mut observed = Vec::new();
    let mut current_windows = HashSet::new();
    let mut skipped_without_wid = 0usize;
    let mut matched_onscreen_layer0 = false;
    let elements = focused_element
        .as_deref()
        .into_iter()
        .map(|window| (window, focused_id.clone()))
        .chain(cf_array_items::<AXUIElement>(&windows).map(|window| (window, None)));
    for (window, known_id) in elements {
        set_ax_timeout(window);
        let Some(window_id) = known_id.or_else(|| physical_window_id(&id, window)) else {
            if is_non_standard_window_element(window) {
                skipped_without_wid += 1;
                continue;
            }
            let error = "physical window ID unavailable".to_owned();
            log_observe_once(&id, &bundle_id, "unavailable", &error);
            return Some(AppObservation::Unavailable { app: id, error });
        };
        if !current_windows.insert(window_id.clone()) {
            continue;
        }
        if onscreen.get(&window_id.window_id) == Some(&0) {
            matched_onscreen_layer0 = true;
        }
        match observe_window(
            window_id, &bundle_id, regular, accessory, window, onscreen, output,
        ) {
            Ok(WindowObservation::Observed(observation)) => {
                cache_managed_window(&observation.id, window);
                observed.push(observation);
            }
            Ok(WindowObservation::Ignored) => {}
            Err(error) => {
                log_observe_once(&id, &bundle_id, "unavailable", &error);
                return Some(AppObservation::Unavailable { app: id, error });
            }
        }
    }
    prune_managed_app(&id, &current_windows);

    if regular
        && observed.is_empty()
        && !matched_onscreen_layer0
        && onscreen.values().any(|&layer| layer == 0)
    {
        let detail = if windows.count() == 0 && focused_element.is_none() {
            "AXWindows empty (0 entries) while CG reports layer-0 window(s)".to_owned()
        } else if skipped_without_wid > 0 {
            format!(
                "AXWindows had {skipped_without_wid} non-standard element(s) without CGWindowID while CG reports layer-0 window(s)"
            )
        } else {
            "AXWindows listed no on-screen CG layer-0 window".to_owned()
        };
        log_observe_once(&id, &bundle_id, "ignored", &detail);
    }

    if id.launched_at == 0 && !observed.is_empty() {
        let error = "application launch date is unavailable".to_owned();
        log_observe_once(&id, &bundle_id, "unavailable", &error);
        return Some(AppObservation::Unavailable { app: id, error });
    }

    Some(AppObservation::Complete {
        app: ObservedApplication { id, bundle_id },
        focused,
        windows: observed,
    })
}

pub(super) fn observe_window(
    id: PhysicalWindowId,
    bundle_id: &str,
    regular: bool,
    accessory: bool,
    window: &AXUIElement,
    onscreen: &HashMap<CGWindowID, i64>,
    output: Rect,
) -> Result<WindowObservation, String> {
    let Some(&layer) = onscreen.get(&id.window_id) else {
        return Ok(WindowObservation::Ignored);
    };
    // Every normal macOS window lives on layer 0 (`kCGNormalWindowLevel`).
    // Always-on-top overlays (e.g. Slack Huddle, PiP, floating panels on
    // layer != 0) must be ignored even when they expose a close or fullscreen
    // button, otherwise tiling fights their floating bounds.
    if layer != 0 {
        return Ok(WindowObservation::Ignored);
    }
    // One round trip for every attribute below; each keeps the result (and
    // error) its own `AXUIElementCopyAttributeValue` would have given.
    let attributes = WindowAttributes::read(window);
    let role = attributes
        .get::<CFString>(WindowAttribute::Role)
        .map_err(|error| format!("AXRole: {error:?}"))?;
    if *role != *CFString::from_static_str("AXWindow") {
        if regular && loggable_ignored_frame(&attributes, output) {
            let safe_role = sanitize_ax_token(&role.to_string());
            log_observe_once(
                &id.app,
                bundle_id,
                "ignored",
                &format!("AXRole={safe_role}"),
            );
        }
        return Ok(WindowObservation::Ignored);
    }
    let subrole = match attributes.get::<CFString>(WindowAttribute::Subrole) {
        Ok(subrole) => {
            let subrole_str = subrole.to_string();
            match WindowSubrole::parse(&subrole_str) {
                Some(subrole) => subrole,
                None => {
                    if regular && loggable_ignored_frame(&attributes, output) {
                        let safe_subrole = sanitize_ax_token(&subrole_str);
                        log_observe_once(
                            &id.app,
                            bundle_id,
                            "ignored",
                            &format!("AXSubrole={safe_subrole}"),
                        );
                    }
                    return Ok(WindowObservation::Ignored);
                }
            }
        }
        Err(error @ (AXError::NoValue | AXError::AttributeUnsupported)) => {
            if regular && loggable_ignored_frame(&attributes, output) {
                log_observe_once(
                    &id.app,
                    bundle_id,
                    "ignored",
                    &format!("AXSubrole={error:?}"),
                );
            }
            return Ok(WindowObservation::Ignored);
        }
        Err(error) => return Err(format!("AXSubrole: {error:?}")),
    };

    if attributes
        .optional_bool(WindowAttribute::Minimized)
        .map_err(|error| format!("AXMinimized: {error:?}"))?
        || attributes
            .optional_bool(WindowAttribute::FullScreen)
            .map_err(|error| format!("AXFullScreen: {error:?}"))?
    {
        return Ok(WindowObservation::Ignored);
    }
    let frame = match frame_before_settable(attributes.frame_result()) {
        Ok(frame) => frame,
        Err(error) => return Err(format!("AX frame: {error:?}")),
    };
    if let Some(frame) = frame
        && (frame.width < MIN_MANAGEABLE_WINDOW_DIMENSION
            || frame.height < MIN_MANAGEABLE_WINDOW_DIMENSION
            || !output.contains_center(frame))
    {
        return Ok(WindowObservation::Ignored);
    }
    if !attributes
        .is_settable("AXPosition")
        .map_err(|error| format!("AXPosition settable: {error:?}"))?
    {
        if regular && frame.is_some() {
            log_observe_once(&id.app, bundle_id, "ignored", "AXPosition not settable");
        }
        return Ok(WindowObservation::Ignored);
    }

    let frame = frame.ok_or("AX frame was unavailable")?;
    let document = attributes
        .get::<CFString>(WindowAttribute::Document)
        .ok()
        .and_then(|document| crate::window_memory::normalize_document(&document.to_string()))
        .map(std::sync::Arc::from);
    let modal = attributes
        .optional_bool(WindowAttribute::Modal)
        .unwrap_or(false);
    let hint = DialogHint {
        file_panel: attributes
            .get::<CFString>(WindowAttribute::Identifier)
            .is_ok_and(|id| is_file_panel_identifier(&id.to_string())),
        cancel_button: attributes
            .get::<AXUIElement>(WindowAttribute::CancelButton)
            .is_ok(),
        default_button: attributes
            .get::<AXUIElement>(WindowAttribute::DefaultButton)
            .is_ok(),
        browser_popup: is_chromium_popup(
            bundle_id,
            attributes
                .get::<AXUIElement>(WindowAttribute::TitleUiElement)
                .is_ok(),
            document.as_deref(),
        ),
    };
    // Standard windows only ask whether `AXCloseButton` exists; dialog and
    // floating subroles also check `AXEnabled` so borderless search bars with
    // disabled standard buttons (Xcode's `Open Quickly`) stay ignored (#705).
    // Likewise, only accessory apps distinguish an enabled fullscreen button
    // from a disabled one; regular apps only check whether it exists.
    let close = match subrole {
        WindowSubrole::Standard => present_button(&attributes, WindowAttribute::CloseButton),
        WindowSubrole::Dialog | WindowSubrole::Floating => {
            title_button(&attributes, WindowAttribute::CloseButton)
        }
    };
    let fullscreen = if accessory {
        title_button(&attributes, WindowAttribute::FullScreenButton)
    } else {
        present_button(&attributes, WindowAttribute::FullScreenButton)
    };
    let mut bar = TitleBar {
        fullscreen,
        zoom: TitleButton::Absent,
        close,
    };
    if is_ignored(accessory, subrole, modal, bar, hint) {
        if regular {
            log_observe_once(
                &id.app,
                bundle_id,
                "ignored",
                &format!(
                    "classified ignored (subrole={subrole:?}, modal={modal}, close={:?}, fullscreen={:?})",
                    bar.close, bar.fullscreen
                ),
            );
        }
        return Ok(WindowObservation::Ignored);
    }
    if needs_zoom_button(accessory, subrole, modal, bar, hint) {
        bar.zoom = title_button(&attributes, WindowAttribute::ZoomButton);
    }
    let dialog = is_dialog(accessory, subrole, modal, bar, hint);
    let resizable = !dialog
        && attributes
            .is_settable("AXSize")
            .map_err(|error| format!("AXSize settable: {error:?}"))?;
    let title = attributes
        .get::<CFString>(WindowAttribute::Title)
        .ok()
        .map(|title| std::sync::Arc::from(title.to_string()));
    Ok(WindowObservation::Observed(ObservedWindow {
        id,
        frame,
        resizable,
        title,
        document,
    }))
}

fn optional_attr<T: objc2_core_foundation::ConcreteType>(
    attributes: &WindowAttributes<'_>,
    attr: WindowAttribute,
) -> Result<Option<objc2_core_foundation::CFRetained<T>>, AXError> {
    match attributes.get::<T>(attr) {
        Ok(value) => Ok(Some(value)),
        Err(error) if is_transient_ax_error(error) => Err(error),
        Err(_) => Ok(None),
    }
}

fn present_button_result(
    attributes: &WindowAttributes<'_>,
    button: WindowAttribute,
) -> Result<TitleButton, AXError> {
    Ok(optional_attr::<AXUIElement>(attributes, button)?
        .map_or(TitleButton::Absent, |_| TitleButton::Enabled))
}

fn title_button_result(
    attributes: &WindowAttributes<'_>,
    button: WindowAttribute,
) -> Result<TitleButton, AXError> {
    let Some(button) = optional_attr::<AXUIElement>(attributes, button)? else {
        return Ok(TitleButton::Absent);
    };
    set_ax_timeout(&button);
    match optional_bool_attribute(&button, "AXEnabled") {
        Ok(true) => Ok(TitleButton::Enabled),
        Ok(false) => Ok(TitleButton::Disabled),
        Err(error) if is_transient_ax_error(error) => Err(error),
        Err(_) => Ok(TitleButton::Disabled),
    }
}

fn element_button_result(window: &AXUIElement, name: &'static str) -> Result<TitleButton, AXError> {
    let button = match attribute::<AXUIElement>(window, name) {
        Ok(button) => button,
        Err(error) if is_transient_ax_error(error) => return Err(error),
        Err(_) => return Ok(TitleButton::Absent),
    };
    set_ax_timeout(&button);
    match optional_bool_attribute(&button, "AXEnabled") {
        Ok(true) => Ok(TitleButton::Enabled),
        Ok(false) => Ok(TitleButton::Disabled),
        Err(error) if is_transient_ax_error(error) => Err(error),
        Err(_) => Ok(TitleButton::Disabled),
    }
}

fn present_button(attributes: &WindowAttributes<'_>, button: WindowAttribute) -> TitleButton {
    attributes
        .get::<AXUIElement>(button)
        .map_or(TitleButton::Absent, |_| TitleButton::Enabled)
}

fn title_button(attributes: &WindowAttributes<'_>, button: WindowAttribute) -> TitleButton {
    match attributes.get::<AXUIElement>(button) {
        Ok(button) => {
            set_ax_timeout(&button);
            if optional_bool_attribute(&button, "AXEnabled").unwrap_or(false) {
                TitleButton::Enabled
            } else {
                TitleButton::Disabled
            }
        }
        Err(_) => TitleButton::Absent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_transient_ax_error_matches_only_cannot_complete_and_api_disabled() {
        assert!(is_transient_ax_error(AXError::CannotComplete));
        assert!(is_transient_ax_error(AXError::APIDisabled));
        assert!(!is_transient_ax_error(AXError::Failure));
        assert!(!is_transient_ax_error(AXError::NoValue));
        assert!(!is_transient_ax_error(AXError::AttributeUnsupported));
        assert!(!is_transient_ax_error(AXError::InvalidUIElement));
    }

    #[test]
    fn frame_before_settable_propagates_transient_errors_and_defers_missing_frames() {
        let rect = Rect {
            x: 0,
            y: 0,
            width: 800,
            height: 600,
        };
        assert_eq!(frame_before_settable(Ok(Some(rect))), Ok(Some(rect)));
        assert_eq!(frame_before_settable(Ok(None)), Ok(None));
        assert_eq!(
            frame_before_settable(Err(AXError::CannotComplete)),
            Err(AXError::CannotComplete)
        );
        assert_eq!(
            frame_before_settable(Err(AXError::APIDisabled)),
            Err(AXError::APIDisabled)
        );
        assert_eq!(frame_before_settable(Err(AXError::NoValue)), Ok(None));
        assert_eq!(
            frame_before_settable(Err(AXError::AttributeUnsupported)),
            Ok(None)
        );
    }

    #[test]
    fn sanitize_ax_token_strips_control_chars_and_caps_length() {
        assert_eq!(
            sanitize_ax_token("AXUnknown\nInjected\rLine"),
            "AXUnknown Injected Line"
        );
        let long = "A".repeat(120);
        assert_eq!(sanitize_ax_token(&long).len(), MAX_AX_TOKEN_LOG_LEN);
    }

    #[test]
    fn observe_diagnostic_log_deduplicates_per_incarnation_and_bounds_entries() {
        let mut log = ObserveDiagnosticLog::default();
        let app1 = crate::AppInstanceId {
            pid: 10,
            launched_at: 1,
        };
        let app2 = crate::AppInstanceId {
            pid: 10,
            launched_at: 2,
        };
        assert!(log.record_once(&app1, "ignored", "AXSubrole=AXUnknown"));
        assert!(!log.record_once(&app1, "ignored", "AXSubrole=AXUnknown"));
        // Same PID with a new launch time (restarted app) logs again.
        assert!(log.record_once(&app2, "ignored", "AXSubrole=AXUnknown"));

        for i in 0..(MAX_LOGGED_OBSERVE_DIAGNOSTICS - 2) {
            let app = crate::AppInstanceId {
                pid: 100 + i as i32,
                launched_at: 1,
            };
            assert!(log.record_once(&app, "unavailable", "AXWindows: CannotComplete"));
        }
        assert_eq!(log.seen.len(), MAX_LOGGED_OBSERVE_DIAGNOSTICS);
        // An already-seen key at capacity must return false without clearing the set.
        assert!(!log.record_once(&app1, "ignored", "AXSubrole=AXUnknown"));
        assert_eq!(log.seen.len(), MAX_LOGGED_OBSERVE_DIAGNOSTICS);
        // A genuinely new key at capacity clears and inserts cleanly.
        let overflow = crate::AppInstanceId {
            pid: 999,
            launched_at: 1,
        };
        assert!(log.record_once(&overflow, "unavailable", "AXWindows: CannotComplete"));
        assert_eq!(log.seen.len(), 1);
    }
}
