//! The panel's chat state, built from `res` and `event` frames on the UI thread. It does no I/O:
//! the requests it wants sent wait in [`Store::take_outbox`].

mod conversation;
mod events;
mod files;
mod forms;
mod list;
mod send;
mod uploads;

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{AgentChoice, ChatLink, FileFetch, FormState, ProjectChoice, SearchHit, Upload, UploadStatus};

use super::frames::{self, ChatRow};
use conversation::Chat;
pub use conversation::Entry;

const OFFLINE: &str = "Mất kết nối pi-core.";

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
}

#[cfg(test)]
mod tests;
