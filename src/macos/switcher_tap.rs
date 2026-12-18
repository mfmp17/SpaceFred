//! The `⌘Tab` switcher's native side: its scoped key tap, and quitting or hiding the app of the
//! window it points at.
//!
//! The tap sits at `kCGHIDEventTap`, ahead of WindowServer's own hotkeys, so the switcher's keys
//! never reach the focused app and `⌘⎋` reaches the switcher before macOS 26's Game Overlay. It
//! is created off and the agent turns it on only while the switcher shows, so no key a user
//! types, composes in an input method, dictates or has a snippet tool insert ever passes
//! through an active tap otherwise. It never reads an event's characters: virtual key codes
//! only, and only the switcher's keys, pressed with ⌘ and without ⌥ or ⌃, are swallowed.
//!
//! `Tab`, `⎋`, the arrows and the number row are physical keys. The letters and the grave are
//! wherever the active keyboard layout types them, resolved as the agent's own shortcuts are
//! ([`LayoutSnapshot`]) each time the switcher opens: on French AZERTY `⌘Q` is the key labelled
//! `Q` (where a US `A` sits), and the key where a US `Q` sits, which types `A` there, is never
//! Quit.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
};

use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use objc2_foundation::NSString;

use crate::{
    keyboard_layout::{LayoutFingerprint, LayoutSnapshot, LogicalKey},
    switcher::SwitcherKey,
};

/// What the scoped tap reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitcherTapEvent {
    /// A switcher key, swallowed.
    Key(SwitcherKey),
    /// macOS turned the tap off (a stall of about a second, or user input). It stays off.
    Disabled,
}

/// The switcher's keys while it shows. Off unless the agent turns it on.
pub struct SwitcherTap {
    tap: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    context: Box<Context>,
}

struct Context {
    report: Box<dyn Fn(SwitcherTapEvent)>,
    /// The letter keys on the layout of the last open, and that layout. Main thread only.
    letters: Cell<LetterKeys>,
    layout: RefCell<Option<LayoutFingerprint>>,
    enabled: Cell<bool>,
}

impl Context {
    /// Re-resolves the letter keys when the keyboard layout changed since the last open. A
    /// layout that cannot be read leaves no letter key, so nothing destructive can land on a
    /// key the user did not mean.
    fn refresh_letters(&self) {
        let Ok(fingerprint) = LayoutSnapshot::current_fingerprint() else {
            self.letters.set(LetterKeys::default());
            self.layout.replace(None);
            return;
        };
        if self.layout.borrow().as_ref() == Some(&fingerprint) {
            return;
        }
        let letters = LayoutSnapshot::current()
            .map(|layout| LetterKeys::from_layout(&layout))
            .unwrap_or_default();
        self.letters.set(letters);
        self.layout.replace(Some(fingerprint));
    }
}

impl SwitcherTap {
    /// Creates the tap on the main run loop, turned off. Fails without Accessibility.
    pub fn create(report: impl Fn(SwitcherTapEvent) + 'static) -> Result<Self, String> {
        let context = Box::new(Context {
            report: Box::new(report),
            letters: Cell::new(LetterKeys::default()),
            layout: RefCell::new(None),
            enabled: Cell::new(false),
        });
        // SAFETY: `tap_callback` matches `CGEventTapCallBack`, and `context` stays heap-pinned
        // in the tap until `Drop` invalidates it.
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::HIDEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                1 << CGEventType::KeyDown.0,
                Some(tap_callback),
                (&raw const *context).cast_mut().cast(),
            )
        }
        .ok_or("the ⌘Tab switcher's keys need Accessibility")?;
        CGEvent::tap_enable(&tap, false);
        let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0)
            .ok_or("could not listen for the ⌘Tab switcher's keys")?;
        let main = CFRunLoop::main().ok_or("the main run loop is unavailable")?;
        // SAFETY: `kCFRunLoopCommonModes` is a static Core Foundation mode constant.
        main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        Ok(Self {
            tap,
            source,
            context,
        })
    }

    /// Turns the tap on or off; turning it on reads the layout's letter keys first. Only a
    /// change reaches macOS: on macOS 26 every `tap_enable(false)`, even on a tap already off,
    /// calls back with `TapDisabledByUserInput`.
    pub fn set_enabled(&self, enabled: bool) {
        if self.context.enabled.get() == enabled {
            return;
        }
        if enabled {
            self.context.refresh_letters();
        }
        self.context.enabled.set(enabled);
        CGEvent::tap_enable(&self.tap, enabled);
    }
}

impl Drop for SwitcherTap {
    fn drop(&mut self) {
        CGEvent::tap_enable(&self.tap, false);
        if let Some(main) = CFRunLoop::main() {
            // SAFETY: `kCFRunLoopCommonModes` is a static Core Foundation mode constant.
            main.remove_source(Some(&self.source), unsafe { kCFRunLoopCommonModes });
        }
        self.tap.invalidate();
    }
}

/// The virtual keys that type the switcher's letters and grave on one keyboard layout. A key
/// the layout cannot type is `None`, and does nothing in the switcher.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct LetterKeys {
    grave: Option<u16>,
    this_desk: Option<u16>,
    float: Option<u16>,
    left: Option<u16>,
    down: Option<u16>,
    up: Option<u16>,
    right: Option<u16>,
    bring: Option<u16>,
    quit: Option<u16>,
}

impl LetterKeys {
    /// Each letter's key as the shortcuts resolve it, without Shift: Shift is the switcher's
    /// own (`⇧H` hides, `⇧\`` steps back).
    fn from_layout(layout: &LayoutSnapshot) -> Self {
        let key = |character| {
            layout
                .candidates(LogicalKey::Character(character))
                .ok()?
                .into_iter()
                .find(|candidate| !candidate.shift)
                .and_then(|candidate| u16::try_from(candidate.key_code).ok())
        };
        Self {
            grave: key('`'),
            this_desk: key('d'),
            float: key('f'),
            left: key('h'),
            down: key('j'),
            up: key('k'),
            right: key('l'),
            bring: key('m'),
            quit: key('q'),
        }
    }

    fn key(&self, key_code: i64, shift: bool) -> Option<SwitcherKey> {
        let key_code = Some(u16::try_from(key_code).ok()?);
        Some(if key_code == self.grave {
            SwitcherKey::Grave { backward: shift }
        } else if key_code == self.this_desk {
            SwitcherKey::ThisDesk
        } else if key_code == self.float {
            SwitcherKey::Float
        } else if key_code == self.left {
            if shift {
                SwitcherKey::Hide
            } else {
                SwitcherKey::Left
            }
        } else if key_code == self.down {
            SwitcherKey::Down
        } else if key_code == self.up {
            SwitcherKey::Up
        } else if key_code == self.right {
            SwitcherKey::Right
        } else if key_code == self.bring {
            SwitcherKey::Bring
        } else if key_code == self.quit {
            SwitcherKey::Quit
        } else {
            return None;
        })
    }
}

/// The switcher key on virtual key `key_code`, and whether its auto-repeat counts again. `Tab`,
/// `⎋`, the arrows and the number row are physical; `letters` places the rest. `H`, `J`, `K`
/// and `L` are the arrows; `⇧H` hides, `⇧\`` steps back.
fn switcher_key(letters: &LetterKeys, key_code: i64, shift: bool) -> Option<(SwitcherKey, bool)> {
    let key = match key_code {
        48 => SwitcherKey::Tab { backward: shift },
        53 => SwitcherKey::Escape,
        123 => SwitcherKey::Left,
        124 => SwitcherKey::Right,
        125 => SwitcherKey::Down,
        126 => SwitcherKey::Up,
        18 => SwitcherKey::Workspace(1),
        19 => SwitcherKey::Workspace(2),
        20 => SwitcherKey::Workspace(3),
        21 => SwitcherKey::Workspace(4),
        23 => SwitcherKey::Workspace(5),
        22 => SwitcherKey::Workspace(6),
        26 => SwitcherKey::Workspace(7),
        28 => SwitcherKey::Workspace(8),
        25 => SwitcherKey::Workspace(9),
        _ => letters.key(key_code, shift)?,
    };
    let repeats = matches!(
        key,
        SwitcherKey::Tab { .. }
            | SwitcherKey::Grave { .. }
            | SwitcherKey::Left
            | SwitcherKey::Right
            | SwitcherKey::Up
            | SwitcherKey::Down
    );
    Some((key, repeats))
}

unsafe extern "C-unwind" fn tap_callback(
    _: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `user_info` points to the `Context` boxed in `SwitcherTap::create`, which
    // outlives the tap, and the tap calls back only on the main thread.
    let context = unsafe { &*user_info.cast::<Context>() };
    if matches!(
        event_type,
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
    ) {
        // A tap already off has no session to close: this is the echo of the agent's own
        // `tap_enable(false)` (macOS 26 sends one per call), and reporting it would loop.
        if !context.enabled.get() {
            return event.as_ptr();
        }
        // macOS turned it off; the agent cancels the session and turns it off for good, whose
        // echo the check above ignores.
        (context.report)(SwitcherTapEvent::Disabled);
        return event.as_ptr();
    }
    // Keys pass untouched unless the agent turned the tap on for a showing switcher.
    if event_type != CGEventType::KeyDown || !context.enabled.get() {
        return event.as_ptr();
    }
    // SAFETY: the tap passes a live event for the duration of the callback.
    let cg_event = unsafe { event.as_ref() };
    let flags = CGEvent::flags(Some(cg_event));
    // Every switcher key comes with ⌘ held. Without it the session is ending: a key typed the
    // moment ⌘ comes up goes to the app, never to the switcher. ⌥ or ⌃ with it is some other
    // shortcut (⌘⌥Q, ⌃⌘Q locks the screen), never the switcher's.
    if !flags.contains(CGEventFlags::MaskCommand)
        || flags.intersects(CGEventFlags::MaskAlternate | CGEventFlags::MaskControl)
    {
        return event.as_ptr();
    }
    let key_code = CGEvent::integer_value_field(Some(cg_event), CGEventField::KeyboardEventKeycode);
    let shift = flags.contains(CGEventFlags::MaskShift);
    let Some((key, repeats)) = switcher_key(&context.letters.get(), key_code, shift) else {
        return event.as_ptr();
    };
    let repeat =
        CGEvent::integer_value_field(Some(cg_event), CGEventField::KeyboardEventAutorepeat) != 0;
    if !repeat || repeats {
        (context.report)(SwitcherTapEvent::Key(key));
    }
    std::ptr::null_mut()
}

/// Every running app with `bundle`, except Spaceman.
fn applications(bundle: &str) -> Vec<objc2::rc::Retained<NSRunningApplication>> {
    let own = NSRunningApplication::currentApplication().processIdentifier();
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle))
        .iter()
        .filter(|application| application.processIdentifier() != own)
        .collect()
}

/// Asks the app to quit, as `⌘Q` in it would.
pub fn quit_application(bundle: &str) {
    for application in applications(bundle) {
        application.terminate();
    }
}

/// Hides the app, as `⌘H` in it would.
pub fn hide_application(bundle: &str) {
    for application in applications(bundle) {
        application.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// US ANSI: every letter where a US keycap shows it.
    fn us() -> LayoutSnapshot {
        LayoutSnapshot::for_test(
            vec![
                (2, 'd', false, false),
                (3, 'f', false, false),
                (4, 'h', false, false),
                (38, 'j', false, false),
                (40, 'k', false, false),
                (37, 'l', false, false),
                (46, 'm', false, false),
                (12, 'q', false, false),
                (50, '`', false, false),
                (50, '~', true, false),
            ],
            vec![],
        )
    }

    /// French AZERTY as `UCKeyTranslate` reports it: A and Q swap, M sits where US `;` is, the
    /// US M key types a comma, and the only grave is a dead key left of Return.
    fn azerty() -> LayoutSnapshot {
        LayoutSnapshot::for_test(
            vec![
                (12, 'a', false, false),
                (0, 'q', false, false),
                (2, 'd', false, false),
                (3, 'f', false, false),
                (4, 'h', false, false),
                (38, 'j', false, false),
                (40, 'k', false, false),
                (37, 'l', false, false),
                (41, 'm', false, false),
                (46, ',', false, false),
                (50, '<', false, false),
                (42, '`', false, true),
            ],
            vec![],
        )
    }

    #[test]
    fn the_switcher_s_keys_map_from_virtual_key_codes() {
        let letters = LetterKeys::from_layout(&us());
        let key = |key_code, shift| switcher_key(&letters, key_code, shift);
        assert_eq!(
            key(48, true),
            Some((SwitcherKey::Tab { backward: true }, true))
        );
        assert_eq!(key(53, false), Some((SwitcherKey::Escape, false)));
        assert_eq!(key(4, false), Some((SwitcherKey::Left, true)));
        assert_eq!(key(4, true), Some((SwitcherKey::Hide, false)));
        assert_eq!(
            key(123, true),
            Some((SwitcherKey::Left, true)),
            "⇧← never hides"
        );
        assert_eq!(key(38, false), Some((SwitcherKey::Down, true)));
        assert_eq!(key(25, false), Some((SwitcherKey::Workspace(9), false)));
        assert_eq!(key(46, false), Some((SwitcherKey::Bring, false)));
        assert_eq!(key(12, false), Some((SwitcherKey::Quit, false)));
        assert_eq!(
            key(50, true),
            Some((SwitcherKey::Grave { backward: true }, true))
        );
        assert_eq!(key(2, false), Some((SwitcherKey::ThisDesk, false)));
        assert_eq!(key(3, false), Some((SwitcherKey::Float, false)));
        // Keys the switcher has no use for pass through to the focused app.
        assert_eq!(key(0, false), None);
        assert_eq!(key(29, false), None, "0 is not a workspace key");
        assert_eq!(key(-1, false), None);
    }

    #[test]
    fn azerty_s_a_key_never_quits_and_its_q_key_does() {
        let letters = LetterKeys::from_layout(&azerty());
        let key = |key_code| switcher_key(&letters, key_code, false).map(|(key, _)| key);
        assert_eq!(key(12), None, "virtual key 12 types A on AZERTY");
        assert_eq!(key(0), Some(SwitcherKey::Quit), "AZERTY's Q");
        assert_eq!(key(46), None, "the US M position types a comma");
        assert_eq!(key(41), Some(SwitcherKey::Bring), "AZERTY's M");
        assert_eq!(key(42), Some(SwitcherKey::Grave { backward: false }));
        assert_eq!(key(50), None);
        assert_eq!(key(4), Some(SwitcherKey::Left));
        assert_eq!(key(37), Some(SwitcherKey::Right));
        // Physical keys stay put.
        assert_eq!(key(48), Some(SwitcherKey::Tab { backward: false }));
        assert_eq!(key(18), Some(SwitcherKey::Workspace(1)));
    }

    #[test]
    fn a_layout_without_latin_letters_or_one_never_read_has_no_letter_keys() {
        // Russian with no ASCII-capable fallback: no letter is typeable, so none is mapped; the
        // grave keeps only its physical ANSI position.
        let russian = LayoutSnapshot::for_test(vec![(12, 'й', false, false)], vec![]);
        let letters = LetterKeys::from_layout(&russian);
        assert_eq!(
            letters,
            LetterKeys {
                grave: Some(50),
                ..LetterKeys::default()
            }
        );
        assert_eq!(switcher_key(&letters, 12, false), None);
        let unread = LetterKeys::default();
        assert_eq!(switcher_key(&unread, 12, false), None);
        assert_eq!(
            switcher_key(&unread, 48, false),
            Some((SwitcherKey::Tab { backward: false }, true))
        );
    }
}
