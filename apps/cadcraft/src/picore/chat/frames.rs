//! pi-core's `/ws` chat protocol, as the panel uses it: `req` frames out, `res` and `event` frames
//! in, and readers for the payloads. Payloads are read field by field: a field of an unexpected
//! shape is skipped, never trusted.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use cadcraft_ui_egui::assistant::pointing::payload::summary_line;
use cadcraft_ui_egui::assistant::{
    Agent, Approval, ChatKind, ChatMessage, ChatSummary, CheckReport, CheckRow, CheckStatus, DelegateCard, DelegateStatus, DelegateTask, FieldKind,
    FormCard, FormField, IndependentCheck, Ledger, LedgerCheck, LedgerCheckStatus, LedgerWrite, Project, SearchHit, Verdict,
};

use super::store::Entry;

/// Tool results and approval arguments are cut to this many characters: the panel shows them in
/// an expander, and pi-core keeps the full text.
const DETAIL_CHARS: usize = 4000;
const ARGS_CHARS: usize = 2000;
/// pi-core's per-turn context rides in the user message; the user never typed it.
const RUNTIME_CONTEXT_TAG: &str = "<runtime_context>";
/// The context section pi-core renders from the message's `cadPointing` (contract P-C2).
const POINTING_OPEN: &str = "<ubotcad_pointing>";
const POINTING_CLOSE: &str = "</ubotcad_pointing>";
/// Tools whose result is a card only the web app draws.
const WEB_ONLY_TOOLS: [&str; 1] = ["update_plan"];
/// The tool whose result may be a form card.
const FORM_TOOL: &str = "form_request";
pub const DELEGATE_TOOL: &str = "delegate";
/// pi-core takes 4 tasks per call; an index past this is not trusted to size the card.
const MAX_DELEGATE_TASKS: usize = 16;

pub fn request(id: &str, method: &str, params: Value) -> String {
    json!({"type": "req", "id": id, "method": method, "params": params}).to_string()
}

/// A `res` frame's error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
    /// `error.details.url`: where a file too large for the socket can be downloaded.
    pub url: Option<String>,
}

impl Failure {
    /// The text the panel shows for it.
    pub fn shown(&self) -> String {
        super::errors::shown(&self.code, &self.message)
    }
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
                    url: error.and_then(|e| e.get("details")).and_then(|details| str_at(details, "url")).map(str::to_owned),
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

/// A chat of `sessions.list`, with the agent its runs must name and the drawing of its latest message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatRow {
    pub summary: ChatSummary,
    pub agent_id: String,
    pub drawing: Option<ChatDrawing>,
    pub kind: ChatKind,
}

/// `sessions.list`'s `cadDrawing`: the drawing key, the path hash while the key was not in the file, and the tab title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatDrawing {
    pub key: String,
    pub path_hash: Option<String>,
    pub title: String,
}

pub fn chat_list(payload: &Value) -> Vec<ChatRow> {
    items(payload, "sessions").filter_map(chat_row).collect()
}

/// `sessions.drawingChat`'s `session`, a row as `sessions.list` gives it; `None` when pi-core found none.
pub fn drawing_chat(payload: &Value) -> Option<ChatRow> {
    payload.get("session").and_then(chat_row)
}

fn chat_row(row: &Value) -> Option<ChatRow> {
    let id = str_at(row, "sessionId").filter(|id| !id.is_empty())?;
    let drawing = row.get("cadDrawing").and_then(|drawing| {
        Some(ChatDrawing {
            key: str_at(drawing, "key").filter(|key| !key.is_empty())?.to_owned(),
            path_hash: str_at(drawing, "pathHash").map(str::to_owned),
            title: str_at(drawing, "title").unwrap_or_default().to_owned(),
        })
    });
    Some(ChatRow {
        summary: ChatSummary {
            id: id.to_owned(),
            title: str_at(row, "title").unwrap_or_default().to_owned(),
            updated: str_at(row, "lastActiveAt").unwrap_or_default().to_owned(),
            this_drawing: false,
            project_id: str_at(row, "projectId").filter(|id| !id.is_empty()).map(str::to_owned),
            ..ChatSummary::default()
        },
        agent_id: str_at(row, "agentId").unwrap_or_default().to_owned(),
        drawing,
        // pi-core sends no kind for chats made before drafter chats.
        kind: if str_at(row, "cadKind") == Some("drafter") { ChatKind::Drafter } else { ChatKind::Head },
    })
}

/// `sessions.search`: the chats whose messages match, with the matching text.
pub fn search_hits(payload: &Value) -> Vec<SearchHit> {
    items(payload, "results")
        .filter_map(|row| {
            let id = str_at(row, "sessionId").filter(|id| !id.is_empty())?;
            Some(SearchHit {
                id: id.to_owned(),
                title: str_at(row, "title").unwrap_or_default().to_owned(),
                snippet: row.get("snippet").and_then(|snippet| str_at(snippet, "text")).unwrap_or_default().to_owned(),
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

/// `drafts.save`'s answer as one line of the chat.
pub fn saved_version(payload: &Value) -> String {
    if payload.get("ref").is_some() {
        return saved_to_cde(payload);
    }
    let path = str_at(payload, "path").unwrap_or_default();
    let revision = match payload.get("revision") {
        Some(Value::String(revision)) => revision.clone(),
        Some(Value::Number(revision)) => revision.to_string(),
        _ => String::new(),
    };
    let count = |key: &str| payload.get("checks").and_then(|checks| checks.get(key)).and_then(Value::as_u64).unwrap_or(0);
    let deep = match str_at(payload, "deep") {
        Some("queued") => "đang chạy",
        Some("unavailable") => "không có trên máy chủ",
        other => other.unwrap_or_default(),
    };
    format!("Đã lưu {path} phiên bản {revision} · kiểm nhanh: {} lỗi, {} cảnh báo · kiểm theo tiêu chuẩn: {deep}", count("errors"), count("warnings"))
}

/// The answer of a chat bound to a UbotBuild project: the drawing became a version of its CDE document.
fn saved_to_cde(payload: &Value) -> String {
    let project = str_at(payload, "projectTitle").unwrap_or_default();
    let title = str_at(payload, "title").unwrap_or_default();
    let code = str_at(payload, "code").unwrap_or_default();
    let revision = str_at(payload, "revision").map(|revision| format!(" phiên bản {revision}")).unwrap_or_default();
    if payload.get("unchanged").and_then(Value::as_bool) == Some(true) {
        return format!("Bản vẽ chưa đổi so với lần lưu trước lên CDE dự án «{project}»: {title} ({code}){revision}");
    }
    let count = |key: &str| payload.get("checks").and_then(|checks| checks.get(key)).and_then(Value::as_u64).unwrap_or(0);
    format!(
        "Đã lưu lên CDE dự án «{project}» (vùng WIP): {title} ({code}){revision} · kiểm nhanh: {} lỗi, {} cảnh báo",
        count("errors"),
        count("warnings")
    )
}

/// `projects.cad`: the CAD projects the user owns or is a CAD member of.
pub fn projects(payload: &Value) -> Vec<Project> {
    items(payload, "projects")
        .filter_map(|project| {
            let id = str_at(project, "id").filter(|id| !id.is_empty())?;
            Some(Project {
                id: id.to_owned(),
                name: str_at(project, "name").unwrap_or(id).to_owned(),
                owner: project.get("owner").and_then(Value::as_bool).unwrap_or(false),
                roles: items(project, "roles").filter_map(Value::as_str).map(str::to_owned).collect(),
            })
        })
        .collect()
}

/// Whether `projects.cad` lists UbotBuild projects (by their PI Link gid) instead of pi-core's.
pub fn projects_from_ubotbuild(payload: &Value) -> bool {
    str_at(payload, "source") == Some("ubotbuild")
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
    /// `cadAutoCheck`: a drafter chat's switch; `None` from a pi-core without independent checks.
    pub auto_check: Option<bool>,
}

pub fn history(payload: &Value) -> History {
    let messages: Vec<&Value> = items(payload, "messages").collect();
    let results: std::collections::HashMap<&str, &Value> = messages
        .iter()
        .filter(|message| str_at(message, "role") == Some("toolResult"))
        .filter_map(|message| Some((str_at(message, "toolCallId")?, *message)))
        .collect();
    let mut placed = placed_after(payload).into_iter().peekable();
    let mut entries = Vec::new();
    for message in &messages {
        if let Some(seq) = message.get("seq").and_then(Value::as_u64) {
            while let Some((_, entry)) = placed.next_if(|(after, _)| *after < seq) {
                entries.push(entry);
            }
        }
        match str_at(message, "role") {
            Some("user") => user_entries(message, &mut entries),
            Some("assistant") => assistant_entries(message, &results, &mut entries),
            // Results show with their call; the divider marks a summary the panel does not show.
            Some("toolResult" | "compaction_divider") => {}
            _ => entries.push(Entry::Shown(ChatMessage::Unsupported)),
        }
    }
    entries.extend(placed.map(|(_, entry)| entry));
    mark_submitted(&mut entries);
    entries.dedup_by(|a, b| matches!((a, b), (Entry::Shown(ChatMessage::Unsupported), Entry::Shown(ChatMessage::Unsupported))));
    let approvals = items(payload, "approvals").filter(|approval| str_at(approval, "status") == Some("pending")).filter_map(approval).collect();
    let auto_check = payload.get("cadAutoCheck").and_then(Value::as_bool);
    History { session_key: str_at(payload, "sessionKey").map(str::to_owned), entries, approvals, auto_check }
}

/// The ledgers and checks of `sessions.history`, each with the seq of the message it follows,
/// in that order (a turn's ledger before its check). A ledger whose run has no answer has no place.
fn placed_after(payload: &Value) -> Vec<(u64, Entry)> {
    let ledgers = items(payload, "ledgers").filter_map(|item| Some((item.get("afterSeq")?.as_u64()?, Entry::Ledger(ledger(item.get("ledger")?)?))));
    let checks = items(payload, "checks").filter_map(|item| {
        let id = str_at(item, "id").filter(|id| !id.is_empty())?;
        Some((item.get("afterSeq")?.as_u64()?, Entry::Check(check_report(id, item)?)))
    });
    let mut placed: Vec<(u64, Entry)> = ledgers.chain(checks).collect();
    placed.sort_by_key(|(after, _)| *after);
    placed
}

/// A run's `TurnLedger`; `None` when any part of it is malformed, as pi-core's `ledgerOf`.
pub fn ledger(value: &Value) -> Option<Ledger> {
    let writes = value.get("writes")?.as_array()?.iter().map(ledger_write).collect::<Option<Vec<_>>>()?;
    let checks = value.get("checks")?.as_array()?.iter().map(ledger_check).collect::<Option<Vec<_>>>()?;
    let independent = match str_at(value, "independent")? {
        "started" => IndependentCheck::Started,
        "skipped" => IndependentCheck::Skipped,
        "off" => IndependentCheck::Off,
        "none" => IndependentCheck::NotRun,
        _ => return None,
    };
    Some(Ledger { writes, checks, wrote_after_last_check: value.get("wroteAfterLastCheck")?.as_bool()?, independent })
}

fn ledger_write(value: &Value) -> Option<LedgerWrite> {
    let refusal = match value.get("refusal") {
        None => None,
        Some(refusal) => Some(refusal.as_str()?.to_owned()),
    };
    Some(LedgerWrite { tool: str_at(value, "tool")?.to_owned(), ok: value.get("ok")?.as_bool()?, refusal })
}

fn ledger_check(value: &Value) -> Option<LedgerCheck> {
    let status = match str_at(value, "status")? {
        "passed" => LedgerCheckStatus::Passed,
        "findings" => LedgerCheckStatus::Findings,
        "not_checked" => LedgerCheckStatus::NotChecked,
        "error" => LedgerCheckStatus::Error,
        _ => return None,
    };
    Some(LedgerCheck { status, checked: value.get("checked")?.as_u64()?, scope: str_at(value, "scope")?.to_owned() })
}

/// A check pi-core has just started.
pub fn running_check(id: &str) -> CheckReport {
    CheckReport { id: id.to_owned(), status: CheckStatus::Running, stale: false, rows: Vec::new(), fix_sent: false }
}

/// Check `id` from a history row or a `cad.check.ended` event (`status`, `stale`, `rows`); `None`
/// for an unknown status. A completed report with a row that cannot be read shows as failed: a
/// report with a row left out could read as a pass.
pub fn check_report(id: &str, value: &Value) -> Option<CheckReport> {
    let status = match str_at(value, "status")? {
        "running" => CheckStatus::Running,
        "completed" => CheckStatus::Completed,
        "failed" => CheckStatus::Failed,
        "cancelled" => CheckStatus::Cancelled,
        _ => return None,
    };
    let rows = match status {
        CheckStatus::Completed => {
            value.get("rows").and_then(Value::as_array).and_then(|rows| rows.iter().map(check_row).collect::<Option<Vec<_>>>()).unwrap_or_default()
        }
        _ => Vec::new(),
    };
    let status = if status == CheckStatus::Completed && rows.is_empty() { CheckStatus::Failed } else { status };
    let stale = value.get("stale").and_then(Value::as_bool).unwrap_or(false);
    Some(CheckReport { id: id.to_owned(), status, stale, rows, fix_sent: false })
}

fn check_row(value: &Value) -> Option<CheckRow> {
    let verdict = match str_at(value, "verdict")? {
        "pass" => Verdict::Pass,
        "fail" => Verdict::Fail,
        "unchecked" => Verdict::Unchecked,
        _ => return None,
    };
    let requirement = str_at(value, "requirement").filter(|text| !text.trim().is_empty())?;
    let evidence = str_at(value, "evidence").filter(|text| !text.trim().is_empty())?;
    let at = value.get("at").and_then(Value::as_array).and_then(|at| match at.as_slice() {
        [Value::Number(x), Value::Number(y)] => Some(format!("{x}, {y}")),
        _ => None,
    });
    Some(CheckRow { verdict, requirement: requirement.to_owned(), evidence: evidence.to_owned(), at })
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
    let (context, text): (Vec<&str>, Vec<&str>) =
        text_parts(message.get("content")).into_iter().partition(|part| part.starts_with(RUNTIME_CONTEXT_TAG));
    entries.extend(context.into_iter().filter_map(pointed_summary).map(|summary| Entry::Shown(ChatMessage::Pointed { summary })));
    let text = text.join("\n");
    if !text.is_empty() {
        entries.push(Entry::Shown(ChatMessage::User(text)));
    }
    entries.extend(items(message, "attachments").filter_map(file_message).map(Entry::Shown));
}

/// "Đã chỉ: …" from the `pointed:` line of a runtime context's pointing section; `None` when it
/// has no such section or nothing was pointed at.
fn pointed_summary(context: &str) -> Option<String> {
    let (_, section) = context.split_once(POINTING_OPEN)?;
    let (section, _) = section.split_once(POINTING_CLOSE)?;
    let line = section.lines().find_map(|line| line.strip_prefix("pointed: "))?;
    let mut counts = [0usize; 4];
    for part in line.split(", ") {
        let Some((n, noun)) = part.split_once(' ') else { continue };
        let Ok(n) = n.parse::<usize>() else { continue };
        let kind = match noun.trim_end_matches('s') {
            "point" => 0,
            "region" => 1,
            "markup" => 2,
            "selected object" => 3,
            _ => continue,
        };
        counts[kind] += n;
    }
    let [points, regions, markups, objects] = counts;
    counts.iter().any(|&n| n > 0).then(|| summary_line(points, regions, markups, objects))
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
        if name == DELEGATE_TOOL {
            let mut card = delegate_card(call_id, part.get("arguments"));
            if let Some(result) = result {
                delegate_results(&mut card, result.get("details"));
            }
            entries.push(Entry::Delegate(card));
            continue;
        }
        if let Some(card) = tool_form(name, result.and_then(|result| result.get("details"))) {
            entries.push(Entry::Shown(ChatMessage::Form(card)));
            continue;
        }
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

fn field_kind(name: &str) -> Option<FieldKind> {
    Some(match name {
        "text" => FieldKind::Text,
        "number" => FieldKind::Number,
        "enum" => FieldKind::Enum,
        "boolean" => FieldKind::Boolean,
        "levels" => FieldKind::Levels,
        "grid" => FieldKind::Grid,
        "file" => FieldKind::File,
        _ => return None,
    })
}

fn form_field(field: &Value) -> Option<FormField> {
    let options = match field.get("options") {
        None => Vec::new(),
        Some(Value::Array(options)) => {
            options.iter().filter_map(|option| Some((str_at(option, "value")?.to_owned(), str_at(option, "label")?.to_owned()))).collect()
        }
        Some(_) => return None,
    };
    Some(FormField {
        id: str_at(field, "id")?.to_owned(),
        label: str_at(field, "label")?.to_owned(),
        kind: field_kind(str_at(field, "type")?)?,
        unit: str_at(field, "unit").map(str::to_owned),
        options,
        why: str_at(field, "why")?.to_owned(),
        allow_unknown: field.get("allowUnknown") == Some(&Value::Bool(true)),
        allow_not_applicable: field.get("allowNotApplicable") == Some(&Value::Bool(true)),
    })
}

/// A `form_request` result's `details` as a form card. `None` unless it sent a form and the panel
/// can draw every field (as the web's `formDetails`); a result that only reported known facts has
/// no instance.
pub fn form_card(details: &Value) -> Option<FormCard> {
    let instance_id = str_at(details, "instanceId")?;
    let form = details.get("form").filter(|form| form.is_object())?;
    let fields = details.get("fields")?.as_array()?.iter().map(form_field).collect::<Option<Vec<_>>>()?;
    let form_id = match form.get("id") {
        Some(Value::String(id)) => id.clone(),
        Some(id) => id.to_string(),
        None => String::new(),
    };
    let known = details
        .get("known")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(id, fact)| fact.get("value").filter(|value| !value.is_null()).map(|value| (id.clone(), value.to_string())))
        .collect();
    Some(FormCard { instance_id: instance_id.to_owned(), form_id, title: str_at(form, "title")?.to_owned(), fields, known, submitted: None })
}

/// The form card of tool `name`'s result `details`, if it is one.
pub fn tool_form(name: &str, details: Option<&Value>) -> Option<FormCard> {
    details.filter(|_| name == FORM_TOOL).and_then(form_card)
}

/// Each form card's answer: the first later user message that starts with `Đã điền {title}:`,
/// unless the same form is asked again first (as the web's `formSubmissionText`).
fn mark_submitted(entries: &mut [Entry]) {
    for at in 0..entries.len() {
        let Entry::Shown(ChatMessage::Form(card)) = &entries[at] else { continue };
        let heading = format!("Đã điền {}:", card.title);
        let answer = entries[at + 1..]
            .iter()
            .find_map(|entry| match entry {
                Entry::Shown(ChatMessage::User(text)) if text.starts_with(&heading) => Some(Some(text.clone())),
                Entry::Shown(ChatMessage::Form(later)) if later.form_id == card.form_id => Some(None),
                _ => None,
            })
            .flatten();
        if let Entry::Shown(ChatMessage::Form(card)) = &mut entries[at] {
            card.submitted = answer;
        }
    }
}

fn running_task() -> DelegateTask {
    DelegateTask {
        agent: String::new(),
        region: None,
        status: DelegateStatus::Running,
        steps: Vec::new(),
        started_ms: None,
        elapsed_ms: None,
        answer: String::new(),
    }
}

/// A `delegate` call's card from its arguments: each task running, named by its agent and region.
pub fn delegate_card(call_id: &str, arguments: Option<&Value>) -> DelegateCard {
    let tasks = arguments
        .into_iter()
        .flat_map(|arguments| items(arguments, "tasks"))
        .take(MAX_DELEGATE_TASKS)
        .map(|task| DelegateTask {
            agent: str_at(task, "agent").unwrap_or_default().to_owned(),
            region: task.get("region").and_then(|region| str_at(region, "id")).map(str::to_owned),
            ..running_task()
        })
        .collect();
    DelegateCard { call_id: call_id.to_owned(), tasks }
}

/// Task `index` of `card`, added (running) when the card has fewer; `None` past the cap.
pub fn delegate_task(card: &mut DelegateCard, index: Option<u64>) -> Option<&mut DelegateTask> {
    let index = usize::try_from(index?).ok().filter(|&index| index < MAX_DELEGATE_TASKS)?;
    while card.tasks.len() <= index {
        card.tasks.push(running_task());
    }
    card.tasks.get_mut(index)
}

/// pi-core's `DelegateStatus`, with the reason of a `partial` one.
pub fn delegate_status(status: &str, reason: Option<&str>) -> Option<DelegateStatus> {
    Some(match status {
        "running" => DelegateStatus::Running,
        "completed" => DelegateStatus::Completed,
        "partial" => DelegateStatus::Partial(reason.map(str::to_owned)),
        "needs_input" => DelegateStatus::NeedsInput,
        "failed" => DelegateStatus::Failed,
        "interrupted" => DelegateStatus::Interrupted,
        _ => return None,
    })
}

fn millis(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_f64().filter(|ms| ms.is_finite() && *ms >= 0.0).map(|ms| ms.round() as u64))
}

/// The ended call's `details` (one `DelegateResult` per task) set each task's end; a task left
/// running, or every task of a call that ended without them, failed.
pub fn delegate_results(card: &mut DelegateCard, details: Option<&Value>) {
    for (index, result) in details.and_then(Value::as_array).into_iter().flatten().enumerate() {
        let Some(status) = str_at(result, "status").and_then(|status| delegate_status(status, str_at(result, "reason"))) else { continue };
        let Some(task) = delegate_task(card, Some(index as u64)) else { break };
        task.status = status;
        if task.agent.is_empty() {
            task.agent = str_at(result, "agent").unwrap_or_default().to_owned();
        }
        if let Some(region) = str_at(result, "region") {
            task.region = Some(region.to_owned());
        }
        task.elapsed_ms = result.get("elapsedMs").and_then(millis);
        task.answer = str_at(result, "answer").unwrap_or_default().to_owned();
    }
    for task in &mut card.tasks {
        if task.status == DelegateStatus::Running {
            task.status = DelegateStatus::Failed;
        }
    }
}

/// `forms.submit`'s `{status: "invalid", fieldErrors}`: (field id, message) of each refused answer.
pub fn field_errors(payload: &Value) -> Vec<(String, String)> {
    items(payload, "fieldErrors").filter_map(|error| Some((str_at(error, "field")?.to_owned(), str_at(error, "message")?.to_owned()))).collect()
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

/// `files.read`: the file's bytes and MIME type, only when they have the `size` pi-core announced and, when it sent
/// one, the `sha256` (hex, either case).
pub fn file(payload: &Value) -> Result<(Vec<u8>, String), String> {
    let data = str_at(payload, "data").ok_or("pi-core không gửi dữ liệu tệp.")?;
    let bytes = STANDARD.decode(data).map_err(|e| format!("Dữ liệu tệp từ pi-core không đọc được ({e})."))?;
    if !matches_announced(&bytes, payload.get("size").and_then(Value::as_u64), str_at(payload, "sha256")) {
        return Err(cadcraft_ui_egui::assistant::corrupt_file_text());
    }
    Ok((bytes, str_at(payload, "mime").unwrap_or("application/octet-stream").to_owned()))
}

/// Whether `bytes` are `size` long (when pi-core said) and hash to `sha256` (when pi-core sent one; an older pi-core
/// sends none).
pub fn matches_announced(bytes: &[u8], size: Option<u64>, sha256: Option<&str>) -> bool {
    use sha2::{Digest, Sha256};
    if size.is_some_and(|size| size != bytes.len() as u64) {
        return false;
    }
    let Some(expected) = sha256 else { return true };
    let actual: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    expected.eq_ignore_ascii_case(&actual)
}

/// The signed link of a `files.read` refused as too large (over 50 MiB): `error.details.url`.
pub fn large_file_link(failure: &Failure) -> Option<&str> {
    let large = failure.code.eq_ignore_ascii_case("SIZE_LIMIT") || failure.code == "too_large";
    failure.url.as_deref().filter(|url| large && !url.is_empty())
}

/// `files.upload`'s answer: the new file's id and its extraction status.
pub fn uploaded(payload: &Value) -> Result<(String, String), String> {
    let id = str_at(payload, "id").filter(|id| !id.is_empty()).ok_or("pi-core không gửi mã tệp.")?;
    Ok((id.to_owned(), str_at(payload, "extractStatus").unwrap_or("pending").to_owned()))
}

/// A `file.progress` event: the file id, its extraction status and the error of a failed one.
pub fn file_progress(payload: &Value) -> Option<(String, String, Option<String>)> {
    Some((str_at(payload, "fileId")?.to_owned(), str_at(payload, "status")?.to_owned(), str_at(payload, "error").map(str::to_owned)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn shown(entries: &[Entry]) -> Vec<ChatMessage> {
        entries.iter().filter_map(|entry| if let Entry::Shown(message) = entry { Some(message.clone()) } else { None }).collect()
    }

    #[test]
    fn history_shows_the_pointed_line() {
        let context = concat!(
            "<runtime_context>\n<ubotcad>\ndrawing 7\n</ubotcad>\n<ubotcad_pointing>\n",
            "drawing: \"Tầng 1\" (drawing 7), units mm\npointed: 1 point, 3 selected objects\npoint 1: [1, 2]\n",
            "selection: 3 objects in [0, 0] to [1, 1]\n</ubotcad_pointing>\n</runtime_context>"
        );
        let nothing = "<runtime_context>\n<ubotcad_pointing>\ndrawing: \"Tầng 1\" (drawing 7), units mm\npointed: nothing\n</ubotcad_pointing>\n</runtime_context>";
        let payload = json!({"messages": [
            {"role": "user", "content": [{"type": "text", "text": context}, {"type": "text", "text": "Sửa chỗ này"}]},
            {"role": "user", "content": [{"type": "text", "text": nothing}, {"type": "text", "text": "Còn gì nữa?"}]}
        ]});
        assert_eq!(
            shown(&history(&payload).entries),
            [
                ChatMessage::Pointed { summary: "Đã chỉ: 1 điểm, 3 đối tượng".into() },
                ChatMessage::User("Sửa chỗ này".into()),
                ChatMessage::User("Còn gì nữa?".into()),
            ]
        );
    }

    fn read(size: u64, sha256: Option<&str>) -> Value {
        let mut payload = json!({"name": "a.pdf", "mime": "application/pdf", "size": size, "data": "AQID"});
        if let Some(sha256) = sha256 {
            payload["sha256"] = json!(sha256);
        }
        payload
    }

    /// SHA-256 of the bytes 1, 2, 3.
    const SHA_123: &str = "039058c6f2c0cb492c533b0a4d14ef77cc0f78abccced5287d84a1a2011cfb81";

    #[test]
    fn a_fetched_file_must_match_its_size_and_hash() {
        let corrupt = Err(cadcraft_ui_egui::assistant::corrupt_file_text());
        assert_eq!(file(&read(3, Some(SHA_123))), Ok((vec![1, 2, 3], "application/pdf".to_owned())));
        assert_eq!(file(&read(3, Some(&SHA_123.to_ascii_uppercase()))), Ok((vec![1, 2, 3], "application/pdf".to_owned())), "upper-case hex");
        assert_eq!(file(&read(3, None)), Ok((vec![1, 2, 3], "application/pdf".to_owned())), "an older pi-core sends no hash");
        assert_eq!(file(&read(4, Some(SHA_123))), corrupt, "size mismatch");
        assert_eq!(file(&read(2, None)), corrupt, "size mismatch without a hash");
        let other = format!("{}0", &SHA_123[..63]);
        assert_eq!(file(&read(3, Some(&other))), corrupt, "hash mismatch");
        assert_eq!(file(&read(3, Some("abc"))), corrupt, "not a hash");
    }

    #[test]
    fn a_size_limit_refusal_carries_its_link() {
        let frame = |code: &str, details: Value| {
            json!({"type": "res", "id": "r1", "ok": false, "error": {"code": code, "message": "File is larger than 50 MiB", "details": details}})
                .to_string()
        };
        let failure = |text: String| match parse(&text) {
            Incoming::Res { outcome: Err(failure), .. } => failure,
            other => panic!("{other:?}"),
        };
        let big = failure(frame("SIZE_LIMIT", json!({"url": "/api/files/f1/signed?sig=x"})));
        assert_eq!(large_file_link(&big), Some("/api/files/f1/signed?sig=x"));
        assert_eq!(large_file_link(&failure(frame("too_large", json!({"url": "/api/files/f1/signed"})))), Some("/api/files/f1/signed"));
        assert_eq!(large_file_link(&failure(frame("SIZE_LIMIT", json!({})))), None, "no link");
        assert_eq!(large_file_link(&failure(frame("not_found", json!({"url": "/api/files/f1/signed"})))), None, "another error");
    }

    #[test]
    fn pointed_counts_every_kind() {
        let section = "<runtime_context>\n<ubotcad_pointing>\ndrawing: \"A\" (drawing 1), units mm\npointed: 2 points, 1 region, 1 markup, 1 selected object\n</ubotcad_pointing>\n</runtime_context>";
        assert_eq!(pointed_summary(section).as_deref(), Some("Đã chỉ: 2 điểm, 1 vùng, 1 đám mây, 1 đối tượng"));
        assert_eq!(pointed_summary("<runtime_context>\n<now>today</now>\n</runtime_context>"), None);
    }
}
