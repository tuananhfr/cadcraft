//! The conversations: one per drawing tab, with their items, the reply being written, tool calls
//! settling, delegate cards and the messages waiting for a run to end.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use cadcraft_ui_egui::assistant::{
    Approval, ChatKind, ChatMessage, CheckReport, CheckStatus, Conversation, DelegateCard, DelegateStatus, Ledger, ReadOnly, StepStatus, TabChat,
};

use super::super::frames::{self, ChatDrawing};
use super::Store;

/// Steps kept per delegated task; the oldest go first.
const MAX_STEPS: usize = 50;
/// Checks known from their events per chat; the oldest go first.
const MAX_LIVE_CHECKS: usize = 16;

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
    /// The system's record of a drafter turn, after the turn's answer.
    Ledger(Ledger),
    /// An independent check, kept by id so its events can update it.
    Check(CheckReport),
}

#[derive(Default)]
pub(super) struct Chat {
    pub(super) id: Option<String>,
    pub(super) generation: u64,
    /// pi-core refuses a run that names another agent than the chat's own.
    pub(super) agent_id: Option<String>,
    /// The CAD project the chat belongs to: only such a chat saves a drawing version.
    pub(super) project_id: Option<String>,
    /// `None` for a chat opened by id before its row was listed.
    pub(super) kind: Option<ChatKind>,
    /// The drawing its row names; a new chat has none until pi-core binds it.
    pub(super) drawing: Option<ChatDrawing>,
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
    pub(super) task_cards: Vec<Value>,
    /// "Giao việc theo mẫu": the templates pi-core offered, once it has answered.
    pub(super) task_catalog: Option<Vec<Value>>,
    /// Why the form's last request failed, shown in the form.
    pub(super) task_form_error: Option<String>,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    /// A new chat's first run is in flight: until it returns the session id, more texts wait.
    pub(super) first_run: bool,
    /// "Tạo phiếu" is opening this new chat (`newChat`), with the agent and project it opens with:
    /// until pi-core returns the session id, messages wait as for a first run.
    pub(super) opening: Option<(String, Option<String>)>,
    /// The history read after a run's end is in flight: a waiting message goes after it.
    pub(super) reloading: bool,
    /// Messages sent while a run was going, oldest first.
    pub(super) queued: Vec<Queued>,
    /// A run ended while another tab was in view.
    pub(super) unread: bool,
    /// The tab's first conversation: it opens the drawing's chat once the chat list is known.
    pub(super) follow: bool,
    /// `cadAutoCheck`: the drafter chat's switch, once pi-core has said it.
    pub(super) auto_check: Option<bool>,
    /// Checks as their events reported them, oldest first: newer than a history read before they came.
    pub(super) live_checks: Vec<CheckReport>,
    /// Checks whose failed rows the user asked to fix.
    pub(super) fixed: HashSet<String>,
}

/// A message waiting for the run before it to end.
pub(super) struct Queued {
    pub(super) text: String,
    pub(super) key: String,
    pub(super) pointing: Option<Value>,
    pub(super) files: Vec<String>,
    /// The chat items of `files`.
    pub(super) attached: Vec<ChatMessage>,
    /// `agent.run`'s `cadTab`: the tab it was sent from.
    pub(super) cad_tab: Option<Value>,
}

impl Queued {
    /// What the panel shows while it waits: its text, else its files' names.
    fn shown(&self) -> String {
        if !self.text.trim().is_empty() {
            return self.text.clone();
        }
        let names: Vec<&str> =
            self.attached.iter().filter_map(|item| if let ChatMessage::File { name, .. } = item { Some(name.as_str()) } else { None }).collect();
        names.join(", ")
    }
}

impl Chat {
    /// A run holds the chat: a message sent now waits.
    pub(super) fn busy(&self) -> bool {
        self.running || self.first_run || self.opening.is_some() || self.reloading
    }

    /// Nothing was said in it and pi-core has not named it.
    pub(super) fn untouched(&self) -> bool {
        self.id.is_none() && self.entries.is_empty() && !self.busy() && self.queued.is_empty()
    }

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

    /// A check as an event or `sessions.cadCheck` reported it: its card is updated, or added at the end.
    pub(super) fn on_check(&mut self, report: CheckReport) {
        let card = self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Check(card) if card.id == report.id => Some(card),
            _ => None,
        });
        match card {
            Some(card) => newer(card, &report),
            None => self.entries.push(Entry::Check(report.clone())),
        }
        match self.live_checks.iter_mut().find(|known| known.id == report.id) {
            Some(known) => newer(known, &report),
            None => {
                self.live_checks.push(report);
                if self.live_checks.len() > MAX_LIVE_CHECKS {
                    self.live_checks.remove(0);
                }
            }
        }
    }

    /// After a history read: a check its events reported stays where the history has it running
    /// or lacks it; one the history has ended is the history's, which knows if it went stale since.
    pub(super) fn keep_live_checks(&mut self) {
        for report in std::mem::take(&mut self.live_checks) {
            let card = self.entries.iter_mut().find_map(|entry| match entry {
                Entry::Check(card) if card.id == report.id => Some(card),
                _ => None,
            });
            match card {
                Some(card) if card.status != CheckStatus::Running => continue,
                Some(card) => *card = report.clone(),
                None => self.entries.push(Entry::Check(report.clone())),
            }
            self.live_checks.push(report);
        }
    }

    /// The latest check report the panel shows.
    pub(super) fn latest_check(&self) -> Option<&CheckReport> {
        self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Check(card) if card.status != CheckStatus::Cancelled => Some(card),
            _ => None,
        })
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

/// `report` replaces `known`, except that a late `started` never undoes an end.
fn newer(known: &mut CheckReport, report: &CheckReport) {
    if known.status == CheckStatus::Running || report.status != CheckStatus::Running {
        *known = report.clone();
    }
}

fn now_ms() -> Option<u64> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

impl Store {
    /// The tab in view, as the key of its chat in [`Store::chats`].
    pub(super) fn slot(&self) -> Option<u64> {
        self.view.as_ref().map(|tab| tab.uid)
    }

    pub(super) fn in_view(&self) -> Option<&Chat> {
        self.chats.get(&self.slot())
    }

    pub(super) fn in_view_mut(&mut self) -> Option<&mut Chat> {
        let slot = self.slot();
        self.chats.get_mut(&slot)
    }

    pub(super) fn new_chat(&mut self) -> Chat {
        self.next_generation += 1;
        Chat { generation: self.next_generation, kind: Some(ChatKind::Drafter), ..Chat::default() }
    }

    /// The id of the chat in view, once pi-core gave it one.
    #[cfg(test)]
    pub fn open_id(&self) -> Option<&str> {
        self.in_view().and_then(|chat| chat.id.as_deref())
    }

    /// The chat of the tab in view, with tab ids resolved through `titles` (tab id -> title).
    pub fn current(&self, titles: &HashMap<String, String>) -> Option<Conversation> {
        let slot = self.slot();
        let chat = self.chats.get(&slot)?;
        let messages = chat
            .entries
            .iter()
            .filter_map(|entry| {
                Some(match entry {
                    Entry::Shown(message) => message.clone(),
                    Entry::Tool { name, drawing, ok, detail, .. } => ChatMessage::Tool {
                        name: name.clone(),
                        drawing_title: drawing.as_ref().and_then(|id| titles.get(id)).cloned(),
                        ok: *ok,
                        detail: detail.clone(),
                    },
                    Entry::Delegate(card) => ChatMessage::Delegate(card.clone()),
                    Entry::Ledger(ledger) => ChatMessage::Ledger(ledger.clone()),
                    // A newer turn or check replaced it: pi-core shows nothing for it either.
                    Entry::Check(report) if report.status == CheckStatus::Cancelled => return None,
                    Entry::Check(report) => ChatMessage::Check(CheckReport { fix_sent: chat.fixed.contains(&report.id), ..report.clone() }),
                })
            })
            .collect();
        Some(Conversation {
            id: chat.id.clone(),
            messages,
            streaming: chat.streaming.clone(),
            running: chat.running,
            waiting: chat.queued.iter().map(Queued::shown).collect(),
            read_only: self.read_only(slot, chat),
            approvals: chat.approvals.clone(),
            loading: chat.loading,
            error: chat.error.clone(),
            auto_check: chat.auto_check,
        })
    }

    /// Why `chat`, shown on tab `slot`, takes no message.
    pub(super) fn read_only(&self, slot: Option<u64>, chat: &Chat) -> Option<ReadOnly> {
        chat.id.as_ref()?;
        if chat.kind == Some(ChatKind::Head) {
            return Some(ReadOnly::OldChat);
        }
        let drawing = chat.drawing.as_ref()?;
        let tab = slot.and_then(|uid| self.tabs.get(&uid));
        if tab.is_some_and(|tab| tab.shows(drawing)) { None } else { Some(ReadOnly::OtherDrawing(drawing.title.clone())) }
    }

    /// For the tab strip: every tab whose chat runs or has an answer the user has not seen.
    pub fn tab_chats(&self) -> Vec<(u64, TabChat)> {
        let mut tabs: Vec<(u64, TabChat)> = self
            .chats
            .iter()
            .filter_map(|(slot, chat)| {
                let state = if chat.running || chat.first_run {
                    TabChat::Running
                } else if chat.unread {
                    TabChat::Unread
                } else {
                    return None;
                };
                Some(((*slot)?, state))
            })
            .collect();
        tabs.sort_by_key(|(uid, _)| *uid);
        tabs
    }

    /// Tab `uid` was closed: its conversation goes from memory; pi-core keeps the chat.
    pub fn close_tab(&mut self, uid: u64) {
        self.chats.remove(&Some(uid));
        self.tabs.remove(&uid);
    }

    pub(super) fn chat_of(&mut self, generation: u64) -> Option<&mut Chat> {
        self.chats.values_mut().find(|chat| chat.generation == generation)
    }

    /// The tab whose chat has `generation`.
    pub(super) fn slot_of(&self, generation: u64) -> Option<Option<u64>> {
        self.chats.iter().find(|(_, chat)| chat.generation == generation).map(|(slot, _)| *slot)
    }
}
