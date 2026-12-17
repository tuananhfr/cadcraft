//! The panel's chat state, built from `res` and `event` frames on the UI thread. It does no I/O:
//! the requests it wants sent wait in [`Store::take_outbox`].

mod conversation;
mod events;
mod files;
mod forms;
mod list;
mod send;
mod uploads;

pub use files::LargeFile;
pub use uploads::{UPLOAD_MAX_BYTES, UPLOAD_OLD_PICORE};

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{AgentChoice, ChatLink, FileFetch, FormState, ProjectChoice, SearchHit, Upload, UploadStatus};

use super::errors;
use super::frames::{self, ChatRow};
use conversation::Chat;
pub use conversation::Entry;
pub use list::TabRef;

pub const OFFLINE: &str = "Mất kết nối pi-core.";
/// A gateway without the actions `catalog`/`create` of `sessions.cadTasks`.
pub const TASK_FORM_UNSUPPORTED: &str = "Máy chủ PI chưa hỗ trợ giao việc theo mẫu.";
const TASK_FORM_NO_TAB: &str = "Hãy mở bản vẽ của cuộc trò chuyện trước khi giao việc.";
const TASK_FORM_READ_ONLY: &str = "Không giao việc được trong cuộc trò chuyện này.";
const TASK_FORM_BUSY: &str = "Phiếu đang được cập nhật. Thử lại sau giây lát.";
/// A new chat's first message is on its way: the chat it opens takes the task once pi-core has named it.
const TASK_FORM_OPENING: &str = "Cuộc trò chuyện đang được mở. Thử lại sau giây lát.";
/// The task form this app reads (`form` of every `sessions.cadTasks` call): pi-core with
/// `tasks.form_v3` answers form 3 (typed fields, files); with the V4 catalog only, form 2
/// (sections, kinds and risk); an older one ignores it and answers as before.
const TASK_FORM_VERSION: u64 = 3;
/// How old the agent list may be when the panel opens before `agents.cad` is asked again.
const AGENTS_FRESH: Duration = Duration::from_secs(60);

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
    /// `sessions.cadTasks` of the chat with this generation: a card action or a list its history called for.
    Tasks(u64),
    /// `sessions.cadTasks` list asked on opening a chat whose history names no `assign_task`, for
    /// tasks made from the form: a gateway that refuses it says nothing.
    TasksQuiet(u64),
    /// `sessions.cadTasks` action `catalog` ("Giao việc theo mẫu") of the chat with this generation.
    TaskCatalog(u64),
    /// `sessions.cadTasks` action `create` of the chat with this generation.
    TaskCreate(u64),
    Renamed,
    /// `sessions.delete` of the chat with this id.
    Deleted(String),
    /// `sessions.search`, with the search's generation: only the latest search's answer is shown.
    Search(u64),
    /// `sessions.drawingChat` for the tab whose chat has this generation.
    DrawingChat(u64),
    /// `sessions.cadCheck` of the chat with this generation; `auto` is the switch it set.
    CadCheck {
        generation: u64,
        auto: Option<bool>,
    },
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

pub struct Store {
    paired: bool,
    replaced: bool,
    unsupported: bool,
    connection: Connection,
    next_id: u64,
    next_generation: u64,
    asked: HashMap<String, Asked>,
    outbox: Vec<String>,
    /// The chat list (one project's chats).
    rows: Vec<ChatRow>,
    agents: AgentChoice,
    /// When `agents.cad` was last asked on this connection.
    agents_asked: Option<Instant>,
    /// `selected` is the project new chats start in; `locked` is worked out from the chat in view when read.
    projects: ProjectChoice,
    /// While the picker lists UbotBuild projects: the one chosen for each drawing, by drawing key, for this run of
    /// the app, so a tab coming back into view brings its project back.
    drawing_projects: HashMap<String, String>,
    /// One conversation per tab, by tab uid; `None` while no drawing is open.
    chats: HashMap<Option<u64>, Chat>,
    view: Option<TabRef>,
    /// The tabs seen, by uid, as last seen.
    tabs: HashMap<u64, TabRef>,
    /// The key a tab is to take from the chat its file was matched to: (tab, key).
    adoption: Option<(u64, String)>,
    files: HashMap<String, FileFetch>,
    file_order: VecDeque<String>,
    file_bytes: usize,
    /// Files over 50 MiB for the host to download by their links.
    large: Vec<LargeFile>,
    /// Downloaded files as they were checked, by file id.
    /// Result files on disk as checked, with the SHA-256 they were checked against.
    on_disk: HashMap<String, (super::results::Checked, String)>,
    next_upload: u64,
    uploads: HashMap<u64, Upload>,
    /// pi-core file id -> local upload key.
    upload_ids: HashMap<String, u64>,
    /// File id, status and error of progress events for ids not known yet, newest last.
    early_progress: VecDeque<(String, String, Option<String>)>,
    /// Files on disk for the assistant to start sending through tus.
    transfers: Vec<uploads::Transfer>,
    /// Upload keys going up through tus: a lost chat socket does not fail them.
    tus: std::collections::HashSet<u64>,
    /// Form card instance id -> how its answer stands.
    forms: HashMap<String, FormState>,
    search_generation: u64,
    search_results: Option<Vec<SearchHit>>,
    /// A `sessions.list` answer has arrived: tabs can be matched to their drawing's chat.
    listed: bool,
    /// The gateway on this connection predates `drafts.save`.
    save_unsupported: bool,
    /// The gateway on this connection predates `sessions.cadTasks`: no task list is asked until the next connection.
    tasks_unsupported: bool,
    /// The gateway on this connection predates the task form (or its catalog without a chat): no
    /// catalog is fetched ahead until the next connection.
    catalog_unsupported: bool,
    /// The last catalog pi-core answered on this connection, with the `cadTab` of the tab it was
    /// asked from: shown at once for any chat of that tab while its own catalog loads.
    catalog_ahead: Option<(Option<Value>, Vec<Value>)>,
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
            rows: Vec::new(),
            agents: AgentChoice::default(),
            agents_asked: None,
            projects: ProjectChoice::default(),
            drawing_projects: HashMap::new(),
            chats: HashMap::new(),
            view: None,
            tabs: HashMap::new(),
            adoption: None,
            files: HashMap::new(),
            file_order: VecDeque::new(),
            file_bytes: 0,
            large: Vec::new(),
            on_disk: HashMap::new(),
            next_upload: 0,
            uploads: HashMap::new(),
            upload_ids: HashMap::new(),
            early_progress: VecDeque::new(),
            transfers: Vec::new(),
            tus: std::collections::HashSet::new(),
            forms: HashMap::new(),
            search_generation: 0,
            search_results: None,
            listed: false,
            save_unsupported: false,
            tasks_unsupported: false,
            catalog_unsupported: false,
            catalog_ahead: None,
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

    /// `sessions.cadTasks` with `params`, naming the task form this app reads.
    fn ask_tasks(&mut self, asked: Asked, mut params: Value) {
        if let Some(params) = params.as_object_mut() {
            params.insert("form".into(), json!(TASK_FORM_VERSION));
        }
        self.ask(asked, "sessions.cadTasks", params);
    }

    /// A card action, a list or a task made from the form is in flight for the chat with `generation`.
    fn tasks_busy(&self, generation: u64) -> bool {
        self.asked.values().any(|a| matches!(a, Asked::Tasks(g) | Asked::TasksQuiet(g) | Asked::TaskCreate(g) if *g == generation))
    }

    pub fn task_cards(&self) -> (Vec<Value>, bool) {
        let Some(chat) = self.in_view() else { return (Vec::new(), false) };
        (chat.task_cards.clone(), self.tasks_busy(chat.generation))
    }

    pub fn task_action(&mut self, mut payload: Value) {
        let Some(chat) = self.in_view() else { return };
        if !self.online() || self.tasks_busy(chat.generation) {
            return;
        }
        let Some(id) = chat.id.clone() else { return };
        let generation = chat.generation;
        let Some(params) = payload.as_object_mut() else { return };
        params.insert("sessionId".into(), json!(id));
        if let Some(tab) = self.view.as_ref() {
            params.insert("cadTab".into(), tab.cad_tab());
        }
        self.ask_tasks(Asked::Tasks(generation), payload);
    }

    /// "Giao việc theo mẫu" of the chat in view: the templates (`None` until pi-core answers; the
    /// tab's last catalog meanwhile), whether the catalog or a new task is in flight, and what went wrong last.
    pub fn task_catalog(&self) -> (Option<Vec<Value>>, bool, Option<String>) {
        let Some(chat) = self.in_view() else { return (None, false, None) };
        let loading = self.asked.values().any(|a| matches!(a, Asked::TaskCatalog(g) | Asked::TaskCreate(g) if *g == chat.generation));
        let catalog = chat.task_catalog.clone().or_else(|| {
            let tab = self.view.as_ref().map(TabRef::cad_tab);
            self.catalog_ahead.as_ref().filter(|(asked_from, _)| *asked_from == tab).map(|(_, catalog)| catalog.clone())
        });
        (catalog, loading, chat.task_form_error.clone())
    }

    /// The chat in view's generation and session id (`None` for a chat pi-core has not opened yet),
    /// for the form's requests; otherwise the reason it cannot ask now goes where the form shows it.
    fn task_form_chat(&mut self) -> Option<(u64, Option<String>)> {
        let online = self.online();
        let slot = self.slot();
        if !self.chats.contains_key(&slot) {
            let chat = self.new_chat();
            self.chats.insert(slot, chat);
        }
        let read_only = self.chats.get(&slot).is_some_and(|chat| self.read_only(slot, chat).is_some());
        let chat = self.chats.get_mut(&slot)?;
        let refused = if !online {
            Some(OFFLINE)
        } else if read_only {
            Some(TASK_FORM_READ_ONLY)
        } else {
            None
        };
        if let Some(why) = refused {
            chat.task_form_error = Some(why.to_owned());
            return None;
        }
        Some((chat.generation, chat.id.clone()))
    }

    /// Asks pi-core for the templates the user can assign in the chat in view; a new chat asks
    /// without a session (pi-core answers for the chat its first message would open).
    pub fn load_task_catalog(&mut self) {
        let Some((generation, id)) = self.task_form_chat() else { return };
        if self.asked.values().any(|a| matches!(a, Asked::TaskCatalog(g) if *g == generation)) {
            return;
        }
        if let Some(chat) = self.chat_of(generation) {
            chat.task_form_error = None;
        }
        let mut params = json!({"action": "catalog"});
        if let Some(id) = id {
            params["sessionId"] = json!(id);
        }
        // TSK-0179's fixed field names the drawing of this tab.
        if let Some(tab) = self.view.as_ref() {
            params["cadTab"] = tab.cad_tab();
        }
        self.ask_tasks(Asked::TaskCatalog(generation), params);
    }

    /// Fetches the catalog of the chat in view ahead of "Giao việc" (the connection is up, or the
    /// panel opened), so the form shows its templates at once; nothing when the tab's catalog is known.
    fn fetch_catalog_ahead(&mut self) {
        let slot = self.slot();
        let Some(chat) = self.chats.get(&slot) else { return };
        let tab = self.view.as_ref().map(TabRef::cad_tab);
        let known = chat.task_catalog.is_some() || self.catalog_ahead.as_ref().is_some_and(|(asked_from, _)| *asked_from == tab);
        if !self.online() || self.catalog_unsupported || known || self.read_only(slot, chat).is_some() {
            return;
        }
        self.load_task_catalog();
    }

    /// Makes a task from template `catalog_id` in the chat in view, with the drawing tab in view
    /// (pi-core checks it is the chat's drawing); its answer replaces the chat's task cards. A new
    /// chat sends `newChat`, its first `agent.run`'s chat params: pi-core opens that chat for the
    /// task, and its id becomes the chat's as a first run's would.
    pub fn create_task(&mut self, catalog_id: &str, request: &str, values: Value) {
        self.create_task_with_files(catalog_id, request, values, Vec::new());
    }

    /// [`Store::create_task`] with a form 3 form's `files` (`[{id, field}]`, uploads pi-core has
    /// read); none is sent without files.
    pub fn create_task_with_files(&mut self, catalog_id: &str, request: &str, values: Value, files: Vec<Value>) {
        let Some((generation, id)) = self.task_form_chat() else { return };
        let selected = self.agents.selected.clone();
        let project = self.pi_core_project();
        let context = self.project_context();
        let busy = self.tasks_busy(generation);
        // pi-core makes a CAD task only for the chat's drawing open in the tab in view.
        let cad_tab = self.view.as_ref().map(TabRef::cad_tab);
        let Some(chat) = self.chat_of(generation) else { return };
        let refused = match &cad_tab {
            None => Some(TASK_FORM_NO_TAB),
            Some(_) if busy => Some(TASK_FORM_BUSY),
            // The first message is opening the chat: a second one would be opened for the task.
            Some(_) if id.is_none() && chat.busy() => Some(TASK_FORM_OPENING),
            Some(_) if id.is_none() && chat.agent_id.is_none() && selected.is_none() => Some(errors::NO_AGENT),
            Some(_) => None,
        };
        chat.task_form_error = refused.map(str::to_owned);
        let Some(cad_tab) = cad_tab.filter(|_| refused.is_none()) else { return };
        let mut params = json!({"action": "create", "catalogId": catalog_id, "request": request.trim(), "values": values, "cadTab": cad_tab.clone()});
        if !files.is_empty() {
            params["files"] = Value::Array(files);
        }
        match id {
            Some(id) => params["sessionId"] = json!(id),
            None => {
                let Some(agent_id) = chat.agent_id.clone().or(selected) else { return };
                params["newChat"] = send::chat_params(&agent_id, Some(cad_tab), None, project.as_deref());
                if let Some(context) = context {
                    params["newChat"]["context"] = context;
                }
                chat.opening = Some((agent_id, project));
            }
        }
        self.ask_tasks(Asked::TaskCreate(generation), params);
    }

    fn online(&self) -> bool {
        self.connection == Connection::Online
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

    /// Uploads, form answers and task form requests whose answer went with the connection.
    fn fail_in_flight(&mut self) {
        let tus = &self.tus;
        for (_, upload) in self.uploads.iter_mut().filter(|(key, _)| !tus.contains(key)) {
            if upload.status == UploadStatus::Uploading {
                upload.status = UploadStatus::Failed(OFFLINE.to_owned());
            }
        }
        for state in self.forms.values_mut() {
            if *state == FormState::Sending {
                *state = FormState::Failed(OFFLINE.to_owned());
            }
        }
        let task_forms: Vec<u64> =
            self.asked.values().filter_map(|a| if let Asked::TaskCatalog(g) | Asked::TaskCreate(g) = a { Some(*g) } else { None }).collect();
        for chat in self.chats.values_mut().filter(|chat| task_forms.contains(&chat.generation)) {
            chat.task_form_error = Some(OFFLINE.to_owned());
        }
    }

    /// A connection is up: what was asked on the last one is lost, so the list, the agents, the
    /// projects and every tab's chat are asked again (its history, then attach, which subscribes this connection).
    pub fn connected(&mut self) {
        self.connection = Connection::Online;
        let unanswered: Vec<u64> = self.asked.values().filter_map(|asked| if let Asked::DrawingChat(g) = asked { Some(*g) } else { None }).collect();
        self.asked.clear();
        self.fail_in_flight();
        self.uploads_read_anyway();
        self.files.retain(|_, fetch| *fetch != FileFetch::Pending);
        self.ask_list();
        self.ask_agents(Instant::now());
        self.ask(Asked::Projects, "projects.cad", json!({}));
        self.save_unsupported = false;
        self.tasks_unsupported = false;
        self.catalog_unsupported = false;
        self.catalog_ahead = None;
        let mut reload = Vec::new();
        for chat in self.chats.values_mut() {
            chat.saving = false;
            chat.reloading = false;
            // Matched again when the new list arrives.
            chat.follow |= unanswered.contains(&chat.generation);
            if chat.first_run || chat.opening.is_some() {
                // Its answer (a first run's, or a task's that opened the chat) went with the
                // connection; the chat's id is unknown.
                chat.first_run = false;
                chat.opening = None;
                chat.running = false;
                chat.queued.clear();
            }
            if let Some(id) = chat.id.clone() {
                chat.loading = true;
                reload.push((chat.generation, id));
            }
        }
        reload.sort();
        for (generation, id) in reload {
            self.ask(Asked::History { generation, refresh: false }, "sessions.history", json!({"sessionId": id}));
        }
    }

    fn ask_agents(&mut self, now: Instant) {
        self.agents_asked = Some(now);
        self.ask(Asked::Agents, "agents.cad", json!({}));
    }

    /// The panel opened: `agents.cad` is asked again when the last list is over [`AGENTS_FRESH`]
    /// old, so an agent renamed on pi-core shows its new name without a restart.
    pub fn reload_agents(&mut self, now: Instant) {
        let stale = self.agents_asked.is_none_or(|at| now.saturating_duration_since(at) >= AGENTS_FRESH);
        let asking = self.asked.values().any(|asked| matches!(asked, Asked::Agents));
        if self.online() && stale && !asking {
            self.ask_agents(now);
        }
        self.fetch_catalog_ahead();
    }
}

#[cfg(test)]
mod tests;
