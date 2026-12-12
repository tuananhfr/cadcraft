//! Insert ▸ PDF Import…: the host's picker chooses a PDF and PDFIMPORT places the lines of one of
//! its pages. The assistant panel's PDF chips start the same command with the attached file.

use serde_json::{Value, json};

use crate::{CadApp, FileKind};

pub const COMMAND: &str = "ui.pdfimport";

pub const PDF_KIND: FileKind = FileKind { label: "PDF", extensions: &["pdf"] };

/// The web's picker hands files to the page, which has no route for a PDF to import.
pub fn enabled() -> bool {
    !cfg!(target_arch = "wasm32")
}

pub fn route(app: &mut CadApp, id: &str, _params: &Value) -> Option<Result<Value, String>> {
    if id != COMMAND {
        return None;
    }
    if !enabled() {
        return Some(Err(crate::tl!("PDF import is not available in this build.").to_owned()));
    }
    if let Err(error) = app.session.state() {
        app.open_failed(crate::i18n::echo(&error.to_string()).into_owned());
        return Some(Ok(Value::Null));
    }
    let Some(path) = app.services.open_file(&PDF_KIND) else { return Some(Ok(json!({"cancelled": true}))) };
    import_path(app, &path);
    Some(Ok(Value::Null))
}

/// Whether file `name` is a PDF by its extension.
pub fn is_pdf_name(name: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Starts PDFIMPORT with the PDF at `path` (picked, dropped on the window or opened with the app),
/// or says why it can't.
pub fn import_path(app: &mut CadApp, path: &str) {
    if !enabled() {
        return app.open_failed(crate::tl!("PDF import is not available in this build.").to_owned());
    }
    match read(path) {
        Ok(bytes) => {
            if let Err(error) = start(app, &crate::menus::file_name(path), bytes) {
                app.open_failed(error);
            }
        }
        Err(error) => app.open_failed(crate::tf!("Can't read {path}: {error}", path = path, error = error)),
    }
}

/// Starts PDFIMPORT on the drawing in view with PDF file `name`: it asks for the page, where it
/// goes and its scale.
pub fn start(app: &mut CadApp, name: &str, bytes: Vec<u8>) -> Result<(), String> {
    app.session.start_pdfimport_from_bytes(name, bytes).map_err(|error| crate::i18n::echo(&error.to_string()).into_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| error.to_string())
}

#[cfg(target_arch = "wasm32")]
fn read(_path: &str) -> Result<Vec<u8>, String> {
    Err("no files on the web".into())
}
