//! Putting pictures into the drawing (UbotCAD V5.8.1 #40): IMAGEATTACH typed or chosen from a
//! menu asks for the file with the host's picker; a PNG or JPEG dropped on the window, opened, or
//! pasted from the clipboard (the web page hands the pasted picture over) starts IMAGEATTACH with
//! it, which asks where it goes and how wide it is.

use serde_json::Value;

use crate::{CadApp, FileKind};

/// Image files IMAGEATTACH takes.
pub const IMAGE_FILE: FileKind = FileKind { label: "Images (PNG, JPEG)", extensions: &["png", "jpg", "jpeg"] };

/// The largest image file taken.
pub const MAX_IMAGE_FILE: u64 = 32 << 20;

/// Whether `name` is a PNG or JPEG file name.
pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    IMAGE_FILE.extensions.iter().any(|e| lower.ends_with(&format!(".{e}")))
}

/// Why image file `name` of `len` bytes can't be taken, if it can't.
pub fn size_error(name: &str, len: u64) -> Option<String> {
    (len > MAX_IMAGE_FILE).then(|| crate::tf!("{name}: the image file is larger than 32 MB", name = name).to_string())
}

/// IMAGEATTACH from a menu or the command line: the host's picker chooses the file. On the web the
/// picker answers later (the page hands the file to [`CadApp::attach_image_bytes`]). JSON calls
/// (with parameters), and hosts without a picker, run the engine's command as it is.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if !params.is_null() || cadcraft_engine::cmd::resolve_alias(id) != "imageattach" {
        return None;
    }
    app.services.pick_open_kind.as_ref()?;
    if let Some(path) = app.services.open_file(&IMAGE_FILE) {
        app.attach_image_path(&path);
    }
    Some(Ok(Value::Null))
}

impl CadApp {
    /// Start IMAGEATTACH with image file `name` (its `bytes`), or say why it can't be.
    pub fn attach_image_bytes(&mut self, name: &str, bytes: Vec<u8>) {
        if let Some(e) = size_error(name, bytes.len() as u64) {
            return self.open_failed(e);
        }
        if let Err(e) = self.session.start_imageattach_from_bytes(name, bytes) {
            self.open_failed(e.to_string());
        }
    }

    /// Start IMAGEATTACH with the image file at `path` (desktop).
    pub fn attach_image_path(&mut self, path: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        match std::fs::read(path) {
            Ok(bytes) => {
                let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
                self.attach_image_bytes(&name, bytes);
            }
            Err(e) => self.open_failed(crate::tf!("Can't read {path}: {error}", path = path, error = e.to_string())),
        }
        #[cfg(target_arch = "wasm32")]
        self.open_failed(crate::tf!("Can't read {path}: {error}", path = path, error = "no files on the web"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_names_and_sizes() {
        assert!(is_image_name("Chup man hinh.PNG"));
        assert!(is_image_name("logo.jpeg"));
        assert!(!is_image_name("plan.dwg"));
        assert!(size_error("a.png", MAX_IMAGE_FILE).is_none());
        assert!(size_error("a.png", MAX_IMAGE_FILE + 1).is_some());
    }
}
