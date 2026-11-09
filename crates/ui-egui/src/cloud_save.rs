//! Settles the drawing saves the host page answers later (UbotCAD Cloud) and reports failures.

use cadcraft_engine::cmd::file::{expire_pending_stores, finish_store};
use egui::{RichText, vec2};

use crate::CadApp;
use crate::theme::Tokens;

impl CadApp {
    /// Applies the host's queued answers, then gives up the saves it never answered.
    pub fn settle_host_saves(&mut self, now_ms: f64) {
        for (id, result) in self.take_host_saves() {
            match finish_store(&mut self.session, id, result.clone()) {
                None => {}
                Some(_) => match result {
                    Ok(()) => {
                        let done = crate::tl!("Saved to UbotCAD Cloud").to_string();
                        self.session.echo(done.clone());
                        self.set_status(done);
                    }
                    Err(error) => self.cloud_save_failed(crate::tl!("Could not save to UbotCAD Cloud: {0}").replace("{0}", &error)),
                },
            }
        }
        for _ in expire_pending_stores(&mut self.session, now_ms) {
            self.cloud_save_failed(crate::tl!("The page holding this drawing did not answer; it was not saved.").to_string());
        }
    }

    fn cloud_save_failed(&mut self, message: String) {
        self.session.echo(message.clone());
        self.set_status(message.clone());
        self.ui.cloud_save_errors.push(message);
    }
}

/// The oldest unacknowledged failure, until the user dismisses it.
pub fn show_errors(app: &mut CadApp, ctx: &egui::Context) {
    let Some(message) = app.ui.cloud_save_errors.first().cloned() else { return };
    let t = Tokens::get();
    let mut dismiss = false;
    egui::Window::new(crate::tl!("Save"))
        .id(egui::Id::new("cc_cloud_save_error"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 48.0))
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(message).color(t.text));
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                dismiss = ui.button(crate::tl!("OK")).clicked();
            });
        });
    if dismiss {
        app.ui.cloud_save_errors.remove(0);
    }
}
