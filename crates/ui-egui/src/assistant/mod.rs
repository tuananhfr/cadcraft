//! The "Pi Cad" panel: the user chats with their pi-core assistant from inside the app. This
//! crate makes no network request, so the host ([`AssistantHost`]) holds the chat connection and
//! hands the panel plain data ([`model`]); [`panel`] draws it.

mod approval;
mod attachments;
mod chat_list;
pub mod check;
mod composer;
mod delegate;
mod form;
pub mod host;
pub mod markdown;
pub mod model;
pub mod name;
pub mod panel;
pub mod pointing;
mod review;
mod underlay_line;
mod viewer;

pub use host::AssistantHost;
pub use model::{
    Agent, AgentChoice, Approval, ApprovalDecision, ChatKind, ChatLink, ChatMessage, ChatSummary, CheckReport, CheckRow, CheckStatus, Conversation,
    DelegateCard, DelegateStatus, DelegateTask, FieldKind, FileFetch, FormCard, FormField, FormState, IndependentCheck, Ledger, LedgerCheck,
    LedgerCheckStatus, LedgerWrite, Project, ProjectChoice, ReadOnly, SearchHit, StepStatus, TabChat, Upload, UploadStatus, Verdict,
    corrupt_file_text,
};
