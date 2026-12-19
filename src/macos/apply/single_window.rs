//! Focusing a single window through SkyLight without activating every window of
//! its application.
//!
//! Setting `AXFrontmost` on an `AXApplication` (or calling AppKit's
//! `activateWithOptions`) asks WindowServer to bring all of the application's
//! windows forward across every display. `_SLPSSetFrontProcessWithOptions` with
//! `kCPSUserGenerated` fronts the target process with only the target
//! `CGWindowID`, and `SLPSPostEventRecordTo` delivers a paired mouse-down/up
//! event record outside window content so the application makes that window key.
//!
//! All three C entry points are resolved dynamically once via `dlsym`. When any
//! symbol is missing or returns a non-zero status, [`activate_single_window`]
//! returns `false` so `focus_window` falls back to `AXFrontmost`.

use std::{
    ffi::{CStr, c_void},
    sync::OnceLock,
};

use objc2_core_graphics::CGWindowID;

const SKYLIGHT: &CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";

/// `kCPSUserGenerated`: mark the front-process switch as user-initiated and
/// raise only the passed `CGWindowID` (unlike `kCPSAllWindows = 0x100`).
const CPS_USER_GENERATED: libc::c_ulong = 0x200;

/// Declared `CGSEventRecord` byte length written at offset `0x04`.
const EVENT_RECORD_LENGTH: u32 = 0xf8;

/// Allocated record size passed to `SLPSPostEventRecordTo`. WindowServer's
/// `CGSEncodeEventRecord` reads trailing bytes past `0xf8` on macOS 14+, so the
/// padding in `0xf8..0x100` stays allocated and zeroed.
const EVENT_BUFFER_SIZE: usize = 0x100;

/// Verified macOS major versions for the private `CGSEventRecord` byte layout below.
/// On untested future major releases, single-window activation disables itself with a
/// one-time log and `focus_window` falls back cleanly to `AXFrontmost`.
const MIN_TESTED_MACOS_MAJOR: u32 = 14;
const MAX_TESTED_MACOS_MAJOR: u32 = 27;

fn parse_macos_major_version(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse::<u32>().ok()
}

const fn is_tested_macos_major(major: u32) -> bool {
    major >= MIN_TESTED_MACOS_MAJOR && major <= MAX_TESTED_MACOS_MAJOR
}

fn current_macos_product_version() -> Option<String> {
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    // SAFETY: `kern.osproductversion` is a read-only NUL-terminated sysctl string;
    // `buf` is writable for `len` bytes and we pass null for `newp`.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buf.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len == 0 {
        return None;
    }
    let bytes = &buf[..len.min(buf.len())];
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).ok().map(str::to_owned)
}

/// Event types written at offset `0x08` (`kCGEventLeftMouseDown` / `Up`).
const KEY_WINDOW_EVENT_DOWN: u32 = 0x01;
const KEY_WINDOW_EVENT_UP: u32 = 0x02;

/// Finite coordinate far outside any display, hot corner, window resize border,
/// or window content, written to both global (`0x10`) and window-relative
/// (`0x20`) `CGPoint` fields so clients neither click `(0, 0)` nor sanitize a
/// `NaN` coordinate into window chrome.
const OFF_CONTENT_COORDINATE: f64 = 300_000.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ProcessSerialNumber {
    high_long_of_psn: u32,
    low_long_of_psn: u32,
}

/// 8-byte-aligned `CGSEventRecord` storage so SkyLight's `SLSEventRecord` and
/// `CGPoint` field reads never see an unaligned buffer.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct KeyWindowRecord([u8; EVENT_BUFFER_SIZE]);

type GetProcessForPid = unsafe extern "C" fn(libc::pid_t, *mut ProcessSerialNumber) -> i32;
type SetFrontProcessWithOptions =
    unsafe extern "C" fn(*const ProcessSerialNumber, CGWindowID, libc::c_ulong) -> i32;
type PostEventRecordTo = unsafe extern "C" fn(*const ProcessSerialNumber, *mut u8) -> i32;

struct Functions {
    get_process_for_pid: GetProcessForPid,
    set_front_process_with_options: SetFrontProcessWithOptions,
    post_event_record_to: PostEventRecordTo,
}

fn functions() -> Option<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| {
            let version = current_macos_product_version();
            let major = version.as_deref().and_then(parse_macos_major_version);
            if !major.is_some_and(is_tested_macos_major) {
                crate::agent_log::write_line(&format!(
                    "spaceman: disabling SkyLight single-window focus on untested macOS {} (verified {MIN_TESTED_MACOS_MAJOR}..={MAX_TESTED_MACOS_MAJOR}); falling back to AXFrontmost\n",
                    version.as_deref().unwrap_or("unknown")
                ));
                return None;
            }
            let mut skylight = std::ptr::null_mut();
            let get_process_for_pid = resolve(c"GetProcessForPID", &mut skylight)?;
            let set_front_process_with_options =
                resolve(c"_SLPSSetFrontProcessWithOptions", &mut skylight)?;
            let post_event_record_to = resolve(c"SLPSPostEventRecordTo", &mut skylight)?;
            // SAFETY: Each symbol was resolved by exact C name from the loaded process image or
            // `SkyLight.framework` and matches its HIServices / SkyLight C ABI:
            // - `GetProcessForPID(pid_t, ProcessSerialNumber*) -> OSStatus`
            // - `_SLPSSetFrontProcessWithOptions(const ProcessSerialNumber*, uint32_t, unsigned long) -> CGError`
            // - `SLPSPostEventRecordTo(const ProcessSerialNumber*, uint8_t*) -> CGError`
            Some(unsafe {
                Functions {
                    get_process_for_pid: std::mem::transmute::<*mut c_void, GetProcessForPid>(
                        get_process_for_pid,
                    ),
                    set_front_process_with_options: std::mem::transmute::<
                        *mut c_void,
                        SetFrontProcessWithOptions,
                    >(
                        set_front_process_with_options
                    ),
                    post_event_record_to: std::mem::transmute::<*mut c_void, PostEventRecordTo>(
                        post_event_record_to,
                    ),
                }
            })
        })
        .as_ref()
}

fn resolve(name: &CStr, skylight: &mut *mut c_void) -> Option<*mut c_void> {
    // SAFETY: `name` is a NUL-terminated static C string looked up in already-loaded images.
    let loaded = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if !loaded.is_null() {
        return Some(loaded);
    }
    if skylight.is_null() {
        // SAFETY: `SKYLIGHT` is a NUL-terminated path to the system SkyLight framework; opened
        // lazily and kept open for the lifetime of the process so symbol pointers stay valid.
        *skylight = unsafe { libc::dlopen(SKYLIGHT.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if skylight.is_null() {
            return None;
        }
    }
    // SAFETY: `*skylight` is a non-null `dlopen` handle kept open for the process's lifetime.
    let found = unsafe { libc::dlsym(*skylight, name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

/// Builds one 8-byte-aligned `CGSEventRecord` buffer for `SLPSPostEventRecordTo`
/// with `event_type` ([`KEY_WINDOW_EVENT_DOWN`] or [`KEY_WINDOW_EVENT_UP`])
/// targeting `window_id`.
#[must_use]
fn make_key_window_record(window_id: CGWindowID, event_type: u32) -> KeyWindowRecord {
    let mut bytes = [0u8; EVENT_BUFFER_SIZE];
    let coord = OFF_CONTENT_COORDINATE.to_ne_bytes();
    bytes[0x04..0x08].copy_from_slice(&EVENT_RECORD_LENGTH.to_ne_bytes());
    bytes[0x08..0x0c].copy_from_slice(&event_type.to_ne_bytes());
    bytes[0x10..0x18].copy_from_slice(&coord);
    bytes[0x18..0x20].copy_from_slice(&coord);
    bytes[0x20..0x28].copy_from_slice(&coord);
    bytes[0x28..0x30].copy_from_slice(&coord);
    bytes[0x3a] = 0x10;
    bytes[0x3c..0x40].copy_from_slice(&window_id.to_ne_bytes());
    KeyWindowRecord(bytes)
}

#[cfg(test)]
#[must_use]
fn available() -> bool {
    functions().is_some()
}

fn process_serial_number(pid: i32) -> Option<ProcessSerialNumber> {
    if pid <= 0 {
        return None;
    }
    let functions = functions()?;
    let mut psn = ProcessSerialNumber::default();
    // SAFETY: `psn` is writable stack storage for one `ProcessSerialNumber` and `pid` is positive.
    let status = unsafe { (functions.get_process_for_pid)(pid, std::ptr::from_mut(&mut psn)) };
    (status == 0 && (psn.high_long_of_psn != 0 || psn.low_long_of_psn != 0)).then_some(psn)
}

/// Posts the synthetic press (`0x01`) and, only when that press succeeds, the
/// matching release (`0x02`) so neither an orphan release nor an unmatched
/// press is left behind.
fn post_key_window_pair(
    window_id: CGWindowID,
    mut post: impl FnMut(&mut KeyWindowRecord) -> i32,
) -> bool {
    let mut down = make_key_window_record(window_id, KEY_WINDOW_EVENT_DOWN);
    if post(&mut down) != 0 {
        return false;
    }
    let mut up = make_key_window_record(window_id, KEY_WINDOW_EVENT_UP);
    post(&mut up) == 0
}

/// Fronts `pid` with only `window_id` and posts the paired key-window event
/// record to that process. Returns `false` if any symbol is missing or any
/// call returns a non-zero error code.
#[must_use]
pub(super) fn activate_single_window(pid: i32, window_id: CGWindowID) -> bool {
    if window_id == 0 {
        return false;
    }
    let Some(functions) = functions() else {
        return false;
    };
    let Some(psn) = process_serial_number(pid) else {
        return false;
    };
    // SAFETY: `psn` is a valid `ProcessSerialNumber` on the stack; `CPS_USER_GENERATED` (`0x200`)
    // fronts `psn` with only `window_id`.
    let front_status = unsafe {
        (functions.set_front_process_with_options)(
            std::ptr::from_ref(&psn),
            window_id,
            CPS_USER_GENERATED,
        )
    };
    if front_status != 0 {
        return false;
    }
    post_key_window_pair(window_id, |record| {
        // SAFETY: `psn` is valid on the stack and `record` is an 8-byte-aligned mutable
        // `0x100`-byte zero-padded `CGSEventRecord` buffer consumed synchronously before returning.
        unsafe { (functions.post_event_record_to)(std::ptr::from_ref(&psn), record.0.as_mut_ptr()) }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{
        EVENT_BUFFER_SIZE, EVENT_RECORD_LENGTH, KEY_WINDOW_EVENT_DOWN, KEY_WINDOW_EVENT_UP,
        KeyWindowRecord, OFF_CONTENT_COORDINATE, activate_single_window, available,
        make_key_window_record, post_key_window_pair, process_serial_number,
    };

    #[test]
    fn make_key_window_record_matches_skylight_event_layout_alignment_and_zero_padding() {
        assert_eq!(std::mem::align_of::<KeyWindowRecord>(), 8);
        assert_eq!(std::mem::size_of::<KeyWindowRecord>(), 0x100);

        for wid in [0x1234_5678_u32, u32::MAX] {
            let down = make_key_window_record(wid, KEY_WINDOW_EVENT_DOWN);
            let up = make_key_window_record(wid, KEY_WINDOW_EVENT_UP);

            assert_eq!(down.0.len(), EVENT_BUFFER_SIZE);
            assert_eq!(up.0.len(), 0x100);
            assert_eq!(
                u32::from_ne_bytes(down.0[0x04..0x08].try_into().unwrap()),
                EVENT_RECORD_LENGTH
            );
            assert_eq!(down.0[0x04], 0xf8);
            assert_eq!(
                u32::from_ne_bytes(down.0[0x08..0x0c].try_into().unwrap()),
                1
            );
            assert_eq!(u32::from_ne_bytes(up.0[0x08..0x0c].try_into().unwrap()), 2);

            for offset in [0x10, 0x18, 0x20, 0x28] {
                let value = f64::from_ne_bytes(down.0[offset..offset + 8].try_into().unwrap());
                assert!(value.is_finite());
                assert_eq!(value, OFF_CONTENT_COORDINATE);
            }

            assert_eq!(down.0[0x3a], 0x10);
            assert_eq!(
                u32::from_ne_bytes(down.0[0x3c..0x40].try_into().unwrap()),
                wid
            );
            assert!(down.0[0x00..0x04].iter().all(|&byte| byte == 0));
            assert!(down.0[0x0c..0x10].iter().all(|&byte| byte == 0));
            assert!(down.0[0x30..0x3a].iter().all(|&byte| byte == 0));
            assert_eq!(down.0[0x3b], 0);
            assert!(down.0[0x40..0x100].iter().all(|&byte| byte == 0));

            let mut up_as_down = up;
            up_as_down.0[0x08..0x0c].copy_from_slice(&down.0[0x08..0x0c]);
            assert_eq!(up_as_down, down);
        }
    }

    #[test]
    fn post_key_window_pair_skips_orphan_release_when_press_fails() {
        let edges = RefCell::new(Vec::new());
        assert!(post_key_window_pair(42, |record| {
            edges
                .borrow_mut()
                .push(u32::from_ne_bytes(record.0[0x08..0x0c].try_into().unwrap()));
            0
        }));
        assert_eq!(
            *edges.borrow(),
            [KEY_WINDOW_EVENT_DOWN, KEY_WINDOW_EVENT_UP]
        );

        edges.borrow_mut().clear();
        assert!(!post_key_window_pair(42, |record| {
            edges
                .borrow_mut()
                .push(u32::from_ne_bytes(record.0[0x08..0x0c].try_into().unwrap()));
            1
        }));
        assert_eq!(*edges.borrow(), [KEY_WINDOW_EVENT_DOWN]);

        edges.borrow_mut().clear();
        assert!(!post_key_window_pair(42, |record| {
            let edge = u32::from_ne_bytes(record.0[0x08..0x0c].try_into().unwrap());
            edges.borrow_mut().push(edge);
            i32::from(edge == KEY_WINDOW_EVENT_UP)
        }));
        assert_eq!(
            *edges.borrow(),
            [KEY_WINDOW_EVENT_DOWN, KEY_WINDOW_EVENT_UP]
        );
    }

    #[test]
    fn skylight_single_window_focus_symbols_resolve_cleanly() {
        assert!(available());
        assert_eq!(process_serial_number(0), None);
        assert_eq!(process_serial_number(-1), None);
        assert!(!activate_single_window(-1, 1));
        assert!(!activate_single_window(1, 0));
        if let Some(frontmost) = crate::macos::frontmost_application() {
            let psn = process_serial_number(frontmost.pid);
            assert!(psn.is_some());
        }
    }

    #[test]
    fn macos_major_version_gate_covers_verified_releases_and_rejects_untested_future_majors() {
        assert_eq!(super::parse_macos_major_version("14.6.1"), Some(14));
        assert_eq!(super::parse_macos_major_version("27.0.1\n"), Some(27));
        assert_eq!(super::parse_macos_major_version(""), None);
        assert_eq!(super::parse_macos_major_version("abc"), None);

        assert!(!super::is_tested_macos_major(13));
        assert!(super::is_tested_macos_major(14));
        assert!(super::is_tested_macos_major(15));
        assert!(super::is_tested_macos_major(26));
        assert!(super::is_tested_macos_major(27));
        assert!(!super::is_tested_macos_major(28));
    }
}
