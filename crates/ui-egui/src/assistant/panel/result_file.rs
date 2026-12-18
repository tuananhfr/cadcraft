//! A file the assistant made, as a result card (PIH V06 B3, G03/G04): its name and size, "Mở ngay" and "Tải về…".
//!
//! Nothing is fetched until a button is pressed; the host checks every file it fetches against the size (and SHA-256)
//! pi-core announced, so a card only acts on a whole file. "Mở ngay" opens a drawing (DWG/DXF) as a document of this
//! app, a picture in the panel's viewer, and a document the system opens in a viewer or editor
//! ([`crate::saved_file::openable`]) with the system's program, from a copy in the app's cache folder. A program,
//! script, macro document or shortcut has no "Mở ngay": it can only be saved.

use egui::RichText;

use super::super::AssistantHost;
use super::super::model::FileFetch;
use super::super::viewer;
use super::{COMMAND, State, size_text};
use crate::CadApp;

/// What "Mở ngay" does with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpenNow {
    /// A DWG or DXF, opened as a document of this app.
    Drawing,
    /// A picture the panel's viewer decodes.
    Picture,
    /// A document the system's program shows (PDF, spreadsheet, text…), never runs.
    System,
}

/// An open asked for by "Mở ngay", run once the panel has the app again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Opening {
    Drawing(String),
    System(String),
}

/// What "Mở ngay" does with file `name`; `None` offers no "Mở ngay" at all.
pub(super) fn open_now(name: &str) -> Option<OpenNow> {
    // pi-core names the file; only its last part counts, whichever separator it uses.
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let extension = std::path::Path::new(last).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        // A SAFE text model opens as its Ubot box plan (cadcraft_io::safe_ubot).
        "dwg" | "dxf" | "f2k" | "$sf" => Some(OpenNow::Drawing),
        "png" | "jpg" | "jpeg" => Some(OpenNow::Picture),
        _ if cfg!(not(target_arch = "wasm32")) && crate::saved_file::openable(last) => Some(OpenNow::System),
        _ => None,
    }
}

/// The card of file `id`.
pub(super) fn show(ui: &mut egui::Ui, app: &CadApp, state: &mut State, host: &dyn AssistantHost, id: &str, name: &str, size: u64) {
    // Pressed before the file was here: its action runs once it is.
    if state.saving.contains(id) {
        save(app, state, host, id, name);
    }
    if state.opening.contains(id) {
        open(state, host, id, name);
    }
    let fetch = state.fetched.contains(id).then(|| host.file(id));
    let busy = fetch.as_ref().is_some_and(FileFetch::fetching);
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{name} · {}", size_text(size)));
        if open_now(name).is_some() && ui.add_enabled(!busy, egui::Button::new(crate::tl!("Mở ngay"))).clicked() {
            state.fetched.insert(id.to_owned());
            open(state, host, id, name);
        }
        if ui.add_enabled(!busy, egui::Button::new(crate::tl!("Tải về…"))).clicked() {
            state.fetched.insert(id.to_owned());
            save(app, state, host, id, name);
        }
        match &fetch {
            Some(FileFetch::Pending) => {
                ui.add(egui::Spinner::new().size(12.0));
            }
            Some(FileFetch::Downloading { done, total }) => {
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(format!("{} / {}", size_text(*done), size_text(*total)));
            }
            _ => {}
        }
    });
    if host.keeps_review_log() {
        review_line(ui, state, host, id, name, fetch.as_ref());
    }
    if let Some(FileFetch::Failed(reason)) = &fetch {
        let t = crate::theme::Tokens::get();
        ui.add(egui::Label::new(RichText::new(crate::tf!("Không tải được {name}: {reason}", name = name, reason = reason)).color(t.warn)).wrap());
        if ui.button(crate::tl!("Thử lại")).clicked() {
            host.retry_file(id);
        }
    }
}

/// PIH V06 ADR-V06-06 on this machine: an AI result needs checking, and the user who checked it says so. "Tôi đã kiểm"
/// only once the file was fetched and its bytes checked (opened or saved), so the record names the bytes looked at.
fn review_line(ui: &mut egui::Ui, state: &mut State, host: &dyn AssistantHost, id: &str, name: &str, fetch: Option<&FileFetch>) {
    let t = crate::theme::Tokens::get();
    ui.horizontal_wrapped(|ui| {
        if host.checked(id) {
            ui.label(RichText::new(crate::tl!("Đã kiểm trên máy này")).color(t.text_dim));
            return;
        }
        ui.label(RichText::new(crate::tl!("Cần kiểm: kết quả AI")).color(t.warn));
        let here = matches!(fetch, Some(FileFetch::Ready(..) | FileFetch::OnDisk(..)));
        let button = ui
            .add_enabled(here, egui::Button::new(crate::tl!("Tôi đã kiểm")))
            .on_disabled_hover_text(crate::tl!("Mở ngay hoặc tải tệp về để kiểm trước."));
        if button.clicked()
            && let Err(error) = host.mark_checked(id, name)
        {
            state.notify(crate::tf!("Không ghi được nhật ký kiểm: {error}", error = error));
        }
    });
}

/// "Mở ngay": once the file is here and checked, what [`open_now`] says.
fn open(state: &mut State, host: &dyn AssistantHost, id: &str, name: &str) {
    let fetch = host.file(id);
    if fetch.fetching() {
        state.opening.insert(id.to_owned());
        return;
    }
    state.opening.remove(id);
    let mime = match &fetch {
        FileFetch::Ready(_, mime) | FileFetch::OnDisk(_, mime) => mime.clone(),
        // The card shows why.
        FileFetch::Failed(_) | FileFetch::Pending | FileFetch::Downloading { .. } => return,
    };
    let Some(kind) = open_now(name) else { return };
    if kind == OpenNow::Picture && matches!(fetch, FileFetch::Ready(..)) {
        state.viewer = Some(viewer::Viewer { id: id.to_owned(), name: name.to_owned(), mime, view: None });
        return;
    }
    match host.local_copy(id, name) {
        Ok(path) => {
            let path = path.to_string_lossy().into_owned();
            state.open_now = Some(if kind == OpenNow::Drawing { Opening::Drawing(path) } else { Opening::System(path) });
        }
        Err(error) => state.notify(crate::tf!("Không mở được: {error}", error = error)),
    }
}

/// Runs the open "Mở ngay" asked for.
pub(super) fn run(app: &mut CadApp, state: &mut State, opening: Opening) {
    match opening {
        Opening::Drawing(path) => app.open_path(&path),
        Opening::System(path) => {
            if let Err(error) = crate::saved_file::open_file(&path) {
                state.notify(crate::tf!("Không mở được: {error}", error = error));
            }
        }
    }
}

/// "Tải về…": once the file is here and checked, a save dialog, then the "Đã lưu" card.
pub(super) fn save(app: &CadApp, state: &mut State, host: &dyn AssistantHost, id: &str, name: &str) {
    let fetch = host.file(id);
    if fetch.fetching() {
        state.saving.insert(id.to_owned());
        return;
    }
    state.saving.remove(id);
    if let FileFetch::Failed(reason) = &fetch {
        state.notify(crate::tf!("Không tải được {name}: {reason}", name = name, reason = reason));
        return;
    }
    // pi-core names the file; only its last part may suggest where it goes.
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let suggested = if last.is_empty() { name.to_owned() } else { last.to_owned() };
    let Some(path) = app.services.pick_save.as_ref().and_then(|pick| pick(&suggested)) else { return };
    let written = match &fetch {
        FileFetch::Ready(bytes, _) => cadcraft_engine::cmd::file::store_file(COMMAND, &path, bytes).map_err(|error| error.to_string()),
        // Copied only while it is still the file that was checked.
        FileFetch::OnDisk(..) => host.local_copy(id, name).and_then(|from| std::fs::copy(from, &path).map(|_| ()).map_err(|error| error.to_string())),
        FileFetch::Failed(_) | FileFetch::Pending | FileFetch::Downloading { .. } => return,
    };
    match written {
        Ok(()) => {
            state.notify(crate::tf!("Đã lưu {name}.", name = suggested));
            state.saved_path = Some(path);
        }
        Err(error) => state.notify(crate::tf!("Không lưu được {name}: {error}", name = suggested, error = error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_now_is_offered_for_drawings_pictures_and_documents_only() {
        assert_eq!(open_now("Mặt bằng.DWG"), Some(OpenNow::Drawing));
        assert_eq!(open_now("../khung.dxf"), Some(OpenNow::Drawing));
        // A SAFE text model opens as its Ubot box plan.
        assert_eq!(open_now("T2.$sf"), Some(OpenNow::Drawing));
        assert_eq!(open_now("san tang 2.F2K"), Some(OpenNow::Drawing));
        assert_eq!(open_now("render.png"), Some(OpenNow::Picture));
        for document in ["bao-cao.pdf", "bang.xlsx", "thuyet-minh.docx", r"..\a\b.PDF"] {
            assert_eq!(open_now(document), Some(OpenNow::System), "{document}");
        }
        for never in ["cai.exe", "a.bat", "a.ps1", "a.xlsm", "a.docm", "a.lnk", "a.cmd", "a.vbs", "a.js", "a.msi", "a.pptm", "khong-duoi", ""] {
            assert_eq!(open_now(never), None, "{never}");
        }
    }
}
