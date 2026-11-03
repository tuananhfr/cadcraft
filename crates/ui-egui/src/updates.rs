//! Update checks are host services; the portable UI never performs network requests.
use serde_json::{Value, json};

use crate::CadApp;

pub const COMMAND: &str = "ui.updates";
pub const DIALOG: &str = "updates";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub notes: String,
    /// The installer's SHA-256 (lowercase hex) and size in bytes, from the signed release metadata.
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Unpublished,
    Available(Release),
    Failed,
}

/// Getting the installer of an available release ready, for a host that can install updates itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Download {
    #[default]
    Idle,
    Downloading {
        received: u64,
        total: u64,
    },
    /// Downloaded and checked: installed when the app closes, see [`UpdateHost::install_on_exit`].
    Ready,
    /// Why the installer could not be got ready, as an error code shown to the user (`net`, `disk`, `checksum`…).
    Failed(String),
}

pub trait UpdateHost {
    /// Cached result only: must never block the UI thread.
    fn status(&self) -> Status;
    fn check(&self);
    /// Whether this host downloads and installs an update itself; otherwise the dialog links to the installer.
    fn can_install(&self) -> bool {
        false
    }
    /// Starts downloading and checking the installer of `release` in the background.
    fn download(&self, _release: &Release) {}
    /// Cached progress of [`UpdateHost::download`]: must never block the UI thread.
    fn download_state(&self) -> Download {
        Download::Idle
    }
    /// Installs the downloaded update once the app has closed, then opens the app again.
    fn install_on_exit(&self) {}
    /// Called as the app exits: hands over to the installer if [`UpdateHost::install_on_exit`] asked for it.
    fn on_exit(&self) {}
}

#[derive(Default)]
pub struct State {
    announced: Option<String>,
    /// The user asked to restart and update; the app is closing (or waits for "Save changes?").
    restarting: bool,
}

pub fn enabled(app: &CadApp) -> bool {
    app.services.updates.is_some()
}

pub fn route(app: &mut CadApp, id: &str) -> Option<Result<Value, String>> {
    if id != COMMAND {
        return None;
    }
    let Some(host) = app.services.updates.clone() else {
        return Some(Err(crate::tl!("Updates are not available in this build.").into()));
    };
    host.check();
    app.ui.dialog = Some(DIALOG.into());
    Some(Ok(json!(null)))
}

pub fn poll(app: &mut CadApp) {
    let Some(host) = app.services.updates.clone() else { return };
    if let Status::Available(release) = host.status()
        && app.updates.announced.as_deref() != Some(&release.version)
    {
        let notice = crate::i18n::with_language(app.language(), || crate::tf!("Version {version} is available.", version = release.version));
        app.set_status(notice);
        app.updates.announced = Some(release.version);
        // A host that installs updates itself offers it right away, unless another dialog is in use.
        if host.can_install() && app.ui.dialog.is_none() {
            app.ui.dialog = Some(DIALOG.into());
        }
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

/// The "Update Now" part of the dialog, for a host that installs updates itself.
fn install_controls(app: &mut CadApp, ui: &mut egui::Ui, host: &dyn UpdateHost, release: &Release) {
    match host.download_state() {
        Download::Idle => {
            if ui.button(crate::tl!("Update Now")).clicked() {
                host.download(release);
            }
        }
        Download::Downloading { received, total } => {
            let fraction = if total == 0 { 0.0 } else { received as f32 / total as f32 };
            ui.add(egui::ProgressBar::new(fraction).text(crate::tf!(
                "Downloading {received} of {total} MB",
                received = megabytes(received),
                total = megabytes(total)
            )));
        }
        Download::Ready => {
            if app.updates.restarting {
                ui.label(crate::tl!("UbotCAD will install the update when it closes."));
            } else {
                ui.label(crate::tl!("The update is ready. UbotCAD will close, install it and open again."));
                if app.has_unsaved_drawings() {
                    ui.label(crate::tl!("You'll be asked to save your drawings first."));
                }
                if ui.button(crate::tl!("Restart and Update")).clicked() {
                    host.install_on_exit();
                    app.updates.restarting = true;
                    // Quits through the usual close: drawings with unsaved changes are asked about first.
                    app.quit_requested = true;
                }
            }
        }
        Download::Failed(code) => {
            ui.label(crate::tf!("The update could not be downloaded (error {code}).", code = code));
            ui.horizontal(|ui| {
                if ui.button(crate::tl!("Try Again")).clicked() {
                    host.download(release);
                }
                ui.hyperlink_to(crate::tl!("Download Update"), &release.url);
            });
        }
    }
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let Some(host) = app.services.updates.clone() else {
        *open = false;
        return;
    };
    let status = host.status();
    egui::Window::new(crate::tl!("Software Updates")).id(egui::Id::new(DIALOG)).open(open).default_width(440.0).collapsible(false).show(ctx, |ui| {
        ui.label(crate::tf!("Version {version}", version = env!("CARGO_PKG_VERSION")));
        match &status {
            Status::Idle => {}
            Status::Checking => {
                ui.spinner();
                ui.label(crate::tl!("Checking for updates..."));
            }
            Status::Current => {
                ui.label(crate::tl!("You're up to date."));
            }
            Status::Unpublished => {
                ui.label(crate::tl!("No desktop update has been published yet."));
            }
            Status::Failed => {
                ui.label(crate::tl!("Could not check for updates. Please try again."));
            }
            Status::Available(release) => {
                ui.label(crate::tf!("Version {version} is available.", version = release.version));
                if !release.notes.is_empty() {
                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                        ui.label(&release.notes);
                    });
                }
                if host.can_install() {
                    ui.label(crate::tf!("Download size: {size} MB", size = megabytes(release.size)));
                    install_controls(app, ui, host.as_ref(), release);
                } else {
                    ui.hyperlink_to(crate::tl!("Download Update"), &release.url);
                    ui.label(crate::tl!("Save your drawings before running the installer."));
                }
            }
        }
        if ui.add_enabled(status != Status::Checking, egui::Button::new(crate::tl!("Check for Updates"))).clicked() {
            host.check();
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;
    use crate::Services;

    struct Fake {
        status: RefCell<Status>,
        checks: Cell<usize>,
    }
    impl UpdateHost for Fake {
        fn status(&self) -> Status {
            self.status.borrow().clone()
        }
        fn check(&self) {
            self.checks.set(self.checks.get() + 1);
        }
    }

    #[test]
    fn update_command_opens_the_dialog_without_changing_a_drawing() {
        let host = Rc::new(Fake { status: RefCell::new(Status::Current), checks: Cell::new(0) });
        let mut app = CadApp::new(cadcraft_engine::Session::new(), Services { updates: Some(host.clone()), ..Services::default() });
        app.session.execute("line", &json!({"points":[[0,0],[10,0]]})).unwrap();
        let model = app.session.doc().unwrap().model.len();
        app.run(COMMAND, json!(null)).unwrap();
        assert_eq!(host.checks.get(), 1);
        assert_eq!(app.ui.dialog.as_deref(), Some(DIALOG));
        assert_eq!(app.session.doc().unwrap().model.len(), model);
        let mut h =
            Harness::builder().with_size(egui::vec2(800.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| dialog(app, ui.ctx(), &mut true), app);
        h.run_steps(3);
        assert!(h.query_by_label("You're up to date.").is_some());
    }

    #[test]
    fn available_release_and_save_reminder_are_visible() {
        let host: Rc<dyn UpdateHost> = Rc::new(Fake {
            status: RefCell::new(Status::Available(Release {
                version: "0.11.0".into(),
                url: "https://ubotbuild.com/downloads/ubotcad/ubotcad-v0.11.0/UbotCAD-windows-x64.msi".into(),
                notes: "Drawing improvements".into(),
                sha256: "a".repeat(64),
                size: 32 * 1024 * 1024,
            })),
            checks: Cell::new(0),
        });
        let app = CadApp::new(cadcraft_engine::Session::new(), Services { updates: Some(host), ..Services::default() });
        let mut h =
            Harness::builder().with_size(egui::vec2(800.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| dialog(app, ui.ctx(), &mut true), app);
        h.run_steps(3);
        assert!(h.query_by_label("Version 0.11.0 is available.").is_some());
        assert!(h.query_by_label("Download Update").is_some());
        assert!(h.query_by_label("Save your drawings before running the installer.").is_some());
        if let Some(path) = std::env::var_os("UBOTCAD_UPDATE_SHOT") {
            h.render().unwrap().save(path).unwrap();
        }
    }

    /// A host that installs updates itself, at a given download state.
    struct Installer {
        download: RefCell<Download>,
        downloads: Cell<usize>,
        install: Cell<bool>,
    }
    impl UpdateHost for Installer {
        fn status(&self) -> Status {
            Status::Available(Release {
                version: "0.11.0".into(),
                url: "https://ubotbuild.com/downloads/ubotcad/ubotcad-v0.11.0/UbotCAD-windows-x64.msi".into(),
                notes: String::new(),
                sha256: "a".repeat(64),
                size: 32 * 1024 * 1024,
            })
        }
        fn check(&self) {}
        fn can_install(&self) -> bool {
            true
        }
        fn download(&self, _release: &Release) {
            self.downloads.set(self.downloads.get() + 1);
        }
        fn download_state(&self) -> Download {
            self.download.borrow().clone()
        }
        fn install_on_exit(&self) {
            self.install.set(true);
        }
    }

    fn installer(download: Download) -> (Rc<Installer>, Harness<'static, CadApp>) {
        let host = Rc::new(Installer { download: RefCell::new(download), downloads: Cell::new(0), install: Cell::new(false) });
        let app = CadApp::new(cadcraft_engine::Session::new(), Services { updates: Some(host.clone()), ..Services::default() });
        let h = Harness::builder().with_size(egui::vec2(800.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| dialog(app, ui.ctx(), &mut true), app);
        (host, h)
    }

    #[test]
    fn a_found_update_opens_the_dialog_once_when_the_host_installs_it() {
        let (host, _) = installer(Download::Idle);
        let mut app = CadApp::new(cadcraft_engine::Session::new(), Services { updates: Some(host), ..Services::default() });
        poll(&mut app);
        assert_eq!(app.ui.dialog.as_deref(), Some(DIALOG));
        app.ui.dialog = None;
        poll(&mut app);
        assert!(app.ui.dialog.is_none(), "closing the dialog is not undone for the same version");
    }

    #[test]
    fn update_now_downloads_inside_the_app() {
        let (host, mut h) = installer(Download::Idle);
        h.run_steps(3);
        assert!(h.query_by_label("Download Update").is_none(), "no installer to run by hand");
        h.get_by_label("Update Now").click();
        h.run_steps(2);
        assert_eq!(host.downloads.get(), 1);
        *host.download.borrow_mut() = Download::Downloading { received: 8 * 1024 * 1024, total: 32 * 1024 * 1024 };
        h.run_steps(2);
        assert!(h.query_by_label_contains("Downloading 8.0 of 32.0 MB").is_some());
    }

    #[test]
    fn restart_and_update_closes_the_app_through_the_usual_close() {
        let (host, mut h) = installer(Download::Ready);
        h.run_steps(3);
        h.get_by_label("Restart and Update").click();
        h.run_steps(2);
        assert!(host.install.get());
        assert!(h.state().quit_requested);
        assert!(h.query_by_label("UbotCAD will install the update when it closes.").is_some());
    }

    #[test]
    fn a_failed_download_can_be_retried_or_downloaded_by_hand() {
        let (host, mut h) = installer(Download::Failed("checksum".into()));
        h.run_steps(3);
        assert!(h.query_by_label("The update could not be downloaded (error checksum).").is_some());
        assert!(h.query_by_label("Download Update").is_some());
        h.get_by_label("Try Again").click();
        h.run_steps(2);
        assert_eq!(host.downloads.get(), 1);
    }

    #[test]
    fn hosts_without_updates_cannot_open_the_dialog() {
        let mut app = CadApp::new(cadcraft_engine::Session::new(), Services::default());
        assert!(!enabled(&app));
        assert!(app.run(COMMAND, json!(null)).is_err());
        assert!(app.ui.dialog.is_none());
    }
}
