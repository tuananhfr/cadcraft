//! Live Draft v1's records on this computer, per drawing (its drawing key, which a saved file
//! keeps): the `idem` ledger (`ledger.json`, the last 1 000 keys or 7 days; written whole through a
//! temporary file) and, beside it, the append-only audit log (`audit.jsonl`, a SHA-256 hash chain).
//! They live under UbotCAD's settings folder: `%APPDATA%\UbotCAD\picore\drafts\<drawing key>\` on
//! Windows (`CADCRAFT_CONFIG_DIR` overrides it; `~/Library/Application Support/UbotCAD` on macOS,
//! `$XDG_CONFIG_HOME/ubotcad` elsewhere). Without a folder (tests) both stay in memory. A file that
//! cannot be read or written loses its records, never the request: the drawing's undo still holds.

use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use cadcraft_engine::live_draft::{AuditChain, AuditEntry, Ledger};
use serde_json::Value;

pub const LEDGER_FILE: &str = "ledger.json";
pub const AUDIT_FILE: &str = "audit.jsonl";
/// Drawings whose records stay loaded when they are kept on disk.
const LOADED: usize = 32;

/// Milliseconds since 1970, as the ledger and the audit log keep time.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// A drawing key as a folder name: drawing keys are 32 lowercase hex digits; anything else is
/// reduced to letters, digits and `-`.
fn folder_name(key: &str) -> String {
    let name: String = key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
    if name.is_empty() { "drawing".into() } else { name.to_ascii_lowercase() }
}

#[derive(Default)]
struct Records {
    ledger: Ledger,
    chain: AuditChain,
    /// The audit lines written, when there is no folder.
    lines: Vec<String>,
}

#[derive(Default)]
pub struct Book {
    root: Option<PathBuf>,
    drawings: HashMap<String, Records>,
    /// The loaded drawings, least recently used first.
    order: VecDeque<String>,
}

impl Book {
    pub fn new(root: Option<PathBuf>) -> Book {
        Book { root, ..Book::default() }
    }

    fn folder(&self, key: &str) -> Option<PathBuf> {
        self.root.as_ref().map(|root| root.join(folder_name(key)))
    }

    fn records(&mut self, key: &str) -> &mut Records {
        self.order.retain(|loaded| loaded != key);
        self.order.push_back(key.to_owned());
        if self.root.is_some() {
            while self.order.len() > LOADED {
                if let Some(old) = self.order.pop_front() {
                    self.drawings.remove(&old);
                }
            }
        }
        if !self.drawings.contains_key(key) {
            let folder = self.folder(key);
            let read = |name: &str| folder.as_ref().and_then(|folder| std::fs::read_to_string(folder.join(name)).ok());
            let ledger = read(LEDGER_FILE).map(|text| Ledger::from_json(&text)).unwrap_or_default();
            let last = read(AUDIT_FILE).and_then(|text| text.lines().rev().find(|line| !line.trim().is_empty()).map(str::to_owned));
            self.drawings.insert(key.to_owned(), Records { ledger, chain: AuditChain::after(last.as_deref()), lines: Vec::new() });
        }
        self.drawings.entry(key.to_owned()).or_default()
    }

    /// The reply recorded for `idem` in drawing `key`'s ledger.
    pub fn replay(&mut self, key: &str, idem: &str) -> Option<Value> {
        self.records(key).ledger.get(idem, now_ms()).cloned()
    }

    pub fn record(&mut self, key: &str, idem: &str, reply: Value) {
        let folder = self.folder(key);
        let records = self.records(key);
        records.ledger.record(idem, now_ms(), reply);
        let text = records.ledger.to_json();
        if let Some(folder) = folder
            && let Err(error) = write_atomic(&folder, LEDGER_FILE, &text)
        {
            log::warn!("pi-core: the draft ledger could not be kept: {error}");
        }
    }

    /// Appends `entry` to drawing `key`'s audit log.
    pub fn audit(&mut self, key: &str, mut entry: AuditEntry) {
        entry.ts = now_ms();
        let folder = self.folder(key);
        let records = self.records(key);
        let line = records.chain.line(&entry);
        match folder {
            Some(folder) => {
                if let Err(error) = append(&folder, AUDIT_FILE, &line) {
                    log::warn!("pi-core: the draft audit log could not be written: {error}");
                }
            }
            None => records.lines.push(line),
        }
    }

    /// The audit lines kept in memory for drawing `key` (no folder).
    #[cfg(test)]
    pub fn lines(&self, key: &str) -> Vec<String> {
        self.drawings.get(key).map(|records| records.lines.clone()).unwrap_or_default()
    }
}

fn write_atomic(folder: &Path, name: &str, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let temp = folder.join(format!("{name}.tmp"));
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, folder.join(name))
}

fn append(folder: &Path, name: &str, line: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(folder.join(name))?;
    file.write_all(format!("{line}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_engine::live_draft::chain_holds;
    use serde_json::json;

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn records_outlive_the_app_and_the_audit_chains_across_runs() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::new(Some(dir.path().to_path_buf()));
        book.record(KEY, "call_1", json!({"ok": true, "revision": 3}));
        book.audit(KEY, AuditEntry { kind: "command".into(), turn: "t1".into(), idem: Some("call_1".into()), ..AuditEntry::default() });
        assert_eq!(book.replay("fedcba9876543210fedcba9876543210", "call_1"), None, "another drawing has its own ledger");
        let mut again = Book::new(Some(dir.path().to_path_buf()));
        assert_eq!(again.replay(KEY, "call_1"), Some(json!({"ok": true, "revision": 3})), "the ledger outlives the app");
        again.audit(KEY, AuditEntry { kind: "draft.applied".into(), turn: "t1".into(), by: Some("app".into()), ..AuditEntry::default() });
        let text = std::fs::read_to_string(dir.path().join(KEY).join(AUDIT_FILE)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(chain_holds(&lines), "{text}");
        assert!(dir.path().join(KEY).join(LEDGER_FILE).is_file());
    }

    #[test]
    fn folder_names_are_tame() {
        assert_eq!(folder_name(KEY), KEY);
        assert_eq!(folder_name("..\\..\\x"), "x");
        assert_eq!(folder_name("tab-7"), "tab-7");
        assert_eq!(folder_name("/"), "drawing");
    }
}
