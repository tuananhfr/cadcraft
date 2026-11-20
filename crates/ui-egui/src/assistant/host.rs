//! The host side of the assistant panel. Every method returns at once: the host sends requests on
//! its own thread and the panel sees their outcome in a later frame.

use serde_json::Value;

use super::model::{AgentChoice, ApprovalDecision, ChatLink, ChatSummary, Conversation, FileFetch};

pub trait AssistantHost {
    /// The chat connection's state.
    fn state(&self) -> ChatLink;
    /// The user's chats, newest first.
    fn chats(&self) -> Vec<ChatSummary>;
    /// The open chat, if any.
    fn current(&self) -> Option<Conversation>;
    /// Opens chat `id` (its history, then its live run), or a new empty chat with `None`.
    fn open_chat(&self, id: Option<&str>);
    /// Sends `text` in the open chat, starting a new chat when none is open; mid-run it steers the run.
    /// `pointing` is what the user pointed at on the drawing in view (pi-core's `cadPointing`).
    fn send(&self, text: &str, pointing: Option<Value>);
    /// Stops the open chat's run.
    fn stop(&self);
    /// Answers an approval card of the open chat.
    fn approve(&self, approval_id: &str, decision: ApprovalDecision);
    /// The agents with the UbotCAD tools and the one new chats use.
    fn agents(&self) -> AgentChoice;
    /// Uses agent `id` for new chats; an id not in [`Self::agents`] is ignored.
    fn select_agent(&self, id: &str);
    /// File `file_id`'s bytes: asked for on the first call, then kept.
    fn file(&self, file_id: &str) -> FileFetch;
    /// Takes the drawing connection back from another UbotCAD window (after [`ChatLink::Replaced`]).
    fn take_over(&self);
}
