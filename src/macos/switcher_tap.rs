//! The `⌘Tab` switcher's native side: its scoped key tap, and quitting or hiding the app of the
//! window it points at.
//!
//! The tap sits at `kCGHIDEventTap`, ahead of WindowServer's own hotkeys, so the switcher's keys
//! never reach the focused app and `⌘⎋` reaches the switcher before macOS 26's Game Overlay. It
//! is created off and the agent turns it on only while the switcher shows, so no key a user
//! types, composes in an input method, dictates or has a snippet tool insert ever passes
//! through an active tap otherwise. It never reads characters: virtual key codes only, and only
//! the switcher's keys, pressed with ⌘ held, are swallowed.

use std::{ffi::c_void, ptr::NonNull};

use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use objc2_foundation::NSString;

use crate::switcher::SwitcherKey;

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
    _context: Box<Context>,
}

struct Context {
    report: Box<dyn Fn(SwitcherTapEvent)>,
}

impl SwitcherTap {
    /// Creates the tap on the main run loop, turned off. Fails without Accessibility.
    pub fn create(report: impl Fn(SwitcherTapEvent) + 'static) -> Result<Self, String> {
        let context = Box::new(Context {
            report: Box::new(report),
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
            _context: context,
        })
    }

    pub fn set_enabled(&self, enabled: bool) {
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

/// The switcher key on virtual key `key_code` (ANSI positions), and whether its auto-repeat
/// counts again. `H`, `J`, `K` and `L` are the arrows; `⇧H` hides.
fn switcher_key(key_code: i64, shift: bool) -> Option<(SwitcherKey, bool)> {
    let key = match key_code {
        48 => SwitcherKey::Tab { backward: shift },
        53 => SwitcherKey::Escape,
        50 => SwitcherKey::Grave,
        4 if shift => SwitcherKey::Hide,
        123 | 4 => SwitcherKey::Left,
        124 | 37 => SwitcherKey::Right,
        125 | 38 => SwitcherKey::Down,
        126 | 40 => SwitcherKey::Up,
        18 => SwitcherKey::Workspace(1),
        19 => SwitcherKey::Workspace(2),
        20 => SwitcherKey::Workspace(3),
        21 => SwitcherKey::Workspace(4),
        23 => SwitcherKey::Workspace(5),
        22 => SwitcherKey::Workspace(6),
        26 => SwitcherKey::Workspace(7),
        28 => SwitcherKey::Workspace(8),
        25 => SwitcherKey::Workspace(9),
        46 => SwitcherKey::Bring,
        12 => SwitcherKey::Quit,
        _ => return None,
    };
    let repeats = matches!(
        key,
        SwitcherKey::Tab { .. }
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
        // Left off: the agent cancels the session, which keeps it off.
        (context.report)(SwitcherTapEvent::Disabled);
        return event.as_ptr();
    }
    if event_type != CGEventType::KeyDown {
        return event.as_ptr();
    }
    // SAFETY: the tap passes a live event for the duration of the callback.
    let cg_event = unsafe { event.as_ref() };
    let flags = CGEvent::flags(Some(cg_event));
    // Every switcher key comes with ⌘ held. Without it the session is ending: a key typed the
    // moment ⌘ comes up goes to the app, never to the switcher.
    if !flags.contains(CGEventFlags::MaskCommand) {
        return event.as_ptr();
    }
    let key_code = CGEvent::integer_value_field(Some(cg_event), CGEventField::KeyboardEventKeycode);
    let shift = flags.contains(CGEventFlags::MaskShift);
    let Some((key, repeats)) = switcher_key(key_code, shift) else {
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

    #[test]
    fn the_switcher_s_keys_map_from_virtual_key_codes() {
        assert_eq!(
            switcher_key(48, true),
            Some((SwitcherKey::Tab { backward: true }, true))
        );
        assert_eq!(switcher_key(53, false), Some((SwitcherKey::Escape, false)));
        assert_eq!(switcher_key(4, false), Some((SwitcherKey::Left, true)));
        assert_eq!(switcher_key(4, true), Some((SwitcherKey::Hide, false)));
        assert_eq!(switcher_key(38, false), Some((SwitcherKey::Down, true)));
        assert_eq!(
            switcher_key(25, false),
            Some((SwitcherKey::Workspace(9), false))
        );
        assert_eq!(switcher_key(46, false), Some((SwitcherKey::Bring, false)));
        // Keys the switcher has no use for pass through to the focused app.
        assert_eq!(switcher_key(0, false), None);
        assert_eq!(switcher_key(29, false), None, "0 is not a workspace key");
    }
}
