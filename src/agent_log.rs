//! `agent.log`: where an app-bundle agent's stderr goes. It is owner-only and capped at
//! [`LIMIT`] bytes both at launch and while the agent runs, so a line logged in a loop can't fill
//! the disk: past the limit the file moves to `agent.log.prev` (replacing the previous generation)
//! and stderr moves to a fresh `agent.log`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Largest `agent.log` the agent keeps writing to before it moves the file aside.
pub const LIMIT: u64 = 5 * 1024 * 1024;

/// Bytes written between size checks, so a busy log costs one `fstat` per 64 KiB.
const CHECK_EVERY: u64 = 64 * 1024;

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Points stderr at the log file at `path`, first moving a file past [`LIMIT`] to `.prev`.
/// Does nothing more if the file can't be opened.
pub fn redirect_stderr(path: &Path) {
    if let Some(parent) = path.parent() {
        drop(fs::create_dir_all(parent));
    }
    if fs::metadata(path).is_ok_and(|metadata| metadata.len() > LIMIT) {
        // Keep one previous generation: the history before a restart is
        // usually what a bug report needs.
        drop(move_aside(path));
    }
    let Ok(file) = open(path) else {
        return;
    };
    if redirect_stderr_to(&file) {
        *sink() = Some(Sink::new(path.to_path_buf(), file, LIMIT));
    }
}

/// Writes one whole line to stderr in a single call, ignoring a failed write (such as a full
/// disk) rather than panicking, and keeps a redirected log under [`LIMIT`].
pub fn write_line(line: &str) {
    let mut guard = sink();
    // Writing to stderr itself has no fallback sink when the pipe or disk is full.
    drop(io::stderr().lock().write_all(line.as_bytes()));
    if let Some(sink) = guard.as_mut()
        && let Some(fresh) = sink.record(line.len())
        && redirect_stderr_to(&fresh)
    {
        sink.file = fresh;
    }
}

fn sink() -> MutexGuard<'static, Option<Sink>> {
    SINK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The open log file stderr writes to, and how much has been written since its size was checked.
struct Sink {
    path: PathBuf,
    file: File,
    limit: u64,
    unchecked: u64,
}

impl Sink {
    fn new(path: PathBuf, file: File, limit: u64) -> Self {
        Self {
            path,
            file,
            limit,
            unchecked: 0,
        }
    }

    /// Counts `bytes` just written. Once the file is past the limit, moves it to `.prev` and
    /// returns a fresh file for stderr; if it can't be moved or replaced, empties it in place.
    fn record(&mut self, bytes: usize) -> Option<File> {
        self.unchecked = self
            .unchecked
            .saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX));
        if self.unchecked < CHECK_EVERY.min(self.limit) {
            return None;
        }
        self.unchecked = 0;
        // The open file, not the path: it counts every writer to stderr and survives a rename.
        let length = self.file.metadata().map_or(0, |metadata| metadata.len());
        if length <= self.limit {
            return None;
        }
        let fresh = move_aside(&self.path).and_then(|()| open(&self.path));
        if fresh.is_err() {
            // Appends continue from the new end, so the file stays bounded either way.
            drop(self.file.set_len(0));
        }
        fresh.ok()
    }
}

/// Moves the log at `path` to `<path>.prev`, owner-only, replacing any previous generation.
fn move_aside(path: &Path) -> io::Result<()> {
    let previous = path.with_extension("log.prev");
    fs::rename(path, &previous)?;
    drop(fs::set_permissions(
        &previous,
        fs::Permissions::from_mode(0o600),
    ));
    Ok(())
}

fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    drop(fs::set_permissions(path, fs::Permissions::from_mode(0o600)));
    Ok(file)
}

fn redirect_stderr_to(file: &File) -> bool {
    let fd = std::os::unix::io::AsRawFd::as_raw_fd(file);
    // SAFETY: dup2 atomically replaces descriptor 2 with a duplicate of a
    // descriptor we own; the original File may close independently afterwards.
    unsafe { libc::dup2(fd, libc::STDERR_FILENO) >= 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink_in(name: &str, limit: u64) -> (PathBuf, Sink) {
        let directory =
            std::env::temp_dir().join(format!("spaceman-agent-log-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&directory));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent.log");
        let file = open(&path).unwrap();
        (directory, Sink::new(path, file, limit))
    }

    #[test]
    fn moves_the_log_aside_once_it_passes_the_limit() {
        let (directory, mut sink) = sink_in("rotate", 100);
        let mut writer = sink.file.try_clone().unwrap();
        writer.write_all(&[b'x'; 80]).unwrap();
        assert!(sink.record(80).is_none(), "under the limit");
        writer.write_all(&[b'y'; 40]).unwrap();
        let mut fresh = sink.record(40).expect("past the limit");

        let previous = directory.join("agent.log.prev");
        assert_eq!(fs::metadata(&previous).unwrap().len(), 120);
        assert_eq!(
            fs::metadata(&previous).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fresh.write_all(b"next\n").unwrap();
        assert_eq!(fs::read(&sink.path).unwrap(), b"next\n");
        assert_eq!(
            fs::metadata(&sink.path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn empties_the_log_in_place_when_it_cannot_be_moved() {
        let (directory, mut sink) = sink_in("truncate", 100);
        let mut writer = sink.file.try_clone().unwrap();
        writer.write_all(&[b'x'; 150]).unwrap();
        fs::remove_file(&sink.path).unwrap();
        assert!(sink.record(150).is_none());
        assert_eq!(sink.file.metadata().unwrap().len(), 0);
        writer.write_all(b"next\n").unwrap();
        assert_eq!(sink.file.metadata().unwrap().len(), 5);
        fs::remove_dir_all(directory).unwrap();
    }
}
