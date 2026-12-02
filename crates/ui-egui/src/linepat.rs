//! The user's own linetypes and hatch patterns: `.lin` and `.pat` files loaded through the host's
//! file picker (on the web the file arrives later, through the host's upload inbox), and forms
//! that make or edit one without writing the file by hand. The forms write the definition as the
//! file would hold it and load it with LINETYPE `{text}` / HATCH.PATTERNS `{text}`, so a form
//! makes exactly what a file would. Linetypes live in the drawing; the hatch patterns loaded or
//! made here are kept in the preferences ([`State::saved`]) and loaded again at the next start.

use crate::popup::Centered as _;
use cadcraft_doc::library::PatternLine;
use cadcraft_doc::library::files::{UserPattern, parse_lin};
use cadcraft_doc::{DashElement, Linetype};
use egui::{RichText, Sense, Stroke, vec2};
use serde_json::{Value, json};

use crate::CadApp;
use crate::theme::Tokens;

/// Names a linetype can't have: they are not definitions.
const RESERVED: [&str; 3] = ["bylayer", "byblock", "continuous"];

/// Most saved patterns' definitions kept in the preferences, in bytes of `.pat` text.
const MAX_SAVED_BYTES: usize = 256 << 10;

/// The forms and the file chooser while open, and the patterns kept for the next start.
#[derive(Default)]
pub struct State {
    choose: Option<Choose>,
    linetype: Option<LinetypeForm>,
    pattern: Option<PatternForm>,
    /// A pattern loaded or made here for the Hatch dialog to select.
    pub(crate) chosen_pattern: Option<String>,
    /// The hatch patterns loaded or made here, loaded again at the next start.
    pub saved: Vec<UserPattern>,
}

// ---------- files ----------

/// Load Linetypes from a file: the host's picker, then the file's linetypes to choose from. On the
/// web the picker returns nothing; the file comes back through [`received`].
pub fn pick_linetypes(app: &mut CadApp) {
    let Some(path) = app.services.open_file(&crate::LINETYPE_FILE) else { return };
    match cadcraft_engine::lisp::builtins::read_text_file(&path) {
        Some(text) => choose_linetypes(app, &path, text),
        None => app.open_failed(crate::tf!("Can't read {path}", path = path)),
    }
}

/// Load hatch patterns from a `.pat` file the host's picker chooses (on the web, see [`received`]).
pub fn pick_patterns(app: &mut CadApp) {
    let Some(path) = app.services.open_file(&crate::PATTERN_FILE) else { return };
    match cadcraft_engine::lisp::builtins::read_text_file(&path) {
        Some(text) => load_patterns(app, &path, &text),
        None => app.open_failed(crate::tf!("Can't read {path}", path = path)),
    }
}

/// A `.lin` or `.pat` file that arrived from the host (the browser's picker).
pub fn received(app: &mut CadApp, name: &str, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes).into_owned();
    if is_pattern_file(name) { load_patterns(app, name, &text) } else { choose_linetypes(app, name, text) }
}

/// A hatch pattern file, by its name.
pub fn is_pattern_file(name: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("pat"))
}

fn file_name(source: &str) -> &str {
    source.rsplit(['/', '\\']).next().unwrap_or(source)
}

fn choose_linetypes(app: &mut CadApp, source: &str, text: String) {
    let parsed = parse_lin(&text);
    if parsed.items.is_empty() {
        let why = parsed.warnings.first().cloned().unwrap_or_default();
        return app.open_failed(crate::tf!("No linetype could be read from {name}: {why}", name = file_name(source), why = why));
    }
    let loaded: Vec<String> = app.session.doc().map(|d| d.linetypes.iter().map(|l| l.name.to_ascii_lowercase()).collect()).unwrap_or_default();
    let items = parsed
        .items
        .into_iter()
        .filter(|l| !RESERVED.contains(&l.name.to_ascii_lowercase().as_str()))
        .map(|l| {
            let there = loaded.contains(&l.name.to_ascii_lowercase());
            ChooseItem {
                pattern: l.pattern.iter().map(|e| e.length).collect(),
                checked: !there,
                loaded: there,
                name: l.name,
                description: l.description,
            }
        })
        .collect();
    app.linepat.choose = Some(Choose { source: file_name(source).to_string(), text, items, reload: false, warnings: parsed.warnings, error: None });
}

/// Load the patterns of a `.pat` file's text; the first one added is offered to the Hatch dialog.
fn load_patterns(app: &mut CadApp, source: &str, text: &str) {
    let name = file_name(source).to_string();
    match app.run("hatch.patterns", json!({ "text": text })) {
        Ok(r) => {
            let added: Vec<String> = names(&r["added"]);
            for w in names(&r["warnings"]) {
                app.session.echo(w);
            }
            if added.is_empty() {
                return app.open_failed(crate::tf!("No new hatch pattern in {name}", name = name));
            }
            keep(app, &added);
            app.linepat.chosen_pattern = added.first().cloned();
            let msg = crate::tf!("Hatch patterns loaded from {name}: {list}", name = name, list = added.join(", "));
            app.session.echo(msg.clone());
            app.set_status(msg);
        }
        Err(e) => app.open_failed(e),
    }
}

fn names(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// Keep the user patterns `added` (as the engine now holds them) for the next start.
fn keep(app: &mut CadApp, added: &[String]) {
    for p in cadcraft_engine::user_patterns().into_iter().filter(|p| added.iter().any(|a| a.eq_ignore_ascii_case(&p.name))) {
        app.linepat.saved.retain(|q| !q.name.eq_ignore_ascii_case(&p.name));
        app.linepat.saved.push(p);
    }
}

/// Forget user pattern `name`: no longer offered, nor loaded at the next start. Hatches made
/// with it keep its lines.
pub fn remove_pattern(app: &mut CadApp, name: &str) {
    app.linepat.saved.retain(|q| !q.name.eq_ignore_ascii_case(name));
    if let Err(e) = app.run("hatch.patterns", json!({ "remove": name })) {
        app.session.echo(e);
    }
}

/// Whether `name` is a pattern the user loaded or made (not a built-in one).
pub fn is_user_pattern(name: &str) -> bool {
    cadcraft_engine::user_patterns().iter().any(|p| p.name.eq_ignore_ascii_case(name))
}

/// The saved patterns as a `.pat` file's text, for the preferences.
pub fn saved_text(app: &CadApp) -> String {
    let mut out = String::new();
    for p in &app.linepat.saved {
        let text = pat_text(&p.name, &p.description, &p.lines);
        if out.len() + text.len() > MAX_SAVED_BYTES {
            break;
        }
        out.push_str(&text);
    }
    out
}

/// Load the patterns the preferences kept (at start).
pub fn restore(app: &mut CadApp, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if let Ok(r) = app.session.execute("hatch.patterns", &json!({ "text": text })) {
        keep(app, &names(&r["added"]));
    }
}

// ---------- definitions as file text ----------

fn num(v: f64) -> String {
    // Display never uses an exponent and drops a trailing ".0".
    format!("{v}")
}

/// A `.pat` definition: `*NAME,description` and one line per family.
pub fn pat_text(name: &str, description: &str, lines: &[PatternLine]) -> String {
    let mut out = if description.is_empty() { format!("*{name}\n") } else { format!("*{name},{description}\n") };
    for l in lines {
        let mut fields = vec![num(l.angle), num(l.origin.0), num(l.origin.1), num(l.delta.0), num(l.delta.1)];
        fields.extend(l.dashes.iter().map(|d| num(*d)));
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

/// One element of a linetype in the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegKind {
    Dash,
    Gap,
    Dot,
    /// Text in the line, at the end of the element before it.
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub kind: SegKind,
    /// Dash or gap length (positive).
    pub length: f64,
    pub text: String,
    pub height: f64,
    pub x: f64,
    pub y: f64,
}

impl Segment {
    fn new(kind: SegKind, length: f64) -> Self {
        Segment { kind, length, text: String::new(), height: 2.5, x: -1.25, y: -1.25 }
    }
    fn text(text: &str) -> Self {
        Segment { text: text.to_string(), ..Segment::new(SegKind::Text, 0.0) }
    }
}

/// The form's rows for a linetype's elements (text it carries becomes a Text row after it).
fn segments(pattern: &[DashElement]) -> Vec<Segment> {
    let mut out = Vec::new();
    for e in pattern {
        out.push(match e.length {
            l if l > 0.0 => Segment::new(SegKind::Dash, l),
            l if l < 0.0 => Segment::new(SegKind::Gap, -l),
            _ => Segment::new(SegKind::Dot, 0.0),
        });
        if let Some(t) = &e.text {
            out.push(Segment { height: e.scale, x: e.offset.x, y: e.offset.y, ..Segment::text(t) });
        }
    }
    out
}

/// A `.lin` definition from the form, or why it can't be one.
pub fn lin_text(name: &str, description: &str, segs: &[Segment], style: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(crate::tl!("Enter a name").to_string());
    }
    if name.contains([',', '*', '"', '[', ']']) || RESERVED.contains(&name.to_ascii_lowercase().as_str()) {
        return Err(crate::tf!("{name} can't be a linetype name", name = name).to_string());
    }
    let first = segs.iter().find(|s| s.kind != SegKind::Text).map(|s| s.kind);
    if !matches!(first, Some(SegKind::Dash | SegKind::Dot)) || segs.first().is_some_and(|s| s.kind == SegKind::Text) {
        return Err(crate::tl!("A linetype starts with a dash or a dot").to_string());
    }
    if !segs.iter().any(|s| s.kind == SegKind::Gap) {
        return Err(crate::tl!("Add a gap: without one the line is continuous").to_string());
    }
    let mut fields = vec!["A".to_string()];
    for s in segs {
        fields.push(match s.kind {
            SegKind::Dash | SegKind::Gap if !(s.length.is_finite() && s.length > 0.0) => {
                return Err(crate::tl!("Dash and gap lengths must be greater than 0").to_string());
            }
            SegKind::Dash => num(s.length),
            SegKind::Gap => num(-s.length),
            SegKind::Dot => "0".into(),
            SegKind::Text if s.text.trim().is_empty() || s.text.contains(['"', '\n']) => {
                return Err(crate::tl!("Enter the text to show in the line").to_string());
            }
            SegKind::Text => format!("[\"{}\",{style},S={},R=0,X={},Y={}]", s.text.trim(), num(s.height.max(1e-6)), num(s.x), num(s.y)),
        });
    }
    let description = description.replace(['\r', '\n'], " ");
    Ok(format!("*{name},{}\n{}\n", description.trim(), fields.join(",")))
}

/// One line family in the pattern form; dashes as typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub angle: f64,
    pub x: f64,
    pub y: f64,
    pub shift: f64,
    pub spacing: f64,
    pub dashes: String,
}

impl Family {
    fn lines(angle: f64, spacing: f64) -> Self {
        Family { angle, x: 0.0, y: 0.0, shift: 0.0, spacing, dashes: String::new() }
    }
    fn of(l: &PatternLine) -> Self {
        Family {
            angle: l.angle,
            x: l.origin.0,
            y: l.origin.1,
            shift: l.delta.0,
            spacing: l.delta.1,
            dashes: l.dashes.iter().map(|d| num(*d)).collect::<Vec<_>>().join(", "),
        }
    }
}

/// The pattern's line families from the form, or why they can't be.
pub fn pattern_lines(families: &[Family]) -> Result<Vec<PatternLine>, String> {
    if families.is_empty() {
        return Err(crate::tl!("Add a line family").to_string());
    }
    families
        .iter()
        .map(|f| {
            if !(f.spacing.is_finite() && f.spacing.abs() > 1e-9) {
                return Err(crate::tl!("The spacing between lines can't be 0").to_string());
            }
            let dashes: Option<Vec<f64>> = f
                .dashes
                .split([',', ';', ' '])
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(|d| d.parse::<f64>().ok().filter(|v| v.is_finite()))
                .collect();
            let dashes = dashes.ok_or_else(|| crate::tl!("Dashes are numbers: a dash > 0, a gap < 0, a dot 0").to_string())?;
            Ok(PatternLine { angle: f.angle, origin: (f.x, f.y), delta: (f.shift, f.spacing), dashes })
        })
        .collect()
}

fn check_pattern_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(crate::tl!("Enter a name").to_string());
    }
    if name.contains([',', '*', ' ']) {
        return Err(crate::tf!("{name} can't be a pattern name", name = name).to_string());
    }
    if cadcraft_doc::library::pattern(name).is_some() {
        return Err(crate::tf!("{name} is a built-in pattern; choose another name", name = name).to_string());
    }
    Ok(())
}

// ---------- the windows ----------

struct ChooseItem {
    name: String,
    description: String,
    pattern: Vec<f64>,
    checked: bool,
    /// Already in the drawing.
    loaded: bool,
}

/// Load or Reload Linetypes: a file's linetypes, the ones to load ticked.
struct Choose {
    source: String,
    text: String,
    items: Vec<ChooseItem>,
    /// Replace the definitions of linetypes already in the drawing.
    reload: bool,
    warnings: Vec<String>,
    error: Option<String>,
}

struct LinetypeForm {
    /// The linetype edited; `None` makes a new one.
    editing: Option<String>,
    name: String,
    description: String,
    segs: Vec<Segment>,
    error: Option<String>,
}

struct PatternForm {
    editing: Option<String>,
    name: String,
    description: String,
    families: Vec<Family>,
    error: Option<String>,
}

/// New Linetype, or Edit Linetype on `name` (a linetype of the drawing shown).
pub fn edit_linetype(app: &mut CadApp, name: Option<&str>) {
    let existing: Option<Linetype> = name.and_then(|n| app.session.doc().ok()?.linetype(n).cloned());
    app.linepat.linetype = Some(match existing {
        Some(lt) => {
            LinetypeForm { editing: Some(lt.name.clone()), segs: segments(&lt.pattern), name: lt.name, description: lt.description, error: None }
        }
        None => LinetypeForm {
            editing: None,
            name: String::new(),
            description: String::new(),
            segs: vec![Segment::new(SegKind::Dash, 12.7), Segment::new(SegKind::Gap, 6.35)],
            error: None,
        },
    });
}

/// New Hatch Pattern, or Edit on user pattern `name`.
pub fn edit_pattern(app: &mut CadApp, name: Option<&str>) {
    let existing = name.and_then(|n| cadcraft_engine::user_patterns().into_iter().find(|p| p.name.eq_ignore_ascii_case(n)));
    app.linepat.pattern = Some(match existing {
        Some(p) => PatternForm {
            editing: Some(p.name.clone()),
            families: p.lines.iter().map(Family::of).collect(),
            name: p.name,
            description: p.description,
            error: None,
        },
        None => PatternForm { editing: None, name: String::new(), description: String::new(), families: vec![Family::lines(45.0, 3.0)], error: None },
    });
}

/// The open forms and chooser (over whichever dialog opened them).
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    choose_window(app, ctx);
    linetype_window(app, ctx);
    pattern_window(app, ctx);
}

fn choose_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut c) = app.linepat.choose.take() else { return };
    let t = Tokens::get();
    let (mut open, mut ok, mut cancel) = (true, false, false);
    egui::Window::new(crate::tl!("Load or Reload Linetypes"))
        .id(egui::Id::new("Load or Reload Linetypes"))
        .open(&mut open)
        .collapsible(false)
        .default_size(vec2(480.0, 360.0))
        .centered(ctx)
        .show(ctx, |ui| {
            ui.label(crate::tf!("File: {name}", name = c.source));
            ui.horizontal(|ui| {
                if ui.small_button(crate::tl!("Select All")).clicked() {
                    c.items.iter_mut().for_each(|i| i.checked = true);
                }
                if ui.small_button(crate::tl!("Clear All")).clicked() {
                    c.items.iter_mut().for_each(|i| i.checked = false);
                }
            });
            egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("linepat-choose").striped(true).num_columns(3).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                    for item in &mut c.items {
                        let label = if item.loaded { format!("{} ({})", item.name, crate::tl!("loaded")) } else { item.name.clone() };
                        ui.checkbox(&mut item.checked, label);
                        let (rect, _) = ui.allocate_exact_size(vec2(110.0, 14.0), Sense::hover());
                        crate::managers::draw_pattern(ui.painter(), rect, &item.pattern, Stroke::new(1.5, t.text));
                        ui.label(RichText::new(&item.description).color(t.text_dim));
                        ui.end_row();
                    }
                });
            });
            if c.items.iter().any(|i| i.loaded) {
                ui.checkbox(&mut c.reload, crate::tl!("Replace the linetypes already in the drawing"));
            }
            if !c.warnings.is_empty() {
                ui.collapsing(crate::tf!("{n} problem(s) in the file", n = c.warnings.len()), |ui| {
                    for w in c.warnings.iter().take(20) {
                        ui.label(RichText::new(w).color(t.text_dim));
                    }
                });
            }
            if let Some(e) = &c.error {
                ui.colored_label(t.warn, e);
            }
            ui.separator();
            ui.horizontal(|ui| {
                let any = c.items.iter().any(|i| i.checked);
                if ui.add_enabled(any, egui::Button::new(crate::tl!("OK"))).clicked() {
                    ok = true;
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
    if ok {
        let wanted: Vec<&str> = c.items.iter().filter(|i| i.checked).map(|i| i.name.as_str()).collect();
        match app.run("linetype", json!({ "load": wanted.join(","), "text": c.text, "reload": c.reload })) {
            Ok(r) => {
                let mut done = names(&r["added"]);
                done.extend(names(&r["reloaded"]));
                let msg = crate::tf!("Linetypes loaded from {name}: {list}", name = c.source, list = done.join(", "));
                app.session.echo(msg.clone());
                app.set_status(msg);
                return;
            }
            Err(e) => c.error = Some(e),
        }
    }
    if open && !cancel {
        app.linepat.choose = Some(c);
    }
}

fn linetype_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut f) = app.linepat.linetype.take() else { return };
    if app.session.doc().is_err() {
        return;
    }
    let t = Tokens::get();
    let (mut open, mut ok, mut cancel) = (true, false, false);
    let title = if f.editing.is_some() { crate::tl!("Edit Linetype") } else { crate::tl!("New Linetype") };
    egui::Window::new(title).id(egui::Id::new("cadcraft-linetype-form")).open(&mut open).collapsible(false).default_width(460.0).centered(ctx).show(
        ctx,
        |ui| {
            egui::Grid::new("linepat-lt-head").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                ui.label(crate::tl!("Name"));
                ui.add_enabled(f.editing.is_none(), egui::TextEdit::singleline(&mut f.name).desired_width(260.0));
                ui.end_row();
                ui.label(crate::tl!("Description"));
                ui.add(egui::TextEdit::singleline(&mut f.description).desired_width(260.0));
                ui.end_row();
            });
            ui.separator();
            ui.label(RichText::new(crate::tl!("Elements, in order along the line (drawing units at linetype scale 1)")).color(t.text_dim));
            let mut remove = None;
            let mut swap = None;
            egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, s) in f.segs.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("kind").width(78.0).selected_text(seg_label(s.kind)).show_ui(ui, |ui| {
                                for k in [SegKind::Dash, SegKind::Gap, SegKind::Dot, SegKind::Text] {
                                    ui.selectable_value(&mut s.kind, k, seg_label(k));
                                }
                            });
                            match s.kind {
                                SegKind::Dash | SegKind::Gap => {
                                    ui.label(crate::tl!("Length"));
                                    ui.add(egui::DragValue::new(&mut s.length).speed(0.1).range(0.0..=1.0e6));
                                }
                                SegKind::Dot => {}
                                SegKind::Text => {
                                    ui.add(egui::TextEdit::singleline(&mut s.text).hint_text(crate::tl!("Text")).desired_width(60.0));
                                    ui.label(crate::tl!("Height"));
                                    ui.add(egui::DragValue::new(&mut s.height).speed(0.05).range(0.001..=1.0e4));
                                    ui.label("X");
                                    ui.add(egui::DragValue::new(&mut s.x).speed(0.05));
                                    ui.label("Y");
                                    ui.add(egui::DragValue::new(&mut s.y).speed(0.05));
                                }
                            }
                            if ui.small_button("▲").on_hover_text(crate::tl!("Move up")).clicked() && i > 0 {
                                swap = Some(i);
                            }
                            if ui.small_button("×").on_hover_text(crate::tl!("Remove")).clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                }
            });
            if let Some(i) = remove {
                f.segs.remove(i);
            }
            if let Some(i) = swap {
                f.segs.swap(i - 1, i);
            }
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Add"));
                if ui.button(crate::tl!("Dash")).clicked() {
                    f.segs.push(Segment::new(SegKind::Dash, 6.0));
                }
                if ui.button(crate::tl!("Gap")).clicked() {
                    f.segs.push(Segment::new(SegKind::Gap, 3.0));
                }
                if ui.button(crate::tl!("Dot")).clicked() {
                    f.segs.push(Segment::new(SegKind::Dot, 0.0));
                }
                if ui.button(crate::tl!("Text")).on_hover_text(crate::tl!("Text in the line, such as N for a water pipe")).clicked() {
                    f.segs.push(Segment::text("A"));
                }
            });
            ui.add_space(4.0);
            let preview: Vec<f64> = f
                .segs
                .iter()
                .filter(|s| s.kind != SegKind::Text)
                .map(|s| match s.kind {
                    SegKind::Dash => s.length,
                    SegKind::Gap => -s.length,
                    _ => 0.0,
                })
                .collect();
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(420.0), 18.0), Sense::hover());
            ui.painter().rect_filled(rect, 2.0, t.field);
            crate::managers::draw_pattern(ui.painter(), rect.shrink2(vec2(6.0, 0.0)), &preview, Stroke::new(1.5, t.text));
            if let Some(e) = &f.error {
                ui.colored_label(t.warn, e);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(crate::tl!("OK")).clicked() {
                    ok = true;
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    cancel = true;
                }
            });
        },
    );
    if ok {
        match save_linetype(app, &f) {
            Ok(()) => return,
            Err(e) => f.error = Some(e),
        }
    }
    if open && !cancel {
        app.linepat.linetype = Some(f);
    }
}

fn seg_label(k: SegKind) -> String {
    match k {
        SegKind::Dash => crate::tl!("Dash"),
        SegKind::Gap => crate::tl!("Gap"),
        SegKind::Dot => crate::tl!("Dot"),
        SegKind::Text => crate::tl!("Text"),
    }
    .to_string()
}

fn save_linetype(app: &mut CadApp, f: &LinetypeForm) -> Result<(), String> {
    let name = f.name.trim();
    let d = app.session.doc().map_err(|e| e.to_string())?;
    if f.editing.is_none() && d.linetype(name).is_some() {
        return Err(crate::tf!("A linetype named {name} is already loaded; choose it and press Edit", name = name).to_string());
    }
    let style = d.text_styles.iter().map(|s| s.name.clone()).find(|n| n.eq_ignore_ascii_case("Standard")).unwrap_or_else(|| "Standard".into());
    let text = lin_text(name, &f.description, &f.segs, &style)?;
    app.run("linetype", json!({ "load": name, "text": text, "reload": true }))?;
    let msg =
        if f.editing.is_some() { crate::tf!("Linetype {name} changed", name = name) } else { crate::tf!("Linetype {name} created", name = name) };
    app.session.echo(msg.clone());
    app.set_status(msg);
    Ok(())
}

fn pattern_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut f) = app.linepat.pattern.take() else { return };
    let t = Tokens::get();
    let (mut open, mut ok, mut cancel) = (true, false, false);
    let title = if f.editing.is_some() { crate::tl!("Edit Hatch Pattern") } else { crate::tl!("New Hatch Pattern") };
    egui::Window::new(title).id(egui::Id::new("cadcraft-pattern-form")).open(&mut open).collapsible(false).resizable(false).centered(ctx).show(
        ctx,
        |ui| {
            egui::Grid::new("linepat-pat-head").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                ui.label(crate::tl!("Name"));
                ui.add_enabled(f.editing.is_none(), egui::TextEdit::singleline(&mut f.name).desired_width(260.0));
                ui.end_row();
                ui.label(crate::tl!("Description"));
                ui.add(egui::TextEdit::singleline(&mut f.description).desired_width(260.0));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                ui.label(crate::tl!("Start from"));
                if ui.small_button(crate::tl!("Lines")).clicked() {
                    f.families = vec![Family::lines(45.0, 3.0)];
                }
                if ui.small_button(crate::tl!("Grid")).clicked() {
                    f.families = vec![Family::lines(0.0, 3.0), Family::lines(90.0, 3.0)];
                }
                if ui.small_button(crate::tl!("Cross")).clicked() {
                    f.families = vec![Family::lines(45.0, 3.0), Family::lines(135.0, 3.0)];
                }
                if ui.small_button(crate::tl!("Dashed")).clicked() {
                    f.families = vec![Family { dashes: "3, -1.5".into(), ..Family::lines(0.0, 3.0) }];
                }
            });
            ui.separator();
            let lines = pattern_lines(&f.families);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let mut remove = None;
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        egui::Grid::new("linepat-families").num_columns(7).spacing(vec2(6.0, 4.0)).show(ui, |ui| {
                            for h in [
                                crate::tl!("Angle"),
                                crate::tl!("Origin X"),
                                crate::tl!("Origin Y"),
                                crate::tl!("Shift"),
                                crate::tl!("Spacing"),
                                crate::tl!("Dashes"),
                            ] {
                                ui.label(RichText::new(h).color(t.text_dim));
                            }
                            ui.label("");
                            ui.end_row();
                            for (i, fam) in f.families.iter_mut().enumerate() {
                                ui.add(egui::DragValue::new(&mut fam.angle).speed(1.0).range(-360.0..=360.0).suffix("°"));
                                ui.add(egui::DragValue::new(&mut fam.x).speed(0.05));
                                ui.add(egui::DragValue::new(&mut fam.y).speed(0.05));
                                ui.add(egui::DragValue::new(&mut fam.shift).speed(0.05));
                                ui.add(egui::DragValue::new(&mut fam.spacing).speed(0.05));
                                ui.add(egui::TextEdit::singleline(&mut fam.dashes).desired_width(110.0))
                                    .on_hover_text(crate::tl!("Dashes are numbers: a dash > 0, a gap < 0, a dot 0"));
                                if ui.small_button("×").on_hover_text(crate::tl!("Remove")).clicked() {
                                    remove = Some(i);
                                }
                                ui.end_row();
                            }
                        });
                    });
                    if let Some(i) = remove {
                        f.families.remove(i);
                    }
                    if ui.button(crate::tl!("Add line family")).clicked() {
                        let next =
                            f.families.last().map(|l| Family { angle: l.angle + 90.0, ..l.clone() }).unwrap_or_else(|| Family::lines(0.0, 3.0));
                        f.families.push(next);
                    }
                });
                if let Ok(lines) = &lines {
                    crate::palettes::patterns::preview(ui, lines, 96.0);
                }
            });
            if let Err(e) = &lines {
                ui.colored_label(t.warn, e);
            }
            if let Some(e) = &f.error {
                ui.colored_label(t.warn, e);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(crate::tl!("OK")).clicked() {
                    ok = true;
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    cancel = true;
                }
            });
        },
    );
    if ok {
        match save_pattern(app, &f) {
            Ok(()) => return,
            Err(e) => f.error = Some(e),
        }
    }
    if open && !cancel {
        app.linepat.pattern = Some(f);
    }
}

fn save_pattern(app: &mut CadApp, f: &PatternForm) -> Result<(), String> {
    let name = f.name.trim().to_ascii_uppercase();
    check_pattern_name(&name)?;
    if f.editing.is_none() && is_user_pattern(&name) {
        return Err(crate::tf!("A pattern named {name} is already loaded; choose it and press Edit", name = name).to_string());
    }
    let lines = pattern_lines(&f.families)?;
    let text = pat_text(&name, f.description.replace(['\r', '\n'], " ").trim(), &lines);
    let r = app.run("hatch.patterns", json!({ "text": text }))?;
    if !names(&r["added"]).iter().any(|a| a.eq_ignore_ascii_case(&name)) {
        return Err(names(&r["warnings"]).join("; "));
    }
    keep(app, std::slice::from_ref(&name));
    app.linepat.chosen_pattern = Some(name.clone());
    let msg = if f.editing.is_some() {
        crate::tf!("Hatch pattern {name} changed", name = name)
    } else {
        crate::tf!("Hatch pattern {name} created", name = name)
    };
    app.session.echo(msg.clone());
    app.set_status(msg);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_doc::library::files::parse_pat;

    #[test]
    fn a_linetype_from_the_form_reads_back_as_the_same_elements() {
        let segs = vec![
            Segment::new(SegKind::Dash, 12.7),
            Segment::new(SegKind::Gap, 5.0),
            Segment::text("N"),
            Segment::new(SegKind::Gap, 5.0),
            Segment::new(SegKind::Dot, 0.0),
            Segment::new(SegKind::Gap, 2.5),
        ];
        let text = lin_text("NUOC", "Ong nuoc, cap", &segs, "Standard").unwrap();
        assert!(text.starts_with("*NUOC,Ong nuoc, cap\nA,12.7,-5,[\"N\",Standard,S=2.5,R=0,X=-1.25,Y=-1.25],-5,0,-2.5"), "{text}");
        let parsed = parse_lin(&text);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let lt = &parsed.items[0];
        let lengths: Vec<f64> = lt.pattern.iter().map(|e| e.length).collect();
        assert_eq!(lengths, [12.7, -5.0, -5.0, 0.0, -2.5]);
        assert_eq!(lt.pattern[1].text.as_deref(), Some("N"));
        // And back into the form, unchanged.
        assert_eq!(segments(&lt.pattern), segs);
    }

    #[test]
    fn the_linetype_form_refuses_what_a_file_could_not_hold() {
        let dash = Segment::new(SegKind::Dash, 1.0);
        let gap = Segment::new(SegKind::Gap, 1.0);
        assert!(lin_text("", "", &[dash.clone(), gap.clone()], "Standard").is_err());
        assert!(lin_text("ByLayer", "", &[dash.clone(), gap.clone()], "Standard").is_err());
        assert!(lin_text("A,B", "", &[dash.clone(), gap.clone()], "Standard").is_err());
        assert!(lin_text("X", "", &[gap.clone(), dash.clone()], "Standard").is_err(), "starts with a gap");
        assert!(lin_text("X", "", std::slice::from_ref(&dash), "Standard").is_err(), "no gap: continuous");
        assert!(lin_text("X", "", &[Segment::text("T"), dash.clone(), gap.clone()], "Standard").is_err());
        assert!(lin_text("X", "", &[dash.clone(), Segment { length: 0.0, ..gap.clone() }], "Standard").is_err());
        assert!(lin_text("X", "", &[dash, gap, Segment::text("\"")], "Standard").is_err());
    }

    #[test]
    fn a_pattern_from_the_form_reads_back_as_the_same_families() {
        let families = vec![Family::lines(45.0, 3.0), Family { dashes: "3, -1.5 0".into(), x: 0.5, shift: 1.5, ..Family::lines(135.0, 2.0) }];
        let lines = pattern_lines(&families).unwrap();
        let text = pat_text("MYCROSS", "My cross", &lines);
        assert_eq!(text, "*MYCROSS,My cross\n45,0,0,0,3\n135,0.5,0,1.5,2,3,-1.5,0\n");
        let parsed = parse_pat(&text);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.items[0].lines, lines);
        assert_eq!(parsed.items[0].lines.iter().map(Family::of).collect::<Vec<_>>()[1].dashes, "3, -1.5, 0");
    }

    fn app() -> CadApp {
        CadApp::new(cadcraft_engine::Session::new(), crate::Services::default())
    }

    #[test]
    fn the_linetype_form_makes_a_linetype_and_edits_it_in_place() {
        let mut app = app();
        edit_linetype(&mut app, None);
        let f = app.linepat.linetype.as_mut().unwrap();
        f.name = "LPC_DIEN".into();
        f.description = "Cap dien".into();
        f.segs.push(Segment::text("D"));
        f.segs.push(Segment::new(SegKind::Gap, 6.35));
        let f = app.linepat.linetype.take().unwrap();
        save_linetype(&mut app, &f).unwrap();
        let lt = app.session.doc().unwrap().linetype("LPC_DIEN").unwrap().clone();
        assert_eq!(lt.pattern.iter().map(|e| e.length).collect::<Vec<_>>(), [12.7, -6.35, -6.35]);
        assert_eq!(lt.pattern[1].text.as_deref(), Some("D"));
        // A second New with the same name is refused; Edit changes it.
        assert!(save_linetype(&mut app, &f).is_err());
        edit_linetype(&mut app, Some("lpc_dien"));
        let f = app.linepat.linetype.as_mut().unwrap();
        assert_eq!(f.editing.as_deref(), Some("LPC_DIEN"));
        f.segs[0].length = 20.0;
        let f = app.linepat.linetype.take().unwrap();
        save_linetype(&mut app, &f).unwrap();
        assert_eq!(app.session.doc().unwrap().linetype("LPC_DIEN").unwrap().pattern[0].length, 20.0);
        // One undo step takes the edit back.
        app.run("undo", json!({})).unwrap();
        assert_eq!(app.session.doc().unwrap().linetype("LPC_DIEN").unwrap().pattern[0].length, 12.7);
    }

    #[test]
    fn a_pattern_from_the_form_is_offered_kept_for_the_next_start_and_can_be_removed() {
        let mut app = app();
        edit_pattern(&mut app, None);
        let f = app.linepat.pattern.as_mut().unwrap();
        f.name = "lpc_form_test".into();
        f.description = "Form test".into();
        f.families = vec![Family::lines(0.0, 2.0), Family::lines(90.0, 2.0)];
        let f = app.linepat.pattern.take().unwrap();
        save_pattern(&mut app, &f).unwrap();
        assert_eq!(app.linepat.chosen_pattern.as_deref(), Some("LPC_FORM_TEST"));
        assert!(is_user_pattern("LPC_FORM_TEST"));
        let prefs = app.prefs_json();
        // Edit keeps the name and changes the lines.
        edit_pattern(&mut app, Some("LPC_FORM_TEST"));
        let f = app.linepat.pattern.as_mut().unwrap();
        assert_eq!((f.editing.as_deref(), f.families.len()), (Some("LPC_FORM_TEST"), 2));
        f.families[0].spacing = 4.0;
        let f = app.linepat.pattern.take().unwrap();
        save_pattern(&mut app, &f).unwrap();
        let lines = cadcraft_engine::user_patterns().into_iter().find(|p| p.name == "LPC_FORM_TEST").unwrap().lines;
        assert_eq!(lines[0].delta.1, 4.0);
        // Forgotten, then back from the preferences at the next start.
        remove_pattern(&mut app, "LPC_FORM_TEST");
        assert!(!is_user_pattern("LPC_FORM_TEST"));
        assert!(!app.prefs_json().contains("LPC_FORM_TEST"));
        let mut next = self::app();
        next.load_prefs(&prefs);
        assert!(is_user_pattern("LPC_FORM_TEST"));
        assert_eq!(next.linepat.saved.len(), 1);
        remove_pattern(&mut next, "LPC_FORM_TEST");
    }

    #[test]
    fn the_pattern_form_refuses_zero_spacing_bad_dashes_and_library_names() {
        assert!(pattern_lines(&[]).is_err());
        assert!(pattern_lines(&[Family::lines(0.0, 0.0)]).is_err());
        assert!(pattern_lines(&[Family { dashes: "1, x".into(), ..Family::lines(0.0, 1.0) }]).is_err());
        assert!(check_pattern_name("ANSI31").is_err());
        assert!(check_pattern_name("MY PAT").is_err());
        assert!(check_pattern_name("").is_err());
        assert!(check_pattern_name("LPC_GACH").is_ok());
    }
}
