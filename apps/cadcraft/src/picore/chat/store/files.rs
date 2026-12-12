//! Files shown in the chat (`files.read`), fetched once, checked against the size and SHA-256 pi-core announced, and
//! kept up to a memory cap. A file pi-core refuses to send on the socket (over 50 MiB, `SIZE_LIMIT`) comes down by its
//! signed link to the app's cache folder off the UI thread ([`Store::take_large`]) and is kept there, never in memory.
//! A file fetched and checked once in a session is not fetched again when the chat's history is read again.

use std::path::PathBuf;

use serde_json::json;

use cadcraft_ui_egui::assistant::{ChatMessage, FileFetch};

use super::super::results::Checked;
use super::conversation::Entry;
use super::{Asked, Store};

/// Fetched files kept in memory; the oldest go first past this.
const FILE_CACHE_BYTES: usize = 256 * 1024 * 1024;
/// The largest file downloaded by its link, as an `open` by link.
pub const MAX_LARGE_BYTES: u64 = 2 << 30;
const NO_SIZE: &str = "pi-core không cho biết cỡ tệp này; không tải được.";
const TOO_LARGE: &str = "Tệp lớn hơn 2 GB.";

/// A file to download by its signed link, for the host to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeFile {
    pub id: String,
    /// As pi-core sent it; the host checks it against the paired server.
    pub url: String,
    /// What the chat announced.
    pub size: u64,
    pub name: String,
    pub mime: String,
}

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

    /// "Thử lại": a failed fetch is forgotten, so the next [`Store::file`] asks again.
    pub fn retry_file(&mut self, file_id: &str) {
        if matches!(self.files.get(file_id), Some(FileFetch::Failed(_))) {
            self.files.remove(file_id);
        }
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

    /// `files.read` refused file `file_id` as too large and gave its link: it comes down to disk, checked against the
    /// size the chat announced.
    pub(super) fn fetch_large(&mut self, file_id: String, url: &str) {
        let fetch = match self.announced(&file_id) {
            None => FileFetch::Failed(NO_SIZE.to_owned()),
            Some((size, ..)) if size > MAX_LARGE_BYTES => FileFetch::Failed(TOO_LARGE.to_owned()),
            Some((size, name, mime)) => {
                self.large.push(LargeFile { id: file_id.clone(), url: url.to_owned(), size, name, mime });
                FileFetch::Downloading { done: 0, total: size }
            }
        };
        self.files.insert(file_id, fetch);
    }

    /// The size, name and MIME type the chat gives file `file_id`.
    fn announced(&self, file_id: &str) -> Option<(u64, String, String)> {
        self.chats.values().flat_map(|chat| &chat.entries).find_map(|entry| match entry {
            Entry::Shown(ChatMessage::File { id, size, name, mime }) if id == file_id => Some((*size, name.clone(), mime.clone())),
            _ => None,
        })
    }

    /// Files to download by their links, oldest first.
    pub fn take_large(&mut self) -> Vec<LargeFile> {
        std::mem::take(&mut self.large)
    }

    /// The download of file `file_id` ended: the checked file on disk with its MIME type and SHA-256, or why not.
    /// Ignored for a file no longer waited for (another account's store).
    pub fn large_finished(&mut self, file_id: &str, outcome: Result<(PathBuf, String, String), String>) {
        if !matches!(self.files.get(file_id), Some(FileFetch::Downloading { .. })) {
            return;
        }
        let fetch = match outcome {
            Ok((path, mime, sha256)) => match Checked::of(&path) {
                Some(checked) => {
                    self.on_disk.insert(file_id.to_owned(), (checked, sha256));
                    FileFetch::OnDisk(path, mime)
                }
                None => FileFetch::Failed(cadcraft_ui_egui::assistant::corrupt_file_text()),
            },
            Err(why) => FileFetch::Failed(why),
        };
        self.files.insert(file_id.to_owned(), fetch);
    }

    /// A downloaded file still as it was checked; one changed since is forgotten, to be fetched again.
    pub fn checked_on_disk(&mut self, file_id: &str) -> Option<PathBuf> {
        let Some(FileFetch::OnDisk(path, _)) = self.files.get(file_id) else { return None };
        let path = path.clone();
        if self.on_disk.get(file_id).is_some_and(|(checked, _)| checked.still(&path)) {
            return Some(path);
        }
        self.on_disk.remove(file_id);
        self.files.insert(file_id.to_owned(), FileFetch::Failed(cadcraft_ui_egui::assistant::corrupt_file_text()));
        None
    }

    /// The size and SHA-256 of file `file_id` as fetched and checked, for "Tôi đã kiểm"; `None` before it is here.
    pub fn checked_bytes(&mut self, file_id: &str) -> Option<(u64, String)> {
        use sha2::{Digest, Sha256};
        if let Some(FileFetch::Ready(bytes, _)) = self.files.get(file_id) {
            let sha256 = Sha256::digest(&**bytes).iter().map(|byte| format!("{byte:02x}")).collect();
            return Some((bytes.len() as u64, sha256));
        }
        self.checked_on_disk(file_id)?;
        self.on_disk.get(file_id).map(|(checked, sha256)| (checked.len, sha256.clone()))
    }
}
