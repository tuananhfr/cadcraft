//! Form cards (`form_request`): the user's answers go out with `forms.submit`.

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{ChatMessage, FormState};

use super::super::{errors, frames};
use super::conversation::{Chat, Entry};
use super::{Asked, OFFLINE, Store};

pub(super) const FORMS_UNSUPPORTED: &str = "Máy chủ pi-core chưa nhận biểu mẫu từ UbotCAD; điền trên web.";

impl Store {
    /// Sends the answers to form card `instance_id`.
    pub fn submit_form(&mut self, instance_id: &str, values: Value) {
        if !self.online() {
            self.forms.insert(instance_id.to_owned(), FormState::Failed(OFFLINE.to_owned()));
            return;
        }
        self.forms.insert(instance_id.to_owned(), FormState::Sending);
        self.ask(Asked::Form(instance_id.to_owned()), "forms.submit", json!({"instanceId": instance_id, "values": values}));
    }

    pub fn form_state(&self, instance_id: &str) -> FormState {
        self.forms.get(instance_id).cloned().unwrap_or_default()
    }

    /// The chat with card `instance_id` and the card's position: the answer may come after its
    /// tab left the view.
    fn form_card(&mut self, instance_id: &str) -> Option<(&mut Chat, usize)> {
        self.chats.values_mut().find_map(|chat| {
            let at =
                chat.entries.iter().position(|entry| matches!(entry, Entry::Shown(ChatMessage::Form(card)) if card.instance_id == instance_id))?;
            Some((chat, at))
        })
    }

    /// Card `instance_id` is answered with `answer` (empty: closed, the answer unknown here).
    pub(super) fn close_form(&mut self, instance_id: &str, answer: &str) {
        if let Some((chat, at)) = self.form_card(instance_id)
            && let Entry::Shown(ChatMessage::Form(card)) = &mut chat.entries[at]
        {
            card.submitted = Some(answer.to_owned());
        }
    }

    /// `forms.submit`'s answer: the posted answers start a turn, as a message the user sent.
    pub(super) fn form_answered(&mut self, instance_id: &str, payload: &Value) -> FormState {
        match payload.get("status").and_then(Value::as_str) {
            Some("submitted") => {
                let message = payload.get("message").and_then(Value::as_str).unwrap_or_default().to_owned();
                self.close_form(instance_id, &message);
                if let Some((chat, _)) = self.form_card(instance_id) {
                    chat.flush_streaming();
                    chat.entries.push(Entry::Shown(ChatMessage::User(message)));
                    if let Some(run_id) = payload.get("runId").and_then(Value::as_str) {
                        chat.runs.insert(run_id.to_owned());
                    }
                    chat.running = true;
                    chat.error = None;
                }
                FormState::Submitted
            }
            Some("invalid") => FormState::Invalid(frames::field_errors(payload)),
            _ => FormState::Failed(errors::FORM_ANSWER_UNKNOWN.to_owned()),
        }
    }
}
