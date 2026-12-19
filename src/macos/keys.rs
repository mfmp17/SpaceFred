use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
};

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use crate::hotkeys::{COMMAND_KEY, CONTROL_KEY, OPTION_KEY, SHIFT_KEY};

/// Reports Option key presses so the agent can notice a hotkey macOS stopped delivering, and
/// Option going down and Command coming up, which still arrive while Secure Event Input hides
/// key presses. The tap only listens, never reads characters, and ignores every press without
/// Option held.
pub struct KeyMonitor {
    tap: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    _context: Box<Context>,
}

/// What a [`KeyMonitor`] hears.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyEvent {
    /// A key pressed (not repeated) with Option held: its virtual key and Carbon modifiers.
    OptionChord { key_code: u32, modifiers: u32 },
    /// Option went down; the Carbon modifiers held with it.
    OptionDown { modifiers: u32 },
    /// Command came up: the end of a `⌘Tab` switcher session.
    CommandUp,
    /// macOS turned the tap off. It is already back on.
    TapDisabled(TapDisabled),
}

/// Why macOS turned a keyboard tap off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TapDisabled {
    /// The main thread took too long to return an event (about a second).
    Timeout,
    /// macOS turned it off in response to user input.
    UserInput,
}

struct Context {
    report: Box<dyn Fn(KeyEvent)>,
    tap: RefCell<Option<CFRetained<CFMachPort>>>,
    /// The Carbon modifiers the last modifier change left held.
    held: Cell<u32>,
}

/// The virtual key and Carbon modifiers a [`KeyMonitor`] reports when `chord` is pressed on the
/// active keyboard layout, or `None` when the layout has no key for it.
#[must_use]
pub fn key_press(chord: crate::shortcuts::Chord) -> Option<(u32, u32)> {
    crate::hotkeys::key_press(chord)
}

impl KeyMonitor {
    /// Installs on the main run loop. Fails without Accessibility.
    pub fn install(report: impl Fn(KeyEvent) + 'static) -> Result<Self, String> {
        let context = Box::new(Context {
            report: Box::new(report),
            tap: RefCell::default(),
            held: Cell::new(0),
        });
        // SAFETY: `tap_callback` matches `CGEventTapCallBack`, and `context` stays
        // heap-pinned in the monitor until `Drop` invalidates the tap.
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::TailAppendEventTap,
                CGEventTapOptions::ListenOnly,
                (1 << CGEventType::KeyDown.0) | (1 << CGEventType::FlagsChanged.0),
                Some(tap_callback),
                (&raw const *context).cast_mut().cast(),
            )
        }
        .ok_or("the key press check needs Accessibility")?;
        let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0)
            .ok_or("could not listen for key presses")?;
        let main = CFRunLoop::main().ok_or("the main run loop is unavailable")?;
        // SAFETY: `kCFRunLoopCommonModes` is a static Core Foundation mode constant.
        main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        context.tap.replace(Some(tap.clone()));
        CGEvent::tap_enable(&tap, true);
        Ok(Self {
            tap,
            source,
            _context: context,
        })
    }
}

impl Drop for KeyMonitor {
    fn drop(&mut self) {
        if let Some(main) = CFRunLoop::main() {
            // SAFETY: `kCFRunLoopCommonModes` is a static Core Foundation mode constant.
            main.remove_source(Some(&self.source), unsafe { kCFRunLoopCommonModes });
        }
        self.tap.invalidate();
    }
}

fn carbon_modifiers(flags: CGEventFlags) -> u32 {
    [
        (CGEventFlags::MaskCommand, COMMAND_KEY),
        (CGEventFlags::MaskShift, SHIFT_KEY),
        (CGEventFlags::MaskAlternate, OPTION_KEY),
        (CGEventFlags::MaskControl, CONTROL_KEY),
    ]
    .into_iter()
    .filter(|(flag, _)| flags.contains(*flag))
    .fold(0, |modifiers, (_, carbon)| modifiers | carbon)
}

/// What a modifier change from `was` to `now` means: `OptionDown` only on the change that
/// presses Option, `CommandUp` only on the one that lets Command go.
fn flags_changed(was: u32, now: u32) -> [Option<KeyEvent>; 2] {
    let pressed = |key| now & key != 0 && was & key == 0;
    let released = |key| was & key != 0 && now & key == 0;
    [
        pressed(OPTION_KEY).then_some(KeyEvent::OptionDown { modifiers: now }),
        released(COMMAND_KEY).then_some(KeyEvent::CommandUp),
    ]
}

unsafe extern "C-unwind" fn tap_callback(
    _: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `user_info` points to the `Context` boxed in `KeyMonitor::install`, which
    // outlives the tap, and the tap calls back only on the main thread.
    let context = unsafe { &*user_info.cast::<Context>() };
    let disabled = match event_type {
        CGEventType::TapDisabledByTimeout => Some(TapDisabled::Timeout),
        CGEventType::TapDisabledByUserInput => Some(TapDisabled::UserInput),
        _ => None,
    };
    if let Some(reason) = disabled {
        if let Some(tap) = context.tap.borrow().as_ref() {
            CGEvent::tap_enable(tap, true);
        }
        // Modifiers may have changed while the tap was off; the agent's tick reads them.
        context.held.set(0);
        (context.report)(KeyEvent::TapDisabled(reason));
        return event.as_ptr();
    }
    // SAFETY: the tap passes a live event for the duration of the callback.
    let cg_event = unsafe { event.as_ref() };
    let modifiers = carbon_modifiers(CGEvent::flags(Some(cg_event)));
    if event_type == CGEventType::FlagsChanged {
        let reports = flags_changed(context.held.replace(modifiers), modifiers);
        for report in reports.into_iter().flatten() {
            (context.report)(report);
        }
    } else if event_type == CGEventType::KeyDown
        && modifiers & OPTION_KEY != 0
        && CGEvent::integer_value_field(Some(cg_event), CGEventField::KeyboardEventAutorepeat) == 0
        && let Ok(key_code) = u32::try_from(CGEvent::integer_value_field(
            Some(cg_event),
            CGEventField::KeyboardEventKeycode,
        ))
    {
        (context.report)(KeyEvent::OptionChord {
            key_code,
            modifiers,
        });
    }
    event.as_ptr()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_flags_become_carbon_modifiers() {
        assert_eq!(
            carbon_modifiers(CGEventFlags::MaskAlternate | CGEventFlags::MaskShift),
            OPTION_KEY | SHIFT_KEY
        );
        assert_eq!(
            carbon_modifiers(CGEventFlags::MaskAlternate | CGEventFlags::MaskAlphaShift),
            OPTION_KEY
        );
    }

    #[test]
    fn only_the_change_that_presses_option_reports_it() {
        let down = |modifiers| [Some(KeyEvent::OptionDown { modifiers }), None];
        assert_eq!(flags_changed(0, OPTION_KEY), down(OPTION_KEY));
        // Adding Shift while Option is held, and letting go, report nothing.
        assert_eq!(
            flags_changed(OPTION_KEY, OPTION_KEY | SHIFT_KEY),
            [None, None]
        );
        assert_eq!(flags_changed(OPTION_KEY, 0), [None, None]);
        // Pressing Control alone is not Option.
        assert_eq!(flags_changed(0, CONTROL_KEY), [None, None]);
        // Option joining Control reports, with Control in the modifiers.
        assert_eq!(
            flags_changed(CONTROL_KEY, CONTROL_KEY | OPTION_KEY),
            down(CONTROL_KEY | OPTION_KEY)
        );
    }

    #[test]
    fn only_the_change_that_lets_command_go_reports_it() {
        assert_eq!(flags_changed(0, COMMAND_KEY), [None, None]);
        assert_eq!(
            flags_changed(COMMAND_KEY, COMMAND_KEY | SHIFT_KEY),
            [None, None]
        );
        assert_eq!(
            flags_changed(COMMAND_KEY | SHIFT_KEY, SHIFT_KEY),
            [None, Some(KeyEvent::CommandUp)]
        );
        // Swapping Command for Option at once reports both.
        assert_eq!(
            flags_changed(COMMAND_KEY, OPTION_KEY),
            [
                Some(KeyEvent::OptionDown {
                    modifiers: OPTION_KEY
                }),
                Some(KeyEvent::CommandUp)
            ]
        );
    }
}
