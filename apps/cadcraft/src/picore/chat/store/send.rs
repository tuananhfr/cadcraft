//! What the user sends: messages (`agent.run`), Stop, approval answers, the agent new chats use
//! and saving the drawing as a project version.

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{AgentChoice, ApprovalDecision, ChatMessage};

use super::super::errors;
use super::conversation::{Entry, Queued};
use super::list::TabRef;
use super::{Asked, Store};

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
        let project = self.projects.selected.clone();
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
        let mut params = run_params(&agent_id, &text, key, pointing, &files);
        if let Some(cad_tab) = cad_tab {
            params["cadTab"] = cad_tab;
        }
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
            && self.in_view().is_some_and(|chat| chat.id.is_some() && chat.project_id.is_some() && !chat.running && !chat.saving)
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
}
