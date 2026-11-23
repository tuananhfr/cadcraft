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
    /// Its latest message was about the drawing in view.
    pub this_drawing: bool,
    /// The CAD project the chat belongs to.
    pub project_id: Option<String>,
    pub kind: ChatKind,
    /// The title of the drawing the chat belongs to, when it has one.
    pub drawing_title: Option<String>,
}

/// Which panel chat a session is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatKind {
    /// Bound to one drawing: it takes messages from that drawing's tab.
    Drafter,
    /// Made before drafter chats; the panel shows it read only.
    #[default]
    Head,
}

/// How the chat of a drawing tab stands, for the tab strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabChat {
    Idle,
    Running,
    /// An answer arrived while another tab was in view.
    Unread,
}

/// Why the open chat takes no message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    /// A [`ChatKind::Head`] chat.
    OldChat,
    /// A drafter chat of another drawing, by that drawing's title.
    OtherDrawing(String),
}

/// A chat whose messages match a search (`sessions.search`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchHit {
    /// pi-core's session id.
    pub id: String,
    /// Empty until pi-core names the chat.
    pub title: String,
    /// The matching text with some context around it.
    pub snippet: String,
}

/// The open chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conversation {
    /// pi-core's session id; `None` for a new chat until pi-core accepts its first message.
    pub id: Option<String>,
    pub messages: Vec<ChatMessage>,
    /// The reply being written, until its run ends and it joins `messages`.
    pub streaming: Option<String>,
    /// A run is going: Stop applies, and a message sent now waits for its end.
    pub running: bool,
    /// Messages sent during a run, posted one by one as the runs before them end.
    pub waiting: Vec<String>,
    /// `None` when the user can write in it.
    pub read_only: Option<ReadOnly>,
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
    /// A form the assistant asked the user to fill (`form_request`).
    Form(FormCard),
    /// Tasks the assistant handed to other assistants (`delegate`).
    Delegate(DelegateCard),
    /// Something only the web app can show (a plan card, a notice…).
    Unsupported,
}

/// Where a delegated task stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DelegateStatus {
    Running,
    Completed,
    /// Stopped before the end; pi-core's reason (`quota`, `loop_guard`, `connectivity`) when it gave one.
    Partial(Option<String>),
    NeedsInput,
    Failed,
    Interrupted,
}

/// One tool call of a delegated task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Running,
    Done,
    Error,
}

/// One task of a `delegate` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegateTask {
    pub agent: String,
    /// The region id the task was limited to.
    pub region: Option<String>,
    pub status: DelegateStatus,
    /// Its tool calls, oldest first; only seen live, never in history.
    pub steps: Vec<(String, StepStatus)>,
    /// When the panel saw it start (Unix ms).
    pub started_ms: Option<u64>,
    /// How long it ran, as pi-core measured it.
    pub elapsed_ms: Option<u64>,
    pub answer: String,
}

/// A `delegate` call and its tasks, in the call's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegateCard {
    pub call_id: String,
    pub tasks: Vec<DelegateTask>,
}

/// What a form field takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Enum,
    Boolean,
    /// One height per level.
    Levels,
    /// Axis spacings in X and in Y.
    Grid,
    /// Files the user uploads.
    File,
}

/// One question of a form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormField {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    pub unit: Option<String>,
    /// The choices of an enum field: (value, label).
    pub options: Vec<(String, String)>,
    /// Why the assistant needs it, shown under the field.
    pub why: String,
    pub allow_unknown: bool,
    pub allow_not_applicable: bool,
}

/// A form card: pi-core's `form_request` details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormCard {
    /// The id [`super::AssistantHost::submit_form`] takes.
    pub instance_id: String,
    pub form_id: String,
    pub title: String,
    pub fields: Vec<FormField>,
    /// field id → the known value as compact JSON
    pub known: Vec<(String, String)>,
    /// the user turn that answered it, when the transcript has one
    pub submitted: Option<String>,
}

/// How the answer to a form card is getting to pi-core.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FormState {
    #[default]
    Idle,
    Sending,
    /// pi-core refused some answers: (field id, why).
    Invalid(Vec<(String, String)>),
    Failed(String),
    Submitted,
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

/// A CAD project the user owns or is a CAD member of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub owner: bool,
    /// The user's CAD roles in it, e.g. `drafter`.
    pub roles: Vec<String>,
}

/// The project picker: new chats start in `selected`; an open chat keeps its own project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectChoice {
    pub projects: Vec<Project>,
    /// `None`: new chats belong to no project.
    pub selected: Option<String>,
    /// The list has arrived, so an empty one means there is none.
    pub loaded: bool,
    /// The pi-core server offers projects to the panel; the picker is hidden otherwise.
    pub available: bool,
    /// The open chat already belongs to `selected`, so the choice cannot change.
    pub locked: bool,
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
