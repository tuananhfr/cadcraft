//! What the user sends: messages (`agent.run`), Stop, approval answers, the agent new chats use,
//! saving the drawing as a project version, and a drafter chat's independent checks.

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::check::FIX_FAILED;
use cadcraft_ui_egui::assistant::{AgentChoice, ApprovalDecision, ChatMessage};

use super::super::errors;
use super::conversation::{Entry, Queued};
use super::list::TabRef;
use super::{Asked, Store};

/// What `agent.run` says of the chat it runs in, apart from the message: its agent, the tab it is
/// sent from and either the chat's session or, for a chat pi-core has not opened, its project.
/// "Tạo phiếu" in a new chat sends the same as `newChat`, so pi-core opens the chat the first run would.
pub(super) fn chat_params(agent_id: &str, cad_tab: Option<Value>, session: Option<&str>, project: Option<&str>) -> Value {
    let mut params = json!({"agentId": agent_id});
    if let Some(cad_tab) = cad_tab {
        params["cadTab"] = cad_tab;
    }
    match (session, project) {
        (Some(id), _) => params["sessionId"] = json!(id),
        (None, Some(project)) => params["projectId"] = json!(project),
        (None, None) => {}
    }
    params
}

/// `agent.run`'s params: the chat's ([`chat_params`]) and the message's. A pi-core that predates
/// pointing ignores `cadPointing`.
fn run_params(mut params: Value, text: &str, key: String, pointing: Option<Value>, files: &[String]) -> Value {
    params["text"] = json!(text);
    params["idempotencyKey"] = json!(key);
    if let Some(pointing) = pointing {
        params["cadPointing"] = pointing;
    }
    if !files.is_empty() {
        params["attachments"] = json!(files);
    }
    params
}

impl Store {
    /// Sends `text` with `key` as its idempotency key, what the user pointed at and the ready
    /// uploads `files` (pi-core file ids) in the chat of the tab in view; a new chat starts when
    /// it has none. While a run holds that chat the message waits for the run's end.
    pub fn send(&mut self, text: &str, key: String, pointing: Option<Value>, files: &[String]) {
        if !self.online() || (text.trim().is_empty() && files.is_empty()) {
            return;
        }
        let slot = self.slot();
        if self.chats.get(&slot).is_some_and(|chat| self.read_only(slot, chat).is_some()) {
            return;
        }
        let attached: Vec<ChatMessage> = files.iter().map(|id| self.attached(id)).collect();
        let cad_tab = self.view.as_ref().map(TabRef::cad_tab);
        let selected = self.agents.selected.clone();
        if !self.chats.contains_key(&slot) {
            let chat = self.new_chat();
            self.chats.insert(slot, chat);
        }
        let Some(chat) = self.chats.get_mut(&slot) else { return };
        chat.follow = false;
        if chat.agent_id.is_none() && selected.is_none() {
            chat.error = Some(errors::NO_AGENT.to_owned());
            return;
        }
        chat.error = None;
        let message = Queued { text: text.to_owned(), key, pointing, files: files.to_vec(), attached, cad_tab };
        if chat.busy() {
            chat.queued.push(message);
            return;
        }
        self.post(slot, message);
    }

    /// Posts `message` in the chat of tab `slot`, which no run holds.
    fn post(&mut self, slot: Option<u64>, message: Queued) {
        let selected = self.agents.selected.clone();
        let project = self.pi_core_project();
        let context = self.project_context();
        let Some(chat) = self.chats.get_mut(&slot) else { return };
        let Some(agent_id) = chat.agent_id.clone().or(selected) else {
            chat.error = Some(errors::NO_AGENT.to_owned());
            return;
        };
        let Queued { text, key, pointing, files, attached, cad_tab } = message;
        chat.flush_streaming();
        if !text.trim().is_empty() {
            chat.entries.push(Entry::Shown(ChatMessage::User(text.clone())));
        }
        chat.entries.extend(attached.into_iter().map(Entry::Shown));
        chat.running = true;
        chat.agent_id = Some(agent_id.clone());
        let session = chat.id.clone();
        let mut params = run_params(chat_params(&agent_id, cad_tab, session.as_deref(), project.as_deref()), &text, key, pointing, &files);
        if let Some(context) = context {
            params["context"] = context;
        }
        if session.is_none() {
            chat.first_run = true;
            chat.project_id = project;
        }
        let generation = chat.generation;
        self.ask(Asked::Run { generation }, "agent.run", params);
    }

    /// The oldest waiting message of the chat with `generation` goes out once no run holds it.
    pub(super) fn post_next(&mut self, generation: u64) {
        let Some(slot) = self.slot_of(generation) else { return };
        let Some(chat) = self.chats.get_mut(&slot) else { return };
        if chat.busy() || chat.queued.is_empty() {
            return;
        }
        let message = chat.queued.remove(0);
        self.post(slot, message);
    }

    /// Stops the run of the chat in view and drops the messages waiting for it.
    pub fn stop(&mut self) {
        let online = self.online();
        let Some(chat) = self.in_view_mut() else { return };
        chat.queued.clear();
        let Some(id) = chat.id.clone().filter(|_| chat.running) else { return };
        if online {
            self.ask(Asked::Other, "agent.abort", json!({"sessionId": id}));
        }
    }

    pub fn approve(&mut self, approval_id: &str, decision: ApprovalDecision) {
        if !self.online() {
            return;
        }
        for chat in self.chats.values_mut() {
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

    /// Whether the chat in view can save its drawing as a project version now.
    pub fn can_save_version(&self) -> bool {
        !self.save_unsupported
            && self.online()
            // A UbotBuild project is the chat's once its first message went out, which pi-core binds it to.
            && self.in_view().is_some_and(|chat| {
                let project = if self.projects.ubotbuild { self.projects.selected.is_some() } else { chat.project_id.is_some() };
                chat.id.is_some() && project && !chat.running && !chat.saving
            })
    }

    /// Saves the drawing of the chat in view as a version in its project; the answer becomes one entry of the chat.
    pub fn save_version(&mut self) {
        if !self.can_save_version() {
            return;
        }
        let Some(chat) = self.in_view_mut() else { return };
        let Some(id) = chat.id.clone() else { return };
        chat.saving = true;
        let generation = chat.generation;
        self.ask(Asked::Save { generation }, "drafts.save", json!({"sessionId": id}));
    }

    /// The chat in view's generation and id, while it is a drafter chat with independent checks
    /// and the link is up.
    fn checked_chat(&self) -> Option<(u64, String)> {
        let chat = self.in_view().filter(|chat| self.online() && chat.auto_check.is_some())?;
        Some((chat.generation, chat.id.clone()?))
    }

    /// The switch "Tự kiểm tra sau mỗi lượt vẽ" of the chat in view: shown at once, put back when pi-core refuses it.
    pub fn set_auto_check(&mut self, on: bool) {
        let Some((generation, id)) = self.checked_chat() else { return };
        if let Some(chat) = self.in_view_mut() {
            chat.auto_check = Some(on);
        }
        self.ask(Asked::CadCheck { generation, auto: Some(on) }, "sessions.cadCheck", json!({"sessionId": id, "auto": on}));
    }

    /// "Kiểm tra lại": pi-core checks the drawing of the chat in view, ending a check that runs.
    pub fn run_check(&mut self) {
        let Some((generation, id)) = self.checked_chat() else { return };
        self.ask(Asked::CadCheck { generation, auto: None }, "sessions.cadCheck", json!({"sessionId": id, "run": true}));
    }

    /// "Sửa các mục không đạt": [`FIX_FAILED`] as the user's message in the chat in view, once per
    /// report, and only while its latest report is usable and has a failed row.
    pub fn fix_failed(&mut self, key: String) {
        let slot = self.slot();
        let Some(chat) = self.chats.get(&slot) else { return };
        if !self.online() || self.read_only(slot, chat).is_some() {
            return;
        }
        let Some(report) = chat.latest_check().filter(|report| report.fixable() && !chat.fixed.contains(&report.id)) else { return };
        let id = report.id.clone();
        if let Some(chat) = self.chats.get_mut(&slot) {
            chat.fixed.insert(id);
        }
        self.send(FIX_FAILED, key, None, &[]);
    }
}
