//! A small card in the window's bottom-right corner after a file the user chose a place for is
//! written (Save As, EXPORTPDF, Plot to a file, EXPORT, WBLOCK, a file from the assistant):
//! "Mở file" opens it with the program the system has for it, "Mở thư mục" shows it in its
//! folder (PIH V06 G04). Nothing opens by itself, and a program or script is never offered.

use crate::CadApp;

/// How long the card stays when nothing is done with it.
const SHOWN_MS: f64 = 15_000.0;

/// Kinds of file the app writes that the system opens in a viewer or editor, never runs.
const OPENABLE: &[&str] = &[
    "dwg", "dxf", "dwt", "dws", "dwf", "dwfx", "pdf", "svg", "png", "jpg", "jpeg", "bmp", "tif", "tiff", "wmf", "emf", "eps", "plt", "stl", "sat",
    "ifc", "xlsx", "xls", "csv", "docx", "doc", "txt", "md", "json", "xml", "zip",
];

/// The file last written and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: String,
    pub at: f64,
}

/// Whether "Mở file" is offered for `path`: only kinds a viewer or editor opens.
pub fn openable(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| OPENABLE.contains(&extension.to_ascii_lowercase().as_str()))
}

impl CadApp {
    /// Shows the card for `path`, a file just written where the user chose. The web build has no
    /// paths to open.
    pub fn saved_file(&mut self, path: &str) {
        if cfg!(target_arch = "wasm32") || path.trim().is_empty() {
            return;
        }
        self.saved = Some(Saved { path: path.to_owned(), at: crate::now_ms() });
    }
}

pub(crate) fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(saved) = app.saved.clone() else { return };
    let age = crate::now_ms() - saved.at;
    if !(0.0..SHOWN_MS).contains(&age) {
        app.saved = None;
        return;
    }
    ctx.request_repaint_after(std::time::Duration::try_from_secs_f64((SHOWN_MS - age) / 1000.0).unwrap_or_default());
    let name = std::path::Path::new(&saved.path).file_name().map_or_else(|| saved.path.clone(), |name| name.to_string_lossy().into_owned());
    let mut close = false;
    egui::Area::new(egui::Id::new("cc_saved_file")).order(egui::Order::Foreground).anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -56.0)).show(
        ctx,
        |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(420.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(crate::tf!("Đã lưu {name}", name = name)).truncate()).on_hover_text(&saved.path);
                    if ui.small_button("×").on_hover_text(crate::tl!("Close")).clicked() {
                        close = true;
                    }
                });
                ui.horizontal(|ui| {
                    if openable(&saved.path) && ui.button(crate::tl!("Mở file")).clicked() {
                        report(app, open_file(&saved.path));
                        close = true;
                    }
                    if ui.button(crate::tl!("Open folder")).clicked() {
                        report(app, show_in_folder(&saved.path));
                        close = true;
                    }
                });
            });
        },
    );
    if close {
        app.saved = None;
    }
}

fn report(app: &mut CadApp, result: Result<(), String>) {
    if let Err(error) = result {
        app.set_status(crate::tf!("Không mở được: {error}", error = error));
    }
}

/// Opens `path` with the system's program for its kind; the opener is waited for off the UI thread.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_file(path: &str) -> Result<(), String> {
    if !openable(path) {
        return Err(path.to_owned());
    }
    #[cfg(target_os = "windows")]
    let command = {
        let mut command = std::process::Command::new("explorer");
        command.arg(path);
        command
    };
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = std::process::Command::new("open");
        command.arg(path);
        command
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(path);
        command
    };
    spawn(command)
}

/// Shows `path` selected in its folder (Explorer, Finder), or opens the folder where the file
/// manager cannot select.
#[cfg(not(target_arch = "wasm32"))]
fn show_in_folder(path: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let command = {
        use std::os::windows::process::CommandExt as _;
        let mut command = std::process::Command::new("explorer");
        // Explorer reads `/select,` and the quoted path as one argument; Rust's own quoting would
        // put the quotes around both.
        command.raw_arg(format!("/select,\"{path}\""));
        command
    };
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = std::process::Command::new("open");
        command.arg("-R").arg(path);
        command
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(std::path::Path::new(path).parent().unwrap_or(std::path::Path::new(".")));
        command
    };
    spawn(command)
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(mut command: std::process::Command) -> Result<(), String> {
    std::thread::Builder::new()
        .name("cadcraft-open-saved".into())
        .spawn(move || {
            if let Err(error) = command.status() {
                log::warn!("could not open the saved file: {error}");
            }
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn open_file(_path: &str) -> Result<(), String> {
    Err("files can't be opened here".into())
}

#[cfg(target_arch = "wasm32")]
fn show_in_folder(_path: &str) -> Result<(), String> {
    Err("folders can't be opened here".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use cadcraft_engine::Session;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    #[test]
    fn only_documents_and_drawings_are_offered_to_open() {
        assert!(openable(r"C:\Bản vẽ\Nhà phố.PDF"));
        assert!(openable("/tmp/khung.dwg"));
        assert!(openable("bang.xlsx"));
        for program in ["cai.exe", "a.bat", "a.cmd", "a.js", "a.vbs", "a.ps1", "a.lnk", "a.xlsm", "khong-duoi"] {
            assert!(!openable(program), "{program}");
        }
    }

    fn harness(app: CadApp) -> Harness<'static, CadApp> {
        Harness::builder().with_size(egui::vec2(900.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| show(app, ui.ctx()), app)
    }

    #[test]
    fn a_saved_drawing_offers_to_open_it_or_its_folder() {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.saved_file(r"C:\Bản vẽ\Nhà phố.pdf");
        let mut h = harness(app);
        h.run();
        assert!(h.query_by_label("Đã lưu Nhà phố.pdf").is_some());
        assert!(h.query_by_label("Mở file").is_some());
        assert!(h.query_by_label("Open folder").is_some());
        h.get_by_label("×").click();
        h.run();
        assert!(h.state().saved.is_none(), "× closes the card");
    }

    #[test]
    fn a_program_is_only_shown_in_its_folder() {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.saved_file(r"C:\tmp\cai.exe");
        let mut h = harness(app);
        h.run();
        assert!(h.query_by_label("Mở file").is_none());
        assert!(h.query_by_label("Open folder").is_some());
    }

    #[test]
    fn the_card_goes_by_itself() {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.saved_file("a.pdf");
        if let Some(saved) = app.saved.as_mut() {
            saved.at -= SHOWN_MS + 1.0;
        }
        let mut h = harness(app);
        h.run();
        assert!(h.query_by_label("Mở file").is_none());
        assert!(h.state().saved.is_none());
    }
}
