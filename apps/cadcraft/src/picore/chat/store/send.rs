//! What the user sends: messages (`agent.run`), Stop, approval answers, the agent new chats use
//! and saving the drawing as a project version.

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{AgentChoice, ApprovalDecision, ChatMessage};

use super::super::errors;
use super::conversation::{Chat, Entry, Queued};
use super::{Asked, Store};

/// `agent.run`'s params. A pi-core that predates pointing ignores `cadPointing`.
pub(super) fn run_params(agent_id: &str, text: &str, key: String, pointing: Option<Value>, files: &[String]) -> Value {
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
}
