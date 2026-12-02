//! VC (VC.dll, vẽ cột): its form, as Form1 has it. The fields are the session's (`netlpc.vc`),
//! so the form opens again with its stories. "Quét đường" hides it and runs VC's scan of STORY
//! lines, then shows it again; "Vẽ" hides it and runs VC (the point, then the blocks), and as in
//! VC.dll the form stays hidden after drawing (VC again brings it back). "Trở lại" hides it.

use crate::popup::Centered as _;
use egui::{RichText, vec2};

use crate::CadApp;
use crate::theme::Tokens;

pub const DIALOG: &str = "vc";

/// Open the form (VC typed, after NETLOAD of VC.dll).
pub fn open(app: &mut CadApp) {
    app.vc_scanning = false;
    app.ui.dialog = Some(DIALOG.into());
}

/// Every frame: once a scan the form started has ended, show the form again.
pub fn resume(app: &mut CadApp) {
    if !app.vc_scanning || app.session.running.is_some() {
        return;
    }
    app.vc_scanning = false;
    if cadcraft_engine::cmd::netlpc::find(&app.session, "vc").is_some() {
        app.ui.dialog = Some(DIALOG.into());
    }
}

/// Hide the form and run VC; with `scan`, its scan of STORY lines.
fn start(app: &mut CadApp, scan: bool) {
    app.ui.dialog = None;
    app.vc_scanning = scan;
    app.start("vc");
    if scan
        && app.session.running.is_some()
        && let Err(e) = app.session.input(cadcraft_engine::Input::Keyword("Scan".into()))
    {
        app.session.echo(e.to_string());
    }
}

/// Which story cell was typed in this frame.
enum Edit {
    Name(usize),
    Height(usize),
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let t = Tokens::get();
    let mut action: Option<bool> = None;
    let mut hide = false;
    let mut edit: Option<Edit> = None;
    let mut remove: Option<usize> = None;
    // Form1's "Phải là dữ liệu dạng số!": a height or the base elevation that is not a number.
    let f = &app.session.netlpc.vc;
    let bad = f.elevations().is_none() || f.stories.iter().any(|s| !s.height.trim().is_empty() && s.height.trim().parse::<f64>().is_err());
    egui::Window::new(crate::tl!("VC"))
        .id(egui::Id::new("cadcraft-vc-form"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(460.0)
        .centered(ctx)
        .show(ctx, |ui| {
            let f = &mut app.session.netlpc.vc;
            ui.horizontal(|ui| {
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(crate::tl!("Loại cấu kiện"));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.column, true, crate::tl!("Cột"));
                            ui.radio_value(&mut f.column, false, crate::tl!("Vách"));
                        });
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(crate::tl!("Nối thép mỗi"));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.splice_one, true, crate::tl!("1 tầng"));
                            ui.radio_value(&mut f.splice_one, false, crate::tl!("2 tầng"));
                        });
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(crate::tl!("Xét động đất:"));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.seismic, true, crate::tl!("Có"));
                            ui.radio_value(&mut f.seismic, false, crate::tl!("Không"));
                        });
                    });
                });
            });
            ui.add_space(4.0);
            let elev = f.elevations();
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                let name_w = crate::fit::edit(ui, crate::tl!("Tên tầng"), f.stories.iter().map(|s| s.name.as_str()), 70.0);
                let height_w = crate::fit::edit(ui, crate::tl!("Chiều cao"), f.stories.iter().map(|s| s.height.as_str()), 80.0);
                let base_w = crate::fit::edit(ui, crate::tl!("Cao độ (m)"), [f.base.as_str()], 80.0);
                egui::Grid::new("vc-stories").num_columns(5).striped(true).spacing(vec2(8.0, 3.0)).show(ui, |ui| {
                    ui.strong(crate::tl!("Tên tầng"));
                    ui.strong(crate::tl!("Chiều cao"));
                    ui.strong(crate::tl!("Cao độ (m)"));
                    ui.strong(crate::tl!("Thay đổi thép"));
                    ui.label("");
                    ui.end_row();
                    let n = f.stories.len();
                    for i in 0..=n {
                        if i < n {
                            let st = &mut f.stories[i];
                            if ui.add(egui::TextEdit::singleline(&mut st.name).desired_width(name_w).min_size(egui::vec2(name_w, 0.0))).changed() {
                                edit = Some(Edit::Name(i));
                            }
                            if ui
                                .add(egui::TextEdit::singleline(&mut st.height).desired_width(height_w).min_size(egui::vec2(height_w, 0.0)))
                                .changed()
                            {
                                edit = Some(Edit::Height(i));
                            }
                        } else {
                            ui.label("");
                            ui.label("");
                        }
                        // The base elevation is typed; the levels above follow from the heights.
                        if i == 0 {
                            ui.add(egui::TextEdit::singleline(&mut f.base).desired_width(base_w).min_size(egui::vec2(base_w, 0.0)));
                        } else {
                            let v = elev.as_ref().and_then(|e| e.get(i)).map(|v| cadcraft_engine::cmd::netlpc::number_text(*v)).unwrap_or_default();
                            ui.label(RichText::new(v).color(t.text_dim));
                        }
                        if i < n {
                            ui.checkbox(&mut f.stories[i].change, "");
                            if crate::icons::button(ui, crate::icons::Icon::Close, 18.0, "Delete row", false).clicked() {
                                remove = Some(i);
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            if ui.button(crate::tl!("+ Add story")).clicked() {
                f.stories.push(Default::default());
            }
            if bad {
                ui.colored_label(t.warn, crate::tl!("Phải là dữ liệu dạng số!"));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Tên cột:"));
                crate::fit::line(ui, &mut f.name, 50.0);
                ui.label(crate::tl!("Số lượng:"));
                crate::fit::line(ui, &mut f.qty, 30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::tl!("Vẽ")).clicked() {
                        action = Some(false);
                    }
                    if ui.button(crate::tl!("Trở lại")).clicked() {
                        hide = true;
                    }
                    if ui.button(crate::tl!("Quét đường")).clicked() {
                        action = Some(true);
                    }
                });
            });
        });
    let f = &mut app.session.netlpc.vc;
    if let Some(i) = remove
        && i < f.stories.len()
    {
        f.stories.remove(i);
    }
    match edit {
        Some(Edit::Name(i)) => f.renamed(i),
        Some(Edit::Height(i)) => {
            f.height_changed(i);
        }
        None => {}
    }
    if hide {
        *open = false;
    }
    if let Some(scan) = action {
        *open = false;
        start(app, scan);
    }
}
