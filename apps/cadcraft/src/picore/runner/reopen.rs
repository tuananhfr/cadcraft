//! `open` of a file already open in this window. pi-core sends a file's contents, never its path,
//! so a tab holds that file when the runner opened it from the same name and bytes, or when the
//! user opened it from a file of that name whose bytes on disk are the same.

use std::collections::HashMap;
use std::path::Path;

use cadcraft_ui_egui::CadApp;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

/// The name and content hash of each tab the runner opened, by `DocState::uid`.
#[derive(Default)]
pub(super) struct OpenedFiles(HashMap<u64, (String, [u8; 32])>);

impl OpenedFiles {
    pub(super) fn record(&mut self, app: &CadApp, uid: u64, name: &str, bytes: &[u8]) {
        // Entries of closed tabs go, so the map stays as small as the open tabs.
        self.0.retain(|kept, _| app.session.docs.iter().any(|doc| doc.uid == *kept));
        self.0.insert(uid, (name.to_owned(), Sha256::digest(bytes).into()));
    }

    /// The index of the first open tab holding the file `name` with contents `bytes`. A tab with
    /// unsaved edits counts: it is the user's working copy of that file.
    pub(super) fn find(&self, app: &CadApp, name: &str, bytes: &[u8]) -> Option<usize> {
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        app.session.docs.iter().position(|doc| {
            self.0.get(&doc.uid).is_some_and(|(opened, opened_hash)| same_name(opened, name) && *opened_hash == hash)
                || doc.path.as_deref().is_some_and(|path| same_file_on_disk(Path::new(path), name, bytes))
        })
    }
}

/// File names compare as Windows does, ignoring case, and in one Unicode form, since a Vietnamese
/// name may reach the app composed or decomposed.
fn same_name(a: &str, b: &str) -> bool {
    let fold = |name: &str| name.nfc().collect::<String>().to_lowercase();
    fold(a) == fold(b)
}

fn same_file_on_disk(path: &Path, name: &str, bytes: &[u8]) -> bool {
    if !path.file_name().and_then(|file| file.to_str()).is_some_and(|file| same_name(file, name)) {
        return false;
    }
    // The size first, so another large file of that name is not read for nothing.
    std::fs::metadata(path).is_ok_and(|meta| meta.len() == bytes.len() as u64) && std::fs::read(path).is_ok_and(|disk| disk == bytes)
}
