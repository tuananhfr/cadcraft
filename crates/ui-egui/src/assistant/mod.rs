//! The "Trợ lý AI" panel's contract: the user chats with their pi-core assistant from inside the
//! app. This crate makes no network request, so the host ([`AssistantHost`]) holds the chat
//! connection and hands the panel plain data ([`model`]).

pub mod host;
pub mod model;

pub use host::AssistantHost;
pub use model::{Agent, AgentChoice, Approval, ApprovalDecision, ChatLink, ChatMessage, ChatSummary, Conversation, FileFetch};
