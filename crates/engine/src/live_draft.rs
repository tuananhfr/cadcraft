//! Live Draft v1 (UbotBuild Master V3 §25, ADR-V3-01; pi-core's
//! `2026-12-11-v3-command-contract-design.md` §2): the writes of a pi-core agent turn stay a draft
//! until a person applies or rejects them. This module holds the parts of it that need neither the
//! interface, the network nor a disk: the `preview_hash` and its canonical JSON, the report a
//! `draft` frame carries and its one-line Vietnamese summary, the `idem` ledger of recorded replies
//! and the audit log's hash chain. The turn itself is the app's AI turn ([`crate::ai_turn`]).

use std::collections::{HashMap, HashSet, VecDeque};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::ai_turn::ModelDiff;
use crate::hash::sha256_hex;

pub mod scope;

/// Ids of each kind a `draft` frame lists; the counts and the hash cover them all.
pub const MAX_IDS: usize = 200;
/// The `idem` ledger keeps the last this many keys…
pub const LEDGER_KEYS: usize = 1000;
/// …none older than this, in milliseconds (7 days).
pub const LEDGER_AGE_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Longest `turn`, `idem` or `base` taken, in characters: pi-core's are UUIDs, tool-call ids and numbers.
pub const MAX_KEY_CHARS: usize = 256;
/// Longest recorded reply the ledger keeps whole, in bytes of JSON; a longer one is kept as a note
/// that the call ran.
pub const MAX_RECORDED: usize = 8 * 1024;
/// Recorded replies a damaged or foreign ledger file may offer before the rest is ignored.
const MAX_LOADED: usize = LEDGER_KEYS * 2;

/// `s` as JSON writes it: `serde_json`'s escaping, which is `JSON.stringify`'s.
fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// The ids in UTF-8 byte order (Rust's `str` order), as a JSON array without whitespace.
fn json_list(ids: &[String]) -> String {
    let mut sorted: Vec<&String> = ids.iter().collect();
    sorted.sort_unstable();
    let items: Vec<String> = sorted.into_iter().map(|id| json_string(id)).collect();
    format!("[{}]", items.join(","))
}

/// The canonical JSON the `preview_hash` hashes: `{v: 1, model, base, revision, added, changed,
/// removed}` with its keys and id lists sorted by UTF-8 bytes and no whitespace.
pub fn canonical(model: &str, base: &str, revision: &str, added: &[String], changed: &[String], removed: &[String]) -> String {
    format!(
        "{{\"added\":{},\"base\":{},\"changed\":{},\"model\":{},\"removed\":{},\"revision\":{},\"v\":1}}",
        json_list(added),
        json_string(base),
        json_list(changed),
        json_string(model),
        json_list(removed),
        json_string(revision),
    )
}

/// SHA-256 hex of [`canonical`]: what a person saw, which a decision must name.
pub fn preview_hash(model: &str, base: &str, revision: &str, added: &[String], changed: &[String], removed: &[String]) -> String {
    sha256_hex(canonical(model, base, revision, added, changed, removed).as_bytes())
}

/// The one-line Vietnamese summary pi-core shows, e.g. "Thêm 12 đối tượng, sửa 3, xoá 1".
/// `settings`: the turn also changed what is not an object (layers, layouts, blocks, settings).
pub fn summary(added: usize, changed: usize, removed: usize, settings: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (verb, n) in [("thêm", added), ("sửa", changed), ("xoá", removed)] {
        if n == 0 {
            continue;
        }
        // The first count names what it counts; the others read on from it.
        if parts.is_empty() {
            parts.push(format!("{verb} {n} đối tượng"));
        } else {
            parts.push(format!("{verb} {n}"));
        }
    }
    if settings {
        parts.push("đổi thiết lập bản vẽ".into());
    }
    if parts.is_empty() {
        return "Không có thay đổi".into();
    }
    let line = parts.join(", ");
    let mut chars = line.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or(line)
}

/// One drawing's draft as it stands: what the `draft` frame and the window's bar show. Revisions are
/// the app's numbers in decimal, as pi-core keys them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The root chat's run (`req.draft.turn`).
    pub turn: String,
    /// The tab id pi-core knows the drawing by.
    pub model: String,
    /// The revision before the turn's first write.
    pub base_revision: String,
    /// The revision now.
    pub revision: String,
    /// Handles in hex, each list in UTF-8 byte order.
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    /// The turn changed more than model-space objects.
    pub settings: bool,
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort_unstable();
    ids
}

impl Report {
    /// The report of a turn whose net effect on model space is `diff`.
    pub fn new(turn: &str, model: &str, base_revision: &str, revision: &str, diff: &ModelDiff, settings: bool) -> Report {
        let hex = |handles: &[cadcraft_doc::Handle]| sorted(handles.iter().map(|h| h.hex()).collect());
        Report {
            turn: turn.to_owned(),
            model: model.to_owned(),
            base_revision: base_revision.to_owned(),
            revision: revision.to_owned(),
            added: hex(diff.added.as_slice()),
            changed: hex(diff.changed.as_slice()),
            removed: hex(diff.erased.as_slice()),
            settings,
        }
    }

    /// Nothing to decide: the drawing is as the turn found it.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty() && !self.settings
    }

    /// The changes the bar counts: the objects, or one for a change of settings alone.
    pub fn count(&self) -> usize {
        (self.added.len() + self.changed.len() + self.removed.len()).max(usize::from(self.settings))
    }

    pub fn preview_hash(&self) -> String {
        preview_hash(&self.model, &self.base_revision, &self.revision, &self.added, &self.changed, &self.removed)
    }

    pub fn summary(&self) -> String {
        summary(self.added.len(), self.changed.len(), self.removed.len(), self.settings)
    }

    /// Some id list is longer than a frame carries.
    pub fn truncated(&self) -> bool {
        [&self.added, &self.changed, &self.removed].iter().any(|ids| ids.len() > MAX_IDS)
    }

    /// The `draft` frame's fields but `t`: `{turn, model, empty: true}`, or the whole proposal.
    pub fn body(&self) -> Value {
        if self.is_empty() {
            return json!({"turn": self.turn, "model": self.model, "empty": true});
        }
        let first = |ids: &[String]| ids.iter().take(MAX_IDS).cloned().collect::<Vec<_>>();
        json!({
            "turn": self.turn,
            "model": self.model,
            "base_revision": self.base_revision,
            "revision": self.revision,
            "counts": {"added": self.added.len(), "changed": self.changed.len(), "removed": self.removed.len()},
            "ids": {"added": first(&self.added), "changed": first(&self.changed), "removed": first(&self.removed)},
            "truncated": self.truncated(),
            "preview_hash": self.preview_hash(),
            "summary": self.summary(),
        })
    }
}

/// `body` as the frame `t`.
pub fn frame(t: &str, body: Value) -> String {
    let mut frame = Map::new();
    frame.insert("t".into(), json!(t));
    if let Value::Object(fields) = body {
        frame.extend(fields);
    }
    Value::Object(frame).to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Apply,
    Reject,
}

impl Decision {
    pub fn parse(text: &str) -> Option<Decision> {
        match text {
            "apply" => Some(Decision::Apply),
            "reject" => Some(Decision::Reject),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Apply => "apply",
            Decision::Reject => "reject",
        }
    }
}

/// Who decided: the person in the window, or the person in pi-core's chat card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    App,
    Chat,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            By::App => "app",
            By::Chat => "chat",
        }
    }
}

/// Why a decision from the chat was not carried out (AI Draft v2): nothing changed and the draft
/// stays as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// Taking the AI's part back would also take back the person's own later edits of its objects.
    PersonEdited,
    /// A command is running on that tab, or the turn still draws.
    Busy,
    /// No draft of that turn (on that tab) waits.
    NoDraft,
}

impl Blocked {
    pub fn as_str(self) -> &'static str {
        match self {
            Blocked::PersonEdited => "person_edited",
            Blocked::Busy => "busy",
            Blocked::NoDraft => "no_draft",
        }
    }
}

/// What a partial apply kept of each kind (AI Draft v2 `applied`): the changes that reached the
/// drawing, what the dependency closure added included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

/// The optional fields of a `draft_decided` frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecidedExtra {
    /// The `id` of the `draft_decide` this answers.
    pub id: Option<String>,
    /// With `apply`: the part a person kept, when they applied only some of the changes.
    pub applied: Option<Applied>,
    /// With `blocked`.
    pub reason: Option<Blocked>,
    /// With `stale`: the draft as it is now.
    pub draft: Option<Value>,
}

/// The `draft_decided` frame. `decision`: `apply`, `reject`, `stale` or `blocked`.
pub fn decided_frame(turn: &str, decision: &str, preview_hash: &str, revision: &str, by: By, extra: DecidedExtra) -> String {
    let mut body = Map::new();
    for (key, value) in [("turn", turn), ("decision", decision), ("preview_hash", preview_hash), ("revision", revision), ("by", by.as_str())] {
        body.insert(key.into(), json!(value));
    }
    if let Some(id) = extra.id.filter(|id| !id.is_empty()) {
        body.insert("id".into(), json!(id));
    }
    if let Some(applied) = extra.applied {
        body.insert("applied".into(), json!({"added": applied.added, "changed": applied.changed, "removed": applied.removed}));
    }
    if let Some(reason) = extra.reason {
        body.insert("reason".into(), json!(reason.as_str()));
    }
    if let Some(draft) = extra.draft {
        body.insert("draft".into(), draft);
    }
    frame("draft_decided", Value::Object(body))
}

/// The `idem` ledger of one drawing: the reply each write with an idempotency key got, so a resend
/// is answered with it and runs nothing. The last [`LEDGER_KEYS`] keys, none older than
/// [`LEDGER_AGE_MS`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    /// idem -> (milliseconds since 1970 when recorded, the reply's fields but `t` and `id`).
    entries: HashMap<String, (u64, Value)>,
    /// The keys, oldest first.
    order: VecDeque<String>,
}

fn usable_key(key: &str) -> bool {
    !key.is_empty() && key.chars().count() <= MAX_KEY_CHARS
}

impl Ledger {
    /// A ledger as [`Ledger::to_json`] wrote it; anything unreadable is left out, so a damaged file
    /// loses its keys, never the app.
    pub fn from_json(text: &str) -> Ledger {
        let mut ledger = Ledger::default();
        let Ok(Value::Object(file)) = serde_json::from_str::<Value>(text) else { return ledger };
        let Some(Value::Array(entries)) = file.get("entries") else { return ledger };
        for entry in entries.iter().take(MAX_LOADED) {
            let idem = entry.get("idem").and_then(Value::as_str);
            let ts = entry.get("ts").and_then(Value::as_u64);
            let reply = entry.get("reply").filter(|reply| reply.is_object());
            if let (Some(idem), Some(ts), Some(reply)) = (idem, ts, reply)
                && usable_key(idem)
            {
                ledger.insert(idem, ts, reply.clone());
            }
        }
        let newest = ledger.entries.values().map(|(ts, _)| *ts).max().unwrap_or(0);
        ledger.trim(newest);
        ledger
    }

    pub fn to_json(&self) -> String {
        let entries: Vec<Value> =
            self.order.iter().filter_map(|idem| self.entries.get(idem).map(|(ts, reply)| json!({"idem": idem, "ts": ts, "reply": reply}))).collect();
        json!({"v": 1, "entries": entries}).to_string()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The reply recorded for `idem`, unless it is older than seven days at `now`.
    pub fn get(&self, idem: &str, now: u64) -> Option<&Value> {
        self.entries.get(idem).filter(|(ts, _)| now.saturating_sub(*ts) <= LEDGER_AGE_MS).map(|(_, reply)| reply)
    }

    /// Records `reply` for `idem` at `now`, dropping the oldest keys past the limits. A reply too
    /// long to keep is kept as a short note that the call ran.
    pub fn record(&mut self, idem: &str, now: u64, mut reply: Value) {
        if !usable_key(idem) || !reply.is_object() {
            return;
        }
        if reply.to_string().len() > MAX_RECORDED
            && let Value::Object(fields) = &mut reply
        {
            let note = "This call already ran; its reply was too long to keep. Inspect the drawing for its result.";
            fields.insert("result".into(), json!({"content": [{"type": "text", "text": note}]}));
            fields.remove("file");
        }
        self.insert(idem, now, reply);
        self.trim(now);
    }

    fn insert(&mut self, idem: &str, ts: u64, reply: Value) {
        if self.entries.insert(idem.to_owned(), (ts, reply)).is_some() {
            self.order.retain(|key| key != idem);
        }
        self.order.push_back(idem.to_owned());
    }

    fn trim(&mut self, now: u64) {
        let entries = &self.entries;
        let fresh = |idem: &String| entries.get(idem).is_some_and(|(ts, _)| now.saturating_sub(*ts) <= LEDGER_AGE_MS);
        let mut keep: VecDeque<String> = self.order.iter().filter(|idem| fresh(idem)).cloned().collect();
        while keep.len() > LEDGER_KEYS {
            keep.pop_front();
        }
        let kept: HashSet<&str> = keep.iter().map(String::as_str).collect();
        self.entries.retain(|idem, _| kept.contains(idem.as_str()));
        self.order = keep;
    }
}

/// One line of the audit log, before its `prev`: what happened, never a call's parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AuditEntry {
    /// Milliseconds since 1970.
    pub ts: u64,
    /// `command` (a write with a `draft`), `draft.proposed`, `draft.applied`, `draft.rejected`, `draft.stale`,
    /// `draft.blocked`.
    pub kind: String,
    pub turn: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// The audit log's hash chain: each line's `prev` is the SHA-256 hex of the line before it as
/// written (`""` for the first line).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditChain {
    prev: String,
}

impl AuditChain {
    /// The chain going on after `last`, the log's last line (none for a new log).
    pub fn after(last: Option<&str>) -> AuditChain {
        AuditChain { prev: last.map(|line| sha256_hex(line.trim_end_matches(['\r', '\n']).as_bytes())).unwrap_or_default() }
    }

    /// `entry` as its JSONL line (no newline), chained to the one before.
    pub fn line(&mut self, entry: &AuditEntry) -> String {
        let mut value = serde_json::to_value(entry).unwrap_or_else(|_| json!({}));
        if let Value::Object(fields) = &mut value {
            fields.insert("prev".into(), json!(self.prev));
        }
        let line = value.to_string();
        self.prev = sha256_hex(line.as_bytes());
        line
    }
}

/// Whether the lines of an audit log chain: each `prev` the hash of the line before it.
pub fn chain_holds(lines: &[&str]) -> bool {
    let mut prev = String::new();
    for line in lines {
        let Ok(value) = serde_json::from_str::<Value>(line) else { return false };
        if value.get("prev").and_then(Value::as_str) != Some(prev.as_str()) {
            return false;
        }
        prev = sha256_hex(line.as_bytes());
    }
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use cadcraft_doc::Handle;

    #[test]
    fn summary_reads_as_one_vietnamese_line() {
        assert_eq!(summary(12, 3, 1, false), "Thêm 12 đối tượng, sửa 3, xoá 1");
        assert_eq!(summary(0, 3, 0, false), "Sửa 3 đối tượng");
        assert_eq!(summary(0, 0, 2, true), "Xoá 2 đối tượng, đổi thiết lập bản vẽ");
        assert_eq!(summary(0, 0, 0, true), "Đổi thiết lập bản vẽ");
        assert_eq!(summary(0, 0, 0, false), "Không có thay đổi");
    }

    #[test]
    fn report_body_lists_at_most_200_ids_and_hashes_them_all() {
        let diff = ModelDiff { added: (1..=205).map(Handle).collect(), changed: vec![Handle(0x300)], erased: vec![] };
        let report = Report::new("t-1", "7", "10", "12", &diff, false);
        assert_eq!(report.added.first().map(String::as_str), Some("1"));
        assert!(report.added.windows(2).all(|w| w[0] < w[1]), "UTF-8 byte order, not handle order");
        let body = report.body();
        assert_eq!(body["counts"], json!({"added": 205, "changed": 1, "removed": 0}));
        assert_eq!(body["ids"]["added"].as_array().unwrap().len(), MAX_IDS);
        assert_eq!(body["truncated"], true);
        assert_eq!(body["preview_hash"], json!(preview_hash("7", "10", "12", &report.added, &report.changed, &[])));
        assert_eq!(body["summary"], "Thêm 205 đối tượng, sửa 1");
        assert_eq!((body["base_revision"].as_str(), body["revision"].as_str()), (Some("10"), Some("12")));
        let empty = Report::new("t-1", "7", "10", "10", &ModelDiff::default(), false);
        assert_eq!(empty.body(), json!({"turn": "t-1", "model": "7", "empty": true}));
        assert!(!Report { settings: true, ..empty }.is_empty(), "a change of settings alone is a draft");
    }

    #[test]
    fn frames_carry_their_type_and_body() {
        assert_eq!(
            serde_json::from_str::<Value>(&frame("draft", json!({"turn": "a", "model": "1", "empty": true}))).unwrap(),
            json!({"t": "draft", "turn": "a", "model": "1", "empty": true})
        );
        let stale = decided_frame("a", "stale", "h", "9", By::Chat, DecidedExtra { draft: Some(json!({"model": "1"})), ..DecidedExtra::default() });
        assert_eq!(
            serde_json::from_str::<Value>(&stale).unwrap(),
            json!({"t": "draft_decided", "turn": "a", "decision": "stale", "preview_hash": "h", "revision": "9", "by": "chat", "draft": {"model": "1"}})
        );
        assert!(!decided_frame("a", "apply", "h", "9", By::App, DecidedExtra::default()).contains("draft\":"), "no draft unless stale");
        let blocked = DecidedExtra { id: Some("d1".into()), reason: Some(Blocked::NoDraft), ..DecidedExtra::default() };
        assert_eq!(
            serde_json::from_str::<Value>(&decided_frame("a", "blocked", "h", "9", By::Chat, blocked)).unwrap(),
            json!({"t": "draft_decided", "turn": "a", "decision": "blocked", "preview_hash": "h", "revision": "9", "by": "chat", "id": "d1", "reason": "no_draft"})
        );
        let part = DecidedExtra { applied: Some(Applied { added: 2, changed: 0, removed: 1 }), ..DecidedExtra::default() };
        assert_eq!(
            serde_json::from_str::<Value>(&decided_frame("a", "apply", "h", "9", By::App, part)).unwrap()["applied"],
            json!({"added": 2, "changed": 0, "removed": 1})
        );
        assert!(
            !decided_frame("a", "apply", "h", "9", By::App, DecidedExtra { id: Some(String::new()), ..DecidedExtra::default() }).contains("\"id\"")
        );
    }

    #[test]
    fn ledger_replays_and_forgets_after_seven_days() {
        let mut ledger = Ledger::default();
        ledger.record("call_1", 1_000, json!({"ok": true, "revision": 5}));
        assert_eq!(ledger.get("call_1", 1_000 + LEDGER_AGE_MS), Some(&json!({"ok": true, "revision": 5})));
        assert_eq!(ledger.get("call_1", 1_001 + LEDGER_AGE_MS), None);
        ledger.record("call_2", 2_000 + LEDGER_AGE_MS, json!({"ok": true}));
        assert_eq!(ledger.len(), 1, "recording drops what is past seven days");
        assert_eq!(Ledger::from_json(&ledger.to_json()), ledger);
        ledger.record("", 0, json!({}));
        ledger.record("x", 0, json!("not an object"));
        assert_eq!(ledger.len(), 1);
    }

    #[test]
    fn ledger_keeps_the_last_1000_keys_and_shortens_long_replies() {
        let mut ledger = Ledger::default();
        for i in 0..1005u64 {
            ledger.record(&format!("k{i}"), i, json!({"ok": true}));
        }
        assert_eq!(ledger.len(), LEDGER_KEYS);
        assert!(ledger.get("k4", 2000).is_none() && ledger.get("k5", 2000).is_some());
        ledger.record("big", 2000, json!({"ok": true, "result": {"content": [{"type": "text", "text": "x".repeat(MAX_RECORDED)}]}, "file": {}}));
        let kept = ledger.get("big", 2000).unwrap();
        assert!(kept.to_string().len() < MAX_RECORDED && kept.get("file").is_none() && kept["ok"] == true);
        assert_eq!(Ledger::from_json("not json"), Ledger::default());
        assert_eq!(Ledger::from_json(r#"{"entries":[{"idem":"a","ts":"x","reply":{}},{"idem":"b","ts":1,"reply":{}}]}"#).len(), 1);
    }

    #[test]
    fn audit_lines_chain() {
        let mut chain = AuditChain::default();
        let first = chain.line(&AuditEntry { ts: 1, kind: "command".into(), turn: "t".into(), idem: Some("i".into()), ..AuditEntry::default() });
        let second =
            chain.line(&AuditEntry { ts: 2, kind: "draft.applied".into(), turn: "t".into(), by: Some("app".into()), ..AuditEntry::default() });
        assert_eq!(serde_json::from_str::<Value>(&first).unwrap()["prev"], "");
        assert_eq!(serde_json::from_str::<Value>(&second).unwrap()["prev"], json!(sha256_hex(first.as_bytes())));
        assert!(chain_holds(&[&first, &second]));
        assert!(!chain_holds(&[&second, &first]), "out of order breaks the chain");
        let mut resumed = AuditChain::after(Some(&format!("{second}\r\n")));
        let third = resumed.line(&AuditEntry { kind: "draft.rejected".into(), ..AuditEntry::default() });
        assert!(chain_holds(&[&first, &second, &third]), "a log goes on after a restart");
        let tampered = first.replace("command", "commanx");
        assert!(!chain_holds(&[&tampered, &second]));
    }
}
