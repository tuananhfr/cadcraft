//! The Block Editor on the canvas (BEDIT): a tint over the drawing area so the editor can't be
//! mistaken for the drawing, the block's base point marked at the origin, and a bar with the
//! block's name and Save Block, Save Block As and Close Block Editor. Editing a reference in place
//! (REFEDIT) gets a bar too: the block's name, Add/Remove (REFSET), Save Changes and Discard Changes.
//! Editing a block, the Block Authoring palette beside it adds parameters and actions with one
//! click and lists, switches, makes, renames and deletes the visibility states.

use cadcraft_engine::doc::dynblock::{ParameterKind, dynamic_block};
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
    let current = name == cadcraft_engine::blockedit::CURRENT_DRAWING;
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
                    if ui.add_enabled(!current, egui::Button::new(crate::tl!("Save Block As"))).clicked() {
                        action = Some(("bsaveas", true));
                    }
                    if ui.button(crate::tl!("Close Block Editor")).clicked() {
                        action = Some(("bclose", true));
                    }
                });
            });
        },
    );
    if !current {
        palette(app, ctx, rect);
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

/// What the Block Authoring palette shows of the block edited: its parameters (name, type, and
/// whether actions can follow it), its actions (name, the parameters they follow, how many
/// objects) and its visibility states with the one shown.
struct Authoring {
    parameters: Vec<(String, String, bool)>,
    actions: Vec<(String, String, usize)>,
    states: Option<(Vec<String>, String)>,
}

fn authoring(app: &CadApp) -> Option<Authoring> {
    let st = app.session.state().ok()?;
    let be = st.block_edit.as_ref().filter(|b| !b.current)?;
    let m = dynamic_block(&st.doc, &be.name).unwrap_or_default();
    let label = |node: i32| m.parameters.iter().find(|p| p.node == node).and_then(|p| p.kind.label()).unwrap_or_default().to_string();
    let parameters = m
        .parameters
        .iter()
        .filter_map(|p| {
            let followable = matches!(p.kind, ParameterKind::Linear { .. } | ParameterKind::Point { .. });
            Some((p.kind.label()?.to_string(), p.element.clone(), followable))
        })
        .collect();
    let actions = m
        .actions
        .iter()
        .map(|a| {
            let mut follows: Vec<String> = a.connections.iter().map(|(n, _)| label(*n)).filter(|l| !l.is_empty()).collect();
            follows.dedup();
            (a.name.clone(), follows.join(", "), a.selection.len())
        })
        .collect();
    let states = cadcraft_engine::doc::dynblock::author::visibility(&st.doc, &be.name).map(|(_, _, states)| {
        let names: Vec<String> = states.into_iter().map(|s| s.name).collect();
        let shown = be.vis_state.clone().or_else(|| names.first().cloned()).unwrap_or_default();
        (names, shown)
    });
    Some(Authoring { parameters, actions, states })
}

/// The Block Authoring palette's own state: the parameter new actions follow, the state name typed.
#[derive(Clone, Default)]
struct PaletteState {
    follow: Option<String>,
    state_name: String,
}

/// What a palette button does.
enum Tool {
    /// A prompting command and the answers the button already gives it.
    Start(&'static str, Vec<String>),
    /// A BVSTATE call.
    State(serde_json::Value),
}

/// The Block Authoring palette, beside the drawing while a block is edited: one click adds a
/// parameter or an action of the type chosen (the drawing then asks only for points and objects),
/// and the visibility states are listed, switched, made, renamed and deleted in place.
fn palette(app: &mut CadApp, ctx: &egui::Context, rect: Rect) {
    let Some(info) = authoring(app) else { return };
    let t = Tokens::get();
    let pid = egui::Id::new("cadcraft-block-authoring-state");
    let mut ps = ctx.data_mut(|d| d.get_temp::<PaletteState>(pid)).unwrap_or_default();
    let followable: Vec<&str> = info.parameters.iter().filter(|p| p.2).map(|p| p.0.as_str()).collect();
    if ps.follow.as_deref().is_none_or(|f| !followable.contains(&f)) {
        ps.follow = followable.first().map(|f| f.to_string());
    }
    let busy = app.session.running.is_some();
    let mut tool: Option<Tool> = None;
    egui::Window::new(crate::tl!("Block Authoring"))
        .id(egui::Id::new("cadcraft-block-authoring"))
        .default_pos(rect.left_top() + vec2(12.0, 56.0))
        .default_width(230.0)
        .resizable(false)
        .collapsible(true)
        .constrain_to(rect)
        .show(ctx, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                ui.strong(crate::tl!("Parameters"));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::tl!("Linear")).on_hover_text(crate::tl!("A distance a grip changes: pick its start and end")).clicked() {
                        tool = Some(Tool::Start("bparameter", vec!["Linear".into()]));
                    }
                    if ui.button(crate::tl!("Point")).on_hover_text(crate::tl!("A position a grip moves: pick it")).clicked() {
                        tool = Some(Tool::Start("bparameter", vec!["Point".into()]));
                    }
                    if ui.button(crate::tl!("Visibility")).on_hover_text(crate::tl!("Named states that show different objects")).clicked() {
                        tool = Some(Tool::Start("bparameter", vec!["Visibility".into()]));
                    }
                });
                ui.add_space(4.0);
                ui.strong(crate::tl!("Actions"));
                if followable.is_empty() {
                    ui.label(RichText::new(crate::tl!("Add a Linear or Point parameter first")).color(t.text_dim));
                } else {
                    ui.horizontal(|ui| {
                        ui.label(crate::tl!("Follows"));
                        let shown = ps.follow.clone().unwrap_or_default();
                        egui::ComboBox::from_id_salt("cadcraft-authoring-follow").selected_text(shown.as_str()).show_ui(ui, |ui| {
                            for f in &followable {
                                if ui.selectable_label(shown == *f, *f).clicked() {
                                    ps.follow = Some(f.to_string());
                                }
                            }
                        });
                    });
                    let follow = ps.follow.clone().unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(crate::tl!("Stretch")).on_hover_text(crate::tl!("Pick the stretch frame, then the objects")).clicked() {
                            tool = Some(Tool::Start("baction", vec!["Stretch".into(), follow.clone()]));
                        }
                        if ui.button(crate::tl!("Move")).on_hover_text(crate::tl!("Pick the objects that move with the grip")).clicked() {
                            tool = Some(Tool::Start("baction", vec!["Move".into(), follow.clone()]));
                        }
                    });
                }
                ui.add_space(4.0);
                ui.strong(crate::tl!("Visibility States"));
                match &info.states {
                    None => {
                        ui.label(RichText::new(crate::tl!("Add a Visibility parameter first")).color(t.text_dim));
                    }
                    Some((names, shown)) => {
                        for n in names {
                            if ui.selectable_label(n == shown, n).on_hover_text(crate::tl!("Show this state")).clicked() && n != shown {
                                tool = Some(Tool::State(json!({ "op": "set", "name": n })));
                            }
                        }
                        ui.add(egui::TextEdit::singleline(&mut ps.state_name).hint_text(crate::tl!("State name")).desired_width(200.0));
                        let typed = ps.state_name.trim().to_string();
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(!typed.is_empty(), egui::Button::new(crate::tl!("New")))
                                .on_hover_text(crate::tl!("A new state showing what is shown now"))
                                .clicked()
                            {
                                tool = Some(Tool::State(json!({ "op": "new", "name": typed, "visibility": "current" })));
                            }
                            if ui
                                .add_enabled(!typed.is_empty(), egui::Button::new(crate::tl!("Rename")))
                                .on_hover_text(crate::tl!("Give the state shown this name"))
                                .clicked()
                            {
                                tool = Some(Tool::State(json!({ "op": "rename", "name": shown, "newName": typed })));
                            }
                            if ui
                                .add_enabled(names.len() > 1, egui::Button::new(crate::tl!("Delete")))
                                .on_hover_text(crate::tl!("Delete the state shown"))
                                .clicked()
                            {
                                tool = Some(Tool::State(json!({ "op": "delete", "name": shown })));
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(crate::tl!("Make Invisible")).on_hover_text(crate::tl!("Hide objects in the state shown")).clicked() {
                                tool = Some(Tool::Start("bvhide", Vec::new()));
                            }
                            if ui.button(crate::tl!("Make Visible")).on_hover_text(crate::tl!("Show the hidden objects in the state shown")).clicked()
                            {
                                tool = Some(Tool::Start("bvshow", Vec::new()));
                            }
                        });
                    }
                }
            });
            if !info.parameters.is_empty() || !info.actions.is_empty() {
                ui.separator();
                ui.collapsing(crate::tl!("In this block"), |ui| {
                    for (label, element, _) in &info.parameters {
                        ui.label(RichText::new(format!("{label} · {element}")).color(t.text));
                    }
                    for (name, follows, n) in &info.actions {
                        let text = crate::tf!("{name} follows {follows} ({n} objects)", name = name, follows = follows, n = n);
                        ui.label(RichText::new(text).color(t.text_dim));
                    }
                });
            }
            ui.separator();
            ui.label(RichText::new(crate::tl!("Pick a tool, then answer on the drawing. Save Block to use it.")).color(t.text_dim).small());
        });
    match tool {
        Some(Tool::Start(id, answers)) => {
            app.start(id);
            for a in answers {
                if app.session.running.is_none() {
                    break;
                }
                if let Err(e) = app.session.input(cadcraft_engine::Input::Text(a)) {
                    app.session.echo(e.to_string());
                }
            }
        }
        // Errors are echoed on the command line by `run`; a state made or renamed clears the name.
        Some(Tool::State(params)) => {
            if app.run("bvstate", params).is_ok() {
                ps.state_name.clear();
            }
        }
        None => {}
    }
    ctx.data_mut(|d| d.insert_temp(pid, ps));
}
