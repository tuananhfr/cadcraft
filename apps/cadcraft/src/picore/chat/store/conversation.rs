//! The open chat: its items, the reply being written, tool calls settling and delegate cards.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use cadcraft_ui_egui::assistant::{Approval, ChatMessage, Conversation, DelegateCard, DelegateStatus, StepStatus};

use super::super::frames;
use super::Store;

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

#[derive(Default)]
pub(super) struct Chat {
    pub(super) id: Option<String>,
    pub(super) generation: u64,
    /// pi-core refuses a run that names another agent than the chat's own.
    pub(super) agent_id: Option<String>,
    /// The CAD project the chat belongs to: only such a chat saves a drawing version.
    pub(super) project_id: Option<String>,
    /// A `drafts.save` is in flight.
    pub(super) saving: bool,
    /// Matches `run.started` of runs begun elsewhere (the web app).
    pub(super) session_key: Option<String>,
    /// Events name only their run.
    pub(super) runs: HashSet<String>,
    pub(super) entries: Vec<Entry>,
    pub(super) streaming: Option<String>,
    pub(super) running: bool,
    pub(super) approvals: Vec<Approval>,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    /// A new chat's first run is in flight: until it returns the session id, more texts wait.
    pub(super) first_run: bool,
    /// Messages waiting for the new chat's id.
    pub(super) queued: Vec<Queued>,
}

/// A message sent before its new chat had an id.
pub(super) struct Queued {
    pub(super) text: String,
    pub(super) key: String,
    pub(super) pointing: Option<Value>,
    pub(super) files: Vec<String>,
}

impl Chat {
    pub(super) fn flush_streaming(&mut self) -> bool {
        match self.streaming.take() {
            Some(text) if !text.is_empty() => {
                self.entries.push(Entry::Shown(ChatMessage::Assistant(text)));
                true
            }
            _ => false,
        }
    }

    pub(super) fn settle_tools(&mut self, running: &[String]) {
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

    pub(super) fn delegate(&mut self, call_id: &str) -> Option<&mut DelegateCard> {
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Delegate(card) if card.call_id == call_id => Some(card),
            _ => None,
        })
    }

    /// `delegate.started`, `delegate.event` and `delegate.ended`: one task of a `delegate` call.
    pub(super) fn on_delegate_event(&mut self, name: &str, payload: &Value) {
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

impl Store {
    /// No chat is running and no new chat's first run is in flight, so the panel may switch chats.
    pub fn idle(&self) -> bool {
        self.chat.as_ref().is_none_or(|chat| !chat.running && !chat.first_run)
    }

    /// The id of the open chat, once pi-core gave it one.
    pub fn open_id(&self) -> Option<&str> {
        self.chat.as_ref().and_then(|chat| chat.id.as_deref())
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

    pub(super) fn chat_of(&mut self, generation: u64) -> Option<&mut Chat> {
        self.chat.as_mut().filter(|chat| chat.generation == generation)
    }
}
