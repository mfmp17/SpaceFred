//! The real `spaceman-agent --symbolic-hotkey-watchdog` against a `kill -9`: the process holding
//! its armed pipe dies, and the watchdog turns the Dock's `⌘Tab` back on and exits at once. An
//! unarmed one (its agent never turned `⌘Tab` off) exits without touching anything.
//!
//! Safe on a desk Mac: nothing here turns `⌘Tab` off. The watchdog only ever turns it on, and the
//! test skips itself when another app (AltTab, say) has it off, so it never takes it from them.
#![cfg(target_os = "macos")]

use std::{
    fs,
    io::{self, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use spaceman::macos::symbolic_hotkeys::{WATCHDOG_FLAG, command_tab_enabled};

/// The byte the guard writes before it turns `⌘Tab` off.
const ACTIVATE: u8 = b'1';

/// A ready watchdog on a fresh pipe, with Application Support at `support`.
fn watchdog(support: &std::path::Path) -> io::Result<(std::process::Child, io::PipeWriter)> {
    drop(fs::remove_dir_all(support));
    fs::create_dir_all(support)?;
    let (reader, writer) = io::pipe()?;
    let mut watchdog = Command::new(env!("CARGO_BIN_EXE_spaceman-agent"))
        .arg(WATCHDOG_FLAG)
        .env("SPACEMAN_APPLICATION_SUPPORT", support)
        .stdin(Stdio::from(reader))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = watchdog
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("the watchdog has no standard output"))?;
    let mut said = String::new();
    io::BufRead::read_line(&mut io::BufReader::new(stdout), &mut said)?;
    assert_eq!(said, "ready\n", "the watchdog says when it waits");
    Ok((watchdog, writer))
}

#[test]
fn an_unarmed_watchdog_leaves_command_tab_and_its_record_alone() {
    if command_tab_enabled() != Some(true) {
        return;
    }
    let support = std::env::temp_dir().join(format!(
        "spaceman-watchdog-unarmed-test-{}",
        std::process::id()
    ));
    let (mut watchdog, writer) = watchdog(&support).unwrap();
    let marker = support.join("command-tab.json");
    let record = format!(r#"{{"agent_pid":1,"watchdog_pid":{}}}"#, watchdog.id());
    fs::write(&marker, &record).unwrap();
    drop(writer);
    let closed = Instant::now();
    let status = loop {
        if let Some(status) = watchdog.try_wait().unwrap() {
            break status;
        }
        assert!(closed.elapsed() < Duration::from_secs(2), "it never exited");
        thread::sleep(Duration::from_millis(1));
    };
    assert!(status.success(), "{status}");
    assert_eq!(
        fs::read_to_string(&marker).unwrap(),
        record,
        "restoring nothing, it forgets nothing"
    );
    assert_eq!(command_tab_enabled(), Some(true));
    drop(fs::remove_dir_all(&support));
}

#[test]
fn the_watchdog_restores_command_tab_the_moment_its_agent_is_killed() {
    if command_tab_enabled() != Some(true) {
        return;
    }
    let support =
        std::env::temp_dir().join(format!("spaceman-watchdog-test-{}", std::process::id()));
    let (mut watchdog, mut writer) = watchdog(&support).unwrap();
    // Armed, as the guard arms it just before it turns ⌘Tab off; ⌘Tab itself stays on here.
    writer.write_all(&[ACTIVATE]).unwrap();
    // A stand-in agent holding the only write end, as the real one does.
    let mut agent = {
        let mut command = Command::new("/bin/sleep");
        command.arg("30").stdout(Stdio::from(writer));
        command.spawn().unwrap()
    };
    let marker = support.join("command-tab.json");
    fs::write(
        &marker,
        format!(
            r#"{{"agent_pid":{},"watchdog_pid":{}}}"#,
            agent.id(),
            watchdog.id()
        ),
    )
    .unwrap();
    thread::sleep(Duration::from_millis(50));
    assert!(
        watchdog.try_wait().unwrap().is_none(),
        "the watchdog waits while its agent lives"
    );

    let killed = Instant::now();
    agent.kill().unwrap(); // SIGKILL
    let status = loop {
        if let Some(status) = watchdog.try_wait().unwrap() {
            break status;
        }
        assert!(
            killed.elapsed() < Duration::from_secs(2),
            "the watchdog never noticed its agent die"
        );
        thread::sleep(Duration::from_millis(1));
    };
    let latency = killed.elapsed();
    agent.wait().unwrap();
    eprintln!("watchdog restored ⌘Tab and exited {latency:?} after kill -9");
    assert!(status.success(), "{status}");
    // The claim is under 20 ms; the bound leaves room for a loaded build machine.
    assert!(latency < Duration::from_millis(100), "took {latency:?}");
    assert!(!marker.exists(), "the watchdog forgets its own record");
    assert_eq!(command_tab_enabled(), Some(true));
    drop(fs::remove_dir_all(&support));
}
