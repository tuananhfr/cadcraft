//! The panel's chat state, built from `res` and `event` frames on the UI thread. It does no I/O:
//! the requests it wants sent wait in [`Store::take_outbox`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use serde_json::{Value, json};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cadcraft_ui_egui::assistant::{
    AgentChoice, Approval, ApprovalDecision, ChatLink, ChatMessage, ChatSummary, Conversation, DelegateCard, DelegateStatus, FileFetch, FormState,
    ProjectChoice, SearchHit, StepStatus, Upload, UploadStatus,
};

use super::errors;
use super::frames::{self, ChatRow, Failure, Incoming};

/// Fetched files kept in memory; the oldest go first past this.
const FILE_CACHE_BYTES: usize = 256 * 1024 * 1024;
/// pi-core's cap for a panel upload; its base64 must also fit one chat socket frame.
const UPLOAD_MAX_BYTES: usize = 50 * 1024 * 1024;
/// `file.progress` of ids not known yet: extraction may end before the upload's answer arrives.
const EARLY_PROGRESS: usize = 32;
const OFFLINE: &str = "Mất kết nối pi-core.";
const FORMS_UNSUPPORTED: &str = "Máy chủ pi-core chưa nhận biểu mẫu từ UbotCAD; điền trên web.";
/// Steps kept per delegated task; the oldest go first.
const MAX_STEPS: usize = 50;

/// One item of the open chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Shown(ChatMessage),
    /// A tool call, kept by id so its end can update it, with the tab id its `drawing` argument named.
    Tool {
        call_id: String,
        name: String,
        drawing: Option<String>,
        ok: Option<bool>,
        detail: String,
    },
    /// A `delegate` call, kept by id so its tasks' events can update it.
    Delegate(DelegateCard),
}

/// What a request in flight was for. Chat requests carry the chat's generation, so the answer
/// to a chat the user has since left is dropped.
enum Asked {
    List,
    Agents,
    Projects,
    History {
        generation: u64,
        refresh: bool,
    },
    Attach {
        generation: u64,
    },
    Run {
        generation: u64,
    },
    /// `drafts.save` of the chat with this generation.
    Save {
        generation: u64,
    },
    File(String),
    /// `files.upload` of the upload with this local key.
    Upload(u64),
    /// `forms.submit` of the form card with this instance id.
    Form(String),
    Renamed,
    /// `sessions.delete` of the chat with this id.
    Deleted(String),
    /// `sessions.search`, with the search's generation: only the latest search's answer is shown.
    Search(u64),
    /// `sessions.drawingChat` for the drawing in view at this `drawing_generation`.
    DrawingChat(u64),
    /// Abort and approve: pi-core's events report what they changed.
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    /// No connection has been made yet.
    Waiting,
    Online,
    Offline,
}

#[derive(Default)]
struct Chat {
    id: Option<String>,
    generation: u64,
    /// pi-core refuses a run that names another agent than the chat's own.
    agent_id: Option<String>,
    /// The CAD project the chat belongs to: only such a chat saves a drawing version.
    project_id: Option<String>,
    /// A `drafts.save` is in flight.
    saving: bool,
    /// Matches `run.started` of runs begun elsewhere (the web app).
    session_key: Option<String>,
    /// Events name only their run.
    runs: HashSet<String>,
    entries: Vec<Entry>,
    streaming: Option<String>,
    running: bool,
    approvals: Vec<Approval>,
    loading: bool,
    error: Option<String>,
    /// A new chat's first run is in flight: until it returns the session id, more texts wait.
    first_run: bool,
    /// Messages waiting for the new chat's id.
    queued: Vec<Queued>,
}

/// A message sent before its new chat had an id.
struct Queued {
    text: String,
    key: String,
    pointing: Option<Value>,
    files: Vec<String>,
}

impl Chat {
    fn flush_streaming(&mut self) -> bool {
        match self.streaming.take() {
            Some(text) if !text.is_empty() => {
                self.entries.push(Entry::Shown(ChatMessage::Assistant(text)));
                true
            }
            _ => false,
        }
    }

    fn settle_tools(&mut self, running: &[String]) {
        for entry in &mut self.entries {
            // A call with no stored result that is not running never finished.
            match entry {
                Entry::Tool { call_id, ok: ok @ None, .. } if !running.contains(call_id) => *ok = Some(false),
                Entry::Delegate(card) if !running.contains(&card.call_id) => {
                    for task in card.tasks.iter_mut().filter(|task| task.status == DelegateStatus::Running) {
                        task.status = DelegateStatus::Interrupted;
                    }
                }
                _ => {}
            }
        }
    }

    fn delegate(&mut self, call_id: &str) -> Option<&mut DelegateCard> {
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Delegate(card) if card.call_id == call_id => Some(card),
            _ => None,
        })
    }

    /// `delegate.started`, `delegate.event` and `delegate.ended`: one task of a `delegate` call.
    fn on_delegate_event(&mut self, name: &str, payload: &Value) {
        let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let Some(card) = self.delegate(text("toolCallId")) else { return };
        let Some(task) = frames::delegate_task(card, payload.get("index").and_then(Value::as_u64)) else { return };
        match name {
            "delegate.started" => {
                if !text("agentName").is_empty() {
                    task.agent = text("agentName").to_owned();
                }
                task.status = DelegateStatus::Running;
                task.started_ms = now_ms();
            }
            "delegate.event" => {
                let status = match text("status") {
                    "running" => StepStatus::Running,
                    "done" => StepStatus::Done,
                    "error" => StepStatus::Error,
                    _ => return,
                };
                let tool = text("toolName");
                let open = task.steps.iter_mut().rev().find(|(name, step)| name == tool && *step == StepStatus::Running);
                match open {
                    Some(step) if status != StepStatus::Running => step.1 = status,
                    _ => {
                        task.steps.push((tool.to_owned(), status));
                        if task.steps.len() > MAX_STEPS {
                            task.steps.remove(0);
                        }
                    }
                }
            }
            _ => {
                if let Some(status) = frames::delegate_status(text("status"), None) {
                    task.status = status;
                }
            }
        }
    }
}

fn now_ms() -> Option<u64> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// `agent.run`'s params. A pi-core that predates pointing ignores `cadPointing`.
fn run_params(agent_id: &str, text: &str, key: String, pointing: Option<Value>, files: &[String]) -> Value {
    let mut params = json!({"agentId": agent_id, "text": text, "idempotencyKey": key});
    if let Some(pointing) = pointing {
        params["cadPointing"] = pointing;
    }
    if !files.is_empty() {
        params["attachments"] = json!(files);
    }
    params
}

pub struct Store {
    paired: bool,
    replaced: bool,
    unsupported: bool,
    connection: Connection,
    next_id: u64,
    next_generation: u64,
    asked: HashMap<String, Asked>,
    outbox: Vec<String>,
    chats: Vec<ChatRow>,
    agents: AgentChoice,
    /// `locked` is worked out from the open chat when read.
    projects: ProjectChoice,
    chat: Option<Chat>,
    files: HashMap<String, FileFetch>,
    file_order: VecDeque<String>,
    file_bytes: usize,
    next_upload: u64,
    uploads: HashMap<u64, Upload>,
    /// pi-core file id -> local upload key.
    upload_ids: HashMap<String, u64>,
    /// File id, status and error of progress events for ids not known yet, newest last.
    early_progress: VecDeque<(String, String, Option<String>)>,
    /// Form card instance id -> how its answer stands.
    forms: HashMap<String, FormState>,
    search_generation: u64,
    search_results: Option<Vec<SearchHit>>,
    /// A `sessions.list` answer has arrived: chats can be matched to the drawing in view.
    listed: bool,
    /// The drawing key and, while the key is not in the file, the path hash of the tab in view.
    drawing: Option<(String, Option<String>)>,
    /// The chat of the drawing in view the panel offers, when it did not open it.
    drawing_chat: Option<String>,
    /// The drawing in view was matched to its chat since it came into view.
    drawing_decided: bool,
    /// Counts the changes of the drawing in view: an answer about an earlier one is dropped.
    drawing_generation: u64,
    /// The gateway on this connection predates `drafts.save`.
    save_unsupported: bool,
}

impl Store {
    pub fn new(paired: bool) -> Self {
        Store {
            paired,
            replaced: false,
            unsupported: false,
            connection: Connection::Waiting,
            next_id: 0,
            next_generation: 0,
            asked: HashMap::new(),
            outbox: Vec::new(),
            chats: Vec::new(),
            agents: AgentChoice::default(),
            projects: ProjectChoice::default(),
            chat: None,
            files: HashMap::new(),
            file_order: VecDeque::new(),
            file_bytes: 0,
            next_upload: 0,
            uploads: HashMap::new(),
            upload_ids: HashMap::new(),
            early_progress: VecDeque::new(),
            forms: HashMap::new(),
            search_generation: 0,
            search_results: None,
            listed: false,
            drawing: None,
            drawing_chat: None,
            drawing_decided: false,
            drawing_generation: 0,
            save_unsupported: false,
        }
    }

    /// The frames to send, oldest first.
    pub fn take_outbox(&mut self) -> Vec<String> {
        std::mem::take(&mut self.outbox)
    }

    fn ask(&mut self, asked: Asked, method: &str, params: Value) {
        self.next_id += 1;
        let id = format!("c{}", self.next_id);
        self.outbox.push(frames::request(&id, method, params));
        self.asked.insert(id, asked);
    }

    fn online(&self) -> bool {
        self.connection == Connection::Online
    }

    /// `sessions.list` of the selected project; without one pi-core lists the chats outside any project.
    fn ask_list(&mut self) {
        let params = match &self.projects.selected {
            Some(id) => json!({"projectId": id}),
            None => json!({}),
        };
        self.ask(Asked::List, "sessions.list", params);
    }

    pub fn link(&self) -> ChatLink {
        if !self.paired {
            ChatLink::Unpaired
        } else if self.replaced {
            ChatLink::Replaced
        } else if self.unsupported {
            ChatLink::Unsupported
        } else {
            match self.connection {
                Connection::Waiting => ChatLink::Connecting,
                Connection::Online => ChatLink::Online,
                Connection::Offline => ChatLink::Offline,
            }
        }
    }

    pub fn set_replaced(&mut self, replaced: bool) {
        self.replaced = replaced;
    }

    pub fn set_unsupported(&mut self) {
        self.unsupported = true;
    }

    pub fn lost(&mut self) {
        self.connection = Connection::Offline;
        self.fail_in_flight();
    }

    /// Uploads and form answers whose answer went with the connection.
    fn fail_in_flight(&mut self) {
        for upload in self.uploads.values_mut() {
            if upload.status == UploadStatus::Uploading {
                upload.status = UploadStatus::Failed(OFFLINE.to_owned());
            }
        }
        for state in self.forms.values_mut() {
            if *state == FormState::Sending {
                *state = FormState::Failed(OFFLINE.to_owned());
            }
        }
    }

    /// A connection is up: what was asked on the last one is lost, so the list, the agents, the
    /// projects and the open chat are asked again (its history, then attach, which subscribes this connection).
    pub fn connected(&mut self) {
        self.connection = Connection::Online;
        self.asked.clear();
        self.fail_in_flight();
        self.files.retain(|_, fetch| *fetch != FileFetch::Pending);
        self.ask_list();
        self.ask(Asked::Agents, "agents.cad", json!({}));
        self.ask(Asked::Projects, "projects.cad", json!({}));
        self.save_unsupported = false;
        let Some(chat) = &mut self.chat else { return };
        chat.saving = false;
        if chat.first_run {
            // Its answer went with the connection; the chat's id is unknown.
            chat.first_run = false;
            chat.running = false;
            chat.queued.clear();
        }
        if let Some(id) = chat.id.clone() {
            chat.loading = true;
            let generation = chat.generation;
            self.ask(Asked::History { generation, refresh: false }, "sessions.history", json!({"sessionId": id}));
        }
    }

    pub fn chats(&self) -> Vec<ChatSummary> {
        self.chats.iter().map(|row| ChatSummary { this_drawing: self.of_drawing(row), ..row.summary.clone() }).collect()
    }

    /// Whether `row`'s drawing is the one in view: the same key, or the same file before its key was saved.
    fn of_drawing(&self, row: &ChatRow) -> bool {
        let (Some((key, path_hash)), Some(drawing)) = (&self.drawing, &row.drawing) else { return false };
        drawing.key == *key || (path_hash.is_some() && drawing.path_hash == *path_hash)
    }

    /// The tab in view changed to the drawing `key` (with its path hash while the key is not in the file).
    pub fn set_drawing(&mut self, drawing: Option<(String, Option<String>)>) {
        if self.drawing != drawing {
            self.drawing = drawing;
            self.drawing_chat = None;
            self.drawing_decided = false;
            self.drawing_generation += 1;
        }
    }

    /// Asks pi-core for the newest chat of the drawing in view in any project: the loaded list
    /// holds one project's chats.
    pub fn ask_drawing_chat(&mut self) {
        let Some((key, path_hash)) = self.drawing.clone() else { return };
        if !self.online() {
            return;
        }
        let mut params = json!({"key": key});
        if let Some(path_hash) = path_hash {
            params["pathHash"] = json!(path_hash);
        }
        self.ask(Asked::DrawingChat(self.drawing_generation), "sessions.drawingChat", params);
    }

    /// Opens `row`, the drawing's chat pi-core found outside the loaded list, as a pick from the
    /// history does; it is listed until its project's list arrives.
    fn open_found_chat(&mut self, row: ChatRow) {
        let id = row.summary.id.clone();
        if self.open_id() == Some(id.as_str()) {
            return;
        }
        self.chats.retain(|known| known.summary.id != id);
        self.chats.insert(0, row);
        self.drawing_chat = None;
        self.open_chat(Some(&id));
    }

    /// `sessions.list` again; the loaded list stays until its answer.
    pub fn reload_chats(&mut self) {
        if self.online() {
            self.ask_list();
        }
    }

    /// The tab in view took drawing key `key` from its file's chat; it stays matched.
    pub fn adopted(&mut self, key: String) {
        if let Some((current, _)) = &mut self.drawing {
            *current = key;
        }
    }

    /// True once per drawing in view, as soon as the chat list is known: the time to match it to its chat.
    pub fn take_undecided(&mut self) -> bool {
        let due = self.listed && self.drawing.is_some() && !self.drawing_decided;
        self.drawing_decided |= due;
        due
    }

    /// The newest chat whose drawing is `key`; else, for a file whose key is not saved yet, the
    /// newest chat of the same file, with the key to adopt.
    pub fn chat_for_drawing(&self, key: &str, path_hash: Option<&str>) -> Option<(String, Option<String>)> {
        let newest = |rows: Vec<&ChatRow>| rows.into_iter().rev().max_by(|a, b| a.summary.updated.cmp(&b.summary.updated)).cloned();
        let by_key = newest(self.chats.iter().filter(|row| row.drawing.as_ref().is_some_and(|d| d.key == key)).collect());
        if let Some(row) = by_key {
            return Some((row.summary.id, None));
        }
        let path_hash = path_hash?;
        let row = newest(self.chats.iter().filter(|row| row.drawing.as_ref().is_some_and(|d| d.path_hash.as_deref() == Some(path_hash))).collect())?;
        Some((row.summary.id, row.drawing.map(|d| d.key)))
    }

    /// No chat is running and no new chat's first run is in flight, so the panel may switch chats.
    pub fn idle(&self) -> bool {
        self.chat.as_ref().is_none_or(|chat| !chat.running && !chat.first_run)
    }

    /// The id of the open chat, once pi-core gave it one.
    pub fn open_id(&self) -> Option<&str> {
        self.chat.as_ref().and_then(|chat| chat.id.as_deref())
    }

    /// Offers chat `id` as the drawing's chat instead of opening it.
    pub fn offer_drawing_chat(&mut self, id: String) {
        self.drawing_chat = Some(id);
    }

    /// The offered chat of the drawing in view, while another chat is open.
    pub fn drawing_chat(&self) -> Option<ChatSummary> {
        let id = self.drawing_chat.as_deref().filter(|id| self.open_id() != Some(id))?;
        self.chats().into_iter().find(|chat| chat.id == id)
    }

    /// The open chat, with tab ids resolved through `titles` (tab id -> title).
    pub fn current(&self, titles: &HashMap<String, String>) -> Option<Conversation> {
        let chat = self.chat.as_ref()?;
        let messages = chat
            .entries
            .iter()
            .map(|entry| match entry {
                Entry::Shown(message) => message.clone(),
                Entry::Tool { name, drawing, ok, detail, .. } => ChatMessage::Tool {
                    name: name.clone(),
                    drawing_title: drawing.as_ref().and_then(|id| titles.get(id)).cloned(),
                    ok: *ok,
                    detail: detail.clone(),
                },
                Entry::Delegate(card) => ChatMessage::Delegate(card.clone()),
            })
            .collect();
        Some(Conversation {
            id: chat.id.clone(),
            messages,
            streaming: chat.streaming.clone(),
            running: chat.running,
            approvals: chat.approvals.clone(),
            loading: chat.loading,
            error: chat.error.clone(),
        })
    }

    pub fn open_chat(&mut self, id: Option<&str>) {
        self.next_generation += 1;
        let generation = self.next_generation;
        let row = id.and_then(|id| self.chats.iter().find(|row| row.summary.id == id));
        let agent_id = row.map(|row| row.agent_id.clone()).filter(|id| !id.is_empty());
        // An existing chat keeps its project: the picker shows it, and the list follows it.
        let project = row.map(|row| row.summary.project_id.clone());
        let project_id = project.clone().flatten();
        self.chat = Some(Chat { id: id.map(str::to_owned), generation, agent_id, project_id, loading: id.is_some(), ..Chat::default() });
        if let Some(project) = project
            && project != self.projects.selected
        {
            self.projects.selected = project;
            if self.online() {
                self.ask_list();
            }
        }
        if let Some(id) = id
            && self.online()
        {
            self.ask(Asked::History { generation, refresh: false }, "sessions.history", json!({"sessionId": id}));
        }
    }

    pub fn rename_chat(&mut self, id: &str, title: &str) {
        let title = title.trim();
        if self.online() && !title.is_empty() {
            self.ask(Asked::Renamed, "sessions.rename", json!({"sessionId": id, "title": title}));
        }
    }

    pub fn delete_chat(&mut self, id: &str) {
        if self.online() {
            self.ask(Asked::Deleted(id.to_owned()), "sessions.delete", json!({"sessionId": id}));
        }
    }

    /// Searches the user's chats; an empty query only clears the results (pi-core refuses it).
    pub fn search(&mut self, query: &str) {
        self.search_generation += 1;
        self.search_results = None;
        let query = query.trim();
        if self.online() && !query.is_empty() {
            self.ask(Asked::Search(self.search_generation), "sessions.search", json!({"query": query}));
        }
    }

    pub fn search_results(&self) -> Option<Vec<SearchHit>> {
        self.search_results.clone()
    }

    /// Sends `text` with `key` as its idempotency key, what the user pointed at and the ready
    /// uploads `files` (pi-core file ids); a new chat starts when none is open.
    pub fn send(&mut self, text: &str, key: String, pointing: Option<Value>, files: &[String]) {
        if !self.online() || (text.trim().is_empty() && files.is_empty()) {
            return;
        }
        let attached: Vec<ChatMessage> = files.iter().map(|id| self.attached(id)).collect();
        let selected = self.agents.selected.clone();
        let project = self.projects.selected.clone();
        let chat = self.chat.get_or_insert_with(|| {
            self.next_generation += 1;
            Chat { generation: self.next_generation, ..Chat::default() }
        });
        let Some(agent_id) = chat.agent_id.clone().or(selected) else {
            chat.error = Some(errors::NO_AGENT.to_owned());
            return;
        };
        chat.flush_streaming();
        if !text.trim().is_empty() {
            chat.entries.push(Entry::Shown(ChatMessage::User(text.to_owned())));
        }
        chat.entries.extend(attached.into_iter().map(Entry::Shown));
        chat.error = None;
        if chat.first_run {
            chat.queued.push(Queued { text: text.to_owned(), key, pointing, files: files.to_vec() });
            return;
        }
        chat.running = true;
        chat.agent_id = Some(agent_id.clone());
        let mut params = run_params(&agent_id, text, key, pointing, files);
        match &chat.id {
            Some(id) => params["sessionId"] = json!(id),
            None => {
                chat.first_run = true;
                if let Some(project) = &project {
                    params["projectId"] = json!(project);
                }
                chat.project_id = project;
            }
        }
        let generation = chat.generation;
        self.ask(Asked::Run { generation }, "agent.run", params);
    }

    /// The chat item of attached file `id`, from its upload.
    fn attached(&self, id: &str) -> ChatMessage {
        let upload = self.upload_ids.get(id).and_then(|key| self.uploads.get(key));
        ChatMessage::File {
            id: id.to_owned(),
            name: upload.map_or_else(|| id.to_owned(), |upload| upload.name.clone()),
            mime: upload.map(|upload| upload.mime.clone()).unwrap_or_default(),
            size: upload.map_or(0, |upload| upload.size),
        }
    }

    /// Starts uploading `name` for the next message (into the open chat's organisation, else the
    /// selected agent's); returns the key its state is read by.
    pub fn upload(&mut self, name: &str, bytes: &[u8]) -> u64 {
        self.next_upload += 1;
        let key = self.next_upload;
        let status = if !self.online() {
            UploadStatus::Failed(OFFLINE.to_owned())
        } else if bytes.len() > UPLOAD_MAX_BYTES {
            UploadStatus::Failed("Tệp lớn hơn 50 MB.".to_owned())
        } else {
            UploadStatus::Uploading
        };
        let start = status == UploadStatus::Uploading;
        self.uploads.insert(key, Upload { name: name.to_owned(), mime: String::new(), size: bytes.len() as u64, status });
        if start {
            let mut params = json!({"name": name, "data": STANDARD.encode(bytes)});
            if let Some(id) = self.chat.as_ref().and_then(|chat| chat.id.clone()) {
                params["sessionId"] = json!(id);
            }
            if let Some(agent_id) = self.chat.as_ref().and_then(|chat| chat.agent_id.clone()).or_else(|| self.agents.selected.clone()) {
                params["agentId"] = json!(agent_id);
            }
            self.ask(Asked::Upload(key), "files.upload", params);
        }
        key
    }

    pub fn upload_state(&self, key: u64) -> Option<Upload> {
        self.uploads.get(&key).cloned()
    }

    pub fn forget_upload(&mut self, key: u64) {
        self.uploads.remove(&key);
        self.upload_ids.retain(|_, known| *known != key);
    }

    fn uploaded(&mut self, key: u64, payload: &Value) {
        let Some(upload) = self.uploads.get_mut(&key) else { return };
        let (id, extract_status) = match frames::uploaded(payload) {
            Ok(answer) => answer,
            Err(message) => {
                upload.status = UploadStatus::Failed(message);
                return;
            }
        };
        if let Some(mime) = payload.get("mime").and_then(Value::as_str) {
            upload.mime = mime.to_owned();
        }
        if let Some(size) = payload.get("size").and_then(Value::as_u64) {
            upload.size = size;
        }
        upload.status = UploadStatus::Processing;
        self.upload_ids.insert(id.clone(), key);
        self.progress(&id, &extract_status, None);
        let early: Vec<_> = self.early_progress.iter().filter(|(known, ..)| *known == id).cloned().collect();
        self.early_progress.retain(|(known, ..)| *known != id);
        for (_, status, error) in early {
            self.progress(&id, &status, error);
        }
    }

    /// File `id`'s extraction reached `status`.
    fn progress(&mut self, id: &str, status: &str, error: Option<String>) {
        let Some(upload) = self.upload_ids.get(id).and_then(|key| self.uploads.get_mut(key)) else {
            if self.early_progress.len() == EARLY_PROGRESS {
                self.early_progress.pop_front();
            }
            self.early_progress.push_back((id.to_owned(), status.to_owned(), error));
            return;
        };
        match status {
            "ready" => upload.status = UploadStatus::Ready(id.to_owned()),
            "failed" | "unsupported" => upload.status = UploadStatus::Failed(error.unwrap_or_else(|| "Tệp này không đọc được.".to_owned())),
            _ => {}
        }
    }

    /// Sends the answers to form card `instance_id`.
    pub fn submit_form(&mut self, instance_id: &str, values: Value) {
        if !self.online() {
            self.forms.insert(instance_id.to_owned(), FormState::Failed(OFFLINE.to_owned()));
            return;
        }
        self.forms.insert(instance_id.to_owned(), FormState::Sending);
        self.ask(Asked::Form(instance_id.to_owned()), "forms.submit", json!({"instanceId": instance_id, "values": values}));
    }

    pub fn form_state(&self, instance_id: &str) -> FormState {
        self.forms.get(instance_id).cloned().unwrap_or_default()
    }

    /// The open chat and the position of its card `instance_id`, if it has that card.
    fn form_card(&mut self, instance_id: &str) -> Option<(&mut Chat, usize)> {
        let chat = self.chat.as_mut()?;
        let at = chat.entries.iter().position(|entry| matches!(entry, Entry::Shown(ChatMessage::Form(card)) if card.instance_id == instance_id))?;
        Some((chat, at))
    }

    /// Card `instance_id` is answered with `answer` (empty: closed, the answer unknown here).
    fn close_form(&mut self, instance_id: &str, answer: &str) {
        if let Some((chat, at)) = self.form_card(instance_id)
            && let Entry::Shown(ChatMessage::Form(card)) = &mut chat.entries[at]
        {
            card.submitted = Some(answer.to_owned());
        }
    }

    /// `forms.submit`'s answer: the posted answers start a turn, as a message the user sent.
    fn form_answered(&mut self, instance_id: &str, payload: &Value) -> FormState {
        match payload.get("status").and_then(Value::as_str) {
            Some("submitted") => {
                let message = payload.get("message").and_then(Value::as_str).unwrap_or_default().to_owned();
                self.close_form(instance_id, &message);
                if let Some((chat, _)) = self.form_card(instance_id) {
                    chat.flush_streaming();
                    chat.entries.push(Entry::Shown(ChatMessage::User(message)));
                    if let Some(run_id) = payload.get("runId").and_then(Value::as_str) {
                        chat.runs.insert(run_id.to_owned());
                    }
                    chat.running = true;
                    chat.error = None;
                }
                FormState::Submitted
            }
            Some("invalid") => FormState::Invalid(frames::field_errors(payload)),
            _ => FormState::Failed(errors::FORM_ANSWER_UNKNOWN.to_owned()),
        }
    }

    /// Whether the open chat can save its drawing as a project version now.
    pub fn can_save_version(&self) -> bool {
        !self.save_unsupported
            && self.online()
            && self.chat.as_ref().is_some_and(|chat| chat.id.is_some() && chat.project_id.is_some() && !chat.running && !chat.saving)
    }

    /// Saves the open chat's drawing as a version in its project; the answer becomes one entry of the chat.
    pub fn save_version(&mut self) {
        if !self.can_save_version() {
            return;
        }
        let Some(chat) = &mut self.chat else { return };
        let Some(id) = chat.id.clone() else { return };
        chat.saving = true;
        let generation = chat.generation;
        self.ask(Asked::Save { generation }, "drafts.save", json!({"sessionId": id}));
    }

    pub fn stop(&mut self) {
        let Some(id) = self.chat.as_ref().filter(|chat| chat.running).and_then(|chat| chat.id.clone()) else { return };
        if self.online() {
            self.ask(Asked::Other, "agent.abort", json!({"sessionId": id}));
        }
    }

    pub fn approve(&mut self, approval_id: &str, decision: ApprovalDecision) {
        if !self.online() {
            return;
        }
        if let Some(chat) = &mut self.chat {
            chat.approvals.retain(|approval| approval.id != approval_id);
        }
        let (decision, always) = match decision {
            ApprovalDecision::Allow => ("allow", false),
            ApprovalDecision::AlwaysAllow => ("allow", true),
            ApprovalDecision::Deny => ("deny", false),
        };
        self.ask(Asked::Other, "agent.approve", json!({"approvalId": approval_id, "decision": decision, "always": always}));
    }

    pub fn agents(&self) -> AgentChoice {
        self.agents.clone()
    }

    pub fn select_agent(&mut self, id: &str) {
        if self.agents.agents.iter().any(|agent| agent.id == id) {
            self.agents.selected = Some(id.to_owned());
        }
    }

    pub fn projects(&self) -> ProjectChoice {
        ProjectChoice { locked: self.project_locked(), ..self.projects.clone() }
    }

    /// The open chat has an id, or is getting one: it belongs to its project for good.
    fn project_locked(&self) -> bool {
        self.chat.as_ref().is_some_and(|chat| chat.id.is_some() || chat.first_run)
    }

    pub fn select_project(&mut self, id: Option<&str>) {
        let known = id.is_none_or(|id| self.projects.projects.iter().any(|project| project.id == id));
        if self.project_locked() || !known || self.projects.selected.as_deref() == id {
            return;
        }
        self.projects.selected = id.map(str::to_owned);
        if self.online() {
            self.ask_list();
        }
    }

    pub fn file(&mut self, file_id: &str) -> FileFetch {
        if let Some(fetch) = self.files.get(file_id) {
            return fetch.clone();
        }
        if self.online() && !file_id.is_empty() {
            self.files.insert(file_id.to_owned(), FileFetch::Pending);
            self.ask(Asked::File(file_id.to_owned()), "files.read", json!({"fileId": file_id}));
        }
        FileFetch::Pending
    }

    fn keep_file(&mut self, file_id: String, fetch: FileFetch) {
        if let FileFetch::Ready(bytes, _) = &fetch {
            self.file_bytes = self.file_bytes.saturating_add(bytes.len());
            self.file_order.push_back(file_id.clone());
            while self.file_bytes > FILE_CACHE_BYTES && self.file_order.len() > 1 {
                let Some(oldest) = self.file_order.pop_front() else { break };
                if let Some(FileFetch::Ready(bytes, _)) = self.files.remove(&oldest) {
                    self.file_bytes = self.file_bytes.saturating_sub(bytes.len());
                }
            }
        }
        self.files.insert(file_id, fetch);
    }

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

    fn chat_of(&mut self, generation: u64) -> Option<&mut Chat> {
        self.chat.as_mut().filter(|chat| chat.generation == generation)
    }

    fn on_res(&mut self, asked: Asked, outcome: Result<Value, Failure>) {
        match (asked, outcome) {
            (Asked::List, Ok(payload)) => {
                self.chats = frames::chat_list(&payload);
                self.listed = true;
            }
            (Asked::Agents, Ok(payload)) => {
                let (agents, default) = frames::agents(&payload);
                let has = |id: &String| agents.iter().any(|agent| &agent.id == id);
                let selected =
                    self.agents.selected.clone().filter(has).or(default.filter(has)).or_else(|| agents.first().map(|agent| agent.id.clone()));
                self.agents = AgentChoice { agents, selected, loaded: true };
            }
            // A pi-core without the panel's methods.
            (Asked::Agents, Err(failure)) if failure.code == "not_found" => self.unsupported = true,
            (Asked::Projects, Ok(payload)) => {
                let projects = frames::projects(&payload);
                let kept = self.projects.selected.clone().filter(|id| projects.iter().any(|project| &project.id == id));
                let dropped = kept != self.projects.selected;
                self.projects = ProjectChoice { projects, selected: kept, loaded: true, available: true, locked: false };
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
                let Some(chat) = self.chat_of(generation) else { return };
                // A run started since the refresh was asked: its live items are newer than this history.
                if refresh && chat.running {
                    return;
                }
                let history = frames::history(&payload);
                chat.entries = history.entries;
                chat.approvals = history.approvals;
                chat.session_key = history.session_key;
                chat.loading = false;
                if !refresh && let Some(id) = chat.id.clone() {
                    self.ask(Asked::Attach { generation }, "sessions.attach", json!({"sessionId": id}));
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
                    }
                }
            }
            (Asked::Run { generation }, Ok(payload)) => {
                let Some(chat) = self.chat_of(generation) else { return };
                if let Some(run_id) = payload.get("runId").and_then(Value::as_str) {
                    chat.runs.insert(run_id.to_owned());
                }
                if chat.first_run {
                    chat.first_run = false;
                    chat.id = payload.get("sessionId").and_then(Value::as_str).map(str::to_owned);
                    let queued = std::mem::take(&mut chat.queued);
                    if let (Some(id), Some(agent_id)) = (chat.id.clone(), chat.agent_id.clone()) {
                        for Queued { text, key, pointing, files } in queued {
                            let mut params = run_params(&agent_id, &text, key, pointing, &files);
                            params["sessionId"] = json!(id);
                            self.ask(Asked::Run { generation }, "agent.run", params);
                        }
                    }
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
                chat.error = Some(failure.shown());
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
                if self.chat.as_ref().and_then(|chat| chat.id.as_deref()) == Some(id.as_str()) {
                    self.open_chat(None);
                }
                self.chats.retain(|row| row.summary.id != id);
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
                // A run started since the request is not switched away from.
                if generation == self.drawing_generation
                    && self.idle()
                    && let Some(row) = frames::drawing_chat(&payload)
                {
                    self.open_found_chat(row);
                }
            }
            // `not_found`: a gateway that predates the method; the loaded list is all there is.
            (Asked::DrawingChat(_), Err(failure)) if failure.code == "not_found" => {}
            (Asked::List | Asked::Agents | Asked::Other | Asked::Renamed | Asked::Deleted(_) | Asked::DrawingChat(_), Err(failure)) => {
                log::warn!("pi-core chat: {} ({})", failure.message, failure.code);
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
        let Some(chat) = &mut self.chat else { return };
        let run_id = payload.get("runId").and_then(Value::as_str).unwrap_or_default();
        if name == "run.started" {
            let key = payload.get("sessionKey").and_then(Value::as_str);
            if chat.runs.contains(run_id) || (key.is_some() && key == chat.session_key.as_deref()) {
                chat.runs.insert(run_id.to_owned());
                chat.session_key = key.map(str::to_owned).or(chat.session_key.take());
                chat.running = true;
                chat.error = None;
            }
            return;
        }
        if !chat.runs.contains(run_id) {
            return;
        }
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
            "run.end" => self.run_ended(run_id.to_owned(), payload),
            _ => {}
        }
    }

    fn run_ended(&mut self, run_id: String, payload: &Value) {
        let Some(chat) = &mut self.chat else { return };
        let final_text = payload.get("text").and_then(Value::as_str).unwrap_or_default();
        // Attached after the reply was written: only run.end carries it.
        if !chat.flush_streaming()
            && !final_text.is_empty()
            && chat.entries.last() != Some(&Entry::Shown(ChatMessage::Assistant(final_text.to_owned())))
        {
            chat.entries.push(Entry::Shown(ChatMessage::Assistant(final_text.to_owned())));
        }
        chat.runs.remove(&run_id);
        chat.running = false;
        chat.approvals.clear();
        if payload.get("status").and_then(Value::as_str) == Some("error") {
            let error = payload.get("error").filter(|error| error.is_object());
            let text = |key: &str| error.and_then(|error| error.get(key)).and_then(Value::as_str).unwrap_or_default();
            chat.error = Some(match error {
                Some(_) => errors::shown(text("code"), text("message")),
                None => errors::RUN_FAILED.to_owned(),
            });
        }
        let (generation, id) = (chat.generation, chat.id.clone());
        self.ask_list();
        // History names each call's drawing and holds the results, which live events leave out.
        if let Some(id) = id {
            self.ask(Asked::History { generation, refresh: true }, "sessions.history", json!({"sessionId": id}));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// Online, with agent `a1` chosen and the start-up requests taken.
    fn online() -> Store {
        let mut store = Store::new(true);
        store.connected();
        store.on_frame(Incoming::Res { id: "c2".into(), outcome: Ok(json!({"agents": [{"id": "a1", "name": "Kiến trúc"}], "defaultId": "a1"})) });
        store.take_outbox();
        store
    }

    fn runs(store: &mut Store) -> Vec<Value> {
        store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).filter(|frame| frame["method"] == "agent.run").collect()
    }

    fn pointing() -> Value {
        json!({"drawing": {"id": "7", "title": "Tầng 1"}, "units": "mm", "view": null, "items": [{"kind": "point", "at": [1, 2]}]})
    }

    #[test]
    fn send_adds_cad_pointing() {
        let mut store = online();
        store.open_chat(Some("s1"));
        store.take_outbox();
        store.send("Sửa chỗ này", "k1".into(), Some(pointing()), &[]);
        let sent = runs(&mut store);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["params"]["cadPointing"], pointing());
        assert_eq!(sent[0]["params"]["text"], "Sửa chỗ này");
    }

    #[test]
    fn send_without_pointing_has_no_key() {
        let mut store = online();
        store.send("Chào", "k1".into(), None, &[]);
        let sent = runs(&mut store);
        assert_eq!(sent.len(), 1);
        assert!(sent[0]["params"].get("cadPointing").is_none(), "{}", sent[0]);
    }

    #[test]
    fn queued_message_keeps_its_pointing() {
        let mut store = online();
        store.send("Vẽ trục", "k1".into(), None, &[]);
        let first = runs(&mut store);
        let id = first[0]["id"].as_str().unwrap().to_owned();
        store.send("Sửa chỗ này", "k2".into(), Some(pointing()), &[]);
        assert!(runs(&mut store).is_empty(), "it waits for the new chat's id");
        store.on_frame(Incoming::Res { id, outcome: Ok(json!({"runId": "r1", "sessionId": "s1"})) });
        let queued = runs(&mut store);
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0]["params"]["sessionId"], "s1");
        assert_eq!(queued[0]["params"]["cadPointing"], pointing());
    }

    #[test]
    fn a_delegated_task_keeps_its_last_50_steps() {
        let mut store = online();
        store.send("Giao việc", "k1".into(), None, &[]);
        let id = runs(&mut store)[0]["id"].as_str().unwrap().to_owned();
        store.on_frame(Incoming::Res { id, outcome: Ok(json!({"runId": "r1", "sessionId": "s1"})) });
        let event = |payload: Value| Incoming::Event { name: payload["type"].as_str().unwrap().to_owned(), payload };
        store.on_frame(event(json!({"type": "tool.start", "runId": "r1", "toolCallId": "t1", "toolName": "delegate"})));
        for n in 0..60 {
            let step =
                json!({"type": "delegate.event", "runId": "r1", "toolCallId": "t1", "index": 0, "toolName": format!("tool{n}"), "status": "running"});
            store.on_frame(event(step));
        }
        let Some(ChatMessage::Delegate(card)) = store.current(&HashMap::new()).unwrap().messages.pop() else { panic!("no card") };
        let steps = &card.tasks[0].steps;
        assert_eq!(steps.len(), 50);
        assert_eq!((steps[0].0.as_str(), steps[49].0.as_str()), ("tool10", "tool59"), "the oldest go");
    }
}
