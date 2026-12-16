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
    /// The switch "Tự kiểm tra sau mỗi lượt vẽ"; `None` for a chat without independent checks.
    pub auto_check: Option<bool>,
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
    /// What a drafter turn did to the drawing, as the system recorded it, after the turn's answer.
    Ledger(Ledger),
    /// An independent check of the drawing, after the turn it followed.
    Check(CheckReport),
    /// Something only the web app can show (a plan card, a notice…).
    Unsupported,
}

/// pi-core's record of one drafter turn (its `TurnLedger`): written by the system, not the assistant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    pub writes: Vec<LedgerWrite>,
    pub checks: Vec<LedgerCheck>,
    /// A write succeeded after the turn's last check, or the turn wrote and never checked.
    pub wrote_after_last_check: bool,
    pub independent: IndependentCheck,
}

/// One command of the turn that changed the drawing, or was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerWrite {
    pub tool: String,
    pub ok: bool,
    /// The first line of the refusal.
    pub refusal: Option<String>,
}

/// One check the turn ran on the drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerCheck {
    pub status: LedgerCheckStatus,
    /// How many objects it looked at.
    pub checked: u64,
    pub scope: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerCheckStatus {
    Passed,
    Findings,
    /// It covered nothing: no evidence of a pass.
    NotChecked,
    /// Its answer could not be read.
    Error,
}

/// Whether the turn started an independent check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndependentCheck {
    Started,
    /// The turn changed nothing.
    Skipped,
    /// The chat's switch is off.
    Off,
    NotRun,
}

/// One independent check of the drawing (pi-core's `cad_checks` row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub id: String,
    pub status: CheckStatus,
    /// The drawing changed after the check began.
    pub stale: bool,
    /// One per requirement, in the order pi-core sent them; empty unless completed.
    pub rows: Vec<CheckRow>,
    /// "Sửa các mục không đạt" was pressed for this check.
    pub fix_sent: bool,
}

impl CheckReport {
    /// A completed report of the drawing as it is, with a failed row nobody asked to fix yet.
    pub fn fixable(&self) -> bool {
        self.status == CheckStatus::Completed && !self.stale && !self.fix_sent && self.rows.iter().any(|row| row.verdict == Verdict::Fail)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Running,
    Completed,
    /// It ended without a report that could be read.
    Failed,
    /// A newer turn or check replaced it.
    Cancelled,
}

/// One requirement of a check report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRow {
    pub verdict: Verdict,
    pub requirement: String,
    pub evidence: String,
    /// Where on the drawing, as `x, y`.
    pub at: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Unchecked,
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

impl AgentChoice {
    /// A picker only when there is a choice: pi-core may name the one agent the panel uses.
    pub fn shows_picker(&self) -> bool {
        self.agents.len() > 1
    }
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
    /// The pi-core server lists projects for the panel; the picker is hidden otherwise. A server
    /// that runs panel chats on its own agent answers an empty list.
    pub available: bool,
    /// The open chat already belongs to `selected`, so the choice cannot change.
    pub locked: bool,
    /// The list is the user's UbotBuild projects: `selected` names the project the drawing in view is
    /// worked on, sent with every message so pi-core binds the chat to it, and never locks.
    pub ubotbuild: bool,
}

impl ProjectChoice {
    /// "Lưu phiên bản" is shown only for an open chat bound to a project the server lists projects for; with
    /// UbotBuild projects the picker never locks, so a chosen project is enough and the chat's id enables it.
    pub fn shows_save_version(&self) -> bool {
        self.available && (self.locked || self.ubotbuild) && self.selected.is_some()
    }
}

/// A file's bytes, fetched over the chat connection once and kept. Ready and on-disk files have been
/// checked against the size (and the SHA-256, when pi-core sent one) pi-core announced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileFetch {
    Pending,
    /// The bytes and their MIME type.
    Ready(Arc<[u8]>, String),
    /// A file too large for the chat connection, coming down by its signed link: bytes so far of `total`.
    Downloading {
        done: u64,
        total: u64,
    },
    /// A large file, downloaded and checked, in the app's cache folder (never held in memory), and its MIME type.
    OnDisk(std::path::PathBuf, String),
    Failed(String),
}

impl FileFetch {
    /// Still on its way: nothing can be done with it yet.
    pub fn fetching(&self) -> bool {
        matches!(self, FileFetch::Pending | FileFetch::Downloading { .. })
    }
}

/// What a result card says of a file whose size or SHA-256 did not match what pi-core announced.
pub fn corrupt_file_text() -> String {
    crate::tl!("Tệp tải về bị thiếu hoặc hỏng (không khớp kích thước/mã kiểm). Thử lại.").to_owned()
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
    /// Bytes pi-core has confirmed while [`UploadStatus::Uploading`] (a file sent from disk in parts).
    pub sent: u64,
    pub status: UploadStatus,
}
