//! VD (VD.dll, vẽ dầm): its form, as MainFrm has it. The fields are the session's
//! (`netlpc.vd`), so the form opens again with the beam last typed. Tabs "Kích thước hình học"
//! (a row per support, the cross beams in "Khai báo dầm giao"), "Bố trí thép" (a row per support
//! with a type; main bars greyed out where they come from the span before) and "Thiết lập chung"
//! (stirrup types, paper, anchor, slab, level). "Vẽ" hides the form, shows VD.dll's warnings and
//! asks for the point; "Trở lại" hides it.
//!
//! "Quét đường" hides it while COLUMN, BEAM and CENTER_LINE lines are selected and shows it
//! again with the supports read.
//!
//! VMC's Form3: "Thông số dầm" and "Thông số chung"; "Vẽ dầm" hides it and asks for the point,
//! "Lấy thông số dầm" hides it while a section VMC drew is selected and shows it again filled.

use egui::{RichText, vec2};

use crate::CadApp;
use crate::theme::Tokens;
use cadcraft_engine::cmd::netlpc::vd;

pub const DIALOG: &str = "vd";
/// VMC's form (Form3).
pub const DIALOG_VMC: &str = "vmc";

/// What the form keeps between frames: its tab and the cross beams being edited.
#[derive(Default)]
pub struct State {
    pub tab: usize,
    /// "Khai báo dầm giao": the support's row and its cross beams (width, height, distance, slab).
    pub cross: Option<(usize, Vec<[String; 4]>)>,
    /// Form3's tab.
    pub vmc_tab: usize,
    /// "Lấy thông số dầm" is selecting: the form comes back when it ends.
    pub vmc_reading: bool,
    /// "Quét đường" is selecting: the VD form comes back when it ends.
    pub vd_scanning: bool,
}

/// Open the form (VD typed, after NETLOAD of VD.dll).
pub fn open(app: &mut CadApp) {
    app.vd.vd_scanning = false;
    app.session.netlpc.vd.sync_bars();
    app.ui.dialog = Some(DIALOG.into());
}

fn cell(ui: &mut egui::Ui, text: &mut String, width: f32) -> bool {
    ui.add(egui::TextEdit::singleline(text).desired_width(width)).changed()
}

fn combo(ui: &mut egui::Ui, id: String, value: &mut String, items: &[&str], width: f32) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).selected_text(value.as_str()).width(width).show_ui(ui, |ui| {
        for it in std::iter::once("").chain(items.iter().copied()) {
            changed |= ui.selectable_value(value, it.to_string(), if it.is_empty() { " " } else { it }).changed();
        }
    });
    changed
}

fn geometry(ui: &mut egui::Ui, f: &mut vd::Form, cross: &mut Option<(usize, Vec<[String; 4]>)>) {
    let mut remove = None;
    let mut open_cross = None;
    egui::ScrollArea::both().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("vd-geo").striped(true).spacing(vec2(4.0, 3.0)).show(ui, |ui| {
            for h in [
                crate::tl!("ID"),
                crate::tl!("Tên trục"),
                crate::tl!("Khoảng cách"),
                crate::tl!("Loại gối"),
                crate::tl!("Gối rộng"),
                crate::tl!("Gối cao"),
                crate::tl!("Lệch cao"),
                crate::tl!("Lệch trục"),
                crate::tl!("Dầm rộng"),
                crate::tl!("Dầm cao"),
                crate::tl!("Lệch cao"),
                crate::tl!("Dầm giao"),
            ] {
                ui.strong(h);
            }
            ui.label("");
            ui.end_row();
            let n = f.geo.len();
            for i in 0..n {
                ui.label((i + 1).to_string());
                let g = &mut f.geo[i];
                cell(ui, &mut g.axis, 34.0);
                cell(ui, &mut g.spacing, 50.0);
                combo(ui, format!("vd-kind-{i}"), &mut g.kind, &vd::SUPPORT_KINDS, 70.0);
                cell(ui, &mut g.width, 44.0);
                cell(ui, &mut g.height, 44.0);
                cell(ui, &mut g.drop, 44.0);
                cell(ui, &mut g.offset, 44.0);
                cell(ui, &mut g.beam_width, 44.0);
                cell(ui, &mut g.beam_height, 44.0);
                cell(ui, &mut g.beam_drop, 44.0);
                if ui.button(g.cross.len().to_string()).on_hover_text(crate::tl!("Khai báo dầm giao")).clicked() {
                    open_cross = Some(i);
                }
                if ui.small_button("✕").on_hover_text(crate::tl!("Delete row")).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    });
    if let Some(i) = open_cross {
        *cross = Some((i, f.cross_rows(i)));
    }
    if let Some(i) = remove {
        f.geo.remove(i);
    }
    if ui.button(crate::tl!("+ Thêm gối")).clicked() {
        f.geo.push(vd::GeoRow { beam_width: "600".into(), beam_height: "800".into(), ..Default::default() });
    }
}

fn bars(ui: &mut egui::Ui, f: &mut vd::Form) {
    let t = Tokens::get();
    let areas = vd::areas(f);
    egui::ScrollArea::both().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("vd-bars").striped(true).spacing(vec2(4.0, 3.0)).show(ui, |ui| {
            for h in [
                crate::tl!("ID"),
                crate::tl!("Chủ trên"),
                crate::tl!("Gia cường"),
                crate::tl!("Chủ dưới"),
                crate::tl!("Gia cường"),
                crate::tl!("A- gối"),
                crate::tl!("A+ nhịp"),
                crate::tl!("Ngắt thép"),
                crate::tl!("Kiểu đai"),
            ] {
                ui.strong(h);
            }
            ui.end_row();
            let types: Vec<String> = (1..=f.stirrups.len().max(1)).map(|i| i.to_string()).collect();
            let types: Vec<&str> = types.iter().map(String::as_str).collect();
            for i in 0..f.bars.len() {
                ui.label((i + 1).to_string());
                // Bars on through the support: the span before's, greyed out (MainFrm's ReadOnly).
                let inherit = vd::inherits(f, i);
                let (top, bottom) = vd::main_bars(f, i);
                let b = &mut f.bars[i];
                if inherit {
                    ui.label(RichText::new(top).color(t.text_dim));
                } else {
                    cell(ui, &mut b.top, 60.0);
                }
                cell(ui, &mut b.top_extra, 60.0);
                if inherit {
                    ui.label(RichText::new(bottom).color(t.text_dim));
                } else {
                    cell(ui, &mut b.bottom, 60.0);
                }
                cell(ui, &mut b.bottom_extra, 60.0);
                let (am, ap) = areas.get(i).copied().unwrap_or_default();
                ui.label(RichText::new(vd::g7(am)).color(t.text_dim));
                ui.label(RichText::new(vd::g7(ap)).color(t.text_dim));
                combo(ui, format!("vd-cut-{i}"), &mut b.cut, &vd::CUTS, 60.0);
                combo(ui, format!("vd-stir-{i}"), &mut b.stirrup, &types, 40.0);
                ui.end_row();
            }
        });
    });
}

fn settings(ui: &mut egui::Ui, f: &mut vd::Form) {
    ui.horizontal_top(|ui| {
        ui.group(|ui| {
            ui.vertical(|ui| {
                ui.label(crate::tl!("Kiểu thép đai"));
                let mut remove = None;
                egui::Grid::new("vd-stirrups").striped(true).spacing(vec2(4.0, 3.0)).show(ui, |ui| {
                    for h in [crate::tl!("SH"), "Φ", crate::tl!("a Gối"), crate::tl!("a Nhịp"), crate::tl!("Nhánh")] {
                        ui.strong(h);
                    }
                    ui.label("");
                    ui.end_row();
                    for (i, st) in f.stirrups.iter_mut().enumerate() {
                        ui.label((i + 1).to_string());
                        cell(ui, &mut st.dia, 30.0);
                        cell(ui, &mut st.support, 50.0);
                        cell(ui, &mut st.span, 50.0);
                        ui.add(egui::TextEdit::singleline(&mut st.branches).desired_width(24.0).char_limit(1));
                        if ui.small_button("✕").on_hover_text(crate::tl!("Delete row")).clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove
                    && f.stirrups.len() > 1
                {
                    f.stirrups.remove(i);
                }
                if f.stirrups.len() < 5 && ui.button(crate::tl!("+ Thêm kiểu đai")).clicked() {
                    f.stirrups.push(vd::StirrupType::default());
                }
            });
        });
        ui.group(|ui| {
            egui::Grid::new("vd-other").spacing(vec2(6.0, 4.0)).show(ui, |ui| {
                ui.label(crate::tl!("Trình bày khổ"));
                ui.horizontal(|ui| {
                    let before = f.paper.clone();
                    egui::ComboBox::from_id_salt("vd-paper").selected_text(f.paper.as_str()).width(110.0).show_ui(ui, |ui| {
                        for (p, _) in vd::PAPERS {
                            ui.selectable_value(&mut f.paper, p.to_string(), p);
                        }
                    });
                    if f.paper != before
                        && let Some((_, len)) = vd::PAPERS.iter().find(|(p, _)| *p == f.paper)
                    {
                        f.row_len = len.to_string();
                    }
                    cell(ui, &mut f.row_len, 60.0);
                });
                ui.end_row();
                ui.label(crate::tl!("Neo/nối:"));
                ui.horizontal(|ui| {
                    cell(ui, &mut f.anchor, 30.0);
                    ui.label(crate::tl!("d"));
                });
                ui.end_row();
                ui.label(crate::tl!("Sàn dày:"));
                cell(ui, &mut f.slab, 50.0);
                ui.end_row();
                ui.label(crate::tl!("Cao độ:"));
                cell(ui, &mut f.level, 80.0);
                ui.end_row();
            });
        });
    });
}

/// "Khai báo dầm giao": the cross beams of one support.
fn cross_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some((row, mut rows)) = app.vd.cross.take() else { return };
    let mut open = true;
    let mut accept = false;
    let mut quit = false;
    egui::Window::new(crate::tl!("Khai báo dầm giao")).id(egui::Id::new("cadcraft-vd-cross")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label(crate::tf!("Nhịp chính thứ: {n}", n = row + 1));
        let mut remove = None;
        egui::Grid::new("vd-cross").striped(true).spacing(vec2(4.0, 3.0)).show(ui, |ui| {
            for h in [crate::tl!("ID"), crate::tl!("Dầm rộng"), crate::tl!("Dầm cao"), crate::tl!("Khoảng cách"), crate::tl!("Sàn dày")] {
                ui.strong(h);
            }
            ui.label("");
            ui.end_row();
            for (i, r) in rows.iter_mut().enumerate() {
                ui.label((i + 1).to_string());
                for c in r.iter_mut() {
                    cell(ui, c, 50.0);
                }
                if ui.small_button("✕").on_hover_text(crate::tl!("Delete row")).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            rows.remove(i);
        }
        if rows.len() < 10 && ui.button(crate::tl!("+ Thêm dầm giao")).clicked() {
            rows.push(Default::default());
        }
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Chấp thuận")).clicked() {
                accept = true;
            }
            if ui.button(crate::tl!("Thoát")).clicked() {
                quit = true;
            }
        });
    });
    if accept {
        app.session.netlpc.vd.set_cross(row, &rows);
    } else if open && !quit {
        app.vd.cross = Some((row, rows));
    }
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut draw = false;
    let mut scan = false;
    let mut hide = false;
    let title = format!("{} 19.2.7.0", crate::tl!("VD"));
    egui::Window::new(title)
        .id(egui::Id::new("cadcraft-vd-form"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(760.0)
        .show(ctx, |ui| {
            let st = &mut app.vd;
            ui.horizontal(|ui| {
                for (i, name) in [crate::tl!("Kích thước hình học"), crate::tl!("Bố trí thép"), crate::tl!("Thiết lập chung")].into_iter().enumerate() {
                    ui.selectable_value(&mut st.tab, i, name);
                }
            });
            ui.separator();
            let f = &mut app.session.netlpc.vd;
            match st.tab {
                0 => geometry(ui, f, &mut st.cross),
                1 => bars(ui, f),
                _ => settings(ui, f),
            }
            f.sync_bars();
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Tên dầm:"));
                cell(ui, &mut f.name, 50.0);
                ui.label(crate::tl!("SL:"));
                cell(ui, &mut f.qty, 24.0);
                ui.label(crate::tl!("- MC ngang trục:"));
                cell(ui, &mut f.axis_label, 24.0);
                ui.label(crate::tl!("Lệch trục:"));
                cell(ui, &mut f.offset, 34.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::tl!("Vẽ")).clicked() {
                        draw = true;
                    }
                    if ui.button(crate::tl!("Trở lại")).clicked() {
                        hide = true;
                    }
                    if ui.button(crate::tl!("Quét đường")).on_hover_text(crate::tl!("Chọn các đoạn COLUMN, BEAM và CENTER_LINE cắt dọc dầm")).clicked() {
                        scan = true;
                    }
                });
            });
        });
    cross_window(app, ctx);
    if hide {
        *open = false;
        app.vd.cross = None;
    }
    if draw {
        *open = false;
        app.vd.cross = None;
        app.start("vd");
    }
    if scan {
        *open = false;
        app.vd.cross = None;
        app.vd.vd_scanning = true;
        app.start("vd");
        if app.session.running.is_some()
            && let Err(e) = app.session.input(cadcraft_engine::Input::Keyword("Scan".into()))
        {
            app.session.echo(e.to_string());
        }
    }
}

/// Open Form3 (VMC typed, after NETLOAD of VD.dll).
pub fn open_vmc(app: &mut CadApp) {
    app.vd.vmc_reading = false;
    app.ui.dialog = Some(DIALOG_VMC.into());
}

/// Every frame: once "Lấy thông số dầm" has ended, show Form3 again.
pub fn resume(app: &mut CadApp) {
    if app.session.running.is_some() {
        return;
    }
    if app.vd.vmc_reading {
        app.vd.vmc_reading = false;
        if cadcraft_engine::cmd::netlpc::find(&app.session, "vmc").is_some() {
            app.ui.dialog = Some(DIALOG_VMC.into());
        }
    }
    if app.vd.vd_scanning {
        app.vd.vd_scanning = false;
        if cadcraft_engine::cmd::netlpc::find(&app.session, "vd").is_some() {
            app.vd.tab = 0;
            app.ui.dialog = Some(DIALOG.into());
        }
    }
}

/// Hide Form3 and run VMC; with `read`, "Lấy thông số dầm".
fn start_vmc(app: &mut CadApp, read: bool) {
    app.ui.dialog = None;
    app.vd.vmc_reading = read;
    app.start("vmc");
    if read
        && app.session.running.is_some()
        && let Err(e) = app.session.input(cadcraft_engine::Input::Keyword("Read".into()))
    {
        app.session.echo(e.to_string());
    }
}

pub fn dialog_vmc(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut action: Option<bool> = None;
    let mut hide = false;
    let title = format!("{} 19.2.7.0", crate::tl!("VD"));
    egui::Window::new(title).id(egui::Id::new("cadcraft-vmc-form")).open(open).collapsible(false).resizable(false).show(ctx, |ui| {
        let tab = &mut app.vd.vmc_tab;
        ui.horizontal(|ui| {
            ui.selectable_value(tab, 0, crate::tl!("Thông số dầm"));
            ui.selectable_value(tab, 1, crate::tl!("Thông số chung"));
        });
        ui.separator();
        let f = &mut app.session.netlpc.vmc;
        if *tab == 0 {
            egui::Grid::new("vmc-beam").num_columns(2).spacing(vec2(6.0, 3.0)).show(ui, |ui| {
                for (label, v) in [
                    (crate::tl!("Tên dầm:"), &mut f.name),
                    (crate::tl!("Số lượng:"), &mut f.qty),
                    (crate::tl!("Dầm rộng:"), &mut f.width),
                    (crate::tl!("Dầm cao:"), &mut f.height),
                    (crate::tl!("Tên trục:"), &mut f.axis),
                    (crate::tl!("Lệch trục:"), &mut f.offset),
                    (crate::tl!("Thông thủy:"), &mut f.clear),
                    (crate::tl!("Gối trái rộng:"), &mut f.left),
                    (crate::tl!("Gối phải rộng:"), &mut f.right),
                    (crate::tl!("Thép dọc trên:"), &mut f.top),
                    (crate::tl!("Thép dọc dưới:"), &mut f.bottom),
                    (crate::tl!("Thép đai:"), &mut f.stirrup),
                ] {
                    ui.label(label);
                    cell(ui, v, 90.0);
                    ui.end_row();
                }
            });
        } else {
            egui::Grid::new("vmc-other").num_columns(2).spacing(vec2(6.0, 3.0)).show(ui, |ui| {
                ui.label(crate::tl!("Neo/nối:"));
                ui.horizontal(|ui| {
                    cell(ui, &mut f.anchor, 30.0);
                    ui.label(crate::tl!("d"));
                });
                ui.end_row();
                ui.label(crate::tl!("Sàn dày:"));
                cell(ui, &mut f.slab, 50.0);
                ui.end_row();
                // Form3 shows the level but does not use it.
                ui.label(crate::tl!("Cao độ:"));
                ui.add_enabled(false, egui::TextEdit::singleline(&mut f.level).desired_width(80.0));
                ui.end_row();
            });
            if ui.button(crate::tl!("Thoát")).clicked() {
                hide = true;
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Lấy thông số dầm")).clicked() {
                action = Some(true);
            }
            if ui.button(crate::tl!("Trở lại")).clicked() {
                hide = true;
            }
            if ui.button(crate::tl!("Vẽ dầm")).clicked() {
                action = Some(false);
            }
        });
    });
    if hide {
        *open = false;
    }
    if let Some(read) = action {
        *open = false;
        start_vmc(app, read);
    }
}
