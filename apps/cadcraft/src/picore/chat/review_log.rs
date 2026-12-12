//! "Tôi đã kiểm" on this machine (PIH V06 ADR-V06-06): an AI result file of a project on this machine is checked and
//! approved by its user, and the record stays here, one JSON line per mark in `<config dir>\pi-review.jsonl`. Nothing
//! is sent anywhere; a project on UbotBuild is approved there by its roles, never by this log.
//!
//! A line names the bytes looked at: the file's id, name, size and SHA-256 as fetched and checked. The log is read
//! once, capped, and a line that does not parse is skipped, so a damaged log never stops the panel.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// The log's file name in the app's config folder.
pub const FILE: &str = "pi-review.jsonl";
/// The most of the log read back; older marks past this are not shown as checked.
const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

/// One "Tôi đã kiểm".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// The log in config folder `dir`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Appends `mark`, stamped now, as one line.
pub fn append(path: &Path, mark: &Mark) -> Result<(), String> {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or(0);
    let line = json!({"at": at, "id": mark.id, "name": mark.name, "size": mark.size, "sha256": mark.sha256});
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

/// The checked files in the log: file id → the SHA-256 marked. No log reads as none checked.
pub fn read(path: &Path) -> HashMap<String, String> {
    let mut bytes = Vec::new();
    let Ok(file) = std::fs::File::open(path) else { return HashMap::new() };
    if file.take(MAX_READ_BYTES).read_to_end(&mut bytes).is_err() {
        return HashMap::new();
    }
    // A cut inside a character spoils only its own line.
    String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|line| {
            let id = line.get("id")?.as_str()?.to_owned();
            let sha256 = line.get("sha256")?.as_str()?.to_owned();
            (!id.is_empty()).then_some((id, sha256))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_appended_and_read_back_past_a_damaged_line() {
        let dir = std::env::temp_dir().join(format!("ubotcad-review-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = path_in(&dir);
        assert!(read(&path).is_empty(), "no log yet");
        let mark = |id: &str| Mark { id: id.into(), name: "mat-bang.dwg".into(), size: 6, sha256: "ab".repeat(32) };
        append(&path, &mark("f1")).unwrap();
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{not json\n").unwrap();
        append(&path, &mark("f2")).unwrap();
        let checked = read(&path);
        assert_eq!(checked.len(), 2);
        assert_eq!(checked.get("f1"), Some(&"ab".repeat(32)));
        assert!(checked.contains_key("f2"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
