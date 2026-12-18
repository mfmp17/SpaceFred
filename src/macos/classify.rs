//! Pure rules [`super::observe_window`] uses to tell a primary window, which
//! tiles, from a dialog, settings window, browser popup, or panel, which
//! floats, and from a transient chrome popup, which is ignored.

/// The `AXSubrole` of an `AXWindow` that [`super::observe_window`] considers.
/// Other subroles (`AXUnknown`, `AXDesktop`, `Quick Look`, missing subroles) are
/// transient chrome, tooltips, menus, or desktop surfaces and are ignored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowSubrole {
    /// `AXStandardWindow`: an ordinary document, app, or borderless window.
    Standard,
    /// `AXDialog` or `AXSystemDialog`: a dialog, settings window, Open/Save
    /// panel, or dialog-styled secondary window (such as Arc's Little Arc).
    Dialog,
    /// `AXFloatingWindow` or `AXSystemFloatingWindow`: a normal-level utility,
    /// inspector, or floating-styled secondary window (such as Little Ardia).
    Floating,
}

impl WindowSubrole {
    pub(crate) fn parse(subrole: &str) -> Option<Self> {
        match subrole {
            "AXStandardWindow" => Some(Self::Standard),
            "AXDialog" | "AXSystemDialog" => Some(Self::Dialog),
            "AXFloatingWindow" | "AXSystemFloatingWindow" => Some(Self::Floating),
            _ => None,
        }
    }
}

/// The state of a window's title-bar button (`AXFullScreenButton`, `AXZoomButton`,
/// `AXCloseButton`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TitleButton {
    /// Not exposed.
    Absent,
    /// Exposed but disabled, for now or for good.
    Disabled,
    Enabled,
}

/// The title-bar evidence [`is_dialog`] and [`is_ignored`] weigh.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TitleBar {
    pub(crate) fullscreen: TitleButton,
    pub(crate) zoom: TitleButton,
    pub(crate) close: TitleButton,
}

/// Non-title-bar dialog evidence [`is_dialog`] and [`is_ignored`] weigh: AppKit
/// Open/Save panel identifiers, dialog action buttons, and Chromium popup window
/// traits (`AXIdentifier`, `AXCancelButton`, `AXDefaultButton`,
/// `AXTitleUIElement`, `AXDocument`). Kept in memory only; never logged or
/// persisted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct DialogHint {
    pub(crate) file_panel: bool,
    pub(crate) cancel_button: bool,
    pub(crate) default_button: bool,
    pub(crate) browser_popup: bool,
}

impl TitleBar {
    /// Whether the window looks like an application's primary window: it can go
    /// fullscreen (even if that is blocked right now, as while a sheet is attached
    /// or for FaceTime's aspect-locked portrait window), or it can zoom (SwiftUI
    /// and scene-based windows such as FaceTime's landscape window, Phone, News,
    /// Podcasts, Games, Shortcuts and System Settings expose no fullscreen button).
    pub(crate) fn is_primary(self) -> bool {
        self.fullscreen != TitleButton::Absent || self.zoom == TitleButton::Enabled
    }

    /// Whether the window exposes no title-bar buttons at all (`AXCloseButton`,
    /// `AXFullScreenButton`, and `AXZoomButton` all absent).
    pub(crate) fn is_buttonless(self) -> bool {
        self.close == TitleButton::Absent
            && self.fullscreen == TitleButton::Absent
            && self.zoom == TitleButton::Absent
    }
}

/// Chromium-family browsers whose tabbed (`TYPE_NORMAL`) and installed web-app
/// (`TYPE_APP`) windows always hide the native `NSWindow` title
/// (`NSWindowTitleHidden`, exposing no `AXTitleUIElement`), while popup
/// (`TYPE_POPUP`), extension pop-out (`TYPE_APP_POPUP`), and undocked DevTools
/// (`TYPE_DEVTOOLS`) windows use a native title bar (`AXTitleUIElement` present).
const CHROMIUM_HIDDEN_TITLE_BUNDLES: &[&str] = &[
    "com.google.Chrome",
    "org.chromium.Chromium",
    "com.brave.Browser",
    "com.microsoft.edgemac",
    "net.imput.helium",
    "company.thebrowser.Browser",
    "company.thebrowser.dia",
    "com.operasoftware.Opera",
    "com.operasoftware.OperaGX",
    "com.operasoftware.OperaNext",
    "com.operasoftware.OperaDeveloper",
];

fn matches_bundle_or_child(bundle_id: &str, base: &str) -> bool {
    let bytes = bundle_id.as_bytes();
    let base = base.as_bytes();
    bytes.eq_ignore_ascii_case(base)
        || (bytes.len() > base.len()
            && bytes[base.len()] == b'.'
            && bytes[..base.len()].eq_ignore_ascii_case(base))
}

fn starts_with_ignore_ascii_case(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn is_devtools_document(document: &str) -> bool {
    let trimmed = document.trim_start();
    starts_with_ignore_ascii_case(trimmed, "devtools://")
        || starts_with_ignore_ascii_case(trimmed, "chrome-devtools://")
}

fn is_extension_document(document: &str) -> bool {
    let trimmed = document.trim_start();
    starts_with_ignore_ascii_case(trimmed, "chrome-extension://")
        || starts_with_ignore_ascii_case(trimmed, "extension://")
}

/// Whether `AXIdentifier` names an AppKit Open or Save file panel.
pub(crate) fn is_file_panel_identifier(identifier: &str) -> bool {
    identifier.eq_ignore_ascii_case("open-panel")
        || identifier.eq_ignore_ascii_case("save-panel")
        || identifier.eq_ignore_ascii_case("nsopenpanel")
        || identifier.eq_ignore_ascii_case("nssavepanel")
}

/// Whether a Chromium-based browser window is an extension pop-out or popup
/// window (`chrome.windows.create({ type: "popup" })` or
/// `window.open(..., "popup")`) rather than a tabbed browser, PWA, or undocked
/// DevTools window (#485).
///
/// Chromium enables `AXFullScreenButton`, `AXZoomButton`, and `AXSize` on popup
/// windows, so title-bar button and resizability checks alone look primary.
/// Tabbed and PWA windows hide the native `NSWindow` title (`NSWindowTitleHidden`,
/// no `AXTitleUIElement`), even when a tab visits a `chrome-extension://` page,
/// whereas popup and DevTools windows keep a native title bar (`AXTitleUIElement`
/// present) and DevTools identifies itself via `AXDocument` (`devtools://`).
/// Vivaldi's optional "Use Native Window" mode also exposes `AXTitleUIElement`
/// on normal windows, so Vivaldi requires an extension `AXDocument` URL too.
pub(crate) fn is_chromium_popup(
    bundle_id: &str,
    title_ui_element: bool,
    document: Option<&str>,
) -> bool {
    if !title_ui_element || document.is_some_and(is_devtools_document) {
        return false;
    }
    if CHROMIUM_HIDDEN_TITLE_BUNDLES
        .iter()
        .any(|base| matches_bundle_or_child(bundle_id, base))
    {
        return true;
    }
    matches_bundle_or_child(bundle_id, "com.vivaldi.Vivaldi")
        && document.is_some_and(is_extension_document)
}

/// Whether reading `AXZoomButton`'s enabled state (an extra AX round trip) can
/// change [`is_dialog`]'s answer: only a regular application's standard
/// closable (or default-button) window without a fullscreen button or other
/// dialog hint.
pub(crate) fn needs_zoom_button(
    accessory: bool,
    subrole: WindowSubrole,
    modal: bool,
    bar: TitleBar,
    hint: DialogHint,
) -> bool {
    subrole == WindowSubrole::Standard
        && !accessory
        && !modal
        && !hint.file_panel
        && !hint.cancel_button
        && !hint.browser_popup
        && bar.fullscreen == TitleButton::Absent
        && (bar.close != TitleButton::Absent || hint.default_button)
}

/// Whether to skip the window entirely: an accessory application's window
/// without an enabled close or fullscreen button (a menu-bar popover or
/// overlay), or a non-standard subrole (`AXDialog`, `AXSystemDialog`,
/// `AXFloatingWindow`, `AXSystemFloatingWindow`) that exposes neither an
/// enabled close button, a fullscreen button, nor dialog controls (such as
/// Emacs `corfu`/`posframe` completion popups, macOS screen-share pills, or
/// Xcode's `Open Quickly` search bar).
pub(crate) fn is_ignored(
    accessory: bool,
    subrole: WindowSubrole,
    modal: bool,
    bar: TitleBar,
    hint: DialogHint,
) -> bool {
    if accessory && bar.fullscreen != TitleButton::Enabled && bar.close != TitleButton::Enabled {
        return true;
    }
    match subrole {
        WindowSubrole::Standard => false,
        WindowSubrole::Dialog | WindowSubrole::Floating => {
            bar.close != TitleButton::Enabled
                && bar.fullscreen == TitleButton::Absent
                && !modal
                && !hint.file_panel
                && !hint.cancel_button
                && !hint.default_button
        }
    }
}

/// Whether a window floats as a dialog, browser popup, or utility panel instead
/// of tiling by default. Non-standard window subroles (`AXDialog`,
/// `AXSystemDialog`, `AXFloatingWindow`, `AXSystemFloatingWindow` — including
/// Little Ardia, Little Arc, Settings windows, and inspectors), modal windows,
/// AppKit Open/Save file panels, windows exposing `AXCancelButton`, Chromium
/// popup and extension pop-out windows, and buttonless windows exposing
/// `AXDefaultButton` always float unless overridden by a `tile` rule. A regular
/// application's standard window with a close button floats unless it looks
/// primary ([`TitleBar::is_primary`]); dialogs and settings windows expose
/// neither a fullscreen button nor an enabled zoom button. An accessory
/// application's standard window tiles only with an enabled fullscreen button.
pub(crate) fn is_dialog(
    accessory: bool,
    subrole: WindowSubrole,
    modal: bool,
    bar: TitleBar,
    hint: DialogHint,
) -> bool {
    if subrole != WindowSubrole::Standard
        || modal
        || hint.file_panel
        || hint.cancel_button
        || hint.browser_popup
        || (bar.is_buttonless() && hint.default_button)
    {
        return true;
    }
    if accessory {
        return bar.fullscreen != TitleButton::Enabled;
    }
    bar.close != TitleButton::Absent && !bar.is_primary()
}

/// Accessibility and window-server traits evaluated by [`is_rescuable_offscreen_dialog`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct OffscreenDialogTraits {
    pub(crate) layer: i64,
    pub(crate) accessory: bool,
    pub(crate) subrole: WindowSubrole,
    pub(crate) modal: bool,
    pub(crate) bar: TitleBar,
    pub(crate) close_enabled: TitleButton,
    pub(crate) minimize_enabled: TitleButton,
    pub(crate) hint: DialogHint,
}

/// Whether an off-screen unmanaged window on `layer` (0 = normal, 3 = floating, 8 = modal panel)
/// is a genuine rescuable dialog/modal rather than a floating utility overlay (PiP, Huddle, HUD)
/// or buttonless hidden popup (#894).
pub(crate) fn is_rescuable_offscreen_dialog(traits: OffscreenDialogTraits) -> bool {
    if is_ignored(
        traits.accessory,
        traits.subrole,
        traits.modal,
        traits.bar,
        traits.hint,
    ) {
        return false;
    }
    match traits.layer {
        0 | 8 => true,
        3 => {
            if traits.modal
                || traits.subrole == WindowSubrole::Dialog
                || traits.hint.cancel_button
                || traits.hint.default_button
                || traits.hint.file_panel
            {
                return true;
            }
            // JetBrains Runtime (`AWTWindow_Normal`) raises owned `JDialog`s — including
            // IntelliJ's "Confirm Exit" modal — to `NSFloatingWindowLevel` (layer 3) with
            // `AXStandardWindow`, `AXModal = false`, Swing-painted buttons (no AX default/cancel
            // buttons), enabled `AXCloseButton`, and disabled/absent `AXMinimizeButton`.
            !traits.accessory
                && !traits.hint.browser_popup
                && traits.subrole == WindowSubrole::Standard
                && traits.close_enabled == TitleButton::Enabled
                && (!traits.bar.is_primary() || traits.minimize_enabled != TitleButton::Enabled)
        }
        _ => false,
    }
}

#[cfg(test)]
mod modal_rescue_tests {
    use super::*;

    fn bar(fullscreen: TitleButton, zoom: TitleButton, close: TitleButton) -> TitleBar {
        TitleBar {
            fullscreen,
            zoom,
            close,
        }
    }

    #[test]
    fn layer_3_jetbrains_jdialog_non_resizable_and_resizable_are_rescuable() {
        // IntelliJ "Confirm Exit" JDialog: Standard, modal=false, close=Enabled, non-primary, no minimize.
        assert!(is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 3,
            accessory: false,
            subrole: WindowSubrole::Standard,
            modal: false,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Enabled,
            ),
            close_enabled: TitleButton::Enabled,
            minimize_enabled: TitleButton::Disabled,
            hint: DialogHint::default(),
        }));
        // IntelliJ resizable JDialog ("Commit Changes" / "Process Is Running"): Standard,
        // close=Enabled, fullscreen/zoom may exist, but minimize is disabled/absent on Dialog.
        assert!(is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 3,
            accessory: false,
            subrole: WindowSubrole::Standard,
            modal: false,
            bar: bar(
                TitleButton::Enabled,
                TitleButton::Enabled,
                TitleButton::Enabled,
            ),
            close_enabled: TitleButton::Enabled,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint::default(),
        }));
    }

    #[test]
    fn layer_8_appkit_modal_panel_is_rescuable() {
        assert!(is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 8,
            accessory: false,
            subrole: WindowSubrole::Dialog,
            modal: true,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Absent
            ),
            close_enabled: TitleButton::Absent,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint {
                default_button: true,
                cancel_button: true,
                ..DialogHint::default()
            },
        }));
    }

    #[test]
    fn layer_3_pip_huddle_floating_palettes_and_always_on_top_frames_are_rejected() {
        // Frameless layer-3 PiP / Slack Huddle overlay (no close button).
        assert!(!is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 3,
            accessory: false,
            subrole: WindowSubrole::Standard,
            modal: false,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Absent
            ),
            close_enabled: TitleButton::Absent,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint::default(),
        }));
        // Floating NSPanel utility palette on layer 3 (non-modal, no dialog hints).
        assert!(!is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 3,
            accessory: false,
            subrole: WindowSubrole::Floating,
            modal: false,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Enabled,
            ),
            close_enabled: TitleButton::Enabled,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint::default(),
        }));
        // Minimizable always-on-top primary Frame / BrowserWindow on layer 3.
        assert!(!is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 3,
            accessory: false,
            subrole: WindowSubrole::Standard,
            modal: false,
            bar: bar(
                TitleButton::Enabled,
                TitleButton::Enabled,
                TitleButton::Enabled,
            ),
            close_enabled: TitleButton::Enabled,
            minimize_enabled: TitleButton::Enabled,
            hint: DialogHint::default(),
        }));
    }

    #[test]
    fn layer_0_buttonless_posframe_popup_is_rejected() {
        assert!(!is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 0,
            accessory: false,
            subrole: WindowSubrole::Dialog,
            modal: false,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Absent
            ),
            close_enabled: TitleButton::Absent,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint::default(),
        }));
    }

    #[test]
    fn layer_0_dialog_is_rescuable_and_layer_3_browser_popup_is_rejected() {
        // Layer-0 standard dialog with enabled close button is rescuable.
        assert!(is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 0,
            accessory: false,
            subrole: WindowSubrole::Dialog,
            modal: false,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Enabled,
            ),
            close_enabled: TitleButton::Enabled,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint::default(),
        }));
        // Layer-3 Chromium browser popup (not a modal dialog) is rejected.
        assert!(!is_rescuable_offscreen_dialog(OffscreenDialogTraits {
            layer: 3,
            accessory: false,
            subrole: WindowSubrole::Standard,
            modal: false,
            bar: bar(
                TitleButton::Absent,
                TitleButton::Absent,
                TitleButton::Enabled,
            ),
            close_enabled: TitleButton::Enabled,
            minimize_enabled: TitleButton::Absent,
            hint: DialogHint {
                browser_popup: true,
                ..DialogHint::default()
            },
        }));
    }
}
