//! What the assistant panel shows: plain data the host builds from pi-core's chat socket.

use std::sync::Arc;

/// The chat connection as the panel shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatLink {
    /// No pi-core key on this computer: Help ▸ Connect to pi-core… pairs it.
    #[default]
    Unpaired,
    /// The first connection after pairing or start-up is being made.
    Connecting,
    /// Connected: chats open and messages can be sent.
    Online,
    /// The connection dropped and is retried; what was loaded stays readable, sending is off.
    Offline,
    /// Another UbotCAD window holds the drawing connection; [`super::AssistantHost::take_over`] takes it back.
    Replaced,
    /// The pi-core server predates chat in UbotCAD.
    Unsupported,
}

/// One chat of the user's list (the same list as pi-core's web app), newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatSummary {
    /// pi-core's session id.
    pub id: String,
    /// Empty until pi-core names the chat.
    pub title: String,
    /// When the chat was last active: an RFC 3339 time as pi-core sent it.
    pub updated: String,
}

/// The open chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conversation {
    /// pi-core's session id; `None` for a new chat until pi-core accepts its first message.
    pub id: Option<String>,
    pub messages: Vec<ChatMessage>,
    /// The reply being written, until its run ends and it joins `messages`.
    pub streaming: Option<String>,
    /// A run is going: Stop applies, and a message sent now steers it.
    pub running: bool,
    /// Tool calls waiting for the user's decision, oldest first.
    pub approvals: Vec<Approval>,
    /// The chat's history is being loaded.
    pub loading: bool,
    /// Why the last run or request failed, as pi-core said it.
    pub error: Option<String>,
}

/// One item of a chat, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatMessage {
    /// What the user typed.
    User(String),
    /// What the user pointed at with the message that follows, e.g. "Đã chỉ: 1 điểm, 3 đối tượng".
    Pointed { summary: String },
    /// The assistant's reply, in Markdown.
    Assistant(String),
    /// One tool call.
    Tool {
        name: String,
        /// The open tab the call named with its `drawing` argument, when known.
        drawing_title: Option<String>,
        /// `None` while it runs; then whether it succeeded.
        ok: Option<bool>,
        /// The raw result or error text; may be empty.
        detail: String,
    },
    /// A file the user attached or a tool produced; [`super::AssistantHost::file`] fetches it.
    File { id: String, name: String, mime: String, size: u64 },
    /// Something only the web app can show (a plan card, a delegated task, a notice…).
    Unsupported,
}

/// A tool call waiting for the user's decision.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Approval {
    /// The id [`super::AssistantHost::approve`] takes.
    pub id: String,
    /// The tool's name, e.g. `cad_command`.
    pub tool: String,
    /// What the call would do, as label and value pairs pi-core prepared; may be empty.
    pub details: Vec<(String, String)>,
    /// The call's arguments as compact JSON, cut to a readable length.
    pub args: String,
    /// [`ApprovalDecision::AlwaysAllow`] is offered; false for a tool pi-core asks about every time.
    pub always_allowed: bool,
    /// Another person must decide (four-eyes review); the user can only wait.
    pub awaiting_reviewer: bool,
}

/// The user's answer to an approval card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalDecision {
    Allow,
    /// Allow, and stop asking for this tool.
    AlwaysAllow,
    Deny,
}

/// An agent the user may chat with that has the UbotCAD tools.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
}

/// The agent picker: new chats go to `selected`; a reopened chat keeps its own agent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentChoice {
    pub agents: Vec<Agent>,
    /// `None` when no agent has the UbotCAD tools, or the list has not arrived.
    pub selected: Option<String>,
    /// The list has arrived, so an empty one means there is none.
    pub loaded: bool,
}

/// A file's bytes, fetched over the chat connection once and kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileFetch {
    Pending,
    /// The bytes and their MIME type.
    Ready(Arc<[u8]>, String),
    Failed(String),
}

/// How a file the user added to the next message is getting to pi-core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadStatus {
    Uploading,
    /// pi-core has it and is reading it; a message can carry it once it is ready.
    Processing,
    /// Ready to send: pi-core's file id.
    Ready(String),
    /// Why it cannot be sent; the user removes it.
    Failed(String),
    /// The pi-core server predates uploads from UbotCAD.
    Unsupported,
}

/// A file the user added to the next message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    pub name: String,
    /// Empty until pi-core has stored it.
    pub mime: String,
    pub size: u64,
    pub status: UploadStatus,
}
