//! The Block Editor on the canvas (BEDIT): a tint over the drawing area so the editor can't be
//! mistaken for the drawing, the block's base point marked at the origin, and a bar with the
//! block's name and Save Block, Save Block As and Close Block Editor. Editing a reference in place
//! (REFEDIT) gets a bar too: the block's name, Add/Remove (REFSET), Save Changes and Discard Changes.
//! Editing a block, the bar also adds parameters and actions and picks the visibility state shown.

use cadcraft_engine::geom::Vec2;
use egui::{Rect, RichText, Stroke, vec2};
use serde_json::json;

use super::Xf;
use crate::CadApp;
use crate::theme::Tokens;

fn id() -> egui::Id {
    egui::Id::new("cadcraft-block-editor-bar")
}

/// The block the Block Editor is editing in the drawing shown, and whether it has unsaved changes.
fn editing(app: &CadApp) -> Option<(String, bool)> {
    let st = app.session.state().ok()?;
    st.block_editor().map(|n| (n.to_string(), st.block_unsaved()))
}

fn refedit_id() -> egui::Id {
    egui::Id::new("cadcraft-refedit-bar")
}

/// The block whose reference REFEDIT is editing in place in the drawing shown.
fn editing_reference(app: &CadApp) -> Option<String> {
    app.session.doc().ok()?.refedit.as_ref().map(|r| r.block.clone())
}

/// The bar shown while a reference is edited in place: the edit can't be forgotten or ended blind.
pub(super) fn refedit_bar(app: &mut CadApp, ctx: &egui::Context, rect: Rect) {
    let Some(block) = editing_reference(app) else { return };
    let t = Tokens::get();
    let mut action: Option<(&str, Option<&str>)> = None;
    egui::Area::new(refedit_id()).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_TOP).fixed_pos(rect.center_top() + vec2(0.0, 8.0)).show(
        ctx,
        |ui| {
            egui::Frame::new().fill(t.cmd_bg).stroke(Stroke::new(1.0, t.accent)).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::tl!("Edit Reference In-Place")).color(t.accent).strong());
                    ui.label(RichText::new(&block).color(t.text));
                    ui.separator();
                    if ui.button(crate::tl!("Add to Working Set")).clicked() {
                        action = Some(("refset", Some("Add")));
                    }
                    if ui.button(crate::tl!("Remove from Working Set")).clicked() {
                        action = Some(("refset", Some("Remove")));
                    }
                    ui.separator();
                    if ui.button(crate::tl!("Save Changes")).on_hover_text(crate::tl!("Write the edits into the block definition")).clicked() {
                        action = Some(("save", None));
                    }
                    if ui.button(crate::tl!("Discard Changes")).clicked() {
                        action = Some(("discard", None));
                    }
                });
            });
        },
    );
    match action {
        Some(("refset", Some(option))) => {
            app.start("refset");
            if app.session.running.is_some()
                && let Err(e) = app.session.input(cadcraft_engine::Input::Text(option.into()))
            {
                app.session.echo(e.to_string());
            }
        }
        Some((option, _)) => {
            // Errors are echoed on the command line by `run`.
            let _ = app.run("refclose", json!({ "option": option }));
        }
        None => {}
    }
}

/// Tint the drawing area while the Block Editor is open (under the drawing).
pub(super) fn wash(app: &CadApp, p: &egui::Painter, rect: Rect) {
    if editing(app).is_some() {
        p.rect_filled(rect, 0.0, Tokens::get().accent.gamma_multiply(0.12));
    }
}

/// The base point marker and the Block Editor bar (over the drawing).
pub(super) fn paint(app: &mut CadApp, ctx: &egui::Context, p: &egui::Painter, xf: &Xf, rect: Rect) {
    let Some((name, unsaved)) = editing(app) else { return };
    let t = Tokens::get();
    // The base point: the origin of the editor's coordinates.
    let o = xf.to_screen(Vec2::ZERO);
    if rect.expand(16.0).contains(o) {
        let st = Stroke::new(1.5, t.accent);
        p.circle_stroke(o, 6.0, st);
        p.line_segment([o - vec2(12.0, 0.0), o + vec2(12.0, 0.0)], st);
        p.line_segment([o - vec2(0.0, 12.0), o + vec2(0.0, 12.0)], st);
    }
    super::authoring::paint(app, p, xf);
    // The block's visibility states and the one shown, when it has them.
    let states = app.session.state().ok().and_then(|st| {
        let be = st.block_edit.as_ref().filter(|b| !b.current)?;
        let (_, _, states) = cadcraft_engine::doc::dynblock::author::visibility(&st.doc, &be.name)?;
        let names: Vec<String> = states.into_iter().map(|s| s.name).collect();
        let current = be.vis_state.clone().or_else(|| names.first().cloned()).unwrap_or_default();
        Some((names, current))
    });
    let mut set_state: Option<String> = None;
    let mut action: Option<(&str, bool)> = None;
    egui::Area::new(id()).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_TOP).fixed_pos(rect.center_top() + vec2(0.0, 8.0)).show(
        ctx,
        |ui| {
            egui::Frame::new().fill(t.cmd_bg).stroke(Stroke::new(1.0, t.accent)).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::tl!("Block Editor")).color(t.accent).strong());
                    ui.label(RichText::new(&name).color(t.text));
                    if unsaved {
                        ui.label(RichText::new("●").color(t.warn)).on_hover_text(crate::tl!("Unsaved changes"));
                    }
                    ui.separator();
                    if ui.add_enabled(unsaved, egui::Button::new(crate::tl!("Save Block"))).clicked() {
                        action = Some(("bsave", false));
                    }
                    // The drawing itself has no block to save under another name.
                    let current = name == cadcraft_engine::blockedit::CURRENT_DRAWING;
                    if ui.add_enabled(!current, egui::Button::new(crate::tl!("Save Block As"))).clicked() {
                        action = Some(("bsaveas", true));
                    }
                    if ui.button(crate::tl!("Close Block Editor")).clicked() {
                        action = Some(("bclose", true));
                    }
                    if current {
                        return;
                    }
                    ui.separator();
                    if ui.button(crate::tl!("Parameter")).on_hover_text(crate::tl!("Add a linear, point or visibility parameter")).clicked() {
                        action = Some(("bparameter", true));
                    }
                    if ui.button(crate::tl!("Action")).on_hover_text(crate::tl!("Add a stretch or move action")).clicked() {
                        action = Some(("baction", true));
                    }
                    let Some((names, shown)) = &states else { return };
                    ui.separator();
                    egui::ComboBox::from_id_salt("cadcraft-block-editor-state").selected_text(shown.as_str()).show_ui(ui, |ui| {
                        for n in names {
                            if ui.selectable_label(n == shown, n).clicked() && n != shown {
                                set_state = Some(n.clone());
                            }
                        }
                    });
                    if ui.button(crate::tl!("Visibility States")).clicked() {
                        action = Some(("bvstate", true));
                    }
                    if ui.button(crate::tl!("Make Invisible")).clicked() {
                        action = Some(("bvhide", true));
                    }
                    if ui.button(crate::tl!("Make Visible")).clicked() {
                        action = Some(("bvshow", true));
                    }
                });
            });
        },
    );
    if let Some(name) = set_state {
        let _ = app.run("bvstate", json!({ "op": "set", "name": name }));
    }
    match action {
        // Prompting commands start like a menu item; BSAVE needs no answer.
        Some((id, true)) => app.start(id),
        Some((id, false)) => {
            let _ = app.run(id, json!({}));
        }
        None => {}
    }
}
