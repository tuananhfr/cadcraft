//! Style and settings dialogs opened from the menus: Linetype Manager, Point Style, Text Style,
//! Table Style, Multileader Style, Page Setup Manager, Plot and Constraint Settings.
//!
//! Typed or chosen from a menu (no parameters) these commands open their dialog; JSON calls run
//! the command. The dialogs read the drawing and change it only through the same commands
//! (`app.run`), so every change is undoable and scriptable.

use crate::popup::Centered as _;
use std::sync::atomic::{AtomicU32, Ordering};

use egui::{RichText, Sense, Stroke, vec2};
use serde_json::{Value, json};

use crate::CadApp;
use crate::parametric::expr_field;
use crate::theme::Tokens;

/// The Enhanced Attribute Editor (EATTEDIT).
mod attedit;
/// The Block Attribute Manager (BATTMAN).
mod battman;
mod dimstyle;

/// Open the dialog for a typed or menu-invoked command. `None` if `id` has no dialog here or the
/// call carries parameters.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if !params.is_null() {
        return None;
    }
    if id == "layout.import" && crate::shortcut_menus::pick_layout_template(app) {
        return Some(Ok(Value::Null));
    }
    let dialog = match id {
        "battman" => "battman",
        "linetype" | "lt" | "ltype" => "linetype",
        "ddptype" | "ptype" => "ptype",
        "style" | "st" => "textstyle",
        "tablestyle" | "ts" => "tablestyle",
        "mleaderstyle" | "mls" => "mleaderstyle",
        "dimstyle" | "dimstyle.dimension" | "d" | "dst" | "ddim" => "dimstyle",
        "purge" | "pu" => "purge",
        "attedit" | "ate" | "eattedit" if attedit::open(app) => "eattedit",
        "pagesetup" => "pagesetup",
        "constraintsettings" | "csettings" => "csettings",
        "plot" | "print" => {
            PLOT_GEN.fetch_add(1, Ordering::Relaxed);
            "plot"
        }
        _ => return None,
    };
    app.ui.dialog = Some(dialog.into());
    Some(Ok(Value::Null))
}

/// Show the dialog named `name`; closes it (`open = false`) if it isn't one of these.
pub fn dialog(app: &mut CadApp, ctx: &egui::Context, name: &str, open: &mut bool) {
    let action = match name {
        "battman" => battman::dialog(app, ctx, open),
        "linetype" => linetype(app, ctx, open),
        "ptype" => point_style(app, ctx, open),
        "textstyle" => text_style(app, ctx, open),
        "tablestyle" => table_style(app, ctx, open),
        "mleaderstyle" => mleader_style(app, ctx, open),
        "dimstyle" => dimstyle::dialog(app, ctx, open),
        "purge" => purge(app, ctx, open),
        "eattedit" => attedit::dialog(app, ctx, open),
        "pagesetup" => page_setup(app, ctx, open),
        "csettings" => constraint_settings(app, ctx, open),
        "plot" => plot(app, ctx, open),
        _ => {
            *open = false;
            None
        }
    };
    if let Some((cmd, p)) = action {
        // Errors are echoed on the command line by `run`; PURGE reports what it deleted.
        let done = app.run(cmd, p);
        // A style that can't be deleted says why in its dialog too.
        if cmd.ends_with(".delete") {
            set_temp(ctx, "style_manager_error", done.as_ref().err().cloned().unwrap_or_default());
        }
        if cmd == "purge"
            && let Some(message) = done.ok().as_ref().and_then(|v| v.get("message")).and_then(Value::as_str)
        {
            for line in message.lines() {
                app.session.echo(line.to_string());
            }
        }
    }
}

/// A command to run after the dialog is drawn.
type Action = Option<(&'static str, Value)>;

fn fmt_num(v: f64) -> String {
    let s = format!("{v:.4}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A number field that commits on Enter or focus loss.
fn num_field(ui: &mut egui::Ui, id: impl egui::AsId, v: f64) -> Option<f64> {
    expr_field(ui, egui::Id::new(id), &fmt_num(v)).and_then(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite())
}

fn temp<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: &str) -> Option<T> {
    ctx.data_mut(|d| d.get_temp::<T>(egui::Id::new(id)))
}

fn set_temp<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: &str, v: T) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(id), v));
}

fn no_drawing(ctx: &egui::Context, title: &str, open: &mut bool) {
    egui::Window::new(crate::i18n::t(title)).id(egui::Id::new(title)).open(open).collapsible(false).resizable(false).centered(ctx).show(ctx, |ui| {
        ui.label(crate::tl!("Open a drawing first."));
    });
}

// ---------- Linetype Manager ----------

fn linetype(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let t = Tokens::get();
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Linetype Manager", open);
        return None;
    };
    let current = d.header.str("CELTYPE", "ByLayer");
    let ltscale = d.header.f64("LTSCALE", 1.0);
    let mut rows: Vec<(String, String, Vec<f64>)> =
        vec![("ByLayer".into(), String::new(), Vec::new()), ("ByBlock".into(), String::new(), Vec::new())];
    rows.extend(
        d.linetypes
            .iter()
            .filter(|l| !l.name.eq_ignore_ascii_case("ByLayer") && !l.name.eq_ignore_ascii_case("ByBlock"))
            .map(|l| (l.name.clone(), l.description.clone(), l.pattern.iter().map(|e| e.length).collect())),
    );
    let library: Vec<String> = cadcraft_doc::library::standard_linetypes().into_iter().map(|l| l.name).filter(|n| d.linetype(n).is_none()).collect();
    let mut sel = temp::<String>(ctx, "ltmgr_sel").filter(|s| rows.iter().any(|r| r.0.eq_ignore_ascii_case(s))).unwrap_or_else(|| current.clone());
    let mut action = None;
    let has_picker = app.services.pick_open_kind.is_some() || app.services.pick_open.is_some();
    let mut form: Option<LtForm> = None;
    egui::Window::new(crate::tl!("Linetype Manager"))
        .id(egui::Id::new("Linetype Manager"))
        .open(open)
        .default_size(vec2(520.0, 360.0))
        .resizable(true)
        .centered(ctx)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("ltmgr_load").selected_text(crate::tl!("Load...")).width(110.0).show_ui(ui, |ui| {
                    if library.is_empty() {
                        ui.label(crate::tl!("Every library linetype is loaded."));
                    } else if ui.selectable_label(false, crate::tl!("All")).clicked() {
                        action = Some(("linetype", json!({ "load": "*" })));
                    }
                    for n in &library {
                        if ui.selectable_label(false, n).clicked() {
                            action = Some(("linetype", json!({ "load": n })));
                        }
                    }
                    // The user's own .lin file (where the host has a file picker).
                    if has_picker {
                        ui.separator();
                        if ui.selectable_label(false, crate::tl!("From File...")).clicked() {
                            form = Some(LtForm::File);
                        }
                    }
                });
                if has_picker && ui.button(crate::tl!("Load File...")).on_hover_text(crate::tl!("Load linetypes from a .lin file")).clicked() {
                    form = Some(LtForm::File);
                }
                if ui.button(crate::tl!("New...")).on_hover_text(crate::tl!("Make a linetype of your own")).clicked() {
                    form = Some(LtForm::New);
                }
                let editable = !["bylayer", "byblock", "continuous"].contains(&sel.to_ascii_lowercase().as_str());
                if ui
                    .add_enabled(editable, egui::Button::new(crate::tl!("Edit...")))
                    .on_hover_text(crate::tl!("Change the selected linetype's dashes, gaps and text"))
                    .clicked()
                {
                    form = Some(LtForm::Edit(sel.clone()));
                }
                let is_current = sel.eq_ignore_ascii_case(&current);
                if ui
                    .add_enabled(!is_current, egui::Button::new(crate::tl!("Current")))
                    .on_hover_text(crate::tl!("Draw new objects with the selected linetype"))
                    .clicked()
                {
                    action = Some(("linetype", json!({ "current": sel })));
                }
            });
            ui.label(RichText::new(crate::tf!("Current linetype: {current}", current = current)).color(t.text_dim));
            ui.separator();
            egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("ltmgr_grid").striped(true).num_columns(3).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
                    for h in [crate::tl!("Linetype"), crate::tl!("Appearance"), crate::tl!("Description")] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for (name, desc, pattern) in &rows {
                        let mut label = RichText::new(name);
                        if name.eq_ignore_ascii_case(&current) {
                            label = label.strong();
                        }
                        let r = ui.selectable_label(sel.eq_ignore_ascii_case(name), label);
                        if r.clicked() {
                            sel = name.clone();
                        }
                        if r.double_clicked() {
                            action = Some(("linetype", json!({ "current": name })));
                        }
                        let (rect, _) = ui.allocate_exact_size(vec2(120.0, 14.0), Sense::hover());
                        if !matches!(name.as_str(), "ByLayer" | "ByBlock") {
                            draw_pattern(ui.painter(), rect, pattern, Stroke::new(1.5, t.text));
                        }
                        ui.label(RichText::new(desc).color(t.text_dim));
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Global scale factor"));
                if let Some(v) = num_field(ui, "ltmgr_scale", ltscale).filter(|v| *v > 0.0) {
                    action = Some(("ltscale", json!({ "scale": v })));
                }
            });
        });
    set_temp(ctx, "ltmgr_sel", sel);
    match form {
        Some(LtForm::File) => crate::linepat::pick_linetypes(app),
        Some(LtForm::New) => crate::linepat::edit_linetype(app, None),
        Some(LtForm::Edit(name)) => crate::linepat::edit_linetype(app, Some(&name)),
        None => {}
    }
    action
}

/// What the Linetype Manager's buttons open.
enum LtForm {
    File,
    New,
    Edit(String),
}

/// A linetype sample: dashes (positive lengths), gaps (negative) and dots (zero), two repeats.
pub(crate) fn draw_pattern(p: &egui::Painter, rect: egui::Rect, pattern: &[f64], stroke: Stroke) {
    let y = rect.center().y;
    let total: f64 = pattern.iter().map(|l| l.abs()).sum();
    if pattern.is_empty() || !total.is_finite() || total <= 0.0 {
        p.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], stroke);
        return;
    }
    let k = f64::from(rect.width()) / (total * 2.0);
    let mut x = f64::from(rect.left());
    for l in pattern.iter().cycle().take(400) {
        if x >= f64::from(rect.right()) {
            break;
        }
        let len = l.abs() * k;
        if *l > 0.0 {
            let end = (x + len).min(f64::from(rect.right()));
            p.line_segment([egui::pos2(x as f32, y), egui::pos2(end as f32, y)], stroke);
        } else if *l == 0.0 {
            p.circle_filled(egui::pos2(x as f32, y), stroke.width, stroke.color);
        }
        x += len.max(1.0);
    }
}

// ---------- Point Style ----------

/// PDMODE values in dialog order: four rows of five.
const PDMODES: [i64; 20] = [0, 1, 2, 3, 4, 32, 33, 34, 35, 36, 64, 65, 66, 67, 68, 96, 97, 98, 99, 100];

/// The point glyph for a PDMODE, as drawn by the point style tiles.
fn draw_point(p: &egui::Painter, c: egui::Pos2, r: f32, mode: i64, stroke: Stroke) {
    let line = |a: egui::Vec2, b: egui::Vec2| p.line_segment([c + a, c + b], stroke);
    match mode & 7 {
        0 => {
            p.circle_filled(c, stroke.width, stroke.color);
        }
        2 => {
            line(vec2(-r, 0.0), vec2(r, 0.0));
            line(vec2(0.0, -r), vec2(0.0, r));
        }
        3 => {
            line(vec2(-r, -r), vec2(r, r));
            line(vec2(-r, r), vec2(r, -r));
        }
        4 => {
            line(vec2(0.0, 0.0), vec2(0.0, -r));
        }
        _ => {}
    }
    if mode & 32 != 0 {
        p.circle_stroke(c, r * 0.7, stroke);
    }
    if mode & 64 != 0 {
        p.rect_stroke(egui::Rect::from_center_size(c, vec2(r * 1.4, r * 1.4)), 0.0, stroke, egui::StrokeKind::Middle);
    }
}

fn point_style(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let t = Tokens::get();
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Point Style", open);
        return None;
    };
    let (mode, pdsize) = (d.header.i64("PDMODE", 0), d.header.f64("PDSIZE", 0.0));
    // PDSIZE 0 is 5% of the screen, negative a percentage of the screen, positive drawing units.
    let rel = pdsize <= 0.0;
    let size = if pdsize == 0.0 { 5.0 } else { pdsize.abs() };
    let set = |m: i64, size: f64, rel: bool| Some(("ddptype", json!({ "pdmode": m, "pdsize": if rel { -size } else { size } })));
    let mut action = None;
    egui::Window::new(crate::tl!("Point Style")).id(egui::Id::new("Point Style")).open(open).collapsible(false).resizable(false).centered(ctx).show(
        ctx,
        |ui| {
            egui::Grid::new("ptype_grid").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                for (i, v) in PDMODES.iter().enumerate() {
                    let (rect, r) = ui.allocate_exact_size(vec2(44.0, 36.0), Sense::click());
                    let fill = if *v == mode {
                        t.accent
                    } else if r.hovered() {
                        t.control_hover
                    } else {
                        t.control
                    };
                    ui.painter().rect_filled(rect, 3.0, fill);
                    draw_point(ui.painter(), rect.center(), 9.0, *v, Stroke::new(1.5, t.text));
                    if r.on_hover_text(crate::tf!("PDMODE {value}", value = v)).clicked() && *v != mode {
                        action = set(*v, size, rel);
                    }
                    if i % 5 == 4 {
                        ui.end_row();
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Point Size"));
                if let Some(v) = num_field(ui, "ptype_size", size).filter(|v| *v > 0.0) {
                    action = set(mode, v, rel);
                }
                ui.label(if rel { "%" } else { crate::tl!("units") });
            });
            if ui.radio(rel, crate::tl!("Set Size Relative to Screen")).clicked() && !rel {
                action = set(mode, size, true);
            }
            if ui.radio(!rel, crate::tl!("Set Size in Absolute Units")).clicked() && rel {
                action = set(mode, size, false);
            }
        },
    );
    action
}

// ---------- Text Style, Table Style and Multileader Style ----------

/// One editable style property.
enum Field {
    Num(&'static str, &'static str, f64),
    Bool(&'static str, &'static str, bool),
    Choice(&'static str, &'static str, String, Vec<String>),
    /// A font name: the stroke font, added SHX fonts, then TrueType fonts, with a filter.
    Font(&'static str, &'static str, String),
}

/// The fonts a text style can use: the built-in stroke font, SHX fonts the user added, then the
/// TrueType fonts (added, bundled, installed).
fn style_fonts() -> Vec<String> {
    let mut out = vec![cadcraft_fonts::BUILTIN_FONT.to_string()];
    out.extend(cadcraft_fonts::ttf::user_fonts().into_iter().filter(|u| u.is_shx()).map(|u| u.stem));
    for c in cadcraft_fonts::ttf::font_choices() {
        if !out.contains(&c.name) {
            out.push(c.name);
        }
    }
    out
}

struct Style {
    name: String,
    fields: Vec<Field>,
}

fn text_style(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Text Style", open);
        return None;
    };
    let mut styles: Vec<Style> = d
        .text_styles
        .iter()
        .map(|s| Style {
            name: s.name.clone(),
            fields: vec![
                Field::Font(
                    "font",
                    crate::tl!("Font"),
                    if s.font.trim().is_empty() { cadcraft_fonts::BUILTIN_FONT.to_string() } else { s.font.clone() },
                ),
                Field::Num("height", crate::tl!("Height (0 = ask)"), s.height),
                Field::Num("widthFactor", crate::tl!("Width factor"), s.width_factor),
                Field::Bool("backwards", crate::tl!("Backwards"), s.backwards),
                Field::Bool("upsideDown", crate::tl!("Upside down"), s.upside_down),
            ],
        })
        .collect();
    if styles.is_empty() {
        let s = cadcraft_doc::TextStyle::default();
        styles.push(Style { name: s.name, fields: Vec::new() });
    }
    let current = d.header.str("TEXTSTYLE", "Standard");
    style_manager(ctx, open, "Text Style", "style", &current, &styles)
}

fn table_style(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Table Style", open);
        return None;
    };
    let mut styles: Vec<Style> = d
        .table_styles
        .iter()
        .map(|s| Style {
            name: s.name.clone(),
            fields: vec![
                Field::Num("textHeight", crate::tl!("Text height"), s.text_height),
                Field::Num("margin", crate::tl!("Cell margin"), s.margin),
                Field::Bool("title", crate::tl!("Title row"), s.title),
                Field::Bool("header", crate::tl!("Header row"), s.header),
            ],
        })
        .collect();
    if styles.is_empty() {
        let s = cadcraft_doc::TableStyle::default();
        styles.push(Style { name: s.name, fields: Vec::new() });
    }
    let current = d.header.str("CTABLESTYLE", "Standard");
    style_manager(ctx, open, "Table Style", "tablestyle", &current, &styles)
}

fn mleader_style(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Multileader Style", open);
        return None;
    };
    let text_styles: Vec<String> = d.text_styles.iter().map(|s| s.name.clone()).collect();
    let mut styles: Vec<Style> = d
        .mleader_styles
        .iter()
        .map(|s| Style {
            name: s.name.clone(),
            fields: vec![
                Field::Num("arrowSize", crate::tl!("Arrowhead size"), s.arrow_size),
                Field::Num("textHeight", crate::tl!("Text height"), s.text_height),
                Field::Num("landingGap", crate::tl!("Landing gap"), s.landing_gap),
                Field::Num("dogleg", crate::tl!("Landing length"), s.dogleg),
                Field::Choice("textStyle", crate::tl!("Text style"), s.text_style.clone(), text_styles.clone()),
            ],
        })
        .collect();
    if styles.is_empty() {
        let s = cadcraft_doc::MLeaderStyle::default();
        styles.push(Style { name: s.name, fields: Vec::new() });
    }
    let current = d.header.str("CMLEADERSTYLE", "Standard");
    style_manager(ctx, open, "Multileader Style", "mleaderstyle", &current, &styles)
}

/// The kinds the Purge dialog lists: `purge.list` key, label.
const PURGE_KINDS: &[(&str, &str)] = &[
    ("blocks", "Blocks"),
    ("layers", "Layers"),
    ("linetypes", "Linetypes"),
    ("textstyles", "Text styles"),
    ("dimstyles", "Dimension styles"),
    ("mleaderstyles", "Multileader styles"),
    ("mlinestyles", "Multiline styles"),
    ("tablestyles", "Table styles"),
    ("groups", "Groups"),
];

/// The Purge dialog: what is unused now, by kind (refreshed after each edit), the kinds to
/// purge, nested purging and zero-length geometry / empty text. -PURGE keeps the prompts.
fn purge(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let Ok(st) = app.session.state() else {
        no_drawing(ctx, "Purge", open);
        return None;
    };
    let revision = st.revision;
    let list = match temp::<(u64, Value)>(ctx, "purge_list").filter(|(r, _)| *r == revision) {
        Some((_, list)) => list,
        None => {
            let list = app.session.execute("purge.list", &json!({})).unwrap_or(Value::Null);
            set_temp(ctx, "purge_list", (revision, list.clone()));
            list
        }
    };
    let names = |key: &str| -> Vec<String> {
        list.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    };
    let mut skip: Vec<String> = temp(ctx, "purge_skip").unwrap_or_default();
    let mut nested = temp::<bool>(ctx, "purge_nested").unwrap_or(true);
    let mut degenerate = temp::<bool>(ctx, "purge_degenerate").unwrap_or(false);
    let mut action = None;
    egui::Window::new(crate::tl!("Purge")).id(egui::Id::new("Purge")).open(open).default_size(vec2(420.0, 420.0)).resizable(true).centered(ctx).show(
        ctx,
        |ui| {
            ui.label(RichText::new(crate::tl!("Unused named objects that can be purged:")).strong());
            egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                for (key, label) in PURGE_KINDS {
                    let items = names(key);
                    let mut on = !skip.iter().any(|k| k == key) && !items.is_empty();
                    let title = format!("{} ({})", crate::i18n::t(label), items.len());
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!items.is_empty(), egui::Checkbox::without_text(&mut on)).changed() {
                            skip.retain(|k| k != key);
                            if !on {
                                skip.push((*key).to_string());
                            }
                        }
                        egui::CollapsingHeader::new(title).id_salt(("purge", *key)).show(ui, |ui| {
                            for n in items.iter().take(500) {
                                ui.label(n);
                            }
                        });
                    });
                }
            });
            ui.separator();
            ui.checkbox(&mut nested, crate::tl!("Purge nested items"));
            let zero = list.get("zeroLength").and_then(Value::as_u64).unwrap_or(0);
            let empty = list.get("emptyText").and_then(Value::as_u64).unwrap_or(0);
            ui.checkbox(&mut degenerate, crate::tf!("Zero-length geometry and empty text ({count})", count = zero + empty));
            ui.horizontal(|ui| {
                let mut kinds: Vec<&str> = PURGE_KINDS.iter().map(|(k, _)| *k).filter(|k| !names(k).is_empty()).collect();
                let all = kinds.clone();
                kinds.retain(|k| !skip.iter().any(|s| s == k));
                let extra: &[&str] = if degenerate { &["zerolength", "emptytext"] } else { &[] };
                let checked: Vec<&str> = kinds.iter().copied().chain(extra.iter().copied()).collect();
                if ui.add_enabled(!checked.is_empty(), egui::Button::new(crate::tl!("Purge Checked Items"))).clicked() {
                    action = Some(("purge", json!({ "types": checked, "nested": nested })));
                }
                let every: Vec<&str> = all.iter().copied().chain(extra.iter().copied()).collect();
                if ui.add_enabled(!every.is_empty(), egui::Button::new(crate::tl!("Purge All"))).clicked() {
                    action = Some(("purge", json!({ "types": every, "nested": nested })));
                }
            });
        },
    );
    set_temp(ctx, "purge_skip", skip);
    set_temp(ctx, "purge_nested", nested);
    set_temp(ctx, "purge_degenerate", degenerate);
    action
}

/// A style list (set current, new) beside the selected style's properties. `cmd` takes
/// `{name, <field>: value, current?}`.
fn style_manager(ctx: &egui::Context, open: &mut bool, title: &str, cmd: &'static str, current: &str, styles: &[Style]) -> Action {
    let t = Tokens::get();
    let sel_key = format!("{cmd}_sel");
    let new_key = format!("{cmd}_new");
    let mut sel = temp::<String>(ctx, &sel_key).filter(|s| styles.iter().any(|x| x.name == *s)).unwrap_or_else(|| current.to_string());
    let mut new_name = temp::<String>(ctx, &new_key).unwrap_or_default();
    let mut action = None;
    let mut fonts = false;
    egui::Window::new(crate::i18n::t(title)).id(egui::Id::new(title)).open(open).default_size(vec2(520.0, 280.0)).resizable(true).centered(ctx).show(
        ctx,
        |ui| {
            ui.label(RichText::new(crate::tf!("Current style: {current}", current = current)).color(t.text_dim));
            ui.separator();
            ui.columns(2, |cols| {
                let [left, right] = cols else { return };
                left.label(RichText::new(crate::tl!("Styles")).strong());
                egui::ScrollArea::vertical().id_salt((cmd, "list")).max_height(160.0).auto_shrink([false, true]).show(left, |ui| {
                    for s in styles {
                        let mut label = RichText::new(&s.name);
                        if s.name.eq_ignore_ascii_case(current) {
                            label = label.strong();
                        }
                        if ui.selectable_label(s.name == sel, label).clicked() {
                            sel = s.name.clone();
                            set_temp(ctx, "style_manager_error", String::new());
                        }
                    }
                });
                left.horizontal(|ui| {
                    if ui.add_enabled(!sel.eq_ignore_ascii_case(current), egui::Button::new(crate::tl!("Set Current"))).clicked() {
                        action = Some((cmd, json!({ "name": sel })));
                    }
                    // As AutoCAD's Delete: not Standard nor the current style; one in use says so.
                    if cmd == "style" {
                        let can = !sel.eq_ignore_ascii_case(current) && !sel.eq_ignore_ascii_case("Standard");
                        if ui
                            .add_enabled(can, egui::Button::new(crate::tl!("Delete")))
                            .on_hover_text(crate::tl!("Delete the selected style (not Standard, the current style or one in use)"))
                            .clicked()
                        {
                            action = Some(("style.delete", json!({ "name": sel })));
                        }
                    }
                });
                if let Some(e) = temp::<String>(ctx, "style_manager_error").filter(|e| !e.is_empty()) {
                    left.colored_label(t.warn, e);
                }
                left.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut new_name).hint_text(crate::tl!("New style name")).desired_width(120.0));
                    let name = new_name.trim().to_string();
                    let ok = !name.is_empty() && !styles.iter().any(|s| s.name.eq_ignore_ascii_case(&name));
                    if ui
                        .add_enabled(ok, egui::Button::new(crate::tl!("New")))
                        .on_hover_text(crate::tf!("A new style with the properties of {style}", style = sel))
                        .clicked()
                    {
                        action = Some((cmd, new_style_params(cmd, &name, styles.iter().find(|s| s.name == sel))));
                        sel = name;
                        new_name.clear();
                    }
                });
                right.label(RichText::new(crate::tf!("Properties of {style}", style = sel)).strong());
                let Some(style) = styles.iter().find(|s| s.name == sel) else { return };
                egui::Grid::new((cmd, "props")).num_columns(2).spacing(vec2(10.0, 6.0)).show(right, |ui| {
                    for f in &style.fields {
                        let change = match f {
                            Field::Num(key, label, v) => {
                                ui.label(*label);
                                num_field(ui, (cmd, &style.name, *key), *v).filter(|v| *v >= 0.0).map(|v| (*key, json!(v)))
                            }
                            Field::Bool(key, label, v) => {
                                ui.label("");
                                let mut b = *v;
                                ui.checkbox(&mut b, *label).changed().then(|| (*key, json!(b)))
                            }
                            Field::Choice(key, label, v, choices) => {
                                ui.label(*label);
                                let mut picked = None;
                                egui::ComboBox::from_id_salt((cmd, *key)).selected_text(v.as_str()).show_ui(ui, |ui| {
                                    for c in choices {
                                        if ui.selectable_label(c == v, c).clicked() && c != v {
                                            picked = Some(c.clone());
                                        }
                                    }
                                });
                                picked.map(|c| (*key, json!(c)))
                            }
                            Field::Font(key, label, v) => {
                                ui.label(*label);
                                let mut picked = None;
                                ui.horizontal(|ui| {
                                    ui.menu_button(v.as_str(), |ui| {
                                        let id = ui.id().with("style-font-filter");
                                        let mut filter = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                                        // Typing goes straight to the filter: "A" lists the fonts that start with A first.
                                        let field = ui.add(
                                            egui::TextEdit::singleline(&mut filter).hint_text(crate::tl!("Type to find a font")).desired_width(220.0),
                                        );
                                        if !ui.ctx().memory(|m| m.focused().is_some()) {
                                            field.request_focus();
                                        }
                                        let needle = filter.trim().to_lowercase();
                                        ui.data_mut(|d| d.insert_temp(id, filter));
                                        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                                            for f in font_matches(style_fonts(), &needle) {
                                                if ui.selectable_label(f.eq_ignore_ascii_case(v), &f).clicked() {
                                                    if !f.eq_ignore_ascii_case(v) {
                                                        picked = Some(f);
                                                    }
                                                    ui.close();
                                                }
                                            }
                                        });
                                    });
                                    // Add a font file (.ttf, .otf, .shx) in the Fonts dialog.
                                    if ui.small_button("+").on_hover_text(crate::tl!("Add fonts (Tools > Fonts...)")).clicked() {
                                        fonts = true;
                                    }
                                });
                                picked.map(|c| (*key, json!(c)))
                            }
                        };
                        if let Some((key, v)) = change {
                            action = Some((cmd, json!({ "name": style.name, key: v, "current": false })));
                        }
                        ui.end_row();
                    }
                });
            });
        },
    );
    set_temp(ctx, &sel_key, sel);
    set_temp(ctx, &new_key, new_name);
    if fonts {
        // The Fonts dialog takes this one's place; STYLE comes back to the new font.
        return Some(("fonts", Value::Null));
    }
    action
}

/// The fonts whose name has `needle`, those starting with it first; all of them for no needle.
fn font_matches(fonts: Vec<String>, needle: &str) -> Vec<String> {
    if needle.is_empty() {
        return fonts;
    }
    let (mut first, rest): (Vec<String>, Vec<String>) =
        fonts.into_iter().filter(|f| f.to_lowercase().contains(needle)).partition(|f| f.to_lowercase().starts_with(needle));
    first.extend(rest);
    first
}

/// What New sends: a new text style copies the selected one whole (`copyFrom`); the other
/// styles get the selected style's values for the fields the dialog shows.
fn new_style_params(cmd: &str, name: &str, from: Option<&Style>) -> Value {
    let mut p = json!({ "name": name, "current": false });
    let Some(from) = from else { return p };
    if cmd == "style" {
        p["copyFrom"] = json!(from.name);
        return p;
    }
    for f in &from.fields {
        let (key, v) = match f {
            Field::Num(k, _, v) => (*k, json!(v)),
            Field::Bool(k, _, v) => (*k, json!(v)),
            Field::Choice(k, _, v, _) | Field::Font(k, _, v) => (*k, json!(v)),
        };
        p[key] = v;
    }
    p
}

// ---------- Page Setup Manager ----------

fn page_setup(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let t = Tokens::get();
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Page Setup Manager", open);
        return None;
    };
    let mut layouts: Vec<(u32, String, cadcraft_doc::PageSetup)> = d.layouts.iter().map(|l| (l.tab_order, l.name.clone(), l.page.clone())).collect();
    layouts.sort_by_key(|l| l.0);
    let shown = app.session.layout_space().layout().map(str::to_string);
    let mut sel = temp::<String>(ctx, "pagesetup_sel")
        .filter(|s| layouts.iter().any(|l| l.1 == *s))
        .or(shown)
        .or_else(|| layouts.first().map(|l| l.1.clone()))
        .unwrap_or_default();
    let mut action = None;
    let choices = PageChoices::new(ctx, d);
    egui::Window::new(crate::tl!("Page Setup Manager"))
        .id(egui::Id::new("Page Setup Manager"))
        .open(open)
        .default_size(vec2(560.0, 300.0))
        .resizable(true)
        .centered(ctx)
        .show(ctx, |ui| {
            if layouts.is_empty() {
                ui.label(crate::tl!("This drawing has no layouts."));
                return;
            }
            ui.columns(2, |cols| {
                let [left, right] = cols else { return };
                left.label(RichText::new(crate::tl!("Layouts")).strong());
                egui::ScrollArea::vertical().id_salt("pagesetup_list").max_height(200.0).auto_shrink([false, true]).show(left, |ui| {
                    for (_, name, _) in &layouts {
                        if ui.selectable_label(*name == sel, name).clicked() {
                            sel = name.clone();
                        }
                    }
                });
                let Some((_, name, page)) = layouts.iter().find(|l| l.1 == sel) else { return };
                right.label(RichText::new(crate::tf!("Page setup of {name}", name = name)).strong());
                // Layout plotting always prints the whole sheet, so only that area is offered.
                let rows = PageRows { areas: &["layout"], scale: true, center: true };
                egui::Grid::new("pagesetup_grid").num_columns(2).spacing(vec2(10.0, 6.0)).show(right, |ui| {
                    if let Some((k, v)) = page_rows(ui, egui::Id::new(("pagesetup", name)), page, &rows, &choices, None) {
                        action = Some(match k {
                            EDIT_PLOT_STYLES => ("stylesmanager", Value::Null),
                            // A custom sheet keeps the page's current size until a size is typed.
                            "paper" if v.as_str() == Some(CUSTOM_PAPER) => {
                                ("pagesetup", json!({ "layout": name, "width": page.width_mm, "height": page.height_mm }))
                            }
                            _ => ("pagesetup", json!({ "layout": name, k: v })),
                        });
                    }
                });
                let (w, h) = if page.landscape { (page.height_mm, page.width_mm) } else { (page.width_mm, page.height_mm) };
                right.label(
                    RichText::new(crate::tf!("{width} × {height} mm", width = format!("{w:.1}"), height = format!("{h:.1}"))).color(t.text_dim),
                );
            });
        });
    set_temp(ctx, "pagesetup_sel", sel);
    action
}

/// Which page-setup rows a dialog shows.
struct PageRows {
    /// Plot area choices (`plotArea` values).
    areas: &'static [&'static str],
    scale: bool,
    center: bool,
}

/// The devices and plot style tables the page-setup rows offer.
struct PageChoices {
    devices: std::sync::Arc<Vec<cadcraft_doc::PlotterConfig>>,
    styles: Vec<String>,
}

impl PageChoices {
    fn new(ctx: &egui::Context, d: &cadcraft_doc::Drawing) -> Self {
        PageChoices { devices: device_choices(ctx), styles: cadcraft_doc::plot_style_table_names(d) }
    }
}

/// The plotter devices (built-in, then the user's files), read again at most every 2 s: the
/// dialogs ask every frame and user devices are files.
fn device_choices(ctx: &egui::Context) -> std::sync::Arc<Vec<cadcraft_doc::PlotterConfig>> {
    type Cached = (f64, std::sync::Arc<Vec<cadcraft_doc::PlotterConfig>>);
    let now = crate::now_ms();
    if let Some((at, list)) = temp::<Cached>(ctx, "plot_devices")
        && now - at < 2000.0
    {
        return list;
    }
    let list = std::sync::Arc::new(cadcraft_engine::cmd::plotters::devices());
    set_temp::<Cached>(ctx, "plot_devices", (now, list.clone()));
    list
}

/// A page setup's device, or `"None"` (plot to PDF on the page's paper).
fn device_label(page: &cadcraft_doc::PageSetup) -> &str {
    if page.device.trim().is_empty() { "None" } else { page.device.as_str() }
}

/// A page setup's plot style table, or `"None"`.
fn style_label(page: &cadcraft_doc::PageSetup) -> &str {
    if cadcraft_doc::no_plot_style_table(&page.plot_style_table) { "None" } else { page.plot_style_table.as_str() }
}

fn area_label(a: &str) -> &str {
    match a {
        "layout" => crate::tl!("Layout"),
        "extents" => crate::tl!("Extents"),
        "display" => crate::tl!("Display"),
        "limits" => crate::tl!("Limits"),
        "window" => crate::tl!("Window"),
        other => other,
    }
}

/// A plot scale typed as a number (paper units per drawing unit) or a ratio such as `1:50`.
fn parse_ratio(t: &str) -> Option<f64> {
    let v = match t.trim().split_once([':', '/']) {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => t.trim().trim_end_matches(['x', 'X']).parse().ok()?,
    };
    (v.is_finite() && v > 0.0).then_some(v)
}

/// The page-setup rows (device, paper, orientation, plot area, fit, scale, center, lineweights,
/// transparency, plot style table) shared by the Page Setup Manager and the Plot dialog, inside a
/// two-column grid. Returns the setting the user changed as a `pagesetup` parameter (`device`,
/// `paper`, `landscape`, `plotArea`, `scaleToFit`, `scale`, `center`, `lineweights`,
/// `plotTransparency` or `plotStyleTable`).
/// The paper of a page with its own width and height (no device, no standard size).
const CUSTOM_PAPER: &str = "Custom";
/// A [`page_rows`] change that asks for the Plot Style Manager instead of changing the page.
const EDIT_PLOT_STYLES: &str = "editPlotStyles";

fn page_rows(
    ui: &mut egui::Ui,
    salt: egui::Id,
    page: &cadcraft_doc::PageSetup,
    rows: &PageRows,
    choices: &PageChoices,
    placement: Option<(&mut bool, &mut [f64; 2], bool)>,
) -> Option<(&'static str, Value)> {
    let mut change = None;
    ui.label(crate::tl!("Printer/plotter"));
    egui::ComboBox::from_id_salt(salt.with("device"))
        .selected_text(if device_label(page) == "None" { crate::tl!("None") } else { device_label(page) })
        .width(190.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(device_label(page) == "None", crate::tl!("None"))
                .on_hover_text(crate::tl!("PDF on the paper chosen below"))
                .clicked()
                && device_label(page) != "None"
            {
                change = Some(("device", json!("None")));
            }
            for dev in choices.devices.iter() {
                let on = dev.name.eq_ignore_ascii_case(&page.device);
                if ui
                    .selectable_label(on, &dev.name)
                    .on_hover_text(crate::tf!("{description} ({output})", description = dev.description, output = dev.output.as_str().to_uppercase()))
                    .clicked()
                    && !on
                {
                    change = Some(("device", json!(dev.name)));
                }
            }
        });
    ui.end_row();
    // The device's papers, else the standard sizes.
    let device = choices.devices.iter().find(|dv| dv.name.eq_ignore_ascii_case(&page.device));
    ui.label(crate::tl!("Paper size"));
    egui::ComboBox::from_id_salt(salt.with("paper")).selected_text(page.paper.as_str()).width(190.0).show_ui(ui, |ui| match device {
        Some(dev) => {
            for p in &dev.papers {
                if ui.selectable_label(p.name == page.paper, &p.name).clicked() && p.name != page.paper {
                    change = Some(("paper", json!(p.name)));
                }
            }
        }
        None => {
            for p in cadcraft_render::PAPER_SIZES {
                if ui.selectable_label(p.name == page.paper, p.name).clicked() && p.name != page.paper {
                    change = Some(("paper", json!(p.name)));
                }
            }
            // Drawings aren't always on a standard sheet: any width and height (up to MAX_PAPER_MM).
            let custom = cadcraft_render::paper_size(&page.paper).is_none();
            if ui.selectable_label(custom, crate::tl!("Custom")).clicked() && !custom {
                change = Some(("paper", json!(CUSTOM_PAPER)));
            }
        }
    });
    ui.end_row();
    if device.is_none() && cadcraft_render::paper_size(&page.paper).is_none() {
        for (key, label, mm) in [("width", crate::tl!("Width"), page.width_mm), ("height", crate::tl!("Height"), page.height_mm)] {
            ui.label(format!("{label} (mm)"));
            if let Some(v) = num_field(ui, salt.with(key), mm).filter(|v| *v >= 1.0 && *v <= cadcraft_doc::MAX_PAPER_MM) {
                change = Some((key, json!(v)));
            }
            ui.end_row();
        }
    }
    ui.label(crate::tl!("Orientation"));
    ui.horizontal(|ui| {
        if ui.radio(!page.landscape, crate::tl!("Portrait")).clicked() && page.landscape {
            change = Some(("landscape", json!(false)));
        }
        if ui.radio(page.landscape, crate::tl!("Landscape")).clicked() && !page.landscape {
            change = Some(("landscape", json!(true)));
        }
    });
    ui.end_row();
    ui.label(crate::tl!("Plot area"));
    ui.add_enabled_ui(rows.areas.len() > 1, |ui| {
        egui::ComboBox::from_id_salt(salt.with("area")).selected_text(area_label(&page.plot_area)).show_ui(ui, |ui| {
            for a in rows.areas {
                if ui.selectable_label(page.plot_area == *a, area_label(a)).clicked() && page.plot_area != *a {
                    change = Some(("plotArea", json!(a)));
                }
            }
        });
    });
    ui.end_row();
    ui.label("");
    let mut fit = page.scale_to_fit;
    if ui.checkbox(&mut fit, crate::tl!("Fit to paper")).changed() {
        change = Some(("scaleToFit", json!(fit)));
    }
    ui.end_row();
    if let Some((center, offset_mm, supported)) = placement {
        ui.label(crate::tl!("Plot offset"));
        ui.add_enabled_ui(supported, |ui| ui.checkbox(center, crate::tl!("Center the plot"))).response.on_hover_text(if supported {
            crate::tl!("Center the plotted model bounds on the printable area")
        } else {
            crate::tl!("Model-space offset placement is not supported by SVG")
        });
        ui.end_row();
        for (i, label) in [(0, crate::tl!("X offset (mm)")), (1, crate::tl!("Y offset (mm)"))] {
            ui.label(label);
            ui.add_enabled_ui(supported && !*center, |ui| {
                if let Some(v) = num_field(ui, ("plot_offset", i), offset_mm[i]) {
                    offset_mm[i] = v;
                }
            })
            .response
            .on_hover_text(crate::tl!("Distance from the printable area's lower-left corner; values range from −100000 to 100000 mm"));
            ui.end_row();
        }
        if supported && !*center && offset_mm.iter().any(|v| !v.is_finite() || v.abs() > cadcraft_render::paper::MAX_PLOT_OFFSET_MM) {
            ui.label("");
            ui.colored_label(Tokens::get().warn, crate::tl!("Offsets must be within ±100000 mm"));
            ui.end_row();
        }
    }
    if rows.scale {
        ui.label(crate::tl!("Scale"));
        ui.add_enabled_ui(!page.scale_to_fit, |ui| {
            if let Some(v) = expr_field(ui, salt.with("scale"), &fmt_num(page.scale)).and_then(|t| parse_ratio(&t)) {
                change = Some(("scale", json!(v)));
            }
        })
        .response
        .on_hover_text(crate::tl!("Paper units per drawing unit, or a ratio such as 1:50"));
        ui.end_row();
    }
    if rows.center {
        ui.label("");
        let mut center = page.center;
        if ui.checkbox(&mut center, crate::tl!("Center the plot")).changed() {
            change = Some(("center", json!(center)));
        }
        ui.end_row();
    }
    ui.label("");
    let mut lw = page.lineweights;
    if ui.checkbox(&mut lw, crate::tl!("Plot object lineweights")).changed() {
        change = Some(("lineweights", json!(lw)));
    }
    ui.end_row();
    ui.label("");
    let mut transparency = page.plot_transparency;
    if ui
        .checkbox(&mut transparency, crate::tl!("Plot transparency"))
        .on_hover_text(crate::tl!("Plot objects with their transparency (PLOTTRANSPARENCYOVERRIDE can override it)"))
        .changed()
    {
        change = Some(("plotTransparency", json!(transparency)));
    }
    ui.end_row();
    ui.label(crate::tl!("Plot style table"));
    egui::ComboBox::from_id_salt(salt.with("styles"))
        .selected_text(if style_label(page) == "None" { crate::tl!("None") } else { style_label(page) })
        .width(190.0)
        .show_ui(ui, |ui| {
            if ui.selectable_label(style_label(page) == "None", crate::tl!("None")).clicked() && style_label(page) != "None" {
                change = Some(("plotStyleTable", json!("None")));
            }
            for name in &choices.styles {
                let on = name.eq_ignore_ascii_case(&page.plot_style_table);
                if ui.selectable_label(on, name).clicked() && !on {
                    change = Some(("plotStyleTable", json!(name)));
                }
            }
        });
    ui.end_row();
    // The pens of a table (colour → lineweight, linetype, screening): the Plot Style Manager.
    ui.label("");
    if ui.button(crate::tl!("Plot Styles...")).clicked() {
        change = Some((EDIT_PLOT_STYLES, Value::Null));
    }
    ui.end_row();
    change
}

/// Apply a [`page_rows`] change to a page setup held by a dialog.
/// Device and paper changes follow PAGESETUP's rules (`plotters::page_device`): a device brings
/// its papers, orientation and printable areas.
fn apply_page_change(page: &mut cadcraft_doc::PageSetup, key: &str, v: &Value) {
    use cadcraft_engine::cmd::plotters::page_device;
    match key {
        "device" => {
            let _ = page_device("plot", &json!({ "device": v }), page);
        }
        "paper" if v.as_str() == Some(CUSTOM_PAPER) => page.paper = CUSTOM_PAPER.into(),
        "width" | "height" => {
            if let Some(mm) = v.as_f64().filter(|mm| mm.is_finite() && *mm >= 1.0) {
                if key == "width" {
                    page.width_mm = mm;
                } else {
                    page.height_mm = mm;
                }
            }
        }
        "paper" => {
            // A device's paper, else a standard size (no device).
            if !page_device("plot", &json!({ "paper": v }), page).unwrap_or(false)
                && let Some(ps) = v.as_str().and_then(cadcraft_render::paper_size)
            {
                page.paper = ps.name.into();
                page.width_mm = ps.width_mm;
                page.height_mm = ps.height_mm;
            }
        }
        "plotStyleTable" => page.plot_style_table = v.as_str().unwrap_or_default().chars().take(260).collect(),
        "plotArea" => page.plot_area = v.as_str().unwrap_or("extents").into(),
        "scale" => page.scale = v.as_f64().filter(|s| s.is_finite() && *s > 0.0).unwrap_or(page.scale),
        _ => {
            let b = v.as_bool().unwrap_or_default();
            match key {
                "landscape" => page.landscape = b,
                "scaleToFit" => page.scale_to_fit = b,
                "center" => page.center = b,
                "lineweights" => page.lineweights = b,
                "plotTransparency" => page.plot_transparency = b,
                _ => {}
            }
        }
    }
}

// ---------- Plot ----------

/// Bumped each time PLOT opens its dialog, so it starts again from the page setup.
static PLOT_GEN: AtomicU32 = AtomicU32::new(0);

/// Set while PLOTWINDOW picks the Plot dialog's window ("Window <").
const PICKING_WINDOW: &str = "plot_picking_window";
/// Set by Print... in a preview opened from the Plot dialog: plot as soon as the dialog is back.
pub(crate) const PLOT_NOW: &str = "plot_now";

/// Every frame: once PLOTWINDOW (started by the Plot dialog's "Window <") ends, bring the dialog
/// back with its settings, plotting the picked window (unchanged if the pick was cancelled).
pub fn plot_window_resume(app: &mut CadApp, ctx: &egui::Context) {
    if temp::<bool>(ctx, PICKING_WINDOW) != Some(true) || app.session.running.is_some() {
        return;
    }
    set_temp(ctx, PICKING_WINDOW, false);
    if let (Some(w), Some(mut st)) = (app.session.plot_window.take(), temp::<PlotState>(ctx, "plot_state")) {
        st.window = [w.min.x, w.min.y, w.max.x, w.max.y];
        st.page.plot_area = "window".into();
        set_temp(ctx, "plot_state", st);
    }
    app.ui.dialog = Some("plot".into());
}

/// Set a flag the Plot dialog reads (see [`PLOT_NOW`]).
pub(crate) fn set_flag(ctx: &egui::Context, id: &str, on: bool) {
    set_temp(ctx, id, on);
}

/// Plot areas for model space.
const MODEL_AREAS: &[&str] = &["extents", "display", "limits", "window"];
/// Plot areas for a layout: its sheet, what is drawn on it, or a window of it (paper units).
const LAYOUT_AREAS: &[&str] = &["layout", "extents", "window"];

/// The Plot dialog's starting window for `target`: what is drawn there, else its sheet (a layout)
/// or 12 × 9 units (Model).
fn target_window(d: &cadcraft_doc::Drawing, target: &str) -> [f64; 4] {
    let layout = d.layouts.iter().find(|l| l.name == target);
    let space = match layout {
        Some(l) => cadcraft_doc::Space::Paper(l.name.clone()),
        None => cadcraft_doc::Space::Model,
    };
    let ext = d.extents(&space);
    if !ext.is_empty() {
        return [ext.min.x, ext.min.y, ext.max.x, ext.max.y];
    }
    match layout {
        Some(l) => {
            let unit = cadcraft_render::paper::paper_unit_mm(d).max(1e-9);
            let (w, h) = if l.page.landscape { (l.page.height_mm, l.page.width_mm) } else { (l.page.width_mm, l.page.height_mm) };
            [0.0, 0.0, w / unit, h / unit]
        }
        None => [0.0, 0.0, 12.0, 9.0],
    }
}

/// The Plot dialog's settings until OK.
#[derive(Clone)]
struct PlotState {
    generation: u32,
    /// "Model" or a layout name.
    target: String,
    page: cadcraft_doc::PageSetup,
    /// Plot area "window" corners in drawing units: [x1, y1, x2, y2].
    window: [f64; 4],
    /// Model-space placement; stays outside PageSetup so layouts keep their existing behavior.
    center: bool,
    offset_mm: [f64; 2],
}

/// The page setup a plot of `target` starts from: the layout's, or model-space defaults (fitted
/// extents on A4 in metric drawings, ANSI A otherwise).
fn plot_page(d: &cadcraft_doc::Drawing, target: &str) -> cadcraft_doc::PageSetup {
    if let Some(l) = d.layouts.iter().find(|l| l.name == target) {
        let mut page = l.page.clone();
        page.plot_area = "layout".into();
        return page;
    }
    let mut page = cadcraft_doc::PageSetup { plot_area: "extents".into(), scale_to_fit: true, ..Default::default() };
    if cadcraft_render::paper::paper_unit_mm(d) == 1.0
        && let Some(a4) = cadcraft_render::paper_size("A4")
    {
        page.paper = a4.name.into();
        page.width_mm = a4.width_mm;
        page.height_mm = a4.height_mm;
    }
    page
}

/// The `plot` parameters for the dialog's settings (without the output path). `preview_dpi`
/// asks for a PNG at that resolution instead of the device's output, on the same sheet.
fn plot_params(st: &PlotState, preview_dpi: Option<f64>) -> Value {
    let page = &st.page;
    let mut p = json!({
        "layout": st.target,
        "landscape": page.landscape,
        "fit": page.scale_to_fit,
        "lineweights": page.lineweights,
        "plotTransparency": page.plot_transparency,
    });
    if let Some(o) = p.as_object_mut() {
        let device = device_label(page) != "None";
        let output = cadcraft_engine::cmd::plotters::find_device(&page.device).map_or("pdf", |d| d.output.as_str());
        match preview_dpi {
            // The page's own sheet, so a device's paper and printable area show as they plot.
            Some(dpi) => {
                o.insert("device".into(), json!("None"));
                o.insert("output".into(), json!("png"));
                o.insert("resolution".into(), json!(dpi));
                o.insert("width".into(), json!(page.width_mm));
                o.insert("height".into(), json!(page.height_mm));
                o.insert("margins".into(), json!(page.margins_mm));
            }
            None if device => {
                o.insert("device".into(), json!(page.device));
                o.insert("paper".into(), json!(page.paper));
            }
            None if cadcraft_render::paper_size(&page.paper).is_some() => {
                o.insert("device".into(), json!("None"));
                o.insert("paper".into(), json!(page.paper));
            }
            None => {
                o.insert("device".into(), json!("None"));
                o.insert("width".into(), json!(page.width_mm));
                o.insert("height".into(), json!(page.height_mm));
            }
        }
        if style_label(page) != "None" {
            o.insert("plotStyleTable".into(), json!(page.plot_style_table));
        }
        if st.target == "Model" {
            o.insert("plotArea".into(), json!(page.plot_area));
            if output != "svg" {
                o.insert("center".into(), json!(st.center));
                if !st.center {
                    o.insert("offset".into(), json!(st.offset_mm));
                }
            }
            if !page.scale_to_fit {
                o.insert("scale".into(), json!(page.scale));
            }
            if page.plot_area == "window" {
                let [x1, y1, x2, y2] = st.window;
                o.insert("window".into(), json!([[x1, y1], [x2, y2]]));
            }
        } else if page.plot_area != "layout" {
            // A layout's extents or a window of its sheet, fitted or at 1:1 like the sheet.
            o.insert("plotArea".into(), json!(page.plot_area));
            if page.plot_area == "window" {
                let [x1, y1, x2, y2] = st.window;
                o.insert("window".into(), json!([[x1, y1], [x2, y2]]));
            }
        }
    }
    p
}

fn pagesetup_params(st: &PlotState) -> Value {
    let page = &st.page;
    let mut p = json!({
        "layout": st.target,
        "device": page.device,
        "landscape": page.landscape,
        "margins": page.margins_mm,
        "lineweights": page.lineweights,
        "plotTransparency": page.plot_transparency,
        "displayPlotStyles": page.show_plot_styles,
        "center": page.center,
        "scaleToFit": page.scale_to_fit,
    });
    if let Some(o) = p.as_object_mut() {
        let known_paper = cadcraft_render::paper_size(&page.paper).is_some()
            || cadcraft_engine::cmd::plotters::find_device(&page.device).is_some_and(|dev| dev.paper(&page.paper).is_some());
        if known_paper {
            o.insert("paper".into(), json!(page.paper));
        } else {
            o.insert("width".into(), json!(page.width_mm));
            o.insert("height".into(), json!(page.height_mm));
        }
        if !page.plot_style_table.is_empty() {
            o.insert("plotStyleTable".into(), json!(page.plot_style_table));
        }
        if !page.scale_to_fit {
            o.insert("scale".into(), json!(page.scale));
        }
    }
    p
}

/// The Plot dialog: what to plot, on which paper and at what scale; OK asks where to save the PDF
/// (where the host has a file dialog) and runs `plot` with those settings.
fn plot(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let t = Tokens::get();
    let mut edit_styles = false;
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Plot", open);
        return None;
    };
    let mut targets = vec!["Model".to_string()];
    let mut layouts: Vec<(u32, String)> = d.layouts.iter().map(|l| (l.tab_order, l.name.clone())).collect();
    layouts.sort_by_key(|l| l.0);
    targets.extend(layouts.into_iter().map(|l| l.1));
    let generation = PLOT_GEN.load(Ordering::Relaxed);
    let mut st = temp::<PlotState>(ctx, "plot_state").filter(|s| s.generation == generation && targets.contains(&s.target)).unwrap_or_else(|| {
        let target = app.session.layout_space().tab_name().to_string();
        PlotState { generation, page: plot_page(d, &target), window: target_window(d, &target), target, center: true, offset_mm: [0.0, 0.0] }
    });
    let model = st.target == "Model";
    let choices = PageChoices::new(ctx, d);
    let offset_supported =
        choices.devices.iter().find(|dev| dev.name.eq_ignore_ascii_case(&st.page.device)).is_none_or(|dev| dev.output.as_str() != "svg");
    // Print... in a preview opened from here plots with these settings.
    let mut ok = temp::<bool>(ctx, PLOT_NOW) == Some(true);
    set_temp(ctx, PLOT_NOW, false);
    let (mut cancel, mut action, mut pick, mut preview) = (false, None, false, false);
    let center = ctx.content_rect().center();
    egui::Window::new(crate::tl!("Plot"))
        .id(egui::Id::new("Plot"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(center)
        .show(ctx, |ui| {
            egui::Grid::new("plot_target").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                ui.label(crate::tl!("Layout"));
                // Model is a built-in space label; named layouts must retain the user's spelling.
                let target_label = if model { crate::tl!("Model") } else { st.target.as_str() };
                egui::ComboBox::from_id_salt("plot_layout").selected_text(target_label).width(190.0).show_ui(ui, |ui| {
                    for n in &targets {
                        let label = if n == "Model" { crate::tl!("Model") } else { n.as_str() };
                        if ui.selectable_label(*n == st.target, label).clicked() && *n != st.target {
                            st.page = plot_page(d, n);
                            st.window = target_window(d, n);
                            st.target = n.clone();
                        }
                    }
                });
                ui.end_row();
            });
            ui.separator();
            ui.horizontal_top(|ui| {
                egui::Grid::new("plot_grid").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                    let rows = if model {
                        PageRows { areas: MODEL_AREAS, scale: true, center: false }
                    } else {
                        PageRows { areas: LAYOUT_AREAS, scale: false, center: false }
                    };
                    let placement = model.then_some((&mut st.center, &mut st.offset_mm, offset_supported));
                    if let Some((k, v)) = page_rows(ui, egui::Id::new(("plot", st.target.as_str())), &st.page, &rows, &choices, placement) {
                        if k == EDIT_PLOT_STYLES {
                            edit_styles = true;
                        } else {
                            apply_page_change(&mut st.page, k, &v);
                        }
                    }
                    if st.page.plot_area == "window" {
                        for (i, label) in [(0, crate::tl!("First corner")), (2, crate::tl!("Opposite corner"))] {
                            ui.label(label);
                            ui.horizontal(|ui| {
                                for (j, axis) in ["X", "Y"].iter().enumerate() {
                                    ui.label(*axis);
                                    let k = i + j;
                                    if let Some(slot) = st.window.get_mut(k)
                                        && let Some(v) = num_field(ui, ("plot_window", k), *slot)
                                    {
                                        *slot = v;
                                    }
                                }
                            });
                            ui.end_row();
                        }
                        ui.label("");
                        pick = ui.button(crate::tl!("Window <")).on_hover_text(crate::tl!("Pick the window's corners in the drawing")).clicked();
                        ui.end_row();
                    }
                });
                sheet_sketch(ui, &st.page, &t);
            });
            ui.separator();
            ui.horizontal(|ui| {
                if !model
                    && ui.button(crate::tl!("Apply to Layout")).on_hover_text(crate::tl!("Save these settings in the layout's page setup")).clicked()
                {
                    action = Some(("pagesetup", pagesetup_params(&st)));
                }
                preview = ui.button(crate::tl!("Preview")).on_hover_text(crate::tl!("The sheet as these settings plot it")).clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui.button(crate::tl!("Cancel")).clicked();
                    ok |= ui.button(crate::tl!("OK")).clicked();
                });
            });
        });
    // The output file type follows the device.
    let ext = choices.devices.iter().find(|dv| dv.name.eq_ignore_ascii_case(&st.page.device)).map_or("pdf", |dv| dv.output.as_str());
    set_temp(ctx, "plot_state", st.clone());
    if cancel {
        *open = false;
    }
    if pick {
        // The dialog comes back with these settings and the picked window (`plot_window_resume`).
        set_temp(ctx, PICKING_WINDOW, true);
        *open = false;
        // A layout's window is picked on its sheet, in paper units.
        if !model {
            if app.session.layout_space().tab_name() != st.target {
                let _ = app.run("layout.set", json!({ "name": st.target }));
            }
            if app.session.space() != app.session.layout_space() {
                let _ = app.run("pspace", json!({}));
            }
        }
        app.start("plotwindow");
        return action;
    }
    if preview {
        // A sheet about PREVIEW_PX pixels on its long side, sharp enough to zoom into.
        let long_in = st.page.width_mm.max(st.page.height_mm).max(1.0) / 25.4;
        let mut info = crate::tf!("{layout} · {paper}", layout = st.target, paper = st.page.paper);
        if st.page.landscape {
            info.push_str(crate::tl!(" · landscape"));
        }
        crate::exchange::preview_plot(app, ctx, plot_params(&st, Some((crate::exchange::PREVIEW_PX / long_in).clamp(50.0, 600.0))), info);
        return action;
    }
    if ok {
        let mut params = plot_params(&st, None);
        if let Some(pick) = app.services.pick_save.as_ref() {
            let title = app.session.state().map(|s| s.title.clone()).unwrap_or_default();
            let stem = std::path::Path::new(&title).file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty());
            let suggested = format!("{}-{}.{ext}", stem.unwrap_or_else(|| "Drawing".into()), st.target);
            // Cancelling the file dialog keeps the Plot dialog open with its settings.
            let Some(path) = pick(&app.plot_file_name(&suggested)) else { return action };
            if let Some(o) = params.as_object_mut() {
                o.insert("path".into(), json!(path));
            }
        }
        *open = false;
        match app.run("plot", params) {
            Ok(r) => {
                let msg = match r.get("path").and_then(Value::as_str) {
                    Some(path) => crate::tf!("Plotted {layout} to {path}", layout = st.target, path = path),
                    None => crate::tf!(
                        "Plotted {layout} ({bytes} bytes of PDF; there is no file dialog here)",
                        layout = st.target,
                        bytes = r.get("bytes").unwrap_or(&Value::Null)
                    ),
                };
                app.session.echo(msg);
                if let Some(path) = r.get("path").and_then(Value::as_str) {
                    app.saved_file(path);
                }
            }
            // `run` already echoed the error; keep the dialog open to fix the settings.
            Err(_) => *open = true,
        }
    }
    if edit_styles {
        return Some(("stylesmanager", Value::Null));
    }
    action
}

/// The sheet in the chosen orientation with its printable area, and its size.
fn sheet_sketch(ui: &mut egui::Ui, page: &cadcraft_doc::PageSetup, t: &Tokens) {
    let (w, h) = if page.landscape { (page.height_mm, page.width_mm) } else { (page.width_mm, page.height_mm) };
    ui.vertical(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(120.0, 120.0), Sense::hover());
        let k = (110.0 / w.max(h).max(1.0)) as f32;
        let sheet = egui::Rect::from_center_size(rect.center(), vec2(w as f32 * k, h as f32 * k));
        ui.painter().rect_filled(sheet, 0.0, t.field);
        ui.painter().rect_stroke(sheet, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        let [l, b, r, top] = page.margins_mm.map(|m| m as f32 * k);
        let printable = egui::Rect::from_min_max(sheet.min + vec2(l, top), sheet.max - vec2(r, b));
        if printable.is_positive() {
            ui.painter().rect_stroke(printable, 0.0, Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
        }
        ui.label(RichText::new(crate::tf!("{width} × {height} mm", width = format!("{w:.1}"), height = format!("{h:.1}"))).color(t.text_dim));
    });
}

// ---------- Constraint Settings ----------

fn constraint_settings(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let t = Tokens::get();
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Constraint Settings", open);
        return None;
    };
    let s = d.parametric.settings.clone();
    let types = cadcraft_doc::ParametricSettings::default().auto_types;
    let mut action = None;
    let set = |k: &str, v: Value| Some(("constraintsettings", json!({ k: v })));
    egui::Window::new(crate::tl!("Constraint Settings"))
        .id(egui::Id::new("Constraint Settings"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .centered(ctx)
        .show(ctx, |ui| {
            ui.heading(crate::tl!("Geometric"));
            let mut infer = s.infer;
            if ui.checkbox(&mut infer, crate::tl!("Infer geometric constraints")).changed() {
                action = set("infer", json!(infer));
            }
            let mut bars = s.bars_visible;
            if ui.checkbox(&mut bars, crate::tl!("Show constraint bars")).changed() {
                action = set("barsVisible", json!(bars));
            }
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Constraint bar transparency (%)"));
                if let Some(v) = num_field(ui, "csettings_transp", f64::from(s.bar_transparency)) {
                    action = set("barTransparency", json!(v));
                }
            });
            ui.separator();
            ui.heading(crate::tl!("Dimensional"));
            let mut dims = s.dims_visible;
            if ui.checkbox(&mut dims, crate::tl!("Show dynamic constraints")).changed() {
                action = set("dimsVisible", json!(dims));
            }
            ui.separator();
            ui.heading(crate::tl!("AutoConstrain"));
            ui.label(RichText::new(crate::tl!("Constraint types AUTOCONSTRAIN applies")).color(t.text_dim));
            egui::Grid::new("csettings_types").num_columns(3).show(ui, |ui| {
                for (i, ty) in types.iter().enumerate() {
                    let mut on = s.auto_types.iter().any(|a| a.eq_ignore_ascii_case(ty));
                    if ui.checkbox(&mut on, crate::i18n::t(ty)).changed() {
                        let list: Vec<&String> =
                            types.iter().filter(|x| if *x == ty { on } else { s.auto_types.iter().any(|a| a.eq_ignore_ascii_case(x)) }).collect();
                        action = set("autoTypes", json!(list));
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
            egui::Grid::new("csettings_tol").num_columns(2).show(ui, |ui| {
                ui.label(crate::tl!("Distance tolerance"));
                if let Some(v) = num_field(ui, "csettings_dist", s.distance_tolerance) {
                    action = set("distanceTolerance", json!(v));
                }
                ui.end_row();
                ui.label(crate::tl!("Angle tolerance (degrees)"));
                if let Some(v) = num_field(ui, "csettings_angle", s.angle_tolerance) {
                    action = set("angleTolerance", json!(v));
                }
                ui.end_row();
            });
        });
    action
}

#[cfg(test)]
mod style_manager_tests {
    use super::*;

    #[test]
    fn typing_finds_fonts_that_start_with_it_first() {
        let fonts = ["Tahoma", "Arial", "Calibri", "Arial Narrow", "Segoe UI"].map(String::from).to_vec();
        assert_eq!(font_matches(fonts.clone(), ""), fonts);
        assert_eq!(font_matches(fonts.clone(), "a"), ["Arial", "Arial Narrow", "Tahoma", "Calibri"].map(String::from).to_vec());
        assert!(font_matches(fonts, "zz").is_empty());
    }

    #[test]
    fn new_copies_the_selected_style() {
        let text = Style { name: "ketcau-2".into(), fields: vec![Field::Num("height", "Height", 250.0)] };
        assert_eq!(new_style_params("style", "ketcau-9", Some(&text)), json!({ "name": "ketcau-9", "current": false, "copyFrom": "ketcau-2" }));
        let table =
            Style { name: "Bang".into(), fields: vec![Field::Num("textHeight", "Text height", 3.5), Field::Bool("title", "Title row", false)] };
        assert_eq!(
            new_style_params("tablestyle", "Bang 2", Some(&table)),
            json!({ "name": "Bang 2", "current": false, "textHeight": 3.5, "title": false })
        );
        assert_eq!(new_style_params("style", "A", None), json!({ "name": "A", "current": false }));
    }
}

#[cfg(test)]
mod plot_dialog_tests {
    use super::*;
    use cadcraft_engine::Session;

    fn state(target: &str) -> PlotState {
        let d = cadcraft_doc::Drawing::new_metric();
        PlotState {
            generation: 0,
            page: plot_page(&d, target),
            target: target.into(),
            window: [0.0, 0.0, 10.0, 10.0],
            center: true,
            offset_mm: [0.0, 0.0],
        }
    }

    #[test]
    fn a_device_brings_its_papers_and_the_plot_names_them() {
        let mut st = state("Model");
        apply_page_change(&mut st.page, "device", &json!("CADCraft PNG"));
        assert_eq!(st.page.device, "CADCraft PNG");
        let dev = cadcraft_engine::cmd::plotters::find_device("CADCraft PNG").unwrap();
        assert!(dev.papers.iter().any(|p| p.name == st.page.paper), "a paper of the device: {}", st.page.paper);
        assert!(st.page.margins_mm.iter().any(|m| *m > 0.0), "the paper's printable area");
        apply_page_change(&mut st.page, "plotStyleTable", &json!("monochrome.ctb"));
        let p = plot_params(&st, None);
        assert_eq!((p["device"].as_str(), p["paper"].as_str()), (Some("CADCraft PNG"), Some(st.page.paper.as_str())));
        assert_eq!(p["plotStyleTable"], json!("monochrome.ctb"));
        // The preview plots the same sheet to PNG, whatever the device.
        let q = plot_params(&st, Some(150.0));
        assert_eq!((q["output"].as_str(), q["device"].as_str()), (Some("png"), Some("None")));
        assert_eq!(q["width"].as_f64(), Some(st.page.width_mm));
        assert_eq!(q["margins"], json!(st.page.margins_mm));
        // Back to no device: a standard paper, no device sent.
        apply_page_change(&mut st.page, "device", &json!("None"));
        apply_page_change(&mut st.page, "paper", &json!("A3"));
        let p = plot_params(&st, None);
        let a3 = cadcraft_render::paper_size("A3").unwrap().name;
        assert_eq!((p["device"].as_str(), p["paper"].as_str()), (Some("None"), Some(a3)));
        apply_page_change(&mut st.page, "plotStyleTable", &json!("None"));
        assert!(plot_params(&st, None).get("plotStyleTable").is_none());
    }

    #[test]
    fn apply_to_layout_keeps_device_paper_and_plot_style() {
        let mut st = state("Layout1");
        assert!(cadcraft_engine::cmd::plotters::device_names().iter().any(|name| name == "CADCraft PDF"));
        st.page.device = "CADCraft PDF".into();
        let a1 = cadcraft_render::paper_size("A1").unwrap();
        st.page.paper = a1.name.into();
        st.page.width_mm = a1.width_mm;
        st.page.height_mm = a1.height_mm;
        st.page.plot_style_table = "monochrome.ctb".into();
        st.page.margins_mm = [5.0; 4];
        st.page.scale_to_fit = false;
        st.page.scale = 0.01;
        st.page.landscape = false;
        st.page.lineweights = false;
        st.page.plot_transparency = true;
        st.page.show_plot_styles = true;
        st.page.center = true;
        st.center = false;
        let params = pagesetup_params(&st);
        assert_eq!(params["paper"], json!(st.page.paper));
        assert!(params.get("width").is_none() && params.get("height").is_none());
        assert!(params.get("plotArea").is_none());
        let mut s = Session::new();
        s.execute("pagesetup", &params).unwrap();
        let report = s.execute("pagesetup", &json!({ "layout": "Layout1" })).unwrap();
        let page: cadcraft_doc::PageSetup = serde_json::from_value(report["page"].clone()).unwrap();
        assert_eq!(page, st.page);
    }

    #[test]
    fn apply_to_layout_custom_size_round_trips() {
        let mut st = state("Layout1");
        st.page.device = "CADCraft PDF".into();
        st.page.paper = "User (841.00 x 2400.00 MM)".into();
        st.page.width_mm = 841.0;
        st.page.height_mm = 2400.0;
        st.page.margins_mm = [2.0, 3.0, 4.0, 5.0];
        st.page.scale_to_fit = true;
        let params = pagesetup_params(&st);
        assert_eq!(params["width"], json!(841.0));
        assert_eq!(params["height"], json!(2400.0));
        assert!(params.get("paper").is_none());
        assert!(params.get("scale").is_none());
        assert!(params.get("plotStyleTable").is_none());
        assert!(params.get("plotArea").is_none());
        let mut s = Session::new();
        s.execute("pagesetup", &params).unwrap();
        let report = s.execute("pagesetup", &json!({ "layout": "Layout1" })).unwrap();
        let page: cadcraft_doc::PageSetup = serde_json::from_value(report["page"].clone()).unwrap();
        assert_eq!(page.width_mm, 841.0);
        assert_eq!(page.height_mm, 2400.0);
        assert_eq!(page, st.page);
    }

    #[test]
    fn plot_transparency_checkbox_reaches_the_plot() {
        let mut st = state("Model");
        assert!(!st.page.plot_transparency, "off by default");
        assert_eq!(plot_params(&st, None)["plotTransparency"], json!(false));
        apply_page_change(&mut st.page, "plotTransparency", &json!(true));
        assert!(st.page.plot_transparency);
        assert_eq!(plot_params(&st, None)["plotTransparency"], json!(true));
        // The preview plots it the same way.
        assert_eq!(plot_params(&st, Some(150.0))["plotTransparency"], json!(true));
        // Into a layout's page setup and back out to its Plot dialog.
        let mut s = Session::new();
        s.execute("pagesetup", &json!({ "layout": "Layout1", "plotTransparency": true })).unwrap();
        let page = plot_page(s.doc().unwrap(), "Layout1");
        assert!(page.plot_transparency);
        apply_page_change(&mut st.page, "plotTransparency", &json!(false));
        assert_eq!(plot_params(&st, None)["plotTransparency"], json!(false));
    }

    #[test]
    fn plot_center_and_offsets_are_model_only_and_omitted_for_svg() {
        let mut st = state("Model");
        assert_eq!(plot_params(&st, None)["center"], json!(true));
        st.center = false;
        st.offset_mm = [12.5, -7.0];
        let params = plot_params(&st, None);
        assert_eq!(params["center"], json!(false));
        assert_eq!(params["offset"], json!([12.5, -7.0]));
        let preview = plot_params(&st, Some(150.0));
        assert_eq!(preview["output"], json!("png"));
        assert_eq!(preview["offset"], json!([12.5, -7.0]));

        let svg = cadcraft_engine::cmd::plotters::devices().into_iter().find(|dev| dev.output.as_str() == "svg").expect("built-in SVG device");
        apply_page_change(&mut st.page, "device", &json!(svg.name));
        let params = plot_params(&st, None);
        assert!(params.get("center").is_none() && params.get("offset").is_none(), "SVG does not receive unsupported placement options: {params}");
        let preview = plot_params(&st, Some(150.0));
        assert!(
            preview.get("center").is_none() && preview.get("offset").is_none(),
            "disabled SVG placement controls cannot affect preview output either"
        );

        st.target = "Layout1".into();
        st.page = plot_page(&cadcraft_doc::Drawing::new_metric(), "Layout1");
        let params = plot_params(&st, None);
        assert!(params.get("center").is_none() && params.get("offset").is_none(), "layout plots retain their page setup mapping");
    }

    #[test]
    fn window_pick_brings_the_dialog_back_with_the_picked_window() {
        let ctx = egui::Context::default();
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        set_temp(&ctx, "plot_state", state("Model"));
        set_temp(&ctx, PICKING_WINDOW, true);
        app.start("plotwindow");
        plot_window_resume(&mut app, &ctx);
        assert_eq!(app.ui.dialog, None, "still picking");
        app.session.cmdline("2,3").unwrap();
        app.session.cmdline("12,9").unwrap();
        plot_window_resume(&mut app, &ctx);
        assert_eq!(app.ui.dialog.as_deref(), Some("plot"));
        let st = temp::<PlotState>(&ctx, "plot_state").unwrap();
        assert_eq!((st.page.plot_area.as_str(), st.window), ("window", [2.0, 3.0, 12.0, 9.0]));
        // A cancelled pick brings the dialog back unchanged.
        app.ui.dialog = None;
        set_temp(&ctx, PICKING_WINDOW, true);
        app.start("plotwindow");
        app.session.input(cadcraft_engine::Input::Cancel).ok();
        plot_window_resume(&mut app, &ctx);
        assert_eq!(app.ui.dialog.as_deref(), Some("plot"));
        assert_eq!(temp::<PlotState>(&ctx, "plot_state").unwrap().window, [2.0, 3.0, 12.0, 9.0]);
    }
}
