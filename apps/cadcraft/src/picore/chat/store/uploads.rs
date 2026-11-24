//! Files the user adds to the next message: `files.upload`, then pi-core's extraction progress.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{ChatMessage, Upload, UploadStatus};

use super::super::frames;
use super::{Asked, OFFLINE, Store};

/// pi-core's cap for a panel upload; its base64 must also fit one chat socket frame.
const UPLOAD_MAX_BYTES: usize = 50 * 1024 * 1024;
/// `file.progress` of ids not known yet: extraction may end before the upload's answer arrives.
const EARLY_PROGRESS: usize = 32;

impl Store {
    /// The chat item of attached file `id`, from its upload.
    pub(super) fn attached(&self, id: &str) -> ChatMessage {
        let upload = self.upload_ids.get(id).and_then(|key| self.uploads.get(key));
        ChatMessage::File {
            id: id.to_owned(),
            name: upload.map_or_else(|| id.to_owned(), |upload| upload.name.clone()),
            mime: upload.map(|upload| upload.mime.clone()).unwrap_or_default(),
            size: upload.map_or(0, |upload| upload.size),
        }
    }

    /// Starts uploading `name` for the next message (into the organisation of the chat in view, else the
    /// selected agent's); returns the key its state is read by.
    pub fn upload(&mut self, name: &str, bytes: &[u8]) -> u64 {
        self.next_upload += 1;
        let key = self.next_upload;
        let status = if !self.online() {
            UploadStatus::Failed(OFFLINE.to_owned())
        } else if bytes.len() > UPLOAD_MAX_BYTES {
            UploadStatus::Failed("Tệp lớn hơn 50 MB.".to_owned())
        } else {
            UploadStatus::Uploading
        };
        let start = status == UploadStatus::Uploading;
        self.uploads.insert(key, Upload { name: name.to_owned(), mime: String::new(), size: bytes.len() as u64, status });
        if start {
            let mut params = json!({"name": name, "data": STANDARD.encode(bytes)});
            if let Some(id) = self.in_view().and_then(|chat| chat.id.clone()) {
                params["sessionId"] = json!(id);
            }
            if let Some(agent_id) = self.in_view().and_then(|chat| chat.agent_id.clone()).or_else(|| self.agents.selected.clone()) {
                params["agentId"] = json!(agent_id);
            }
            self.ask(Asked::Upload(key), "files.upload", params);
        }
        key
    }

    pub fn upload_state(&self, key: u64) -> Option<Upload> {
        self.uploads.get(&key).cloned()
    }

    pub fn forget_upload(&mut self, key: u64) {
        self.uploads.remove(&key);
        self.upload_ids.retain(|_, known| *known != key);
    }

    pub(super) fn uploaded(&mut self, key: u64, payload: &Value) {
        let Some(upload) = self.uploads.get_mut(&key) else { return };
        let (id, extract_status) = match frames::uploaded(payload) {
            Ok(answer) => answer,
            Err(message) => {
                upload.status = UploadStatus::Failed(message);
                return;
            }
        };
        if let Some(mime) = payload.get("mime").and_then(Value::as_str) {
            upload.mime = mime.to_owned();
        }
        if let Some(size) = payload.get("size").and_then(Value::as_u64) {
            upload.size = size;
        }
        upload.status = UploadStatus::Processing;
        self.upload_ids.insert(id.clone(), key);
        self.progress(&id, &extract_status, None);
        let early: Vec<_> = self.early_progress.iter().filter(|(known, ..)| *known == id).cloned().collect();
        self.early_progress.retain(|(known, ..)| *known != id);
        for (_, status, error) in early {
            self.progress(&id, &status, error);
        }
    }

    /// File `id`'s extraction reached `status`.
    pub(super) fn progress(&mut self, id: &str, status: &str, error: Option<String>) {
        let Some(upload) = self.upload_ids.get(id).and_then(|key| self.uploads.get_mut(key)) else {
            if self.early_progress.len() == EARLY_PROGRESS {
                self.early_progress.pop_front();
            }
            self.early_progress.push_back((id.to_owned(), status.to_owned(), error));
            return;
        };
        match status {
            "ready" => upload.status = UploadStatus::Ready(id.to_owned()),
            "failed" | "unsupported" => upload.status = UploadStatus::Failed(error.unwrap_or_else(|| "Tệp này không đọc được.".to_owned())),
            _ => {}
        }
    }
}
