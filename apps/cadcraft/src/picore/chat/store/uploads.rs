//! Files the user adds to the next message, then pi-core's extraction progress. A file on disk goes up through tus on a
//! thread of the assistant ([`Store::upload_file`], [`Store::take_transfers`]; PIH V06 B2), whatever the chat socket does
//! meanwhile; bytes in memory, and a file for a pi-core without device uploads, go as `files.upload` on the chat socket
//! (50 MiB).

use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{ChatMessage, Upload, UploadStatus};

use super::super::frames;
use super::{Asked, OFFLINE, Store};

/// pi-core's cap for a panel upload; its base64 must also fit one chat socket frame.
pub const UPLOAD_MAX_BYTES: usize = 50 * 1024 * 1024;
/// The attachment limit agreed for PIH V06 (the org's `max_upload_mb` on pi-core may be lower and says so).
pub const UPLOAD_FILE_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const UPLOAD_FILE_TOO_LARGE: &str = "Tệp lớn hơn 2 GB.";
pub const UPLOAD_OLD_PICORE: &str = "Máy chủ pi-core này chỉ nhận tệp tới 50 MB từ UbotCAD.";

/// A file on disk for the assistant to send through tus ([`super::super::upload`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub key: u64,
    pub path: PathBuf,
    pub name: String,
    pub session_id: Option<String>,
    pub agent_id: Option<String>,
}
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
        let status = if !self.online() {
            UploadStatus::Failed(OFFLINE.to_owned())
        } else if bytes.len() > UPLOAD_MAX_BYTES {
            UploadStatus::Failed("Tệp lớn hơn 50 MB.".to_owned())
        } else {
            UploadStatus::Uploading
        };
        let start = status == UploadStatus::Uploading;
        let key = self.add_upload(name, bytes.len() as u64, status);
        if start {
            self.send_inline(key, name, bytes);
        }
        key
    }

    fn add_upload(&mut self, name: &str, size: u64, status: UploadStatus) -> u64 {
        self.next_upload += 1;
        let key = self.next_upload;
        self.uploads.insert(key, Upload { name: name.to_owned(), mime: String::new(), size, sent: 0, status });
        key
    }

    /// The chat in view and its agent (else the selected one): where pi-core puts the file.
    fn upload_hints(&self) -> (Option<String>, Option<String>) {
        let session = self.in_view().and_then(|chat| chat.id.clone());
        let agent = self.in_view().and_then(|chat| chat.agent_id.clone()).or_else(|| self.agents.selected.clone());
        (session, agent)
    }

    fn send_inline(&mut self, key: u64, name: &str, bytes: &[u8]) {
        let (session, agent) = self.upload_hints();
        let mut params = json!({"name": name, "data": STANDARD.encode(bytes)});
        if let Some(id) = session {
            params["sessionId"] = json!(id);
        }
        if let Some(agent_id) = agent {
            params["agentId"] = json!(agent_id);
        }
        self.ask(Asked::Upload(key), "files.upload", params);
    }

    /// Starts sending the file at `path` (`size` bytes) through tus; the assistant picks it up with
    /// [`Store::take_transfers`]. Offline or over 2 GB it fails at once.
    pub fn upload_file(&mut self, name: &str, path: PathBuf, size: u64) -> u64 {
        let status = if !self.online() {
            UploadStatus::Failed(OFFLINE.to_owned())
        } else if size > UPLOAD_FILE_MAX_BYTES {
            UploadStatus::Failed(UPLOAD_FILE_TOO_LARGE.to_owned())
        } else {
            UploadStatus::Uploading
        };
        let start = status == UploadStatus::Uploading;
        let key = self.add_upload(name, size, status);
        if start {
            let (session_id, agent_id) = self.upload_hints();
            self.tus.insert(key);
            self.transfers.push(Transfer { key, path, name: name.to_owned(), session_id, agent_id });
        }
        key
    }

    /// A file that could not be added (unreadable): shown with why, so the person removes it.
    pub fn upload_refused(&mut self, name: &str, why: &str) -> u64 {
        self.add_upload(name, 0, UploadStatus::Failed(why.to_owned()))
    }

    /// Files for the assistant to start sending, oldest first.
    pub fn take_transfers(&mut self) -> Vec<Transfer> {
        std::mem::take(&mut self.transfers)
    }

    /// pi-core has `sent` bytes of the tus upload `key`.
    pub fn upload_sent(&mut self, key: u64, sent: u64) {
        if let Some(upload) = self.uploads.get_mut(&key).filter(|upload| upload.status == UploadStatus::Uploading) {
            upload.sent = sent.min(upload.size);
        }
    }

    /// The tus upload `key` ended: pi-core's file (as `files.upload` answers it), or why not.
    pub fn upload_finished(&mut self, key: u64, outcome: Result<Value, String>) {
        self.tus.remove(&key);
        match outcome {
            Ok(file) => self.uploaded(key, &file),
            Err(why) => {
                if let Some(upload) = self.uploads.get_mut(&key) {
                    upload.status = UploadStatus::Failed(why);
                }
            }
        }
    }

    /// pi-core has no device uploads: the file's `bytes` go on the chat socket instead.
    pub fn upload_inline(&mut self, key: u64, bytes: &[u8]) {
        self.tus.remove(&key);
        let Some(upload) = self.uploads.get(&key) else { return };
        let name = upload.name.clone();
        if !self.online() {
            self.upload_finished(key, Err(OFFLINE.to_owned()));
        } else if bytes.len() > UPLOAD_MAX_BYTES {
            self.upload_finished(key, Err(UPLOAD_OLD_PICORE.to_owned()));
        } else {
            self.send_inline(key, &name, bytes);
        }
    }

    pub fn upload_state(&self, key: u64) -> Option<Upload> {
        self.uploads.get(&key).cloned()
    }

    pub fn forget_upload(&mut self, key: u64) {
        self.uploads.remove(&key);
        self.tus.remove(&key);
        self.transfers.retain(|transfer| transfer.key != key);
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

    /// After a lost connection, whose `file.progress` events went with it: the files pi-core was
    /// reading count as read (the chat's attachments and a task form's alike), so none waits for an
    /// event that never comes; pi-core says itself when one is not read yet, as it refuses it.
    pub(super) fn uploads_read_anyway(&mut self) {
        for (id, key) in &self.upload_ids {
            if let Some(upload) = self.uploads.get_mut(key).filter(|upload| upload.status == UploadStatus::Processing) {
                upload.status = UploadStatus::Ready(id.clone());
            }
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
