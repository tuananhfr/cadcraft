//! pi-core's `/ws` chat protocol, as the panel uses it: `req` frames out, `res` and `event` frames
//! in, and readers for the payloads. Payloads are read field by field: a field of an unexpected
//! shape is skipped, never trusted.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use cadcraft_ui_egui::assistant::{Agent, Approval, ChatMessage, ChatSummary};

use super::store::Entry;

/// Tool results and approval arguments are cut to this many characters: the panel shows them in
/// an expander, and pi-core keeps the full text.
const DETAIL_CHARS: usize = 4000;
const ARGS_CHARS: usize = 2000;
/// pi-core's per-turn context rides in the user message; the user never typed it.
const RUNTIME_CONTEXT_TAG: &str = "<runtime_context>";
/// Tools whose result is a card only the web app draws.
const WEB_ONLY_TOOLS: [&str; 2] = ["delegate", "update_plan"];

pub fn request(id: &str, method: &str, params: Value) -> String {
    json!({"type": "req", "id": id, "method": method, "params": params}).to_string()
}

/// A `res` frame's error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

#[derive(Debug)]
pub enum Incoming {
    Res { id: String, outcome: Result<Value, Failure> },
    Event { name: String, payload: Value },
    Ignored,
}

pub fn parse(text: &str) -> Incoming {
    let Ok(Value::Object(mut frame)) = serde_json::from_str::<Value>(text) else { return Incoming::Ignored };
    let payload = frame.remove("payload").unwrap_or(Value::Null);
    match frame.get("type").and_then(Value::as_str) {
        Some("res") => {
            let id = text_of(&frame, "id");
            let outcome = if frame.get("ok") == Some(&Value::Bool(true)) {
                Ok(payload)
            } else {
                let error = frame.get("error").and_then(Value::as_object);
                Err(Failure {
                    code: error.map(|e| text_of(e, "code")).unwrap_or_default(),
                    message: error.map(|e| text_of(e, "message")).unwrap_or_default(),
                })
            };
            Incoming::Res { id, outcome }
        }
        Some("event") => Incoming::Event { name: text_of(&frame, "event"), payload },
        _ => Incoming::Ignored,
    }
}

fn text_of(map: &Map<String, Value>, key: &str) -> String {
    map.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(text)),
        None => text.to_owned(),
    }
}

/// A chat of `sessions.list`, with the agent its runs must name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatRow {
    pub summary: ChatSummary,
    pub agent_id: String,
}

pub fn chat_list(payload: &Value) -> Vec<ChatRow> {
    items(payload, "sessions")
        .filter_map(|row| {
            let id = str_at(row, "sessionId").filter(|id| !id.is_empty())?;
            Some(ChatRow {
                summary: ChatSummary {
                    id: id.to_owned(),
                    title: str_at(row, "title").unwrap_or_default().to_owned(),
                    updated: str_at(row, "lastActiveAt").unwrap_or_default().to_owned(),
                },
                agent_id: str_at(row, "agentId").unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

/// `agents.cad`: the agents with the UbotCAD tools, and pi-core's choice among them.
pub fn agents(payload: &Value) -> (Vec<Agent>, Option<String>) {
    let agents = items(payload, "agents")
        .filter_map(|agent| {
            let id = str_at(agent, "id").filter(|id| !id.is_empty())?;
            Some(Agent { id: id.to_owned(), name: str_at(agent, "name").unwrap_or(id).to_owned() })
        })
        .collect();
    (agents, str_at(payload, "defaultId").map(str::to_owned))
}

/// A pending approval of `sessions.history`, `sessions.attach` or `approval.requested`.
pub fn approval(value: &Value) -> Option<Approval> {
    let id = str_at(value, "id").filter(|id| !id.is_empty())?;
    let details =
        items(value, "details").filter_map(|detail| Some((str_at(detail, "label")?.to_owned(), str_at(detail, "value")?.to_owned()))).collect();
    let args = value.get("args").filter(|args| !args.is_null()).map(|args| cut(&args.to_string(), ARGS_CHARS)).unwrap_or_default();
    // An older pi-core sends neither field: every approval could be always-allowed and none was reviewer-bound.
    let always_allowed = str_at(value, "level") != Some("always");
    let awaiting_reviewer = value.get("reviewerIds").is_some_and(Value::is_array);
    Some(Approval {
        id: id.to_owned(),
        tool: str_at(value, "toolName").unwrap_or_default().to_owned(),
        details,
        args,
        always_allowed,
        awaiting_reviewer,
    })
}

/// The files a tool reported in its `details` (`{files: [{id, name, mime, size}]}`).
pub fn files(details: Option<&Value>) -> Vec<ChatMessage> {
    let Some(details) = details else { return Vec::new() };
    items(details, "files").filter_map(file_message).collect()
}

fn file_message(file: &Value) -> Option<ChatMessage> {
    Some(ChatMessage::File {
        id: str_at(file, "id").filter(|id| !id.is_empty())?.to_owned(),
        name: str_at(file, "name")?.to_owned(),
        mime: str_at(file, "mime")?.to_owned(),
        size: file.get("size")?.as_u64()?,
    })
}

/// `sessions.history`: the chat as pi-core's web app shows it.
#[derive(Debug, Default)]
pub struct History {
    pub session_key: Option<String>,
    pub entries: Vec<Entry>,
    pub approvals: Vec<Approval>,
}

pub fn history(payload: &Value) -> History {
    let messages: Vec<&Value> = items(payload, "messages").collect();
    let results: std::collections::HashMap<&str, &Value> = messages
        .iter()
        .filter(|message| str_at(message, "role") == Some("toolResult"))
        .filter_map(|message| Some((str_at(message, "toolCallId")?, *message)))
        .collect();
    let mut entries = Vec::new();
    for message in &messages {
        match str_at(message, "role") {
            Some("user") => user_entries(message, &mut entries),
            Some("assistant") => assistant_entries(message, &results, &mut entries),
            // Results show with their call; the divider marks a summary the panel does not show.
            Some("toolResult" | "compaction_divider") => {}
            _ => entries.push(Entry::Shown(ChatMessage::Unsupported)),
        }
    }
    entries.dedup_by(|a, b| matches!((a, b), (Entry::Shown(ChatMessage::Unsupported), Entry::Shown(ChatMessage::Unsupported))));
    let approvals = items(payload, "approvals").filter(|approval| str_at(approval, "status") == Some("pending")).filter_map(approval).collect();
    History { session_key: str_at(payload, "sessionKey").map(str::to_owned), entries, approvals }
}

fn text_parts(content: Option<&Value>) -> Vec<&str> {
    match content {
        Some(Value::String(text)) => vec![text.as_str()],
        Some(Value::Array(parts)) => {
            parts.iter().filter(|part| str_at(part, "type") == Some("text")).filter_map(|part| str_at(part, "text")).collect()
        }
        _ => Vec::new(),
    }
}

fn user_entries(message: &Value, entries: &mut Vec<Entry>) {
    // A turn the system started (a schedule, a finished job): the web shows its notice row.
    if message.get("notice").is_some_and(Value::is_string) {
        entries.push(Entry::Shown(ChatMessage::Unsupported));
        return;
    }
    let text: Vec<&str> = text_parts(message.get("content")).into_iter().filter(|part| !part.starts_with(RUNTIME_CONTEXT_TAG)).collect();
    let text = text.join("\n");
    if !text.is_empty() {
        entries.push(Entry::Shown(ChatMessage::User(text)));
    }
    entries.extend(items(message, "attachments").filter_map(file_message).map(Entry::Shown));
}

fn assistant_entries(message: &Value, results: &std::collections::HashMap<&str, &Value>, entries: &mut Vec<Entry>) {
    let text = text_parts(message.get("content")).concat();
    if !text.is_empty() {
        entries.push(Entry::Shown(ChatMessage::Assistant(text)));
    }
    for part in items(message, "content").filter(|part| str_at(part, "type") == Some("toolCall")) {
        let (Some(call_id), Some(name)) = (str_at(part, "id"), str_at(part, "name")) else { continue };
        if WEB_ONLY_TOOLS.contains(&name) {
            entries.push(Entry::Shown(ChatMessage::Unsupported));
            continue;
        }
        let result = results.get(call_id);
        entries.push(Entry::Tool {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            drawing: part.get("arguments").and_then(|args| str_at(args, "drawing")).map(str::to_owned),
            ok: result.map(|result| result.get("isError") != Some(&Value::Bool(true))),
            detail: result.map(|result| cut(&text_parts(result.get("content")).join("\n"), DETAIL_CHARS)).unwrap_or_default(),
        });
        entries.extend(files(result.and_then(|result| result.get("details"))).into_iter().map(Entry::Shown));
    }
}

/// `sessions.attach`: the run going on in the chat, if any.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ActiveRun {
    pub run_id: String,
    pub streaming: String,
    pub approvals: Vec<Approval>,
    pub running_calls: Vec<String>,
}

pub fn attach(payload: &Value) -> Option<ActiveRun> {
    let active = payload.get("active").filter(|active| active.is_object())?;
    Some(ActiveRun {
        run_id: str_at(active, "runId")?.to_owned(),
        streaming: str_at(active, "streamingText").unwrap_or_default().to_owned(),
        approvals: items(active, "pendingApprovals").filter_map(approval).collect(),
        running_calls: items(active, "runningToolCallIds").filter_map(Value::as_str).map(str::to_owned).collect(),
    })
}

/// `files.read`: the file's bytes and MIME type.
pub fn file(payload: &Value) -> Result<(Vec<u8>, String), String> {
    let data = str_at(payload, "data").ok_or("pi-core sent no file data")?;
    let bytes = STANDARD.decode(data).map_err(|e| format!("pi-core sent unreadable file data ({e})"))?;
    Ok((bytes, str_at(payload, "mime").unwrap_or("application/octet-stream").to_owned()))
}
