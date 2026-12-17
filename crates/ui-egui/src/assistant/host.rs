//! The host side of the assistant panel. Every method returns at once: the host sends requests on
//! its own thread and the panel sees their outcome in a later frame.

use std::sync::Arc;

use serde_json::Value;

use super::model::{
    AgentChoice, ApprovalDecision, ChatLink, ChatSummary, Conversation, FileFetch, FormState, ProjectChoice, SearchHit, TabChat, Upload,
};

pub trait AssistantHost {
    /// The chat connection's state.
    fn state(&self) -> ChatLink;
    /// The user's chats, newest first.
    fn chats(&self) -> Vec<ChatSummary>;
    /// Asks for the chat list again (the chat history opened); [`Self::chats`] keeps the last
    /// list until the answer.
    fn reload_chats(&self);
    /// For the tab strip: each tab (`DocState::uid`) whose chat runs or has an answer the user has not seen.
    fn tab_chats(&self) -> Vec<(u64, TabChat)>;
    /// The chat of the tab in view, if any.
    fn current(&self) -> Option<Conversation>;
    fn task_cards(&self) -> (Vec<Value>, bool) {
        (Vec::new(), false)
    }
    /// Asks pi-core about the open chat's task cards: `payload` is `sessions.cadTasks`' params without
    /// the chat (`action`, and `taskId`, `revision`, `values` for one card; `files` too for a form 3
    /// card's `edit`, the whole list).
    fn task_action(&self, _payload: Value) {}
    /// "Giao việc theo mẫu" of the chat in view: the templates (`None` until pi-core answers), whether
    /// the catalog or a new task is in flight, and the last request's error, in Vietnamese.
    fn task_catalog(&self) -> (Option<Vec<Value>>, bool, Option<String>) {
        (None, false, None)
    }
    /// Asks for the templates again (the form opened).
    fn load_task_catalog(&self) {}
    /// Makes a task from template `catalog_id` with the user's `request` (may be empty) and field
    /// `values` (`{key: value}`); its card joins [`Self::task_cards`] when pi-core answers. In a new
    /// chat pi-core opens the chat for the task, which becomes the chat in view.
    fn create_task(&self, _catalog_id: &str, _request: &str, _values: Value) {}
    /// [`Self::create_task`] with the form's files (form 3): `files` is `[{"id": <pi-core's file id>,
    /// "field": <the field's key> | null}]`, ids of uploads pi-core has read. A host that takes no
    /// files makes the task without them.
    fn create_task_with_files(&self, catalog_id: &str, request: &str, values: Value, _files: Vec<Value>) {
        self.create_task(catalog_id, request, values);
    }
    /// Opens chat `id` (its history, then its live run), or a new empty chat with `None`, on the tab in view.
    fn open_chat(&self, id: Option<&str>);
    /// Sends `text` in the chat of the tab in view, starting a new chat when it has none; mid-run it
    /// waits for the run's end. `pointing` is what the user pointed at on the drawing in view
    /// (pi-core's `cadPointing`); `files` are the pi-core ids of ready uploads, and with them `text` may be empty.
    fn send(&self, text: &str, pointing: Option<Value>, files: &[String]);
    /// Starts uploading file `name` for the next message; returns the key its state is read by.
    fn upload(&self, name: &str, bytes: Arc<[u8]>) -> u64;
    /// Starts uploading the file at `path` for the next message from disk (the desktop sends it in parts, up to 2 GB);
    /// a host without its own way reads it and calls [`Self::upload`]. 0 when nothing started.
    fn upload_file(&self, path: &std::path::Path) -> u64 {
        let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned());
        std::fs::read(path).map_or(0, |bytes| self.upload(&name, bytes.into()))
    }
    fn upload_state(&self, key: u64) -> Option<Upload>;
    /// Drops upload `key` (its chip was removed or sent).
    fn forget_upload(&self, key: u64);
    /// Stops the run of the chat in view and drops its waiting messages.
    fn stop(&self);
    /// Answers an approval card of the open chat.
    fn approve(&self, approval_id: &str, decision: ApprovalDecision);
    /// The agents with the UbotCAD tools and the one new chats use.
    fn agents(&self) -> AgentChoice;
    /// Asks for the agents again when the panel opens, so a name changed on pi-core shows; a host
    /// may skip it while its last list is recent. [`Self::agents`] keeps the last list until the answer.
    fn reload_agents(&self) {}
    /// Uses agent `id` for new chats; an id not in [`Self::agents`] is ignored.
    fn select_agent(&self, id: &str);
    /// The CAD projects new chats can belong to and the one they use.
    fn projects(&self) -> ProjectChoice;
    /// Starts new chats in project `id` (none with `None`) and lists its chats; ignored while
    /// locked, and for an id not in [`Self::projects`].
    fn select_project(&self, id: Option<&str>);
    /// Saves the drawing of the open chat as a version in its project; the answer joins the chat.
    fn save_version(&self);
    /// Online, the open chat has an id and a project, it is not running and no save is in flight.
    fn can_save_version(&self) -> bool;
    /// File `file_id`'s bytes: asked for on the first call, then kept.
    fn file(&self, file_id: &str) -> FileFetch;
    /// Forgets file `file_id`'s failed fetch, so the next [`Self::file`] asks for it again ("Thử lại").
    fn retry_file(&self, _file_id: &str) {}
    /// A checked copy of file `file_id` in the app's cache folder, named after `name`, for "Mở ngay": the
    /// downloaded file itself, or its bytes written there (a copy already there is used while it still matches).
    fn local_copy(&self, _file_id: &str, _name: &str) -> Result<std::path::PathBuf, String> {
        Err(crate::tl!("Không mở được tệp này ở đây.").to_owned())
    }
    /// Whether "Tôi đã kiểm" (PIH V06 ADR-V06-06) is offered: a host with a review log on this machine.
    fn keeps_review_log(&self) -> bool {
        false
    }
    /// The user marked file `file_id` as checked on this machine at some time: the record in the review log.
    fn checked(&self, _file_id: &str) -> bool {
        false
    }
    /// "Tôi đã kiểm": records the checked file `file_id` (its bytes as fetched and checked) in this machine's review log.
    fn mark_checked(&self, _file_id: &str, _name: &str) -> Result<(), String> {
        Err(crate::tl!("Không ghi được nhật ký kiểm ở đây.").to_owned())
    }
    /// Takes the drawing connection back from another UbotCAD window (after [`ChatLink::Replaced`]).
    fn take_over(&self);
    /// Sends the answers to form card `instance_id`: per field `{status, value?}`, as pi-core's web sends them.
    fn submit_form(&self, instance_id: &str, values: Value);
    /// How the answer to form card `instance_id` stands.
    fn form_state(&self, instance_id: &str) -> FormState;
    /// Renames chat `id`; the list is asked again once pi-core has renamed it.
    fn rename_chat(&self, id: &str, title: &str);
    /// Deletes chat `id`; when it is the open chat, a new empty chat opens.
    fn delete_chat(&self, id: &str);
    /// Searches the user's chats for `query`; an empty query clears the results.
    fn search(&self, query: &str);
    /// The last search's results: `None` until pi-core answers.
    fn search_results(&self) -> Option<Vec<SearchHit>>;
    /// Sets the open chat's switch "Tự kiểm tra sau mỗi lượt vẽ".
    fn set_auto_check(&self, on: bool);
    /// Starts an independent check of the open chat's drawing ("Kiểm tra lại").
    fn run_check(&self);
    /// Sends [`super::check::FIX_FAILED`] in the open chat, once per check report with a failed row.
    fn fix_failed(&self);
}
