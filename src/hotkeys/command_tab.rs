//! Carbon `⌘Tab` and `⌘⇧Tab` for the `[labs] command_tab` switcher, registered only while the
//! Dock's own are off. ⌘ is a modifier WindowServer trusts, so these fire during Secure Event
//! Input too, when no key tap hears a key.

use super::{
    COMMAND_KEY, EVENT_CLASS_KEYBOARD, EVENT_HOTKEY_PRESSED, EVENT_NOT_HANDLED, EventHotKeyId,
    EventTypeSpec, GetEventDispatcherTarget, GetEventParameter, HotkeyWake, InstallEventHandler,
    RegisterEventHotKey, RemoveEventHandler, SHIFT_KEY, UnregisterEventHotKey,
};
use crate::app::Action;
use std::{ffi::c_void, ptr, sync::mpsc::Sender};

const SIGNATURE: u32 = u32::from_be_bytes(*b"SPCT");
/// `kVK_Tab`.
const KEY_TAB: u32 = 48;
const FORWARD: u32 = 0;
const BACKWARD: u32 = 1;

struct Context {
    sender: Sender<Action>,
    wake: HotkeyWake,
}

/// `⌘Tab` and `⌘⇧Tab`, registered while this lives.
pub(crate) struct CommandTabKeys {
    registrations: Vec<*mut c_void>,
    handler: *mut c_void,
    context: Option<Box<Context>>,
}

impl CommandTabKeys {
    pub(crate) fn install(sender: Sender<Action>, wake: HotkeyWake) -> Result<Self, String> {
        let context = Box::new(Context { sender, wake });
        let context_pointer = (&raw const *context).cast_mut();
        let event_type = EventTypeSpec {
            event_class: EVENT_CLASS_KEYBOARD,
            event_kind: EVENT_HOTKEY_PRESSED,
        };
        let mut handler = ptr::null_mut();
        // SAFETY: `event_type` lives across installation, `context` stays heap-pinned in `self`
        // (or is leaked if removal fails), and `handler` is a valid out-pointer.
        let status = unsafe {
            InstallEventHandler(
                GetEventDispatcherTarget(),
                command_tab_handler,
                1,
                &raw const event_type,
                context_pointer.cast(),
                &raw mut handler,
            )
        };
        if status != 0 {
            return Err(format!("failed to install the ⌘Tab handler ({status})"));
        }
        let mut keys = Self {
            registrations: Vec::with_capacity(2),
            handler,
            context: Some(context),
        };
        for (modifiers, id) in [(COMMAND_KEY, FORWARD), (COMMAND_KEY | SHIFT_KEY, BACKWARD)] {
            let mut registration = ptr::null_mut();
            // SAFETY: the dispatcher target is valid on the main thread and `registration` is
            // a valid out-pointer.
            let status = unsafe {
                RegisterEventHotKey(
                    KEY_TAB,
                    modifiers,
                    EventHotKeyId {
                        signature: SIGNATURE,
                        id,
                    },
                    GetEventDispatcherTarget(),
                    0,
                    &raw mut registration,
                )
            };
            if status != 0 {
                // Dropping `keys` releases what did register.
                return Err(format!("⌘Tab is unavailable ({status})"));
            }
            keys.registrations.push(registration);
        }
        Ok(keys)
    }
}

impl Drop for CommandTabKeys {
    fn drop(&mut self) {
        for registration in self.registrations.drain(..) {
            // SAFETY: each handle came from a successful `RegisterEventHotKey`.
            unsafe { UnregisterEventHotKey(registration) };
        }
        // SAFETY: `self.handler` came from a successful `InstallEventHandler`.
        let removed = unsafe { RemoveEventHandler(self.handler) };
        if removed != 0
            && let Some(context) = self.context.take()
        {
            Box::leak(context);
        }
    }
}

unsafe extern "C" fn command_tab_handler(
    _: *mut c_void,
    event: *mut c_void,
    user_data: *mut c_void,
) -> i32 {
    // SAFETY: `user_data` points to the `Context` boxed in `CommandTabKeys::install`, which
    // outlives the installed handler.
    let context = unsafe { &*user_data.cast::<Context>() };
    let mut hotkey_id = EventHotKeyId {
        signature: 0,
        id: 0,
    };
    // SAFETY: `event` is Carbon's `EVENT_HOTKEY_PRESSED` event and `hotkey_id` matches the
    // `EventHotKeyID` layout and byte count.
    let status = unsafe {
        GetEventParameter(
            event,
            u32::from_be_bytes(*b"----"),
            u32::from_be_bytes(*b"hkid"),
            ptr::null_mut(),
            u32::try_from(std::mem::size_of::<EventHotKeyId>()).unwrap_or_default(),
            ptr::null_mut(),
            (&raw mut hotkey_id).cast(),
        )
    };
    if status != 0 || hotkey_id.signature != SIGNATURE {
        // Spaceman's other hotkeys: their own handler takes them.
        return EVENT_NOT_HANDLED;
    }
    let action = Action::CommandTab {
        backward: hotkey_id.id == BACKWARD,
    };
    if context.sender.send(action).is_ok() {
        (context.wake)();
    }
    0
}
