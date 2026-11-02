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

pub trait UpdateHost {
    /// Cached result only: must never block the UI thread.
    fn status(&self) -> Status;
    fn check(&self);
}

#[derive(Default)]
pub struct State {
    announced: Option<String>,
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
                ui.hyperlink_to(crate::tl!("Download Update"), &release.url);
                ui.label(crate::tl!("Save your drawings before running the installer."));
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

    #[test]
    fn hosts_without_updates_cannot_open_the_dialog() {
        let mut app = CadApp::new(cadcraft_engine::Session::new(), Services::default());
        assert!(!enabled(&app));
        assert!(app.run(COMMAND, json!(null)).is_err());
        assert!(app.ui.dialog.is_none());
    }
}
