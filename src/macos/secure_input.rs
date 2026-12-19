//! Secure Event Input: whether some process in this session holds it, and which one macOS
//! reports holding it.
//!
//! While any process holds `EnableSecureEventInput()` (a password field, a terminal's Secure
//! Keyboard Entry, a password manager), WindowServer skips every Carbon hotkey whose modifiers
//! include neither ⌘ nor ⌃, and the key reaches the focused app instead (⌥1 types `¡`).
//! Keyboard taps stop seeing key presses too, but modifier changes still arrive.
//!
//! Everything here is public API and read-only: it never enables Secure Input or changes the
//! session. [`enabled`] costs about 3 ns, so it is read on every tick; [`holder`] costs about
//! 10 µs and is read only when Secure Input turns on.

use std::{
    ffi::c_void,
    path::Path,
    ptr::{self, NonNull},
};

use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};

use super::ax::{cf_array_items, dictionary_value};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegistryGetRootEntry(main_port: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *const CFType;
    fn IOObjectRelease(object: u32) -> i32;
}

/// `kIOMainPortDefault`: the default IOKit main port.
const IO_MAIN_PORT_DEFAULT: u32 = 0;

/// The process macOS reports holding Secure Event Input.
///
/// macOS can misattribute it: when a background process holds Secure Input, the session often
/// names the app that was frontmost when it turned on, or `loginwindow`. Treat it as a hint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Holder {
    pub pid: i32,
    /// The app's name from its executable path: `1Password` for
    /// `/Applications/1Password.app/Contents/MacOS/1Password`.
    pub name: Option<String>,
}

/// Whether any process in this login session holds Secure Event Input.
#[must_use]
pub fn enabled() -> bool {
    // SAFETY: `IsSecureEventInputEnabled` takes no arguments and only reads session state.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// The process macOS reports holding Secure Event Input, or `None` when it reports none.
#[must_use]
pub fn holder() -> Option<Holder> {
    let pid = holder_pid()?;
    Some(Holder {
        pid,
        name: executable_path(pid).as_deref().and_then(app_name),
    })
}

/// `kCGSSessionSecureInputPID` from this user's entry in the IORegistry root's
/// `IOConsoleUsers`. The key is present only while Secure Input is held.
fn holder_pid() -> Option<i32> {
    // SAFETY: Reading the IORegistry root needs no setup; a zero result means no entry.
    let root = unsafe { IORegistryGetRootEntry(IO_MAIN_PORT_DEFAULT) };
    if root == 0 {
        return None;
    }
    let key = CFString::from_static_str("IOConsoleUsers");
    // SAFETY: `root` is a live registry entry and `key` a valid `CFStringRef`; the property
    // follows the Create rule (+1 retained, or null).
    let raw = unsafe { IORegistryEntryCreateCFProperty(root, &key, ptr::null(), 0) };
    // SAFETY: `root` came from `IORegistryGetRootEntry` and is released exactly once.
    unsafe { IOObjectRelease(root) };
    // SAFETY: `raw` is a +1 retained `CFTypeRef` when non-null.
    let users = unsafe { CFRetained::from_raw(NonNull::new(raw.cast_mut())?) };
    let users = users.downcast_ref::<CFArray>()?;
    // SAFETY: `getuid` cannot fail.
    let uid = i64::from(unsafe { libc::getuid() });
    let pid_key = CFString::from_static_str("kCGSSessionSecureInputPID");
    let uid_key = CFString::from_static_str("kCGSSessionUserIDKey");
    let number = |user: &CFDictionary, key: &CFString| {
        dictionary_value::<CFNumber>(user, key).and_then(CFNumber::as_i64)
    };
    let pid = cf_array_items::<CFDictionary>(users).find_map(|user| {
        let pid = number(user, &pid_key)?;
        // Another user's session holding Secure Input does not pause this one's shortcuts.
        number(user, &uid_key)
            .is_none_or(|owner| owner == uid)
            .then_some(pid)
    })?;
    i32::try_from(pid).ok().filter(|pid| *pid > 0)
}

fn executable_path(pid: i32) -> Option<String> {
    let mut buffer = vec![0_u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?];
    let size = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` is writable for the `size` bytes passed.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), size) };
    buffer.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    String::from_utf8(buffer).ok()
}

/// The app an executable belongs to: its outermost `.app` bundle's name, else the file name.
/// A helper inside an app (`Google Chrome.app/…/Google Chrome Helper.app/…`) names the app.
#[must_use]
pub fn app_name(path: &str) -> Option<String> {
    let path = Path::new(path);
    let bundle = path
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .find_map(|component| component.strip_suffix(".app"))
        .filter(|name| !name.is_empty());
    bundle
        .or_else(|| path.file_name()?.to_str())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_name_is_the_outermost_bundle() {
        assert_eq!(
            app_name("/Applications/1Password.app/Contents/MacOS/1Password").as_deref(),
            Some("1Password")
        );
        assert_eq!(
            app_name(
                "/Applications/Google Chrome.app/Contents/Frameworks/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"
            )
            .as_deref(),
            Some("Google Chrome")
        );
        assert_eq!(
            app_name("/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow")
                .as_deref(),
            Some("loginwindow")
        );
    }

    #[test]
    fn app_name_falls_back_to_the_executable() {
        assert_eq!(app_name("/usr/bin/sudo").as_deref(), Some("sudo"));
        assert_eq!(app_name("/"), None);
    }

    #[test]
    fn reading_the_session_is_read_only_and_never_panics() {
        let _held = enabled();
        if let Some(holder) = holder() {
            assert!(holder.pid > 0);
        }
    }
}
