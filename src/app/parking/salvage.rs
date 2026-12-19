//! Salvaging a `parked-windows.json` that no longer reads whole.
//!
//! The file is a JSON array of `[window, recovery frame]` pairs (`crate::serde_map`). One bad
//! pair used to stop startup, and with it the restoration of every other parked window. When
//! the file is still a JSON array, each pair that reads as a parked window is kept; the rest
//! (and any repeat of a window already kept) go to a mode-`0600` quarantine file beside it
//! before anything else changes, and only then is the file rewritten with what was kept. Bytes
//! that aren't a JSON array at all are refused as before: nothing in them can be told apart,
//! and the file is left exactly as it is.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::app::backend::ParkedWindows;

type Parked = HashMap<crate::PhysicalWindowId, crate::Rect>;

/// Quarantine files tried before giving up (`.corrupt.json`, `.corrupt.2.json`, ...).
const QUARANTINE_SLOTS: usize = 100;

/// An unreadable file's entries split into parked windows and everything else.
#[derive(Debug, PartialEq)]
pub(in crate::app) struct Salvage {
    pub(in crate::app) kept: Parked,
    pub(in crate::app) quarantined: Vec<Value>,
}

/// Splits a JSON array into the entries that read as parked windows and the rest. `None`
/// when `bytes` are not a JSON array at all.
pub(in crate::app) fn salvage(bytes: &[u8]) -> Option<Salvage> {
    let Value::Array(entries) = serde_json::from_slice::<Value>(bytes).ok()? else {
        return None;
    };
    let mut kept = HashMap::with_capacity(entries.len());
    let mut quarantined = Vec::new();
    for entry in entries {
        match serde_json::from_value::<(crate::PhysicalWindowId, crate::Rect)>(entry.clone()) {
            // A repeat can't be told from the first: keep the first, quarantine the repeat.
            Ok((window, frame)) if !kept.contains_key(&window) => {
                kept.insert(window, frame);
            }
            _ => quarantined.push(entry),
        }
    }
    Some(Salvage { kept, quarantined })
}

/// Reads the parked windows at `path`, salvaging a damaged file as the module docs describe.
pub(in crate::app) fn load_parked_file(path: &Path) -> Result<Parked, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(format!("failed to read parked-window state: {error}")),
    };
    let error = match serde_json::from_slice::<ParkedWindows>(&bytes) {
        Ok(parked) => return Ok(parked.0),
        Err(error) => format!("parked-window state is invalid: {error}"),
    };
    let Some(salvage) = salvage(&bytes) else {
        return Err(error);
    };
    let quarantine = quarantine(path, &error, &salvage.quarantined).map_err(|cause| {
        format!("{error}; could not quarantine its unreadable entries: {cause}")
    })?;
    log_event!(
        "{error}; restoring {} parked windows and moving {} unreadable entries to {}",
        salvage.kept.len(),
        salvage.quarantined.len(),
        quarantine.file_name().unwrap_or_default().to_string_lossy()
    );
    // The quarantine holds the rest, so the file may now hold only what reads.
    let rewritten = serde_json::to_vec(&ParkedWindows(salvage.kept.clone()))
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            crate::state_file::write_atomic(path, &bytes).map_err(|error| error.to_string())
        });
    if let Err(cause) = rewritten {
        log_event!("could not rewrite salvaged parked-window state: {cause}");
    }
    Ok(salvage.kept)
}

/// Writes `entries` to the first free `<stem>.corrupt[.N].json` beside `path`, owner-only,
/// and returns where. Never replaces an earlier quarantine.
fn quarantine(path: &Path, error: &str, entries: &[Value]) -> io::Result<PathBuf> {
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let target = (1..=QUARANTINE_SLOTS)
        .map(|slot| match slot {
            1 => path.with_file_name(format!("{stem}.corrupt.json")),
            slot => path.with_file_name(format!("{stem}.corrupt.{slot}.json")),
        })
        .find(|candidate| !candidate.exists())
        .ok_or_else(|| io::Error::other("every quarantine file name is taken"))?;
    let body = serde_json::json!({
        "source": path.file_name().unwrap_or_default().to_string_lossy(),
        "error": error,
        "entries": entries,
    });
    let bytes = serde_json::to_vec_pretty(&body).map_err(io::Error::other)?;
    crate::state_file::write_atomic_owner_only(&target, &bytes)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use serde_json::json;

    use super::*;

    fn window(id: u32) -> crate::PhysicalWindowId {
        crate::PhysicalWindowId {
            app: crate::AppInstanceId {
                pid: 7,
                launched_at: 9,
            },
            window_id: id,
        }
    }

    fn frame(x: i32) -> crate::Rect {
        crate::Rect {
            x,
            y: 20,
            width: 400,
            height: 300,
        }
    }

    fn entry(id: u32, x: i32) -> Value {
        serde_json::to_value((window(id), frame(x))).unwrap()
    }

    fn directory(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "spaceman-parked-salvage-{name}-{}",
            std::process::id()
        ));
        drop(fs::remove_dir_all(&directory));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn damaged() -> Value {
        json!([
            entry(1, 10),
            "not an entry",
            [{ "app": { "pid": 7, "launched_at": 9 }, "window_id": 2 }, { "x": "wide" }],
            entry(3, 30),
            entry(1, 99),
        ])
    }

    #[test]
    fn valid_entries_are_kept_and_the_rest_set_aside() {
        let bytes = serde_json::to_vec(&damaged()).unwrap();
        assert!(serde_json::from_slice::<ParkedWindows>(&bytes).is_err());
        let salvage = salvage(&bytes).unwrap();
        assert_eq!(
            salvage.kept,
            HashMap::from([(window(1), frame(10)), (window(3), frame(30))])
        );
        let damaged = damaged();
        let entries = damaged.as_array().unwrap();
        assert_eq!(
            salvage.quarantined,
            vec![entries[1].clone(), entries[2].clone(), entries[4].clone()]
        );
    }

    #[test]
    fn bytes_that_are_not_a_json_array_salvage_nothing() {
        for bytes in [&b"not json"[..], b"[[{\"app\":", b"{\"window\": 1}", b""] {
            assert_eq!(salvage(bytes), None, "{}", String::from_utf8_lossy(bytes));
        }
    }

    #[test]
    fn a_damaged_file_boots_with_its_valid_windows_and_quarantines_the_rest() {
        let directory = directory("quarantine");
        let path = directory.join("parked-windows.json");
        fs::write(&path, serde_json::to_vec(&damaged()).unwrap()).unwrap();

        let parked = load_parked_file(&path).unwrap();
        assert_eq!(
            parked,
            HashMap::from([(window(1), frame(10)), (window(3), frame(30))])
        );

        let quarantine = directory.join("parked-windows.corrupt.json");
        let mode = fs::metadata(&quarantine).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let body: Value = serde_json::from_slice(&fs::read(&quarantine).unwrap()).unwrap();
        assert_eq!(body["source"], "parked-windows.json");
        assert!(body["error"].as_str().unwrap().contains("invalid"));
        assert_eq!(body["entries"].as_array().unwrap().len(), 3);

        // The file now reads whole, so the next launch neither salvages nor quarantines again.
        let rewritten = serde_json::from_slice::<ParkedWindows>(&fs::read(&path).unwrap());
        assert_eq!(rewritten.unwrap().0, parked);
        assert_eq!(load_parked_file(&path).unwrap(), parked);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_earlier_quarantine_is_never_replaced() {
        let directory = directory("earlier");
        let path = directory.join("parked-windows.json");
        let earlier = directory.join("parked-windows.corrupt.json");
        fs::write(&earlier, b"earlier").unwrap();
        fs::write(&path, serde_json::to_vec(&damaged()).unwrap()).unwrap();

        load_parked_file(&path).unwrap();
        assert_eq!(fs::read(&earlier).unwrap(), b"earlier");
        let second = directory.join("parked-windows.corrupt.2.json");
        let body: Value = serde_json::from_slice(&fs::read(second).unwrap()).unwrap();
        assert_eq!(body["entries"].as_array().unwrap().len(), 3);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_unrecoverable_file_is_refused_and_left_untouched() {
        let directory = directory("refused");
        let path = directory.join("parked-windows.json");
        fs::write(&path, b"[[{\"app\": truncated").unwrap();
        let error = load_parked_file(&path).unwrap_err();
        assert!(error.contains("parked-window state is invalid"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), b"[[{\"app\": truncated");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_missing_or_whole_file_loads_as_before() {
        let directory = directory("whole");
        let path = directory.join("parked-windows.json");
        assert!(load_parked_file(&path).unwrap().is_empty());
        let parked = HashMap::from([(window(4), frame(40))]);
        fs::write(
            &path,
            serde_json::to_vec(&ParkedWindows(parked.clone())).unwrap(),
        )
        .unwrap();
        assert_eq!(load_parked_file(&path).unwrap(), parked);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }
}
