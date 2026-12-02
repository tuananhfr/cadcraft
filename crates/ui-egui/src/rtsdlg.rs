//! RTS (SHT.dll, rải thép sàn): its form, as Form2 has it. The fields are the session's
//! (`netlpc.rts`), so the form opens again with what was typed, as Form2 does once opened.
//! "Thép mẫu" hides it and runs RTS's sample pick; "Tiến hành" hides it and runs RTS (select the
//! outlines); the form comes back when the command ends. "Trở lại" hides it.

use crate::popup::Centered as _;
use egui::vec2;

use crate::CadApp;

pub const DIALOG: &str = "rts";

/// Open the form (RTS typed, after NETLOAD of SHT.dll).
pub fn open(app: &mut CadApp) {
    app.rts_picking = false;
    app.ui.dialog = Some(DIALOG.into());
}

/// Every frame: once a command the form started has ended, show the form again.
pub fn resume(app: &mut CadApp) {
    if !app.rts_picking || app.session.running.is_some() {
        return;
    }
    app.rts_picking = false;
    if cadcraft_engine::cmd::netlpc::find(&app.session, "rts").is_some() {
        app.ui.dialog = Some(DIALOG.into());
    }
}

/// Hide the form and run RTS; with `sample`, its sample pick.
fn start(app: &mut CadApp, sample: bool) {
    app.ui.dialog = None;
    app.rts_picking = true;
    app.start("rts");
    if sample
        && app.session.running.is_some()
        && let Err(e) = app.session.input(cadcraft_engine::Input::Keyword("Sample".into()))
    {
        app.session.echo(e.to_string());
    }
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut action: Option<bool> = None;
    let mut hide = false;
    let field = 120.0;
    egui::Window::new(crate::tl!("RTS")).id(egui::Id::new("cadcraft-rts-form")).open(open).collapsible(false).resizable(false).centered(ctx).show(
        ctx,
        |ui| {
            let f = &mut app.session.netlpc.rts;
            let field = crate::fit::edit(ui, "", [f.sample.as_str(), &f.ext_left, &f.ext_right], field);
            egui::Grid::new("rts-form").num_columns(2).spacing(vec2(6.0, 4.0)).show(ui, |ui| {
                if ui.button(crate::tl!("Thép mẫu")).clicked() {
                    action = Some(true);
                }
                let mut sample = f.sample.clone();
                ui.add_enabled(false, egui::TextEdit::singleline(&mut sample).desired_width(field).min_size(egui::vec2(field, 0.0)));
                ui.end_row();
                ui.label(crate::tl!("Kéo dài trái:"));
                ui.add(egui::TextEdit::singleline(&mut f.ext_left).desired_width(field).min_size(egui::vec2(field, 0.0)));
                ui.end_row();
                ui.label(crate::tl!("Kéo dài phải:"));
                ui.add(egui::TextEdit::singleline(&mut f.ext_right).desired_width(field).min_size(egui::vec2(field, 0.0)));
                ui.end_row();
                ui.horizontal(|ui| {
                    ui.label(crate::tl!("Fi:"));
                    crate::fit::line(ui, &mut f.fi, 31.0);
                });
                ui.horizontal(|ui| {
                    ui.label(crate::tl!("a:"));
                    crate::fit::line(ui, &mut f.a, 35.0);
                    if ui.button(crate::tl!("Trở lại")).clicked() {
                        hide = true;
                    }
                });
                ui.end_row();
                ui.label(crate::tl!("Thép phương:"));
                ui.horizontal(|ui| {
                    let dir_w = crate::fit::combo(ui, "", ["X", "Y"], 35.0);
                    egui::ComboBox::from_id_salt("rts-dir").width(dir_w).selected_text(f.dir.clone()).show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.dir, "X".to_string(), "X");
                        ui.selectable_value(&mut f.dir, "Y".to_string(), "Y");
                    });
                    if ui.button(crate::tl!("Tiến hành")).clicked() {
                        action = Some(false);
                    }
                });
                ui.end_row();
            });
        },
    );
    if hide {
        *open = false;
    }
    if let Some(sample) = action {
        *open = false;
        start(app, sample);
    }
}
