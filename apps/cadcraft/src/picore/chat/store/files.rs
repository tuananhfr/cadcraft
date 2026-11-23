//! Files shown in the chat (`files.read`), fetched once and kept up to a memory cap.

use serde_json::json;

use cadcraft_ui_egui::assistant::FileFetch;

use super::{Asked, Store};

/// Fetched files kept in memory; the oldest go first past this.
const FILE_CACHE_BYTES: usize = 256 * 1024 * 1024;

impl Store {
    pub fn file(&mut self, file_id: &str) -> FileFetch {
        if let Some(fetch) = self.files.get(file_id) {
            return fetch.clone();
        }
        if self.online() && !file_id.is_empty() {
            self.files.insert(file_id.to_owned(), FileFetch::Pending);
            self.ask(Asked::File(file_id.to_owned()), "files.read", json!({"fileId": file_id}));
        }
        FileFetch::Pending
    }

    pub(super) fn keep_file(&mut self, file_id: String, fetch: FileFetch) {
        if let FileFetch::Ready(bytes, _) = &fetch {
            self.file_bytes = self.file_bytes.saturating_add(bytes.len());
            self.file_order.push_back(file_id.clone());
            while self.file_bytes > FILE_CACHE_BYTES && self.file_order.len() > 1 {
                let Some(oldest) = self.file_order.pop_front() else { break };
                if let Some(FileFetch::Ready(bytes, _)) = self.files.remove(&oldest) {
                    self.file_bytes = self.file_bytes.saturating_sub(bytes.len());
                }
            }
        }
        self.files.insert(file_id, fetch);
    }
}
