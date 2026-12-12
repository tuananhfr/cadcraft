//! Frames of the pi-core device protocol (`picore: 1` to `picore: 6`): one JSON object per
//! WebSocket text frame. Protocol 2 adds the tab in view (`state.view`), a target tab per request
//! (`req.drawing`), the tab a request ran on (`res.drawing`) and the `list_drawings` tool.
//! Protocol 3 adds `turn_end` (an agent turn ended) and tabs opened in the background
//! (`req.background`). Protocol 4 names the window (`hello.window`), says whether it has the focus
//! (`state.active`), and which drawing is in view and what AI drew in it (`view.drawing`, `view.ai`),
//! the chat a request's turn belongs to (`req.turn`), what the user approved for a request
//! (`req.confirm`), how a turn ended (`turn_end.status`), and the user's discard of an AI turn
//! (`discarded`). Protocol 5 names the drawing a request must run in by its key (`req.drawingKey`),
//! the independent check a request belongs to (`req.check`), and whether a request edited the
//! drawing (`res.edited`). Protocol 6 has an edit run only while its drawing is at the revision the
//! session last saw (`req.expectedRevision`, else `revision_conflict`), and says the drawing's
//! revision after each request (`res.revision`).
//!
//! Whatever the protocol, the hello says `files: 1` (PIH V06 B2c): pi-core may then send `open` a signed link to
//! download (`{name, url, size, sha256}`) instead of the bytes, and the app may answer a large `save` with the id of a
//! tus upload it finished (`file: {name, upload}`) unless the request says `inline: true`.
//!
//! At any protocol the hello says `receipts: 1`: the app answers `receipt` frames, what became of
//! an earlier request (HT-§03.7). A pi-core that predates them ignores the field.
//!
//! Live Draft v1 (UbotBuild Master V3 §25, ADR-V3-01), protocol 4 and later: the hello says
//! `draft: 1`; a request may carry `draft {turn, idem, base?}` (`turn`: the root chat's run, unlike
//! `req.turn`, the root chat itself), refused `draft_pending` or `stale_revision`, or answered from
//! the drawing's ledger with `replayed: true`; `turn_end` may say `draft: 1`, answered with a `draft`
//! frame per drawing the turn changed; `draft_decide` asks to decide one, answered `draft_decided`.

use cadcraft_engine::live_draft::Decision;
use cadcraft_ui_egui::AiDiscard;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::receipts::Outcome;

pub const PROTOCOL_1: u32 = 1;
pub const PROTOCOL_2: u32 = 2;
pub const PROTOCOL_3: u32 = 3;
pub const PROTOCOL_4: u32 = 4;
pub const PROTOCOL_5: u32 = 5;
pub const PROTOCOL_6: u32 = 6;
pub const PROTOCOL_LATEST: u32 = PROTOCOL_6;
/// The hello's `receipts`: this app answers `receipt` frames from its ledger.
pub const RECEIPTS: u32 = 1;
/// The hello's `draft` (protocol 4 and later): this window holds an agent turn's writes as a draft.
pub const LIVE_DRAFT: u32 = 1;

/// Exact model-facing texts of the pi-core contract.
pub const TIMEOUT_MESSAGE: &str = "The command took longer than 60 s; it may or may not have been applied. Inspect the drawing first.";
pub const NO_DRAWING_MESSAGE: &str = "No drawing is open. Call cad_new or cad_open first.";
pub const BUSY_MESSAGE: &str = "The user is in the middle of a command in UbotCAD; try again in a moment.";
pub const TOO_MANY_MESSAGE: &str = "UbotCAD has too many pi-core requests waiting; try again in a moment.";
pub const BACKGROUND_PROMPT_MESSAGE: &str =
    "The command stopped at a prompt on a drawing the user is not looking at, so it was cancelled. Send the whole command in one cad_command.";
pub const DRAWING_CLOSED_MESSAGE: &str = "No open tab of this window holds this chat's drawing.";
pub const AMBIGUOUS_DRAWING_MESSAGE: &str = "Several open tabs of this window hold this chat's drawing.";
pub const CHECK_READS_ONLY_MESSAGE: &str = "A check only reads the drawing.";
pub const DUPLICATE_MESSAGE: &str = "This request id was already received; it is not run again.";

/// Protocol 6: the refusal of an edit whose drawing moved past the revision the session last saw.
pub fn revision_conflict_message(expected: u64, now: u64) -> String {
    format!("The drawing changed since revision {expected} (now {now}), so the edit was not applied. Read the drawing again before editing.")
}

/// Live Draft v1: an earlier turn's draft of the drawing waits on the user.
pub fn draft_pending_message(now: u64) -> String {
    format!(
        "An earlier AI draft in this drawing is waiting for the user to apply or reject it in UbotCAD; no change was made (revision {now}). Ask the user to decide it first."
    )
}

/// Live Draft v1: something other than this turn changed the drawing since `base`.
pub fn stale_revision_message(base: &str, now: u64) -> String {
    format!("The drawing changed outside this turn since revision {base} (now {now}), so no change was made. Read the drawing again before editing.")
}

/// The tab the user is looking at: its `DocState::uid` in decimal and its title; from protocol 4
/// also its drawing and what AI drew in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing: Option<DrawingRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<AiSummary>,
}

impl View {
    /// The view as protocols 2 and 3 know it.
    pub fn without_drawing(&self) -> View {
        View { id: self.id.clone(), title: self.title.clone(), drawing: None, ai: None }
    }
}

/// The drawing in a tab: its key, whether the key is in its file yet, and its file's path hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DrawingRef {
    pub key: String,
    pub saved: bool,
    #[serde(rename = "pathHash", skip_serializing_if = "Option::is_none")]
    pub path_hash: Option<String>,
}

/// How many objects AI drew in a drawing, and its region names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AiSummary {
    pub objects: usize,
    pub regions: Vec<String>,
}

/// The `error` of a refused request; pi-core maps each to an HTTP-like status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NoDrawing,
    OtherTab,
    Busy,
    Timeout,
    BadRequest,
    Internal,
    /// Protocol 5: no open tab holds the request's `drawingKey`.
    DrawingClosed,
    /// Protocol 5: several open tabs hold the request's `drawingKey`, none of them the one it names.
    AmbiguousDrawing,
    /// Protocol 6: the drawing is no longer at the request's `expectedRevision`.
    RevisionConflict,
    /// Live Draft v1: an earlier turn's draft of the drawing waits on the user; no write runs.
    DraftPending,
    /// Live Draft v1: the drawing is no longer at the request's `draft.base`.
    StaleRevision,
}

/// A `save`'s file: its bytes in base64 (`data`), or from a `files: 1` app the id of the tus upload that holds them
/// (`upload`, then `data` is empty and not sent).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SavedFile {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload: Option<String>,
}

impl SavedFile {
    pub fn inline(name: String, data: String) -> Self {
        SavedFile { name, data, upload: None }
    }

    pub fn uploaded(name: String, upload: String) -> Self {
        SavedFile { name, data: String::new(), upload: Some(upload) }
    }
}

/// What the app answers to one `req`.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// An MCP `tools/call` result (`{content, isError?}`), with the file of a `save`.
    Done {
        result: Value,
        file: Option<SavedFile>,
    },
    Refused {
        error: ErrorCode,
        message: String,
    },
}

impl Reply {
    pub fn refused(error: ErrorCode, message: impl Into<String>) -> Self {
        Reply::Refused { error, message: message.into() }
    }
}

#[derive(Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum AppFrame<'a> {
    Hello {
        protocol: u32,
        app: &'a str,
        #[serde(rename = "canEdit")]
        can_edit: bool,
        name: &'a str,
        /// Protocol 4 only.
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<&'a str>,
        receipts: u32,
        /// Protocol 4 only: Live Draft v1.
        #[serde(skip_serializing_if = "Option::is_none")]
        draft: Option<u32>,
        /// Always 1: `open` by link and `save` by upload (PIH V06 B2c).
        files: u8,
    },
    State {
        #[serde(rename = "canEdit")]
        can_edit: bool,
        /// Protocol 4 only.
        #[serde(skip_serializing_if = "Option::is_none")]
        active: Option<bool>,
        /// Absent in protocol 1, `null` in protocol 2 when no drawing is open.
        #[serde(skip_serializing_if = "Option::is_none")]
        view: Option<Option<&'a View>>,
    },
    Res {
        id: &'a str,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        file: Option<&'a SavedFile>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ErrorCode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        drawing: Option<&'a str>,
        /// Protocol 5 only.
        #[serde(skip_serializing_if = "Option::is_none")]
        edited: Option<bool>,
        /// Protocol 6 only.
        #[serde(skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
    },
    /// Protocol 4 only.
    Discarded { session: &'a str, drawing: &'a str, objects: usize, partial: bool },
    /// A request's file transfer is running (PIH V06 B2c): pi-core waits for it longer.
    Progress { id: &'a str, bytes: u64, total: u64 },
    #[serde(rename = "receipt_res")]
    ReceiptRes {
        id: &'a str,
        of: &'a str,
        outcome: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        edited: Option<bool>,
    },
}

fn encode(frame: &AppFrame) -> String {
    serde_json::to_string(frame).unwrap_or_default()
}

/// `window` and `draft` go out only from protocol 4: an older pi-core refuses fields it does not know. `receipts: 1` and
/// `files: 1` go out on every protocol, also after a fallback, as pi-core reads them beside any protocol.
pub fn hello(protocol: u32, app: &str, can_edit: bool, name: &str, window: Option<&str>) -> String {
    let v4 = protocol >= PROTOCOL_4;
    encode(&AppFrame::Hello {
        protocol,
        app,
        can_edit,
        name,
        window: window.filter(|_| v4),
        receipts: RECEIPTS,
        draft: v4.then_some(LIVE_DRAFT),
        files: 1,
    })
}

/// The answer to the `receipt` frame `id`: what became of the request `of`.
pub fn receipt_res(id: &str, of: &str, outcome: Outcome) -> String {
    let edited = match outcome {
        Outcome::Applied { edited } => edited,
        _ => None,
    };
    encode(&AppFrame::ReceiptRes { id, of, outcome: outcome.tag(), edited })
}

pub fn state(protocol: u32, can_edit: bool, active: bool, view: Option<&View>) -> String {
    if protocol >= PROTOCOL_4 {
        return encode(&AppFrame::State { can_edit, active: Some(active), view: Some(view) });
    }
    let view = view.map(View::without_drawing);
    encode(&AppFrame::State { can_edit, active: None, view: (protocol >= PROTOCOL_2).then_some(view.as_ref()) })
}

/// `drawing` is the tab the request ran on; only an `ok` reply carries it. `edited` (protocol 5):
/// whether the request changed the drawing. `revision` (protocol 6): the drawing's revision after
/// the request, or now on a `revision_conflict`.
pub fn res(id: &str, reply: &Reply, drawing: Option<&str>, edited: Option<bool>, revision: Option<u64>) -> String {
    encode(&match reply {
        Reply::Done { result, file } => {
            AppFrame::Res { id, ok: true, result: Some(result), file: file.as_ref(), error: None, message: None, drawing, edited, revision }
        }
        Reply::Refused { error, message } => {
            AppFrame::Res { id, ok: false, result: None, file: None, error: Some(*error), message: Some(message), drawing: None, edited, revision }
        }
    })
}

/// A `res`'s fields but `t` and `id`, as the drawing's ledger records the reply of a draft write.
pub fn recorded(reply: &Reply, drawing: Option<&str>, edited: Option<bool>, revision: Option<u64>) -> Value {
    let mut fields: Value = serde_json::from_str(&res("", reply, drawing, edited, revision)).unwrap_or_default();
    if let Value::Object(map) = &mut fields {
        map.remove("t");
        map.remove("id");
    }
    fields
}

/// The reply `recorded` for an `idem` sent again, answered with this request's `id`: nothing ran.
pub fn replayed(id: &str, recorded: &Value) -> String {
    let mut frame = serde_json::Map::new();
    frame.insert("t".into(), Value::from("res"));
    frame.insert("id".into(), Value::from(id));
    if let Value::Object(fields) = recorded {
        for (key, value) in fields {
            if key != "t" && key != "id" && key != "replayed" {
                frame.insert(key.clone(), value.clone());
            }
        }
    }
    frame.insert("replayed".into(), Value::Bool(true));
    Value::Object(frame).to_string()
}

/// `bytes` of `total` of request `id`'s download or upload are done.
pub fn progress(id: &str, bytes: u64, total: u64) -> String {
    encode(&AppFrame::Progress { id, bytes, total })
}

pub fn discarded(d: &AiDiscard) -> String {
    encode(&AppFrame::Discarded { session: &d.session, drawing: &d.drawing, objects: d.objects, partial: d.partial })
}

/// How a protocol-4 `turn_end` says the run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnStatus {
    Completed,
    Aborted,
    Error,
}

/// Characters a `req.turn` may have, as a chat session id from pi-core.
const TURN_CHARS: usize = 128;
/// Characters a `req.check` may have.
const CHECK_CHARS: usize = 128;

/// Live Draft v1: a request's `draft`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftTag {
    /// The root chat's current run: the draft's name.
    pub turn: String,
    /// The tool call's idempotency key: a resend reuses it.
    pub idem: String,
    /// The drawing revision pi-core last saw in this turn, in decimal; absent before its first reply.
    pub base: Option<String>,
}

const DRAFT_MESSAGE: &str = "`draft` must be {turn, idem, base?}: strings of 1 to 256 characters (base: a revision).";

/// `req.draft`: none when absent or null; an error when it is there and unusable.
fn parse_draft(value: Option<&Value>) -> Result<Option<DraftTag>, ()> {
    let draft = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(draft)) => draft,
        Some(_) => return Err(()),
    };
    let key = |name: &str| match draft.get(name) {
        Some(Value::String(text)) if cadcraft_engine::live_draft::MAX_KEY_CHARS >= text.chars().count() && !text.is_empty() => Ok(text.clone()),
        _ => Err(()),
    };
    let base = match draft.get("base") {
        None | Some(Value::Null) => None,
        Some(Value::String(base)) if base.chars().count() <= cadcraft_engine::live_draft::MAX_KEY_CHARS => Some(base.clone()),
        Some(Value::Number(base)) => Some(base.as_u64().ok_or(())?.to_string()),
        Some(_) => return Err(()),
    };
    Ok(Some(DraftTag { turn: key("turn")?, idem: key("idem")?, base }))
}

/// A `req` from pi-core.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: String,
    pub session: String,
    pub tool: String,
    pub arguments: Value,
    /// Protocol 2: the target tab's id; absent means the active tab.
    pub drawing: Option<String>,
    /// Protocol 3, `new_drawing` and `open`: the new tab does not become the active tab.
    pub background: bool,
    /// Protocol 4: the chat the user talks to, whose turn this request is part of (a delegate's
    /// parent); absent means `session`'s own.
    pub turn: Option<String>,
    /// Protocol 4: actions the user approved for this request, e.g. "erase".
    pub confirm: Vec<String>,
    /// Protocol 5: the key of the drawing the request must run in.
    pub drawing_key: Option<String>,
    /// Protocol 5: the independent check this request belongs to.
    pub check: Option<String>,
    /// Protocol 6: an edit runs only while its drawing is at this revision.
    pub expected_revision: Option<u64>,
    /// Live Draft v1 (protocol 4 and later): the turn's draft this request belongs to (boxed: most
    /// requests have none).
    pub draft: Option<Box<DraftTag>>,
    /// `save`: answer with the bytes in the reply, never with an upload (PIH V06 B2c).
    pub inline: bool,
}

/// What a server frame asks for.
#[derive(Debug, PartialEq)]
pub enum ServerFrame {
    Request(Request),
    /// A `req` whose id can be answered but whose fields cannot be used.
    BadRequest {
        id: String,
        message: String,
    },
    /// pi-core ends the link: the device was removed, or another window connected with the same token.
    Bye {
        replaced: bool,
    },
    /// Protocol 3: a run of the chat session `session` ended; from protocol 4 with its status, and
    /// with `draft` when the turn's drafts are to be proposed (Live Draft v1).
    TurnEnd {
        session: String,
        status: Option<TurnStatus>,
        draft: bool,
    },
    /// Live Draft v1: decide the draft of `turn` whose preview is `preview_hash` (pi-core's chat card).
    /// AI Draft v2: `model`, the tab id of the draft, when pi-core names it.
    DraftDecide {
        id: String,
        turn: String,
        model: Option<String>,
        decision: Decision,
        preview_hash: String,
    },
    /// pi-core asks what became of the request `of`; answered with `receipt_res` and the same `id`.
    Receipt {
        id: String,
        of: String,
    },
    /// Not JSON, an unknown `t`, or a `req` without an id: nothing to answer.
    Ignored,
}

pub fn parse(text: &str) -> ServerFrame {
    let Ok(Value::Object(frame)) = serde_json::from_str::<Value>(text) else { return ServerFrame::Ignored };
    match frame.get("t").and_then(Value::as_str) {
        Some("bye") => ServerFrame::Bye { replaced: frame.get("reason").and_then(Value::as_str) == Some("replaced") },
        Some("turn_end") => match frame.get("session").and_then(Value::as_str) {
            // A status this app does not know still ends the turn.
            Some(session) => ServerFrame::TurnEnd {
                session: session.to_owned(),
                status: frame.get("status").and_then(|status| TurnStatus::deserialize(status).ok()),
                draft: frame.get("draft").and_then(Value::as_u64) == Some(u64::from(LIVE_DRAFT)),
            },
            None => ServerFrame::Ignored,
        },
        Some("draft_decide") => {
            let text = |key: &str| {
                frame
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty() && text.chars().count() <= cadcraft_engine::live_draft::MAX_KEY_CHARS)
                    .map(str::to_owned)
            };
            let decision = frame.get("decision").and_then(Value::as_str).and_then(Decision::parse);
            let hash = text("preview_hash").filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            // A `model` that is no tab id names no draft: it is kept, so the answer is `no_draft`.
            let model = match frame.get("model") {
                None | Some(Value::Null) => None,
                Some(_) => Some(text("model").unwrap_or_default()),
            };
            match (text("turn"), decision, hash) {
                (Some(turn), Some(decision), Some(preview_hash)) => {
                    ServerFrame::DraftDecide { id: text("id").unwrap_or_default(), turn, model, decision, preview_hash }
                }
                _ => ServerFrame::Ignored,
            }
        }
        Some("receipt") => {
            let text = |key: &str| frame.get(key).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned);
            match (text("id"), text("of")) {
                (Some(id), Some(of)) => ServerFrame::Receipt { id, of },
                _ => ServerFrame::Ignored,
            }
        }
        Some("req") => {
            let Some(id) = frame.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_owned) else {
                return ServerFrame::Ignored;
            };
            let text = |key: &str| frame.get(key).and_then(Value::as_str).map(str::to_owned);
            let (Some(session), Some(tool)) = (text("session"), text("tool")) else {
                return ServerFrame::BadRequest { id, message: "A request needs `session` and `tool`.".into() };
            };
            let arguments = match frame.get("arguments") {
                None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
                Some(arguments @ Value::Object(_)) => arguments.clone(),
                Some(_) => return ServerFrame::BadRequest { id, message: "`arguments` must be an object.".into() },
            };
            let drawing = match frame.get("drawing") {
                None | Some(Value::Null) => None,
                Some(Value::String(drawing)) => Some(drawing.clone()),
                Some(_) => return ServerFrame::BadRequest { id, message: "`drawing` must be a string.".into() },
            };
            let background = match frame.get("background") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(background)) => *background,
                Some(_) => return ServerFrame::BadRequest { id, message: "`background` must be true or false.".into() },
            };
            let inline = match frame.get("inline") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(inline)) => *inline,
                Some(_) => return ServerFrame::BadRequest { id, message: "`inline` must be true or false.".into() },
            };
            let turn = match frame.get("turn") {
                None | Some(Value::Null) => None,
                Some(Value::String(turn)) if turn.chars().count() <= TURN_CHARS => Some(turn.clone()),
                Some(_) => return ServerFrame::BadRequest { id, message: "`turn` must be a string of at most 128 characters.".into() },
            };
            // Unknown approvals are kept but grant nothing, so a newer pi-core's are not refused.
            let confirm = match frame.get("confirm") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) if items.iter().all(Value::is_string) => {
                    items.iter().filter_map(Value::as_str).map(str::to_owned).collect()
                }
                Some(_) => return ServerFrame::BadRequest { id, message: "confirm must be a list of strings".into() },
            };
            // Parsed whatever the protocol; the runner ignores both below protocol 5.
            let drawing_key = match frame.get("drawingKey") {
                None | Some(Value::Null) => None,
                Some(Value::String(key)) if cadcraft_engine::doc::valid_agent_key(key) => Some(key.clone()),
                Some(_) => return ServerFrame::BadRequest { id, message: "`drawingKey` must be 32 lowercase hex digits.".into() },
            };
            let check = match frame.get("check") {
                None | Some(Value::Null) => None,
                Some(Value::String(check)) if (1..=CHECK_CHARS).contains(&check.chars().count()) => Some(check.clone()),
                Some(_) => return ServerFrame::BadRequest { id, message: "`check` must be a string of 1 to 128 characters.".into() },
            };
            // Parsed whatever the protocol; the runner ignores it below protocol 6.
            let expected_revision = match frame.get("expectedRevision") {
                None | Some(Value::Null) => None,
                Some(Value::Number(number)) if number.as_u64().is_some() => number.as_u64(),
                Some(_) => return ServerFrame::BadRequest { id, message: "`expectedRevision` must be a non-negative integer.".into() },
            };
            // Parsed whatever the protocol; the runner ignores it below protocol 4 and on a check.
            let Ok(draft) = parse_draft(frame.get("draft")) else { return ServerFrame::BadRequest { id, message: DRAFT_MESSAGE.into() } };
            ServerFrame::Request(Request {
                id,
                session,
                tool,
                arguments,
                drawing,
                background,
                turn,
                confirm,
                drawing_key,
                check,
                expected_revision,
                draft: draft.map(Box::new),
                inline,
            })
        }
        _ => ServerFrame::Ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn value(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn frames_match_the_contract() {
        assert_eq!(
            value(&hello(1, "0.10.8", true, "PC-1", None)),
            json!({"t": "hello", "protocol": 1, "app": "0.10.8", "canEdit": true, "name": "PC-1", "receipts": 1, "files": 1})
        );
        assert_eq!(value(&state(1, false, false, None)), json!({"t": "state", "canEdit": false}));
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(value(&res("a", &done, None, None, None)), json!({"t": "res", "id": "a", "ok": true, "result": {"content": []}}));
        let saved = Reply::Done { result: json!({"content": []}), file: Some(SavedFile::inline("a.pdf".into(), "QQ==".into())) };
        assert_eq!(value(&res("b", &saved, None, None, None))["file"], json!({"name": "a.pdf", "data": "QQ=="}));
        let uploaded = Reply::Done { result: json!({"content": []}), file: Some(SavedFile::uploaded("a.dwg".into(), UPLOAD.into())) };
        assert_eq!(value(&res("b", &uploaded, None, None, None))["file"], json!({"name": "a.dwg", "upload": UPLOAD}), "no data beside the upload");
        let refused = Reply::refused(ErrorCode::OtherTab, "m");
        assert_eq!(value(&res("c", &refused, None, None, None)), json!({"t": "res", "id": "c", "ok": false, "error": "other_tab", "message": "m"}));
        assert_eq!(value(&res("d", &Reply::refused(ErrorCode::NoDrawing, ""), None, None, None))["error"], "no_drawing");
        assert_eq!(value(&res("e", &Reply::refused(ErrorCode::BadRequest, ""), None, None, None))["error"], "bad_request");
    }

    fn plain_view(id: &str, title: &str) -> View {
        View { id: id.into(), title: title.into(), drawing: None, ai: None }
    }

    #[test]
    fn hello_says_the_latest_protocol() {
        assert_eq!(PROTOCOL_LATEST, 6);
        let hello = value(&hello(PROTOCOL_3, "0.10.21", false, "PC", None));
        assert_eq!(hello, json!({"t": "hello", "protocol": 3, "app": "0.10.21", "canEdit": false, "name": "PC", "receipts": 1, "files": 1}));
        let view = plain_view("7", "A");
        assert_eq!(value(&state(3, true, false, Some(&view)))["view"], json!({"id": "7", "title": "A"}), "protocol 3 keeps the view");
    }

    const WINDOW: &str = "ab12cd34ef56ab12cd34ef56ab12cd34";
    const UPLOAD: &str = "0b5f2c3e-8d7a-4c11-9f00-1234567890ab";

    #[test]
    fn progress_frame_is_exact() {
        assert_eq!(progress("r-1", 5, 9), r#"{"t":"progress","id":"r-1","bytes":5,"total":9}"#);
    }

    #[test]
    fn hello_carries_files_and_receipts_on_every_protocol() {
        for protocol in PROTOCOL_1..=PROTOCOL_LATEST {
            let hello = value(&hello(protocol, "0.10.60", true, "PC", Some(WINDOW)));
            assert_eq!((&hello["files"], &hello["receipts"]), (&json!(1), &json!(1)), "protocol {protocol}");
        }
    }

    #[test]
    fn req_reads_inline() {
        let inline = |text: String| match parse(&text) {
            ServerFrame::Request(request) => Some(request.inline),
            _ => None,
        };
        assert_eq!(inline(format!(r#"{REQ},"inline":true}}"#)), Some(true));
        assert_eq!(inline(format!(r#"{REQ},"inline":null}}"#)), Some(false));
        assert_eq!(inline(format!("{REQ}}}")), Some(false));
        assert_eq!(inline(format!(r#"{REQ},"inline":"yes"}}"#)), None, "not a flag: a bad request");
    }
    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const PATH: &str = "fedcba9876543210fedcba9876543210";

    #[test]
    fn hello_says_protocol_4_with_the_window() {
        assert_eq!(
            value(&hello(4, "0.10.31", true, "PC", Some(WINDOW))),
            json!({"t": "hello", "protocol": 4, "app": "0.10.31", "canEdit": true, "name": "PC", "window": WINDOW, "receipts": 1, "draft": 1, "files": 1})
        );
        assert_eq!(
            value(&hello(3, "0.10.31", true, "PC", Some(WINDOW))),
            json!({"t": "hello", "protocol": 3, "app": "0.10.31", "canEdit": true, "name": "PC", "receipts": 1, "files": 1}),
            "protocol 3 has no window"
        );
    }

    #[test]
    fn state_4_carries_drawing_ai_and_active() {
        let full = View {
            id: "7".into(),
            title: "Nhà A.dwg".into(),
            drawing: Some(DrawingRef { key: KEY.into(), saved: true, path_hash: Some(PATH.into()) }),
            ai: Some(AiSummary { objects: 142, regions: vec!["T1".into(), "T2".into()] }),
        };
        assert_eq!(
            value(&state(4, true, true, Some(&full))),
            json!({"t": "state", "canEdit": true, "active": true,
                   "view": {"id": "7", "title": "Nhà A.dwg",
                            "drawing": {"key": KEY, "saved": true, "pathHash": PATH},
                            "ai": {"objects": 142, "regions": ["T1", "T2"]}}})
        );
        let bare = View { ai: None, drawing: Some(DrawingRef { key: KEY.into(), saved: false, path_hash: None }), ..full.clone() };
        assert_eq!(
            value(&state(4, false, false, Some(&bare))),
            json!({"t": "state", "canEdit": false, "active": false,
                   "view": {"id": "7", "title": "Nhà A.dwg", "drawing": {"key": KEY, "saved": false}}})
        );
        assert_eq!(value(&state(4, true, false, None)), json!({"t": "state", "canEdit": true, "active": false, "view": null}));
        assert_eq!(value(&state(3, true, true, Some(&full))), json!({"t": "state", "canEdit": true, "view": {"id": "7", "title": "Nhà A.dwg"}}));
    }

    #[test]
    fn turn_end_names_its_session() {
        assert_eq!(parse(r#"{"t":"turn_end","session":"s1"}"#), ServerFrame::TurnEnd { session: "s1".into(), status: None, draft: false });
        for junk in [r#"{"t":"turn_end"}"#, r#"{"t":"turn_end","session":1}"#] {
            assert_eq!(parse(junk), ServerFrame::Ignored, "{junk}");
        }
    }

    #[test]
    fn req_reads_turn() {
        let turn = |text: &str| match parse(text) {
            ServerFrame::Request(request) => request.turn,
            other => panic!("not a request: {other:?}"),
        };
        assert_eq!(turn(r#"{"t":"req","id":"1","session":"s","tool":"t","turn":"root-1"}"#).as_deref(), Some("root-1"));
        assert_eq!(turn(r#"{"t":"req","id":"1","session":"s","tool":"t"}"#), None);
    }

    const REQ: &str = r#"{"t":"req","id":"1","session":"s","tool":"execute","arguments":{}"#;

    #[test]
    fn req_with_confirm_parses() {
        let ServerFrame::Request(request) = parse(&format!(r#"{REQ},"confirm":["erase"]}}"#)) else { panic!("not a request") };
        assert_eq!(request.confirm, vec!["erase"]);
    }

    #[test]
    fn req_without_confirm_has_none() {
        let ServerFrame::Request(request) = parse(&format!("{REQ}}}")) else { panic!("not a request") };
        assert!(request.confirm.is_empty());
    }

    #[test]
    fn bad_confirm_is_a_bad_request() {
        assert_eq!(
            parse(&format!(r#"{REQ},"confirm":"erase"}}"#)),
            ServerFrame::BadRequest { id: "1".into(), message: "confirm must be a list of strings".into() }
        );
    }

    #[test]
    fn parses_drawing_key_and_check() {
        let ServerFrame::Request(request) = parse(&format!(r#"{REQ},"drawingKey":"{KEY}","check":"c-1"}}"#)) else { panic!("not a request") };
        assert_eq!((request.drawing_key.as_deref(), request.check.as_deref()), (Some(KEY), Some("c-1")));
        let ServerFrame::Request(request) = parse(&format!(r#"{REQ},"drawingKey":null}}"#)) else { panic!("not a request") };
        assert_eq!((request.drawing_key, request.check), (None, None));
        let frame = |check: String| json!({"t": "req", "id": "1", "session": "s", "tool": "t", "check": check}).to_string();
        assert!(matches!(parse(&frame("ữ".repeat(128))), ServerFrame::Request(r) if r.check.is_some()), "128 characters, not bytes");
        for check in [String::new(), "a".repeat(129)] {
            assert!(matches!(parse(&frame(check.clone())), ServerFrame::BadRequest { .. }), "{check}");
        }
    }

    #[test]
    fn a_malformed_drawing_key_is_a_bad_request() {
        for key in [json!("0123456789ABCDEF0123456789ABCDEF"), json!("0123"), json!(7), json!(""), json!(format!("{KEY}0"))] {
            let frame = json!({"t": "req", "id": "1", "session": "s", "tool": "t", "drawingKey": key}).to_string();
            assert_eq!(
                parse(&frame),
                ServerFrame::BadRequest { id: "1".into(), message: "`drawingKey` must be 32 lowercase hex digits.".into() },
                "{key}"
            );
        }
    }

    #[test]
    fn res_5_carries_edited() {
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(value(&res("a", &done, Some("7"), Some(true), None))["edited"], true);
        assert_eq!(value(&res("a", &done, Some("7"), Some(false), None))["edited"], false);
        assert!(value(&res("a", &done, Some("7"), None, None)).get("edited").is_none());
        assert_eq!(value(&res("b", &Reply::refused(ErrorCode::DrawingClosed, "m"), None, Some(false), None))["error"], "drawing_closed");
        assert_eq!(value(&res("c", &Reply::refused(ErrorCode::AmbiguousDrawing, "m"), None, None, None))["error"], "ambiguous_drawing");
    }

    #[test]
    fn protocol_6_reads_expected_revision_and_says_the_revision() {
        let ServerFrame::Request(request) = parse(&format!(r#"{REQ},"expectedRevision":1796359245586}}"#)) else { panic!("not a request") };
        assert_eq!(request.expected_revision, Some(1_796_359_245_586));
        let ServerFrame::Request(request) = parse(&format!(r#"{REQ},"expectedRevision":null}}"#)) else { panic!("not a request") };
        assert_eq!(request.expected_revision, None);
        for bad in [json!(-1), json!(1.5), json!("4"), json!(true)] {
            let frame = json!({"t": "req", "id": "1", "session": "s", "tool": "t", "expectedRevision": bad}).to_string();
            assert_eq!(
                parse(&frame),
                ServerFrame::BadRequest { id: "1".into(), message: "`expectedRevision` must be a non-negative integer.".into() },
                "{bad}"
            );
        }
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(value(&res("a", &done, Some("7"), Some(true), Some(9)))["revision"], 9);
        assert!(value(&res("a", &done, Some("7"), Some(true), None)).get("revision").is_none());
        let conflict = Reply::refused(ErrorCode::RevisionConflict, revision_conflict_message(4, 9));
        assert_eq!(
            value(&res("b", &conflict, None, Some(false), Some(9))),
            json!({"t": "res", "id": "b", "ok": false, "error": "revision_conflict",
                   "message": "The drawing changed since revision 4 (now 9), so the edit was not applied. Read the drawing again before editing.",
                   "edited": false, "revision": 9})
        );
    }

    #[test]
    fn req_refuses_a_long_turn() {
        let frame = |turn: String| json!({"t": "req", "id": "1", "session": "s", "tool": "t", "turn": turn}).to_string();
        assert!(matches!(parse(&frame("a".repeat(129))), ServerFrame::BadRequest { .. }));
        assert!(matches!(parse(&frame("a".repeat(128))), ServerFrame::Request(_)));
    }

    #[test]
    fn turn_end_reads_status() {
        let turn_end = |status| ServerFrame::TurnEnd { session: "s".into(), status, draft: false };
        assert_eq!(parse(r#"{"t":"turn_end","session":"s","status":"aborted"}"#), turn_end(Some(TurnStatus::Aborted)));
        assert_eq!(parse(r#"{"t":"turn_end","session":"s"}"#), turn_end(None));
        assert_eq!(parse(r#"{"t":"turn_end","session":"s","status":"x"}"#), turn_end(None), "an unknown status is ignored");
    }

    #[test]
    fn discarded_frame_is_exact() {
        let discard = AiDiscard { session: "s1".into(), drawing: "7".into(), objects: 25, partial: false };
        assert_eq!(discarded(&discard), r#"{"t":"discarded","session":"s1","drawing":"7","objects":25,"partial":false}"#);
    }

    #[test]
    fn requests_may_open_in_the_background() {
        let background = |text: &str| match parse(text) {
            ServerFrame::Request(request) => Some(request.background),
            _ => None,
        };
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing","background":true}"#), Some(true));
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing","background":false}"#), Some(false));
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing","background":null}"#), Some(false));
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing"}"#), Some(false));
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"open","background":"yes"}"#), ServerFrame::BadRequest { .. }));
    }

    #[test]
    fn state_frame_carries_the_view() {
        let view = plain_view("7", "Mặt bằng.dwg");
        assert_eq!(value(&state(2, true, false, Some(&view))), json!({"t": "state", "canEdit": true, "view": {"id": "7", "title": "Mặt bằng.dwg"}}));
        assert_eq!(value(&state(2, true, false, None)), json!({"t": "state", "canEdit": true, "view": null}));
        assert_eq!(value(&state(1, true, false, Some(&view))), json!({"t": "state", "canEdit": true}), "protocol 1 never sends view");
    }

    #[test]
    fn res_carries_the_tab_it_ran_on() {
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(
            value(&res("a", &done, Some("7"), None, None)),
            json!({"t": "res", "id": "a", "ok": true, "result": {"content": []}, "drawing": "7"})
        );
        let refused = Reply::refused(ErrorCode::Busy, "m");
        assert!(value(&res("b", &refused, Some("7"), None, None)).get("drawing").is_none(), "only an ok reply names its tab");
    }

    #[test]
    fn requests_may_name_a_drawing() {
        let ServerFrame::Request(request) = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","drawing":"12"}"#) else {
            panic!("not a request")
        };
        assert_eq!(request.drawing.as_deref(), Some("12"));
        let ServerFrame::Request(request) = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","drawing":null}"#) else {
            panic!("not a request")
        };
        assert_eq!(request.drawing, None);
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"t","drawing":12}"#), ServerFrame::BadRequest { .. }));
    }

    #[test]
    fn server_frames_are_parsed_defensively() {
        let req = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","arguments":{"width":64}}"#);
        assert_eq!(
            req,
            ServerFrame::Request(Request {
                id: "1".into(),
                session: "s".into(),
                tool: "render".into(),
                arguments: json!({"width": 64}),
                drawing: None,
                background: false,
                turn: None,
                confirm: Vec::new(),
                drawing_key: None,
                check: None,
                expected_revision: None,
                draft: None,
                inline: false
            })
        );
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"t"}"#), ServerFrame::Request(r) if r.arguments == json!({})));
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"t","arguments":[1]}"#), ServerFrame::BadRequest { .. }));
        assert!(matches!(parse(r#"{"t":"req","id":"1","tool":"t"}"#), ServerFrame::BadRequest { .. }));
        assert_eq!(parse(r#"{"t":"req","session":"s","tool":"t"}"#), ServerFrame::Ignored);
        for junk in ["", "[]", "nope", r#"{"t":"other"}"#, "{\"t\":1}"] {
            assert_eq!(parse(junk), ServerFrame::Ignored, "{junk}");
        }
    }

    #[test]
    fn receipts_are_asked_and_answered() {
        assert_eq!(parse(r#"{"t":"receipt","id":"q1","of":"r1"}"#), ServerFrame::Receipt { id: "q1".into(), of: "r1".into() });
        for junk in [
            r#"{"t":"receipt","id":"q1"}"#,
            r#"{"t":"receipt","of":"r1"}"#,
            r#"{"t":"receipt","id":"","of":"r1"}"#,
            r#"{"t":"receipt","id":1,"of":"r1"}"#,
        ] {
            assert_eq!(parse(junk), ServerFrame::Ignored, "{junk}");
        }
        assert_eq!(
            value(&receipt_res("q1", "r1", Outcome::Applied { edited: Some(true) })),
            json!({"t": "receipt_res", "id": "q1", "of": "r1", "outcome": "applied", "edited": true})
        );
        assert_eq!(
            value(&receipt_res("q2", "r1", Outcome::Applied { edited: None })),
            json!({"t": "receipt_res", "id": "q2", "of": "r1", "outcome": "applied"})
        );
        for (outcome, tag) in [(Outcome::Running, "running"), (Outcome::Refused, "refused"), (Outcome::Unknown, "unknown")] {
            assert_eq!(value(&receipt_res("q", "r", outcome)), json!({"t": "receipt_res", "id": "q", "of": "r", "outcome": tag}));
        }
    }

    #[test]
    fn bye_says_whether_another_window_took_over() {
        assert_eq!(parse(r#"{"t":"bye","reason":"replaced"}"#), ServerFrame::Bye { replaced: true });
        for other in [r#"{"t":"bye","reason":"revoked"}"#, r#"{"t":"bye","reason":"other"}"#, r#"{"t":"bye","reason":1}"#, r#"{"t":"bye"}"#] {
            assert_eq!(parse(other), ServerFrame::Bye { replaced: false }, "{other}");
        }
    }

    #[test]
    fn live_draft_hello_and_turn_end() {
        assert!(value(&hello(3, "0.10.60", true, "PC", Some(WINDOW))).get("draft").is_none(), "protocol 3 has no draft");
        assert_eq!(value(&hello(6, "0.10.60", true, "PC", Some(WINDOW)))["draft"], 1);
        assert_eq!(
            parse(r#"{"t":"turn_end","session":"s","status":"completed","draft":1}"#),
            ServerFrame::TurnEnd { session: "s".into(), status: Some(TurnStatus::Completed), draft: true }
        );
        assert_eq!(parse(r#"{"t":"turn_end","session":"s","draft":2}"#), ServerFrame::TurnEnd { session: "s".into(), status: None, draft: false });
    }

    #[test]
    fn req_reads_its_draft() {
        let draft = |text: &str| match parse(text) {
            ServerFrame::Request(request) => Ok(request.draft.map(|draft| *draft)),
            ServerFrame::BadRequest { message, .. } => Err(message),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            draft(&format!(r#"{REQ},"turn":"chat","draft":{{"turn":"run-1","idem":"call_1","base":"17"}}}}"#)),
            Ok(Some(DraftTag { turn: "run-1".into(), idem: "call_1".into(), base: Some("17".into()) }))
        );
        assert_eq!(
            draft(&format!(r#"{REQ},"draft":{{"turn":"run-1","idem":"call_1#1","base":17}}}}"#)),
            Ok(Some(DraftTag { turn: "run-1".into(), idem: "call_1#1".into(), base: Some("17".into()) })),
            "a numeric base is its decimal string"
        );
        assert_eq!(
            draft(&format!(r#"{REQ},"draft":{{"turn":"r","idem":"i"}}}}"#)),
            Ok(Some(DraftTag { turn: "r".into(), idem: "i".into(), base: None }))
        );
        assert_eq!(draft(&format!(r#"{REQ},"draft":null}}"#)), Ok(None));
        for bad in [
            json!("x"),
            json!({"turn": "r"}),
            json!({"turn": "", "idem": "i"}),
            json!({"turn": "r", "idem": "i", "base": true}),
            json!({"turn": "r", "idem": "a".repeat(257)}),
        ] {
            let frame = json!({"t": "req", "id": "1", "session": "s", "tool": "t", "draft": bad}).to_string();
            assert!(matches!(parse(&frame), ServerFrame::BadRequest { .. }), "{frame}");
        }
    }

    #[test]
    fn draft_decide_is_parsed_defensively() {
        let hash = "a".repeat(64);
        assert_eq!(
            parse(&json!({"t": "draft_decide", "id": "d1", "turn": "run-1", "decision": "reject", "preview_hash": hash}).to_string()),
            ServerFrame::DraftDecide { id: "d1".into(), turn: "run-1".into(), model: None, decision: Decision::Reject, preview_hash: hash.clone() }
        );
        assert_eq!(
            parse(&json!({"t": "draft_decide", "id": "d2", "turn": "run-1", "model": "7", "decision": "apply", "preview_hash": hash}).to_string()),
            ServerFrame::DraftDecide {
                id: "d2".into(),
                turn: "run-1".into(),
                model: Some("7".into()),
                decision: Decision::Apply,
                preview_hash: hash.clone()
            }
        );
        assert!(
            matches!(
                parse(&json!({"t": "draft_decide", "turn": "run-1", "model": 7, "decision": "apply", "preview_hash": hash}).to_string()),
                ServerFrame::DraftDecide { model: Some(model), .. } if model.is_empty()
            ),
            "a model that is not a string names no tab"
        );
        for bad in [
            json!({"t": "draft_decide", "turn": "run-1", "decision": "stale", "preview_hash": hash}),
            json!({"t": "draft_decide", "turn": "run-1", "decision": "apply", "preview_hash": "A".repeat(64)}),
            json!({"t": "draft_decide", "decision": "apply", "preview_hash": hash}),
        ] {
            assert_eq!(parse(&bad.to_string()), ServerFrame::Ignored, "{bad}");
        }
    }

    #[test]
    fn draft_refusals_and_replays_are_exact() {
        let pending = Reply::refused(ErrorCode::DraftPending, draft_pending_message(9));
        assert_eq!(value(&res("a", &pending, None, None, Some(9)))["error"], "draft_pending");
        assert_eq!(value(&res("a", &pending, None, None, Some(9)))["revision"], 9);
        assert_eq!(
            value(&res("b", &Reply::refused(ErrorCode::StaleRevision, stale_revision_message("4", 9)), None, None, Some(9)))["error"],
            "stale_revision"
        );
        let done = Reply::Done { result: json!({"content": []}), file: None };
        let kept = recorded(&done, Some("7"), Some(true), Some(12));
        assert_eq!(kept, json!({"ok": true, "result": {"content": []}, "drawing": "7", "edited": true, "revision": 12}));
        assert_eq!(
            value(&replayed("r2", &kept)),
            json!({"t": "res", "id": "r2", "ok": true, "result": {"content": []}, "drawing": "7", "edited": true, "revision": 12, "replayed": true})
        );
    }
}
