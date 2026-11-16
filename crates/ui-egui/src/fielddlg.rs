//! The Field dialog (góp ý 16/11 mục 8 và 14), as AutoCAD's: pick an object, one of its
//! properties or (a block reference) one of its attributes, a letter case, and see the value.
//! Opened by Insert > Field... (the field becomes a new text where the user clicks, through the
//! FIELD command's prompts) and by Insert Field (Ctrl+F or the right-click menu) in the text
//! editor, where it goes in at the caret and stays live: the engine's `field` command with a
//! `template` (see [`crate::mtext_editor`]).

use cadcraft_engine::doc::{EntityKind, Handle, apply_text_case};
use egui::{RichText, vec2};
use serde_json::{Value, json};

use crate::CadApp;
use crate::theme::Tokens;

pub const DIALOG: &str = "field";

/// What the field shows of its object.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// An attribute of a block reference, by tag.
    Attribute(String),
    /// An object property (`area`, `length`...).
    Property(String),
}

/// A field chosen in the dialog, with the value it shows now.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub object: Handle,
    pub choice: Choice,
    pub case: u8,
    pub value: String,
}

impl Picked {
    /// The `field` command's parameters for this field (without where it goes).
    pub fn params(&self) -> Value {
        let mut p = json!({ "object": self.object.hex(), "textCase": self.case });
        match &self.choice {
            Choice::Attribute(tag) => p["attribute"] = json!(tag),
            Choice::Property(name) => p["property"] = json!(name),
        }
        p
    }
}

/// The dialog's state between frames.
#[derive(Clone, Debug, Default)]
pub struct Dlg {
    pub object: Option<Handle>,
    pub choice: Option<Choice>,
    pub case: u8,
    /// Opened from the text editor: OK hands the field back instead of placing it.
    pub editor: bool,
    filter: String,
    /// The objects selected when the dialog opened, offered first.
    selected: Vec<Handle>,
    /// Hidden while the user picks the object in the drawing.
    picking: bool,
}

fn state_id() -> egui::Id {
    egui::Id::new("cc_field_dialog")
}

/// The field the dialog handed to the text editor, taken once.
fn picked_id() -> egui::Id {
    egui::Id::new("cc_field_picked")
}

pub fn take_picked(ctx: &egui::Context) -> Option<Picked> {
    ctx.data_mut(|d| {
        let p = d.get_temp::<Picked>(picked_id());
        d.remove::<Picked>(picked_id());
        p
    })
}

/// Set by [`route`]: the next frame of the dialog starts afresh from the selection.
static FRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Typed or menu FIELD (no parameters) opens the dialog; with parameters it is the engine command.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if !params.is_null() || id != "field" {
        return None;
    }
    FRESH.store(true, std::sync::atomic::Ordering::Relaxed);
    app.ui.dialog = Some(DIALOG.into());
    Some(Ok(Value::Null))
}

/// The dialog's state as it opens: the selected objects offered first, the first one chosen.
fn fresh(app: &CadApp, editor: bool) -> Dlg {
    let selected: Vec<Handle> =
        if editor { Vec::new() } else { app.session.state().map(|s| s.selection.iter().copied().take(50).collect()).unwrap_or_default() };
    Dlg { object: selected.first().copied(), editor, selected, ..Dlg::default() }
}

/// Open the dialog over the text editor (Insert Field, Ctrl+F).
pub fn open_editor(app: &CadApp, ctx: &egui::Context) {
    let dlg = fresh(app, true);
    ctx.data_mut(|d| d.insert_temp(state_id(), dlg));
}

/// Whether the editor's Field dialog is open.
pub fn editor_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.get_temp::<Dlg>(state_id())).is_some_and(|d| d.editor)
}

/// A short name for an object in the lists.
fn describe(d: &cadcraft_engine::doc::Drawing, h: Handle) -> String {
    let Some(e) = d.entity(h) else { return h.hex() };
    match &e.kind {
        EntityKind::Insert(i) => {
            let first = i.attribs.iter().find(|a| !a.text.value.trim().is_empty()).map(|a| a.text.value.clone()).unwrap_or_default();
            let first: String = first.chars().take(40).collect();
            if first.is_empty() { i.block.clone() } else { format!("{} — {first}", i.block) }
        }
        k => format!("{} {}", k.type_name(), h.hex()),
    }
}

/// The block references with attributes in the space being edited (at most 500).
fn blocks_with_attributes(app: &CadApp) -> Vec<Handle> {
    let Ok(st) = app.session.state() else { return Vec::new() };
    let space = st.edit_space();
    let Some(store) = st.doc.space(&space) else { return Vec::new() };
    store.iter().filter(|e| matches!(&e.kind, EntityKind::Insert(i) if !i.attribs.is_empty())).map(|e| e.handle).take(500).collect()
}

/// The dialog in the dialog layer (Insert > Field...).
pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let stored = ctx.data_mut(|d| d.get_temp::<Dlg>(state_id())).filter(|d| !d.editor);
    let mut dlg = match stored {
        Some(d) if !FRESH.swap(false, std::sync::atomic::Ordering::Relaxed) => d,
        _ => {
            FRESH.store(false, std::sync::atomic::Ordering::Relaxed);
            fresh(app, false)
        }
    };
    match window(app, ctx, &mut dlg) {
        Outcome::Open => {
            ctx.data_mut(|d| d.insert_temp(state_id(), dlg));
        }
        Outcome::Cancel => {
            ctx.data_mut(|d| d.remove::<Dlg>(state_id()));
            *open = false;
        }
        Outcome::Pick => {
            // Hidden until an object is selected in the drawing (`resume`).
            dlg.picking = true;
            ctx.data_mut(|d| d.insert_temp(state_id(), dlg));
            *open = false;
            if let Ok(st) = app.session.state_mut() {
                st.selection.clear();
            }
            app.set_status(crate::tl!("Select the object the field shows; Esc returns to the dialog"));
        }
        Outcome::Ok(p) => {
            ctx.data_mut(|d| d.remove::<Dlg>(state_id()));
            *open = false;
            place(app, &p);
        }
    }
}

/// The editor's dialog, drawn over the text editor: OK leaves the field for [`take_picked`].
pub fn editor_dialog(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut dlg) = ctx.data_mut(|d| d.get_temp::<Dlg>(state_id())).filter(|d| d.editor) else { return };
    match window(app, ctx, &mut dlg) {
        Outcome::Open | Outcome::Pick => {
            ctx.data_mut(|d| d.insert_temp(state_id(), dlg));
        }
        Outcome::Cancel => {
            ctx.data_mut(|d| d.remove::<Dlg>(state_id()));
        }
        Outcome::Ok(p) => {
            ctx.data_mut(|d| {
                d.remove::<Dlg>(state_id());
                d.insert_temp(picked_id(), p);
            });
        }
    }
}

/// Every frame: once the user selected an object for a hidden dialog, bring it back with that
/// object; Esc (nothing selected, no command) brings it back unchanged.
pub fn resume(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut dlg) = ctx.data_mut(|d| d.get_temp::<Dlg>(state_id())).filter(|d| d.picking) else { return };
    if app.session.running.is_some() {
        return;
    }
    let picked = app.session.state().ok().and_then(|s| s.selection.first().copied());
    let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if picked.is_none() && !escaped {
        return;
    }
    if let Some(h) = picked {
        dlg.object = Some(h);
        dlg.choice = None;
        if !dlg.selected.contains(&h) {
            dlg.selected.insert(0, h);
        }
    }
    dlg.picking = false;
    ctx.data_mut(|d| d.insert_temp(state_id(), dlg));
    app.ui.dialog = Some(DIALOG.into());
}

/// A new text showing the field where the user clicks: FIELD's prompts with the dialog's
/// answers given, the insertion point left to the user.
fn place(app: &mut CadApp, p: &Picked) {
    app.start("field");
    let keyword = match &p.choice {
        Choice::Attribute(tag) => tag.clone(),
        Choice::Property(name) => name.clone(),
    };
    let mut inputs = vec![cadcraft_engine::Input::Pick(vec![p.object]), cadcraft_engine::Input::Keyword(keyword)];
    if p.case > 0
        && let Some(word) = ["None", "Uppercase", "Lowercase", "Firstcapital", "Titlecase"].get(usize::from(p.case))
    {
        inputs.push(cadcraft_engine::Input::Keyword((*word).into()));
    }
    for i in inputs {
        if app.session.running.is_none() {
            break;
        }
        if let Err(e) = app.session.input(i) {
            app.session.echo(e.to_string());
            app.session.cancel();
            return;
        }
    }
}

enum Outcome {
    Open,
    Cancel,
    Pick,
    Ok(Picked),
}

/// The names of the letter cases, as AutoCAD's Format list.
const CASES: [&str; 5] = ["(none)", "Uppercase", "Lowercase", "First capital", "Title case"];

fn window(app: &mut CadApp, ctx: &egui::Context, dlg: &mut Dlg) -> Outcome {
    let t = Tokens::get();
    let Ok(d) = app.session.doc() else { return Outcome::Cancel };
    let d = d.clone();
    let blocks = blocks_with_attributes(app);
    let info = dlg.object.and_then(|h| cadcraft_engine::cmd::field_info(&d, h).ok());
    let attributes: Vec<(String, String)> = info
        .as_ref()
        .and_then(|i| i["attributes"].as_array())
        .into_iter()
        .flatten()
        .map(|a| (a["tag"].as_str().unwrap_or_default().to_string(), a["value"].as_str().unwrap_or_default().to_string()))
        .collect();
    let properties: Vec<(String, String)> = info
        .as_ref()
        .and_then(|i| i["properties"].as_array())
        .into_iter()
        .flatten()
        .map(|p| (p["name"].as_str().unwrap_or_default().to_string(), p["value"].as_str().unwrap_or_default().to_string()))
        .collect();
    // The chosen value, in its letter case.
    let value = match &dlg.choice {
        Some(Choice::Attribute(tag)) => attributes.iter().find(|(t, _)| t == tag).map(|(_, v)| apply_text_case(v, dlg.case)),
        Some(Choice::Property(name)) => {
            properties.iter().find(|(n, _)| n == name).map(|(_, v)| if name == "textString" { apply_text_case(v, dlg.case) } else { v.clone() })
        }
        None => None,
    };
    let text_value = matches!(&dlg.choice, Some(Choice::Attribute(_))) || matches!(&dlg.choice, Some(Choice::Property(n)) if n == "textString");
    let mut outcome = Outcome::Open;
    let mut open = true;
    let screen = ctx.content_rect();
    egui::Window::new(crate::tl!("Field"))
        .id(egui::Id::new("cc_field_window"))
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2(760.0, 420.0))
        .max_height((screen.height() - 48.0).max(240.0))
        .constrain_to(screen)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .show(ctx, |ui| {
            ui.columns(3, |cols| {
                // Objects: those selected, then the blocks with attributes (title blocks...).
                let c = &mut cols[0];
                c.label(RichText::new(crate::tl!("Object")).strong());
                c.add(egui::TextEdit::singleline(&mut dlg.filter).hint_text(crate::tl!("Find a block")).desired_width(f32::INFINITY));
                let needle = dlg.filter.trim().to_lowercase();
                egui::ScrollArea::vertical().id_salt("field-objects").max_height(260.0).auto_shrink([false, false]).show(c, |ui| {
                    if !dlg.selected.is_empty() {
                        ui.label(RichText::new(crate::tl!("Selected objects")).color(t.text_dim));
                        for h in dlg.selected.clone() {
                            if ui.selectable_label(dlg.object == Some(h), describe(&d, h)).clicked() {
                                dlg.object = Some(h);
                                dlg.choice = None;
                            }
                        }
                    }
                    ui.label(RichText::new(crate::tl!("Blocks with attributes")).color(t.text_dim));
                    if blocks.is_empty() {
                        ui.label(RichText::new(crate::tl!("None in this space.")).color(t.text_faint));
                    }
                    for h in &blocks {
                        let label = describe(&d, *h);
                        if !needle.is_empty() && !label.to_lowercase().contains(&needle) {
                            continue;
                        }
                        if ui.selectable_label(dlg.object == Some(*h), label).clicked() {
                            dlg.object = Some(*h);
                            dlg.choice = None;
                        }
                    }
                });
                // Picking in the drawing needs the drawing free: not while the text editor runs.
                if !dlg.editor
                    && c.button(crate::tl!("Select object"))
                        .on_hover_text(crate::tl!("Hide the dialog and click the object in the drawing"))
                        .clicked()
                {
                    outcome = Outcome::Pick;
                }

                let c = &mut cols[1];
                c.label(RichText::new(crate::tl!("Property")).strong());
                egui::ScrollArea::vertical().id_salt("field-props").max_height(290.0).auto_shrink([false, false]).show(c, |ui| {
                    if dlg.object.is_none() {
                        ui.label(RichText::new(crate::tl!("Choose an object first.")).color(t.text_faint));
                    }
                    for (tag, v) in &attributes {
                        let label = format!("{tag}  ({})", v.chars().take(30).collect::<String>());
                        let on = dlg.choice == Some(Choice::Attribute(tag.clone()));
                        if ui.selectable_label(on, label).on_hover_text(crate::tl!("Block attribute")).clicked() {
                            dlg.choice = Some(Choice::Attribute(tag.clone()));
                        }
                    }
                    for (name, v) in &properties {
                        let label = format!("{}  ({})", crate::i18n::t(prop_label(name)), v.chars().take(30).collect::<String>());
                        let on = dlg.choice == Some(Choice::Property(name.clone()));
                        if ui.selectable_label(on, label).clicked() {
                            dlg.choice = Some(Choice::Property(name.clone()));
                        }
                    }
                });

                let c = &mut cols[2];
                c.label(RichText::new(crate::tl!("Format")).strong());
                c.add_enabled_ui(text_value, |ui| {
                    for (k, name) in CASES.iter().enumerate() {
                        let k = k as u8;
                        if ui.selectable_label(dlg.case == k, crate::i18n::t(name)).clicked() {
                            dlg.case = k;
                        }
                    }
                });
                c.add_space(8.0);
                c.label(RichText::new(crate::tl!("Preview")).strong());
                c.label(RichText::new(value.clone().unwrap_or_else(|| "----".into())).color(t.text));
            });
            ui.separator();
            ui.horizontal(|ui| {
                let ready = dlg.object.is_some() && dlg.choice.is_some() && value.is_some();
                if ui.add_enabled(ready, egui::Button::new(crate::tl!("OK"))).clicked()
                    && let (Some(object), Some(choice), Some(value)) = (dlg.object, dlg.choice.clone(), value.clone())
                {
                    outcome = Outcome::Ok(Picked { object, choice, case: if text_value { dlg.case } else { 0 }, value });
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    outcome = Outcome::Cancel;
                }
                let hint = if dlg.editor {
                    crate::tl!("The field goes in at the caret and follows its object.")
                } else {
                    crate::tl!("After OK, click where the field text goes.")
                };
                ui.label(RichText::new(hint).color(t.text_dim));
            });
        });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        outcome = Outcome::Cancel;
    }
    outcome
}

/// The name a property is listed under.
fn prop_label(name: &str) -> &'static str {
    match name {
        "area" => "Area",
        "perimeter" => "Perimeter",
        "length" => "Length",
        "position" => "Position",
        "startPoint" => "Start point",
        "endPoint" => "End point",
        "radius" => "Radius",
        "diameter" => "Diameter",
        "measurement" => "Measurement",
        "textString" => "Contents",
        _ => "Property",
    }
}
