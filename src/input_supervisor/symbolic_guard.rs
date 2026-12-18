//! Taking the Dock's `⌘Tab` for the `⌘Tab` switcher Lab without ever leaving the user without
//! one. Turning symbolic hotkeys `1` and `2` off is session-wide and outlives the process that did
//! it, so before it turns them off the guard starts a watchdog, `spaceman-agent
//! --symbolic-hotkey-watchdog`, holding the read end of an anonymous pipe whose only write end
//! stays in the agent (close-on-exec, so no other child inherits it). The watchdog loads SkyLight,
//! says it is ready on its standard output, and blocks in `read` at no CPU; only then does the
//! guard turn `⌘Tab` off. However the agent ends (a clean exit, a panic, a crash or `kill -9`) the
//! kernel closes its end, the watchdog's `read` returns end of file at once, and it turns `⌘Tab`
//! back on before it exits.
//!
//! The watchdog restores only what Spaceman turned off. The guard turns `⌘Tab` off only when it
//! reads as on, and writes [`ACTIVATE`] down the pipe first; a watchdog whose pipe closes without
//! that byte (the Lab gave up while it started, or another app such as AltTab already had `⌘Tab`
//! off) exits without touching anything.
//!
//! A record, `command-tab.json` (mode `0600`, beside `control.sock`), says Spaceman turned them
//! off and which watchdog guards that, so the next agent start, `spaceman doctor` and `spaceman
//! ctl restore-command-tab` can tell Spaceman's `⌘Tab` from another app's (AltTab's, say). It is
//! written only as Spaceman turns `⌘Tab` off.

use std::{
    fs,
    io::{self, PipeWriter, Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};

/// The argument that makes `spaceman-agent` the watchdog.
pub(crate) const WATCHDOG_FLAG: &str = "--symbolic-hotkey-watchdog";
const MARKER_FILE: &str = "command-tab.json";
/// The byte the guard writes down the watchdog's pipe just before it turns `⌘Tab` off. Only a
/// watchdog that read it turns `⌘Tab` back on at end of file.
pub(crate) const ACTIVATE: u8 = b'1';

/// Turns the Dock's `⌘Tab` and `⌘⇧Tab` on or off.
pub(crate) trait CommandTabSwitch {
    fn set_enabled(&self, enabled: bool) -> Result<(), String>;
    /// Whether both are on now; `None` when it cannot be read.
    fn is_enabled(&self) -> Option<bool>;
}

/// Spaceman turned `⌘Tab` off and this watchdog guards it. Process IDs only.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Marker {
    pub(crate) agent_pid: u32,
    pub(crate) watchdog_pid: u32,
}

pub(crate) fn marker_path() -> Option<PathBuf> {
    crate::config::application_support_path(MARKER_FILE)
}

pub(crate) fn read_marker(path: &Path) -> Option<Marker> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_marker(path: &Path, marker: &Marker) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(marker).map_err(|error| error.to_string())?;
    crate::state_file::write_atomic_owner_only(path, &bytes).map_err(|error| error.to_string())
}

pub(crate) fn remove_marker(path: &Path) {
    // Already gone is the outcome wanted.
    drop(fs::remove_file(path));
}

/// Removes the record only while it names this watchdog, never a newer agent's.
pub(crate) fn remove_marker_of(path: &Path, watchdog_pid: u32) {
    if read_marker(path).is_some_and(|marker| marker.watchdog_pid == watchdog_pid) {
        remove_marker(path);
    }
}

/// Reads `pipe` until end of file, then runs `restore` once if [`ACTIVATE`] came down it, and
/// says whether it did. A pipe that closes without it (the guard never turned `⌘Tab` off) leaves
/// `⌘Tab` as it is, whoever set it.
pub(crate) fn watch_until_eof(mut pipe: impl Read, restore: impl FnOnce()) -> bool {
    let mut buffer = [0_u8; 64];
    let mut activated = false;
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => activated |= buffer[..read].contains(&ACTIVATE),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    if activated {
        restore();
    }
    activated
}

/// Turns `⌘Tab` back on when a record (readable or not) says Spaceman left it off. Returns the
/// line to log, or `None` when there was no record and nothing was touched.
pub(crate) fn recover(switch: &impl CommandTabSwitch, marker: &Path) -> Option<String> {
    if !marker.exists() {
        return None;
    }
    let from = read_marker(marker).map_or_else(
        || "an unreadable record".to_owned(),
        |record| format!("agent pid {}", record.agent_pid),
    );
    Some(match switch.set_enabled(true) {
        Ok(()) => {
            remove_marker(marker);
            format!("command tab: turned native ⌘Tab back on, left off by {from}")
        }
        Err(error) => format!("command tab: could not turn native ⌘Tab back on: {error}"),
    })
}

/// `spaceman doctor`'s `symbolic_cmd_tab_override`: what Spaceman's hold on `⌘Tab` is now.
pub(crate) fn describe(
    enabled: Option<bool>,
    marker: Option<&Marker>,
    alive: impl Fn(u32) -> bool,
) -> String {
    match (enabled, marker) {
        (None, _) => "unknown (this macOS has no SkyLight symbolic hotkey functions)".into(),
        (Some(false), Some(marker)) if alive(marker.watchdog_pid) => {
            format!("active (watchdog pid {})", marker.watchdog_pid)
        }
        (Some(false), Some(marker)) => format!(
            "stuck (native ⌘Tab is off and watchdog pid {} is gone; run spaceman ctl restore-command-tab)",
            marker.watchdog_pid
        ),
        (Some(false), None) => "off (another app turned native ⌘Tab off; spaceman ctl restore-command-tab turns it back on)".into(),
        (Some(true), Some(_)) => "off (a leftover record; the next agent start clears it)".into(),
        (Some(true), None) => "off".into(),
    }
}

/// Spaceman's hold on the Dock's `⌘Tab`: off from [`take_over`](Self::take_over) until this
/// drops, and back on through the watchdog if the process dies first.
pub(crate) struct SymbolicHotKeyGuard<S: CommandTabSwitch> {
    switch: S,
    marker: PathBuf,
    /// The only write end of the watchdog's pipe. Dropping it, or dying, wakes the watchdog.
    pipe: Option<PipeWriter>,
    watchdog: Option<Child>,
    /// The watchdog said it is blocked in `read` with SkyLight loaded.
    ready: Arc<AtomicBool>,
    /// [`take_over`](Self::take_over) ran to its decision; later calls change nothing.
    taken: bool,
    /// Spaceman turned `⌘Tab` off (or attempted to, so release turns it back on). Never set
    /// when `⌘Tab` was already off.
    off: bool,
}

impl<S: CommandTabSwitch> SymbolicHotKeyGuard<S> {
    /// Starts `watchdog` on the pipe. `⌘Tab` stays on until the watchdog is ready and
    /// [`take_over`](Self::take_over) turns it off, so even a crash in the first moment finds a
    /// watchdog already waiting.
    pub(crate) fn arm(switch: S, mut watchdog: Command, marker: PathBuf) -> Result<Self, String> {
        let (reader, writer) =
            io::pipe().map_err(|error| format!("could not open the watchdog pipe: {error}"))?;
        watchdog
            .stdin(Stdio::from(reader))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // Its own process group: a Ctrl-C in the agent's terminal must not reach it.
            .process_group(0);
        let mut child = watchdog
            .spawn()
            .map_err(|error| format!("could not start the ⌘Tab watchdog: {error}"))?;
        // The command holds the parent's copy of the read end until dropped.
        drop(watchdog);
        let ready = Arc::new(AtomicBool::new(false));
        if let Some(mut said) = child.stdout.take() {
            let ready = Arc::clone(&ready);
            // Off the main thread: a slow start must not stall it.
            let listening = std::thread::Builder::new()
                .name("spaceman-watchdog-ready".into())
                .spawn(move || {
                    let mut byte = [0_u8; 1];
                    if matches!(said.read(&mut byte), Ok(1)) {
                        ready.store(true, Ordering::Release);
                    }
                });
            if listening.is_err() {
                log("command tab: could not listen for the ⌘Tab watchdog");
            }
        }
        Ok(Self {
            switch,
            marker,
            pipe: Some(writer),
            watchdog: Some(child),
            ready,
            taken: false,
            off: false,
        })
    }

    /// Takes `⌘Tab` once the watchdog is ready: `Ok(true)` when the Dock's is off, `Ok(false)`
    /// while the watchdog is still starting. Turns it off only when it reads as on, recording
    /// that and arming the watchdog first; when another app already has it off, it stays off
    /// and nothing will turn it back on. An error leaves the guard to be dropped, which turns
    /// back on only what this turned off.
    pub(crate) fn take_over(&mut self) -> Result<bool, String> {
        if self.taken {
            return Ok(true);
        }
        if !self.ready.load(Ordering::Acquire) {
            return Ok(false);
        }
        match self.switch.is_enabled() {
            Some(true) => {}
            Some(false) => {
                self.taken = true;
                log(
                    "command tab: native ⌘Tab was already off (another app's); Spaceman leaves it off",
                );
                return Ok(true);
            }
            None => return Err("could not read whether native ⌘Tab is on".into()),
        }
        let record = Marker {
            agent_pid: std::process::id(),
            watchdog_pid: self.watchdog_pid(),
        };
        write_marker(&self.marker, &record)
            .map_err(|error| format!("could not record the ⌘Tab watchdog: {error}"))?;
        // Arm the watchdog before the turn-off: a byte in the pipe outlives the agent.
        let armed = self
            .pipe
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))
            .and_then(|pipe| pipe.write_all(&[ACTIVATE]).and_then(|()| pipe.flush()));
        if let Err(error) = armed {
            remove_marker_of(&self.marker, record.watchdog_pid);
            return Err(format!("could not arm the ⌘Tab watchdog: {error}"));
        }
        self.taken = true;
        // Set first: a half-done turn-off must be undone on release.
        self.off = true;
        self.switch
            .set_enabled(false)
            .map_err(|error| format!("could not turn native ⌘Tab off: {error}"))?;
        Ok(true)
    }

    pub(crate) fn watchdog_pid(&self) -> u32 {
        self.watchdog.as_ref().map_or(0, Child::id)
    }

    /// Turns `⌘Tab` back on if this turned it off, forgets the record, and lets the watchdog go.
    fn release(&mut self) {
        if self.pipe.is_none() {
            // Released already, when arming failed.
            return;
        }
        if self.off
            && let Err(error) = self.switch.set_enabled(true)
        {
            // The watchdog tries again as its pipe closes below.
            log(&format!(
                "command tab: could not turn native ⌘Tab back on: {error}"
            ));
        }
        remove_marker_of(&self.marker, self.watchdog_pid());
        drop(self.pipe.take());
        if let Some(mut child) = self.watchdog.take() {
            // It exits within a millisecond of end of file; reap it off the main thread.
            let reaped = std::thread::Builder::new()
                .name("spaceman-watchdog-reaper".into())
                .spawn(move || drop(child.wait()));
            if reaped.is_err() {
                log("command tab: could not reap the ⌘Tab watchdog");
            }
        }
    }
}

/// A line in `agent.log`, stamped as the agent's own are.
fn log(message: &str) {
    let now = crate::config::now();
    let line = format!("[{}.{:03}] {message}\n", now.as_secs(), now.subsec_millis());
    crate::agent_log::write_line(&line);
}

impl<S: CommandTabSwitch> Drop for SymbolicHotKeyGuard<S> {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, Mutex, mpsc},
        thread,
        time::{Duration, Instant},
    };

    use super::*;

    /// Records every `set_enabled`; `fail_off` refuses to turn ⌘Tab off, and `already_off`
    /// reads it as off, as when AltTab turned it off first.
    #[derive(Clone, Default)]
    struct FakeSwitch {
        calls: Arc<Mutex<Vec<bool>>>,
        fail_off: bool,
        already_off: bool,
    }

    impl FakeSwitch {
        fn calls(&self) -> Vec<bool> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl CommandTabSwitch for FakeSwitch {
        fn set_enabled(&self, enabled: bool) -> Result<(), String> {
            self.calls.lock().unwrap().push(enabled);
            if self.fail_off && !enabled {
                return Err("refused".into());
            }
            Ok(())
        }

        fn is_enabled(&self) -> Option<bool> {
            Some(!self.already_off)
        }
    }

    fn scratch(label: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "spaceman-symbolic-guard-{label}-{}",
            std::process::id()
        ));
        drop(fs::remove_dir_all(&directory));
        fs::create_dir_all(&directory).unwrap();
        directory.join(MARKER_FILE)
    }

    /// A stand-in watchdog that says it is ready, then waits for end of file as the real one does.
    fn ready_watchdog() -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo ready; exec cat >/dev/null"]);
        command
    }

    /// Takes over once the stand-in says it is ready.
    fn take_over<S: CommandTabSwitch>(guard: &mut SymbolicHotKeyGuard<S>) -> Result<bool, String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match guard.take_over() {
                Ok(false) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
                result => return result,
            }
        }
    }

    /// A stand-in watchdog that copies what comes down its pipe to `log`, and touches
    /// `log.done` once its pipe closes.
    fn recording_watchdog(log: &Path) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", r#"echo ready; cat > "$0"; : > "$0.done""#])
            .arg(log);
        command
    }

    /// What came down the stand-in's pipe, once it saw end of file.
    fn piped(log: &Path) -> Vec<u8> {
        let done = log.with_extension("log.done");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done.exists() {
            assert!(
                Instant::now() < deadline,
                "the watchdog never saw end of file"
            );
            thread::sleep(Duration::from_millis(2));
        }
        fs::read(log).unwrap()
    }

    #[test]
    fn end_of_file_restores_once_and_written_bytes_do_not() {
        let (reader, mut writer) = io::pipe().unwrap();
        let (restored, heard) = mpsc::channel();
        let watcher = thread::spawn(move || {
            watch_until_eof(reader, || restored.send(Instant::now()).unwrap())
        });
        // Bytes are not end of file.
        io::Write::write_all(&mut writer, &[ACTIVATE]).unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(50)).is_err());
        let closed = Instant::now();
        drop(writer);
        let at = heard.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(watcher.join().unwrap());
        assert!(at.duration_since(closed) < Duration::from_millis(200));
        assert!(heard.try_recv().is_err(), "restored once");
    }

    #[test]
    fn end_of_file_without_the_activation_byte_restores_nothing() {
        for written in [&b""[..], b"ping", b"ready\n"] {
            let (reader, mut writer) = io::pipe().unwrap();
            io::Write::write_all(&mut writer, written).unwrap();
            drop(writer);
            let mut restored = false;
            assert!(!watch_until_eof(reader, || restored = true));
            assert!(!restored, "{written:?}");
        }
    }

    #[test]
    fn a_killed_pipe_holder_wakes_the_watchdog_at_once() {
        // The only write end lives in another process, as the agent's does; SIGKILL it.
        let (reader, mut writer) = io::pipe().unwrap();
        // Armed before the holder takes it, as the guard arms it before turning ⌘Tab off.
        io::Write::write_all(&mut writer, &[ACTIVATE]).unwrap();
        let mut holder = {
            let mut command = Command::new("/bin/sleep");
            command.arg("30").stdout(Stdio::from(writer));
            command.spawn().unwrap()
        };
        let (restored, heard) = mpsc::channel();
        let watcher = thread::spawn(move || {
            watch_until_eof(reader, || restored.send(Instant::now()).unwrap())
        });
        assert!(
            heard.recv_timeout(Duration::from_millis(100)).is_err(),
            "the pipe is open while its holder lives"
        );
        let killed = Instant::now();
        holder.kill().unwrap(); // SIGKILL
        let at = heard.recv_timeout(Duration::from_secs(2)).unwrap();
        holder.wait().unwrap();
        watcher.join().unwrap();
        let latency = at.duration_since(killed);
        assert!(
            latency < Duration::from_millis(200),
            "woke after {latency:?}"
        );
    }

    #[test]
    fn command_tab_goes_off_only_once_the_watchdog_is_ready_and_back_on_at_drop() {
        let marker = scratch("arm");
        let switch = FakeSwitch::default();
        let mut guard =
            SymbolicHotKeyGuard::arm(switch.clone(), ready_watchdog(), marker.clone()).unwrap();
        assert!(!marker.exists(), "nothing is recorded before ⌘Tab goes off");
        assert_eq!(take_over(&mut guard), Ok(true));
        let record = read_marker(&marker).unwrap();
        assert_eq!(record.agent_pid, std::process::id());
        assert_eq!(record.watchdog_pid, guard.watchdog_pid());
        assert_ne!(record.watchdog_pid, 0);
        assert_eq!(switch.calls(), vec![false]);
        assert_eq!(guard.take_over(), Ok(true), "already off");
        assert_eq!(switch.calls(), vec![false]);
        drop(guard);
        assert_eq!(switch.calls(), vec![false, true]);
        assert!(!marker.exists());
    }

    #[test]
    fn a_guard_dropped_before_it_takes_over_never_arms_the_watchdog() {
        let marker = scratch("never-taken");
        let log = marker.with_file_name("pipe.log");
        let switch = FakeSwitch::default();
        let guard =
            SymbolicHotKeyGuard::arm(switch.clone(), recording_watchdog(&log), marker.clone())
                .unwrap();
        drop(guard);
        assert!(piped(&log).is_empty(), "the watchdog restores nothing");
        assert!(switch.calls().is_empty());
        assert!(!marker.exists());
    }

    #[test]
    fn command_tab_another_app_turned_off_stays_off_and_is_never_restored() {
        // AltTab turned the Dock's ⌘Tab off before Spaceman started.
        let marker = scratch("already-off");
        let log = marker.with_file_name("pipe.log");
        let switch = FakeSwitch {
            already_off: true,
            ..FakeSwitch::default()
        };
        let mut guard =
            SymbolicHotKeyGuard::arm(switch.clone(), recording_watchdog(&log), marker.clone())
                .unwrap();
        assert_eq!(take_over(&mut guard), Ok(true), "the switcher still works");
        assert_eq!(guard.take_over(), Ok(true));
        assert!(!marker.exists(), "no record claims Spaceman turned it off");
        drop(guard);
        assert!(piped(&log).is_empty(), "the watchdog was never armed");
        assert!(switch.calls().is_empty(), "never turned on or off");
        // A startup after a crash finds no record, so AltTab's choice stands there too.
        assert_eq!(recover(&switch, &marker), None);
    }

    #[test]
    fn a_real_takeover_arms_the_watchdog_to_restore_at_end_of_file() {
        let marker = scratch("armed");
        let log = marker.with_file_name("pipe.log");
        let switch = FakeSwitch::default();
        let mut guard =
            SymbolicHotKeyGuard::arm(switch.clone(), recording_watchdog(&log), marker.clone())
                .unwrap();
        assert_eq!(take_over(&mut guard), Ok(true));
        assert_eq!(switch.calls(), vec![false]);
        drop(guard);
        let written = piped(&log);
        assert_eq!(written, vec![ACTIVATE]);
        // What the real watchdog does with those bytes at end of file.
        let mut restored = 0;
        assert!(watch_until_eof(&written[..], || restored += 1));
        assert_eq!(restored, 1);
        assert_eq!(switch.calls(), vec![false, true]);
    }

    #[test]
    fn unreadable_command_tab_is_never_taken() {
        struct Blind;
        impl CommandTabSwitch for Blind {
            fn set_enabled(&self, _: bool) -> Result<(), String> {
                panic!("never flipped")
            }
            fn is_enabled(&self) -> Option<bool> {
                None
            }
        }
        let marker = scratch("blind");
        let mut guard = SymbolicHotKeyGuard::arm(Blind, ready_watchdog(), marker.clone()).unwrap();
        assert!(take_over(&mut guard).is_err());
        drop(guard);
        assert!(!marker.exists());
    }

    #[test]
    fn a_watchdog_that_never_gets_ready_never_takes_command_tab() {
        let marker = scratch("never-ready");
        let switch = FakeSwitch::default();
        // `cat` waits on the pipe but never says it is ready.
        let mut guard =
            SymbolicHotKeyGuard::arm(switch.clone(), Command::new("/bin/cat"), marker.clone())
                .unwrap();
        thread::sleep(Duration::from_millis(50));
        assert_eq!(guard.take_over(), Ok(false));
        drop(guard);
        assert!(
            switch.calls().is_empty(),
            "never off, so nothing to turn on"
        );
        assert!(!marker.exists());
    }

    #[test]
    fn a_watchdog_that_cannot_start_never_turns_command_tab_off() {
        let marker = scratch("spawn");
        let switch = FakeSwitch::default();
        let error =
            SymbolicHotKeyGuard::arm(switch.clone(), Command::new("/nonexistent"), marker.clone())
                .err()
                .unwrap();
        assert!(error.contains("watchdog"), "{error}");
        assert!(switch.calls().is_empty());
        assert!(!marker.exists());
    }

    #[test]
    fn a_refused_turn_off_is_undone_when_the_guard_drops() {
        let marker = scratch("refused");
        let switch = FakeSwitch {
            fail_off: true,
            ..FakeSwitch::default()
        };
        let mut guard =
            SymbolicHotKeyGuard::arm(switch.clone(), ready_watchdog(), marker.clone()).unwrap();
        let error = take_over(&mut guard).unwrap_err();
        assert!(error.contains("refused"), "{error}");
        drop(guard);
        assert_eq!(switch.calls(), vec![false, true]);
        assert!(!marker.exists());
    }

    #[test]
    fn startup_recovery_restores_only_what_spaceman_left_off() {
        let marker = scratch("recover");
        let switch = FakeSwitch::default();
        // No record: another app's choice, untouched.
        assert_eq!(recover(&switch, &marker), None);
        assert!(switch.calls().is_empty());
        write_marker(
            &marker,
            &Marker {
                agent_pid: 41,
                watchdog_pid: 42,
            },
        )
        .unwrap();
        let line = recover(&switch, &marker).unwrap();
        assert!(line.contains("agent pid 41"), "{line}");
        assert_eq!(switch.calls(), vec![true]);
        assert!(!marker.exists());
        // An unreadable record still restores.
        fs::write(&marker, b"{").unwrap();
        assert!(recover(&switch, &marker).unwrap().contains("unreadable"));
        assert_eq!(switch.calls(), vec![true, true]);
    }

    #[test]
    fn a_watchdog_removes_only_its_own_record() {
        let marker = scratch("own");
        let record = Marker {
            agent_pid: 1,
            watchdog_pid: 7,
        };
        write_marker(&marker, &record).unwrap();
        remove_marker_of(&marker, 8);
        assert_eq!(read_marker(&marker), Some(record));
        remove_marker_of(&marker, 7);
        assert!(!marker.exists());
    }

    #[test]
    fn doctor_tells_spaceman_s_hold_from_another_app_s() {
        let record = Marker {
            agent_pid: 1,
            watchdog_pid: 9102,
        };
        let alive = |pid| pid == 9102;
        let dead = |_| false;
        assert_eq!(describe(Some(true), None, alive), "off");
        assert_eq!(
            describe(Some(false), Some(&record), alive),
            "active (watchdog pid 9102)"
        );
        assert!(describe(Some(false), Some(&record), dead).starts_with("stuck"));
        assert!(describe(Some(false), None, alive).contains("another app"));
        assert!(describe(Some(true), Some(&record), alive).contains("leftover"));
        assert!(describe(None, None, alive).starts_with("unknown"));
    }
}
