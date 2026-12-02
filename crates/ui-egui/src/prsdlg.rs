//! PRS (PRS.dll, "Prokon support"): its windows, as PRS.dll has them.
//!
//! - "Prokon support" (Form3): Lấy nội lực từ Etabs, Quét tiết diện (the window hides while the
//!   outlines are selected and comes back with the table), Sao chép; the section table.
//! - "Import Etabs Access/XML Data" (Form1): the export's six tables in tabs, Lấy dữ liệu, Rec/Cir
//!   Column, General Column, the ETABS version and units, Hướng dẫn.
//! - "Prokon data forces" (Form2): the filters (Tiết diện, Tên cột, Tầng, Tổ hợp), Lọc, Sao chép,
//!   and the force table.
//! - "Hướng dẫn" (Form4): how to export from ETABS 9.7.4 and 2016 (text only).
//!
//! The tables are the session's (`netlpc.prs`); "Sao chép" puts the table on the clipboard as
//! tab-separated text, for Prokon.

use crate::popup::Centered as _;
use egui::{RichText, vec2};
use serde_json::json;

use crate::CadApp;

/// Which PRS windows are open.
#[derive(Clone, Debug, Default)]
pub struct Windows {
    pub main: bool,
    pub import: bool,
    pub forces: bool,
    pub help: bool,
    /// The main window is hidden while Quét tiết diện runs.
    pub scanning: bool,
    /// The filters as typed (Lọc applies them).
    pub filters: [String; 4],
    pub tab: usize,
    pub notice: Option<String>,
}

/// PRS typed (after NETLOAD of PRS.dll): the main window.
pub fn open(app: &mut CadApp) {
    app.prs.main = true;
    app.prs.scanning = false;
}

/// Every frame: once Quét tiết diện has ended, show the main window again.
pub fn resume(app: &mut CadApp) {
    if app.prs.scanning && app.session.running.is_none() {
        app.prs.scanning = false;
        app.prs.main = cadcraft_engine::cmd::netlpc::find(&app.session, "prs").is_some();
    }
}

const HELP_9: &str = "Hướng dẫn cách xuất dữ liệu:\n1. Windows 64bit cài office 32bit (cụ thể là Access Database Engine 32 bit) chạy sẽ bị lỗi không tương thích, nếu bị lỗi này thì sử dụng etabs 2016 để tính toán\n2. Xuất dữ liệu Access với định dạng *.MDB\n3. Chọn tổ hợp xuất để giảm dung lượng file xuất\n4. Những bảng gạch chân đỏ hình bên là những bảng cần xuất, hoặc đối với những công trình nhỏ có thể chọn xuất toàn bộ.\n\nCác bảng cần xuất: Control Parameters, Frame Section Properties, Pier Section Properties, Frame Section Assignments, Column Forces, Pier Forces.";
const HELP_2016: &str = "Hướng dẫn cách xuất dữ liệu:\n1. Ứng dụng chưa chạy thử với etabs các phiên bản 13, 15, 17 nhưng có thể sẽ chạy được vì các phiên bản này có dạng dữ liệu tương đồng,\n2. Xuất dữ liệu với định dạng *.XML,\n3. Chỉ xuất Selection only sẽ bị lỗi bảng Pier Section Properties, như vậy nếu có Pier thì nên xuất toàn bộ phần tử,\n4. Chọn tổ hợp xuất để giảm dung lượng file xuất như hình dưới,\n5. Những bảng gạch chân đỏ hình bên là những bảng cần xuất, hoặc đối với những công trình nhỏ có thể chọn xuất toàn bộ.\n\nCác bảng cần xuất: Program Control, Frame Sections, Pier Section Properties, Frame Assignments - Summary, Column Forces, Pier Forces.";

pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    if cadcraft_engine::cmd::netlpc::find(&app.session, "prs").is_none() {
        return;
    }
    if app.prs.main && !app.prs.scanning {
        main(app, ctx);
    }
    if app.prs.import {
        import(app, ctx);
    }
    if app.prs.forces {
        forces(app, ctx);
    }
    if app.prs.help {
        help(app, ctx);
    }
}

fn run(app: &mut CadApp, p: serde_json::Value) {
    if let Err(e) = app.run("prs", p) {
        app.session.echo(e.clone());
        app.prs.notice = Some(e);
    }
}

fn main(app: &mut CadApp, ctx: &egui::Context) {
    let mut open = true;
    let (mut scan, mut copy, mut import) = (false, false, false);
    egui::Window::new(crate::tl!("Prokon support"))
        .id(egui::Id::new("cadcraft-prs-main"))
        .open(&mut open)
        .default_size(vec2(300.0, 380.0))
        .centered(ctx)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                import = ui.button(crate::tl!("Lấy nội lực từ Etabs")).clicked();
                scan = ui.button(crate::tl!("Quét tiết diện")).clicked();
                copy = ui.button(crate::tl!("Sao chép")).clicked();
            });
            let rows = &mut app.session.netlpc.prs.section;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let heads = [crate::tl!("Code"), crate::tl!("X/Radius or Bar dia. (mm)"), crate::tl!("Y (mm) Angle(o)")];
                let w = [
                    crate::fit::edit(ui, heads[0], rows.iter().map(|r| r.code.as_str()), 40.0),
                    crate::fit::edit(ui, heads[1], rows.iter().map(|r| r.x.as_str()), 110.0),
                    crate::fit::edit(ui, heads[2], rows.iter().map(|r| r.y.as_str()), 90.0),
                ];
                egui::Grid::new("prs-section").num_columns(3).striped(true).spacing(vec2(8.0, 3.0)).show(ui, |ui| {
                    for h in heads {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for r in rows.iter_mut() {
                        ui.add(egui::TextEdit::singleline(&mut r.code).desired_width(w[0]).min_size(egui::vec2(w[0], 0.0)));
                        ui.add(egui::TextEdit::singleline(&mut r.x).desired_width(w[1]).min_size(egui::vec2(w[1], 0.0)));
                        ui.add(egui::TextEdit::singleline(&mut r.y).desired_width(w[2]).min_size(egui::vec2(w[2], 0.0)));
                        ui.end_row();
                    }
                });
                if ui.small_button(crate::tl!("+ Add row")).clicked() {
                    rows.push(Default::default());
                }
            });
        });
    app.prs.main = open;
    if import {
        app.prs.import = true;
    }
    if copy {
        ctx.copy_text(cadcraft_engine::cmd::netlpc::prs::section_text(&app.session.netlpc.prs.section));
    }
    if scan {
        app.prs.scanning = true;
        app.start("prs");
    }
}

fn import(app: &mut CadApp, ctx: &egui::Context) {
    let mut open = true;
    let (mut load, mut rec, mut general, mut help) = (false, false, false, false);
    let mut tab = app.prs.tab;
    let notice = app.prs.notice.clone();
    egui::Window::new(crate::tl!("Import Etabs Access/XML Data"))
        .id(egui::Id::new("cadcraft-prs-import"))
        .open(&mut open)
        .default_size(vec2(650.0, 340.0))
        .centered(ctx)
        .show(ctx, |ui| {
            let etabs = app.session.netlpc.prs.etabs.as_ref();
            ui.horizontal_wrapped(|ui| {
                for (i, name) in [
                    "Column Forces",
                    "Frame Section Assignments",
                    "Frame Section Properties",
                    "Control Parameters",
                    "Pier Forces",
                    "Pier Section Properties",
                ]
                .iter()
                .enumerate()
                {
                    ui.selectable_value(&mut tab, i, *name);
                }
            });
            ui.separator();
            let table = etabs.and_then(|e| cadcraft_engine::cmd::netlpc::prs::tabs(e)[tab].1);
            egui::ScrollArea::both().max_height(240.0).auto_shrink([false, false]).show(ui, |ui| {
                if let Some(t) = table {
                    egui::Grid::new(("prs-table", tab)).striped(true).show(ui, |ui| {
                        for f in &t.fields {
                            ui.strong(f);
                        }
                        ui.end_row();
                        // A long table shows its first rows; all of them are used.
                        for r in t.rows.iter().take(2000) {
                            for v in r {
                                ui.label(v);
                            }
                            ui.end_row();
                        }
                    });
                    if t.rows.len() > 2000 {
                        ui.label(crate::tf!("{n} rows in all", n = t.rows.len()));
                    }
                }
            });
            if let Some(n) = &notice {
                ui.label(RichText::new(n.as_str()).color(crate::theme::Tokens::get().warn));
            }
            ui.horizontal(|ui| {
                load = ui.button(crate::tl!("Lấy dữ liệu")).clicked();
                rec = ui.button(crate::tl!("Rec/Cir Column")).clicked();
                general = ui.button(crate::tl!("General Column")).clicked();
                ui.label(crate::tl!("Phiên bản ETABS:"));
                ui.label(etabs.map_or("---", |e| e.version.as_str()));
                ui.label(crate::tl!("Đơn vị:"));
                ui.label(etabs.map_or("---", |e| e.units.as_str()));
                help = ui.button(crate::tl!("Hướng dẫn")).clicked();
            });
        });
    app.prs.tab = tab;
    app.prs.import = open;
    if help {
        app.prs.help = true;
    }
    if load && let Some(path) = app.services.open_file(&crate::ETABS_FILE) {
        app.prs.notice = None;
        match app.run("prs", json!({"load": path})) {
            Ok(_) => {
                app.prs.notice =
                    Some(crate::tl!("Dữ liệu sẵn sàng, chọn Rec/Cir Column hoặc General Column để xuất dữ liệu dạng tương ứng").to_string())
            }
            Err(e) => {
                app.session.echo(e.clone());
                app.prs.notice = Some(e);
            }
        }
    }
    if rec || general {
        app.prs.notice = None;
        run(app, json!({"forces": if general { "general" } else { "rec" }}));
        app.prs.filters = std::array::from_fn(|_| cadcraft_engine::cmd::netlpc::prs::ALL.to_string());
        app.prs.forces = app.session.netlpc.prs.forces.is_some();
    }
}

fn forces(app: &mut CadApp, ctx: &egui::Context) {
    let mut open = true;
    let (mut filter, mut copy) = (false, false);
    let mut filters = app.prs.filters.clone();
    egui::Window::new(crate::tl!("Prokon data forces"))
        .id(egui::Id::new("cadcraft-prs-forces"))
        .open(&mut open)
        .default_size(vec2(730.0, 340.0))
        .centered(ctx)
        .show(ctx, |ui| {
            let Some(f) = app.session.netlpc.prs.forces.as_ref() else { return };
            let choices = f.choices();
            ui.horizontal(|ui| {
                let labels = [crate::tl!("Tiết diện:"), crate::tl!("Tên cột:"), crate::tl!("Tầng:"), crate::tl!("Tổ hợp:")];
                for (i, label) in labels.into_iter().enumerate() {
                    ui.label(label);
                    crate::fit::line(ui, &mut filters[i], 80.0);
                    egui::ComboBox::from_id_salt(("prs-filter", i)).width(16.0).selected_text("").show_ui(ui, |ui| {
                        for c in std::iter::once(cadcraft_engine::cmd::netlpc::prs::ALL).chain(choices[i].iter().map(String::as_str)) {
                            if ui.selectable_label(filters[i] == c, c).clicked() {
                                filters[i] = c.to_string();
                            }
                        }
                    });
                }
                filter = ui.button(crate::tl!("Lọc")).clicked();
                copy = ui.button(crate::tl!("Sao chép")).clicked();
            });
            let shown = f.visible();
            let heads = [crate::tl!("Trường hợp"), crate::tl!("Mô tả"), "P", "MXtop", "MYtop", "MXbot", "MYbot"];
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("prs-forces").striped(true).show(ui, |ui| {
                    ui.label("");
                    for h in heads {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for (n, &i) in shown.iter().enumerate() {
                        let (a, b, head) = f.columns(i, n);
                        ui.label(head);
                        ui.label(a);
                        ui.label(b);
                        for v in f.rows[i].values {
                            ui.label(cadcraft_engine::cmd::netlpc::number_text(v));
                        }
                        ui.end_row();
                    }
                });
            });
        });
    app.prs.filters = filters.clone();
    app.prs.forces = open;
    if filter && let Some(f) = app.session.netlpc.prs.forces.as_mut() {
        f.filters = filters;
    }
    if copy && let Some(f) = app.session.netlpc.prs.forces.as_ref() {
        ctx.copy_text(f.text());
    }
}

fn help(app: &mut CadApp, ctx: &egui::Context) {
    let mut open = true;
    let id = egui::Id::new("cadcraft-prs-help-tab");
    let mut tab = ctx.data(|d| d.get_temp::<usize>(id)).unwrap_or(1);
    egui::Window::new(crate::tl!("Hướng dẫn"))
        .id(egui::Id::new("cadcraft-prs-help"))
        .open(&mut open)
        .default_size(vec2(600.0, 260.0))
        .centered(ctx)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut tab, 0, crate::tl!("Etabs 9.7.4"));
                ui.selectable_value(&mut tab, 1, crate::tl!("Etabs 2016"));
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.label(RichText::new(if tab == 0 { HELP_9 } else { HELP_2016 }).size(14.0));
                if tab == 0 {
                    ui.label(crate::tl!("UbotCAD reads the XML export only: export the same tables as XML."));
                }
            });
        });
    ctx.data_mut(|d| d.insert_temp(id, tab));
    app.prs.help = open;
}
