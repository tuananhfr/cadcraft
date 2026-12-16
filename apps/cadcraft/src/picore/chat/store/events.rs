//! What the chat socket received: `res` frames answer what [`Store`] asked, `event` frames carry
//! the runs as they go.

use std::sync::Arc;

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{AgentChoice, ChatKind, ChatMessage, DelegateCard, FileFetch, FormState, ProjectChoice, UploadStatus};

use super::super::errors;
use super::super::frames::{self, Failure, Incoming};
use super::conversation::{Chat, Entry};
use super::list::TabRef;
use super::forms::FORMS_UNSUPPORTED;
use super::{Asked, Store, TASK_FORM_UNSUPPORTED};

/// pi-core's answer to a method it does not have (`Unknown method: …`, code `not_found`).
fn unknown_method(failure: &Failure) -> bool {
    matches!(failure.code.as_str(), "unknown_method" | "method_not_found")
        || (failure.code == "not_found" && failure.message.to_ascii_lowercase().starts_with("unknown method"))
}

/// A gateway that predates the task form answers `not_found` (an unknown method, or an action
/// without a task); one that predates a form without a chat says the session id is missing.
fn task_form_unsupported(failure: &Failure) -> bool {
    matches!(failure.code.as_str(), "not_found" | "unknown_method" | "method_not_found") || missing_session(failure)
}

/// `sessionId must be a non-empty string`: a gateway that takes the task form only in a chat it has opened.
fn missing_session(failure: &Failure) -> bool {
    failure.code == "bad_request" && failure.message.starts_with("sessionId ")
}

impl Store {
    pub fn on_frame(&mut self, frame: Incoming) {
        match frame {
            Incoming::Res { id, outcome } => {
                if let Some(asked) = self.asked.remove(&id) {
                    self.on_res(asked, outcome);
                }
            }
            Incoming::Event { name, payload } => self.on_event(&name, &payload),
            Incoming::Ignored => {}
        }
    }

    fn on_res(&mut self, asked: Asked, outcome: Result<Value, Failure>) {
        match (asked, outcome) {
            (Asked::List, Ok(payload)) => {
                self.rows = frames::chat_list(&payload);
                self.listed = true;
                for chat in self.chats.values_mut().filter(|chat| chat.kind.is_none()) {
                    if let Some(row) = chat.id.as_ref().and_then(|id| self.rows.iter().find(|row| row.summary.id == *id)) {
                        chat.kind = Some(row.kind);
                        chat.drawing = row.drawing.clone();
                    }
                }
                let slots: Vec<Option<u64>> = self.chats.keys().copied().collect();
                for slot in slots {
                    self.follow_drawing(slot);
                }
            }
            (Asked::Agents, Ok(payload)) => {
                let (agents, default) = frames::agents(&payload);
                let has = |id: &String| agents.iter().any(|agent| &agent.id == id);
                let selected =
                    self.agents.selected.clone().filter(has).or(default.filter(has)).or_else(|| agents.first().map(|agent| agent.id.clone()));
                self.agents = AgentChoice { agents, selected, loaded: true };
                // The panel works with this gateway: "Giao việc" shows its templates at once.
                self.fetch_catalog_ahead();
            }
            // A pi-core without the panel's methods.
            (Asked::Agents, Err(failure)) if failure.code == "not_found" => self.unsupported = true,
            (Asked::Projects, Ok(payload)) => {
                let ubotbuild = frames::projects_from_ubotbuild(&payload);
                let projects = frames::projects(&payload);
                let listed = |id: &String| projects.iter().any(|project| &project.id == id);
                // A gid and a pi-core project id never stand for each other.
                let kept = self.projects.selected.clone().filter(|id| ubotbuild == self.projects.ubotbuild && listed(id));
                if ubotbuild {
                    self.drawing_projects.retain(|_, id| listed(id));
                } else {
                    self.drawing_projects.clear();
                }
                let dropped = kept != self.projects.selected;
                let available = !projects.is_empty();
                self.projects = ProjectChoice { projects, selected: kept, loaded: true, available, locked: false, ubotbuild };
                if dropped {
                    self.ask_list();
                }
            }
            (Asked::Projects, Err(failure)) => {
                // `not_found`: a pi-core that predates projects in the panel.
                if failure.code != "not_found" {
                    log::warn!("pi-core CAD projects: {} ({})", failure.message, failure.code);
                }
                self.projects = ProjectChoice { loaded: true, ..ProjectChoice::default() };
            }
            (Asked::History { generation, refresh }, Ok(payload)) => {
                let tasks_unsupported = self.tasks_unsupported;
                let Some(chat) = self.chat_of(generation) else { return };
                if refresh {
                    chat.reloading = false;
                }
                // A run started since the refresh was asked: its live items are newer than this history.
                if refresh && chat.running {
                    return;
                }
                let history = frames::history(&payload);
                let has_tasks = history.entries.iter().any(|entry| matches!(entry,Entry::Tool{name,..} if name=="assign_task"));
                let task_chat = chat.id.clone();
                // Tasks made from the form leave no `assign_task` in the history: they are asked for on
                // opening (or reloading) the chat, and after a run while the chat shows cards.
                let quiet_tasks = !tasks_unsupported && (!refresh || !chat.task_cards.is_empty());
                chat.entries = history.entries;
                chat.keep_live_checks();
                chat.approvals = history.approvals;
                chat.session_key = history.session_key;
                chat.auto_check = history.auto_check;
                chat.loading = false;
                if !refresh && let Some(id) = chat.id.clone() {
                    self.ask(Asked::Attach { generation }, "sessions.attach", json!({"sessionId": id}));
                }
                if (has_tasks || quiet_tasks)
                    && let Some(id) = task_chat
                    && !self.asked.values().any(|a| matches!(a, Asked::Tasks(g) | Asked::TasksQuiet(g) if *g == generation))
                {
                    let asked = if has_tasks { Asked::Tasks(generation) } else { Asked::TasksQuiet(generation) };
                    self.ask(asked, "sessions.cadTasks", json!({"sessionId":id,"action":"list"}));
                }
                // The ended run's answer is in place: a message that waited for it follows.
                if refresh {
                    self.post_next(generation);
                }
            }
            (Asked::Attach { generation }, Ok(payload)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                match frames::attach(&payload) {
                    Some(active) => {
                        chat.running = true;
                        chat.runs.insert(active.run_id);
                        chat.streaming = Some(active.streaming).filter(|text| !text.is_empty());
                        chat.approvals = active.approvals;
                        chat.settle_tools(&active.running_calls);
                    }
                    None => {
                        chat.running = false;
                        chat.settle_tools(&[]);
                        self.post_next(generation);
                    }
                }
            }
            (Asked::Run { generation }, Ok(payload)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                if let Some(run_id) = payload.get("runId").and_then(Value::as_str) {
                    chat.runs.insert(run_id.to_owned());
                }
                // Waiting messages stay queued: they go after this run's end.
                if chat.first_run {
                    chat.first_run = false;
                    chat.id = payload.get("sessionId").and_then(Value::as_str).map(str::to_owned);
                    self.ask_list();
                }
            }
            (Asked::Run { generation }, Err(failure)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                if chat.runs.is_empty() || chat.first_run {
                    chat.running = false;
                }
                chat.first_run = false;
                chat.queued.clear();
                chat.error = Some(failure.shown());
            }
            // A gateway that predates `drafts.save`: the button goes until the next connection.
            (Asked::Save { generation }, Err(failure)) if failure.code == "not_found" && failure.message.starts_with("Unknown method") => {
                self.save_unsupported = true;
                if let Some(chat) = self.chat_of(generation) {
                    chat.saving = false;
                }
            }
            (Asked::Save { generation }, outcome) => {
                let Some(chat) = self.chat_of(generation) else { return };
                chat.saving = false;
                let text = match outcome {
                    Ok(payload) => frames::saved_version(&payload),
                    Err(failure) => errors::save_refused(&failure.code, &failure.message),
                };
                chat.entries.push(Entry::Shown(ChatMessage::Assistant(text)));
            }
            (Asked::History { generation, .. } | Asked::Attach { generation }, Err(failure)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                chat.loading = false;
                chat.reloading = false;
                chat.error = Some(failure.shown());
                self.post_next(generation);
            }
            (Asked::File(file_id), Err(failure)) if frames::large_file_link(&failure).is_some() => {
                let url = frames::large_file_link(&failure).unwrap_or_default().to_owned();
                self.fetch_large(file_id, &url);
            }
            (Asked::File(file_id), outcome) => {
                let fetch = match outcome.map_err(|failure| failure.shown()).and_then(|payload| frames::file(&payload)) {
                    Ok((bytes, mime)) => FileFetch::Ready(Arc::from(bytes), mime),
                    Err(message) => FileFetch::Failed(message),
                };
                self.keep_file(file_id, fetch);
            }
            (Asked::Upload(key), Ok(payload)) => self.uploaded(key, &payload),
            (Asked::Upload(key), Err(failure)) => {
                if let Some(upload) = self.uploads.get_mut(&key) {
                    // A pi-core that predates uploads from the panel.
                    upload.status = if failure.code == "not_found" { UploadStatus::Unsupported } else { UploadStatus::Failed(failure.shown()) };
                }
            }
            (Asked::Form(instance_id), Ok(payload)) => {
                let state = self.form_answered(&instance_id, &payload);
                self.forms.insert(instance_id, state);
            }
            (Asked::Form(instance_id), Err(failure)) => {
                let state = match failure.code.as_str() {
                    // Answered on the web, or cancelled: the card closes.
                    "form_not_pending" => {
                        self.close_form(&instance_id, "");
                        FormState::Failed(failure.shown())
                    }
                    // A pi-core that predates form answers from the panel; a deleted form is `not_found` too.
                    "not_found" if failure.message.starts_with("Unknown method") => FormState::Failed(FORMS_UNSUPPORTED.to_owned()),
                    "not_found" => FormState::Failed(errors::FORM_NOT_FOUND.to_owned()),
                    _ => FormState::Failed(failure.shown()),
                };
                self.forms.insert(instance_id, state);
            }
            (Asked::Renamed, Ok(_)) => self.ask_list(),
            (Asked::Deleted(id), Ok(_)) => {
                let open: Vec<Option<u64>> =
                    self.chats.iter().filter(|(_, chat)| chat.id.as_deref() == Some(id.as_str())).map(|(slot, _)| *slot).collect();
                for slot in open {
                    self.open_in(slot, None);
                }
                self.rows.retain(|row| row.summary.id != id);
                if let Some(hits) = &mut self.search_results {
                    hits.retain(|hit| hit.id != id);
                }
                self.ask_list();
            }
            (Asked::Search(generation), outcome) => {
                if generation == self.search_generation {
                    self.search_results = Some(outcome.map(|payload| frames::search_hits(&payload)).unwrap_or_else(|failure| {
                        log::warn!("pi-core chat search: {} ({})", failure.message, failure.code);
                        Vec::new()
                    }));
                }
            }
            (Asked::DrawingChat(generation), Ok(payload)) => {
                // The tab's chat is replaced only while nothing was said in it; an old chat never opens this way.
                if let Some(row) = frames::drawing_chat(&payload).filter(|row| row.kind == ChatKind::Drafter)
                    && let Some(slot) = self.slot_of(generation)
                    && self.chats.get(&slot).is_some_and(Chat::untouched)
                {
                    self.open_found_chat(slot, row);
                }
            }
            (Asked::CadCheck { generation, .. }, Ok(payload)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                if let Some(auto) = payload.get("auto").and_then(Value::as_bool) {
                    chat.auto_check = Some(auto);
                }
                if let Some(check) = payload.get("checkId").and_then(Value::as_str).filter(|id| !id.is_empty()) {
                    chat.on_check(frames::running_check(check));
                }
            }
            (Asked::CadCheck { generation, auto }, Err(failure)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                if let Some(on) = auto {
                    chat.auto_check = Some(!on);
                }
                chat.error = Some(failure.shown());
            }
            // `not_found`: a gateway that predates the method; the loaded list is all there is.
            (Asked::DrawingChat(_), Err(failure)) if failure.code == "not_found" => {}
            (Asked::List | Asked::Agents | Asked::Other | Asked::Renamed | Asked::Deleted(_) | Asked::DrawingChat(_), Err(failure)) => {
                log::warn!("pi-core chat: {} ({})", failure.message, failure.code);
            }
            (Asked::Tasks(generation), Ok(payload)) => {
                if let Some(chat) = self.chat_of(generation)
                    && let Some(cards) = payload.get("tasks").and_then(Value::as_array)
                {
                    chat.task_cards = cards.clone();
                    chat.error = None;
                }
            }
            (Asked::TasksQuiet(generation), Ok(payload)) => {
                if let Some(chat) = self.chat_of(generation)
                    && let Some(cards) = payload.get("tasks").and_then(Value::as_array)
                {
                    chat.task_cards = cards.clone();
                }
            }
            // A gateway without task cards stops being asked until the next connection; a chat that
            // has none to show says nothing.
            (Asked::TasksQuiet(_), Err(failure)) => {
                log::debug!("pi-core CAD tasks: {} ({})", failure.message, failure.code);
                if unknown_method(&failure) {
                    self.tasks_unsupported = true;
                }
            }
            (Asked::TaskCatalog(generation), outcome) => {
                // The tab of the chat that asked, while that chat is still open.
                let tab = self.slot_of(generation).map(|slot| slot.and_then(|uid| self.tabs.get(&uid)).map(TabRef::cad_tab));
                let outcome = outcome.map(|payload| payload.get("catalog").and_then(Value::as_array).cloned());
                let unsupported = match &outcome {
                    // A gateway that predates the action answers as for a task it does not know.
                    Ok(None) => true,
                    Ok(Some(_)) => false,
                    Err(failure) => task_form_unsupported(failure),
                };
                self.catalog_unsupported |= unsupported;
                if let (Ok(Some(catalog)), Some(tab)) = (&outcome, tab) {
                    self.catalog_ahead = Some((tab, catalog.clone()));
                }
                let Some(chat) = self.chat_of(generation) else { return };
                match outcome {
                    Ok(Some(catalog)) => {
                        chat.task_catalog = Some(catalog);
                        chat.task_form_error = None;
                    }
                    Err(failure) if !unsupported => chat.task_form_error = Some(failure.shown()),
                    _ => chat.task_form_error = Some(TASK_FORM_UNSUPPORTED.to_owned()),
                }
            }
            (Asked::TaskCreate(generation), outcome) => {
                let Some(chat) = self.chat_of(generation) else { return };
                let opening = chat.opening.take();
                let answer = outcome.map(|payload| {
                    let cards = payload.get("tasks").and_then(Value::as_array).cloned();
                    (cards, payload.get("sessionId").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_owned))
                });
                let mut opened = false;
                match answer {
                    // A new chat takes the session pi-core opened for the task, as from its first run.
                    Ok((Some(cards), session)) if opening.is_none() || session.is_some() => {
                        chat.task_cards = cards;
                        chat.task_form_error = None;
                        if let (Some((agent_id, project)), Some(id)) = (opening.clone(), session) {
                            chat.id = Some(id);
                            chat.agent_id = Some(agent_id);
                            chat.project_id = project;
                            opened = true;
                        }
                    }
                    Ok(_) => chat.task_form_error = Some(TASK_FORM_UNSUPPORTED.to_owned()),
                    // Without a chat, a gateway that predates `newChat` asks for the session id.
                    Err(failure) if opening.is_some() && (unknown_method(&failure) || missing_session(&failure)) => {
                        chat.task_form_error = Some(TASK_FORM_UNSUPPORTED.to_owned());
                    }
                    // The catalog answered, so this gateway has the form: its refusal is about this task or chat.
                    Err(failure) => chat.task_form_error = Some(failure.shown()),
                }
                if opened {
                    self.ask_list();
                }
                // Messages sent meanwhile go to the chat now opened (or open one of their own).
                if opening.is_some() {
                    self.post_next(generation);
                }
            }
            (Asked::Tasks(generation), Err(failure)) => {
                if let Some(chat) = self.chat_of(generation) {
                    chat.error = Some(failure.message);
                }
            }
            (Asked::Other, Ok(_)) => {}
        }
    }

    fn on_event(&mut self, name: &str, payload: &Value) {
        // Uploads outlive the chat they were added in, or start with none open.
        if name == "file.progress" {
            if let Some((id, status, error)) = frames::file_progress(payload) {
                self.progress(&id, &status, error);
            }
            return;
        }
        if let Some(state) = name.strip_prefix("cad.check.") {
            self.on_check_event(state, payload);
            return;
        }
        let run_id = payload.get("runId").and_then(Value::as_str).unwrap_or_default();
        if name == "run.started" {
            let key = payload.get("sessionKey").and_then(Value::as_str);
            for chat in self.chats.values_mut() {
                if chat.runs.contains(run_id) || (key.is_some() && key == chat.session_key.as_deref()) {
                    chat.runs.insert(run_id.to_owned());
                    chat.session_key = key.map(str::to_owned).or(chat.session_key.take());
                    chat.running = true;
                    chat.error = None;
                }
            }
            return;
        }
        // Each chat that owns the run, whichever tab is in view (two tabs may show one chat).
        let owners: Vec<u64> = self.chats.values().filter(|chat| chat.runs.contains(run_id)).map(|chat| chat.generation).collect();
        for generation in owners {
            self.on_run_event(generation, name, run_id, payload);
        }
    }

    /// `cad.check.started` and `cad.check.ended` name their chat, not a run: every tab showing that
    /// chat takes them, whichever tab is in view.
    fn on_check_event(&mut self, state: &str, payload: &Value) {
        let text = |key: &str| payload.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
        let (Some(session), Some(check)) = (text("sessionId"), text("checkId")) else { return };
        let report = match state {
            "started" => frames::running_check(check),
            "ended" => match frames::check_report(check, payload) {
                Some(report) => report,
                None => return,
            },
            _ => return,
        };
        for chat in self.chats.values_mut().filter(|chat| chat.id.as_deref() == Some(session)) {
            chat.on_check(report.clone());
        }
    }

    fn on_run_event(&mut self, generation: u64, name: &str, run_id: &str, payload: &Value) {
        let Some(chat) = self.chat_of(generation) else { return };
        let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        match name {
            "text.delta" => chat.streaming.get_or_insert_with(String::new).push_str(&text("delta")),
            "tool.start" => {
                chat.flush_streaming();
                let (call_id, name) = (text("toolCallId"), text("toolName"));
                chat.entries.push(if name == frames::DELEGATE_TOOL {
                    Entry::Delegate(DelegateCard { call_id, tasks: Vec::new() })
                } else {
                    Entry::Tool { call_id, name, drawing: None, ok: None, detail: String::new() }
                });
            }
            "delegate.started" | "delegate.event" | "delegate.ended" => chat.on_delegate_event(name, payload),
            "tool.end" if text("toolName") == frames::DELEGATE_TOOL => {
                let call = text("toolCallId");
                if chat.delegate(&call).is_none() {
                    chat.entries.push(Entry::Delegate(DelegateCard { call_id: call.clone(), tasks: Vec::new() }));
                }
                if let Some(card) = chat.delegate(&call) {
                    frames::delegate_results(card, payload.get("details"));
                }
            }
            "tool.end" => {
                let call = text("toolCallId");
                let failed = payload.get("isError") == Some(&Value::Bool(true));
                let at = chat.entries.iter().rposition(|entry| matches!(entry, Entry::Tool { call_id, .. } if *call_id == call));
                match (frames::tool_form(&text("toolName"), payload.get("details")), at) {
                    (Some(card), Some(at)) => chat.entries[at] = Entry::Shown(ChatMessage::Form(card)),
                    (Some(card), None) => chat.entries.push(Entry::Shown(ChatMessage::Form(card))),
                    (None, Some(at)) => {
                        if let Entry::Tool { ok, detail, .. } = &mut chat.entries[at] {
                            *ok = Some(!failed);
                            *detail = text("errorText");
                        }
                    }
                    (None, None) => {}
                }
                chat.entries.extend(frames::files(payload.get("details")).into_iter().map(Entry::Shown));
            }
            "file.created" => {
                let file = payload.get("file").map(|file| json!({"files": [file]}));
                chat.entries.extend(frames::files(file.as_ref()).into_iter().map(Entry::Shown));
            }
            "approval.requested" => {
                if let Some(approval) = payload.get("approval").and_then(frames::approval)
                    && !chat.approvals.iter().any(|known| known.id == approval.id)
                {
                    chat.approvals.push(approval);
                }
            }
            "approval.resolved" => {
                let id = text("approvalId");
                chat.approvals.retain(|approval| approval.id != id);
            }
            "run.end" => self.run_ended(generation, run_id, payload),
            _ => {}
        }
    }

    fn run_ended(&mut self, generation: u64, run_id: &str, payload: &Value) {
        let in_view = self.slot_of(generation) == Some(self.slot());
        let Some(chat) = self.chat_of(generation) else { return };
        let final_text = payload.get("text").and_then(Value::as_str).unwrap_or_default();
        // Attached after the reply was written: only run.end carries it.
        if !chat.flush_streaming()
            && !final_text.is_empty()
            && chat.entries.last() != Some(&Entry::Shown(ChatMessage::Assistant(final_text.to_owned())))
        {
            chat.entries.push(Entry::Shown(ChatMessage::Assistant(final_text.to_owned())));
        }
        chat.runs.remove(run_id);
        chat.running = false;
        chat.unread |= !in_view;
        chat.approvals.clear();
        if payload.get("status").and_then(Value::as_str) == Some("error") {
            let error = payload.get("error").filter(|error| error.is_object());
            let text = |key: &str| error.and_then(|error| error.get(key)).and_then(Value::as_str).unwrap_or_default();
            chat.error = Some(match error {
                Some(_) => errors::shown(text("code"), text("message")),
                None => errors::RUN_FAILED.to_owned(),
            });
        }
        let id = chat.id.clone();
        chat.reloading = id.is_some();
        self.ask_list();
        // History names each call's drawing and holds the results, which live events leave out.
        match id {
            Some(id) => self.ask(Asked::History { generation, refresh: true }, "sessions.history", json!({"sessionId": id})),
            None => self.post_next(generation),
        }
    }
}
