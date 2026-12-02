//! The External References palette: the drawing's xrefs with their status, type and path, and
//! Attach, Reload, Unload, Detach, Bind, Path and Open, plus Choose file… where the host picks
//! xref files ([`crate::xref_pick`]); which of them show depends on the host
//! ([`crate::xref_controls`]). A thin view over the engine's XREF commands (`xref`, `-xref`,
//! `xattach`, `xopen`): it reads the drawing and acts through [`CadApp::run`] / [`CadApp::start`].

use craft_ui::docking::Node;
use egui::RichText;
use serde_json::{Value, json};

use crate::CadApp;
use crate::docking::Panel;
use crate::xref_controls::{Control, Host};

/// XREF typed or chosen from a menu opens this palette; XATTACH there asks for the file first
/// (with the host's file picker, where there is one). JSON calls (with parameters) run the
/// engine's commands as they are.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if !params.is_null() {
        return None;
    }
    match cadcraft_engine::cmd::resolve_alias(id).as_str() {
        "xref" => Some(open_palette(app)),
        "xattach" => {
            let picked = app.services.pick_open.as_ref().and_then(|f| f())?;
            let path = relative_to_host(app, &picked);
            if let Err(e) = app.session.start("xattach") {
                return Some(Err(e.to_string()));
            }
            app.cmdline(&path);
            Some(Ok(Value::Null))
        }
        _ => None,
    }
}

/// Show the palette. The first time it joins the Layers palette's column below it, where each
/// palette can be collapsed (−/+); after that it comes back where it was. A saved place beside the
/// drawing counts as a first time: workspace presets (UbotBuild's) keep it hidden there, and opened
/// there it split the drawing in half.
fn open_palette(app: &mut CadApp) -> Result<Value, String> {
    let panel = Panel::ExternalRefs;
    let saved = app.ui.docking.hidden.iter().find(|(p, _)| *p == panel).map(|(_, location)| location.anchor);
    let first = !app.ui.docking.layout.contains(&panel) && saved.is_none_or(|anchor| anchor.is_none_or(|a| a == Panel::Canvas));
    let r = crate::docking::command(app, false, &json!({ "operation": "open", "panel": panel.id() }))?;
    if first && app.ui.docking.layout.contains(&Panel::Layers) {
        let moved = json!({ "operation": "move", "panel": panel.id(), "target": Panel::Layers.id(), "zone": "center" });
        if let Ok(r) = crate::docking::command(app, false, &moved) {
            // A third of the column, so the list shows a few xrefs (an unsized section gets the least).
            if let Some(others) = app.ui.docking.layout.root.as_ref().and_then(|root| others_in_stack(root, panel, 0)) {
                let _ = crate::docking::command(app, false, &json!({ "operation": "resizeStack", "panel": panel.id(), "height": others / 2.0 }));
            }
            return Ok(r);
        }
    }
    Ok(r)
}

/// The heights of the other open sections of the stack `panel` is in, an unsized one counting as
/// the smallest pane as the docking surface draws it.
pub(crate) fn others_in_stack(node: &Node<Panel>, panel: Panel, depth: usize) -> Option<f32> {
    if depth > craft_ui::docking::MAX_DEPTH {
        return None;
    }
    match node {
        Node::Stack { entries } if entries.iter().any(|e| e.panel == panel) => {
            Some(entries.iter().filter(|e| e.panel != panel && e.open).map(|e| e.height.unwrap_or(crate::docking::MIN_PANE).max(1.0)).sum())
        }
        Node::Split { first, second, .. } => others_in_stack(first, panel, depth + 1).or_else(|| others_in_stack(second, panel, depth + 1)),
        _ => None,
    }
}

/// A picked file inside the host drawing's folder is attached by its relative path, so the
/// project folder can move.
fn relative_to_host(app: &CadApp, picked: &str) -> String {
    let host = app.session.state().ok().and_then(|st| st.path.clone());
    let dir = host.as_deref().and_then(|h| std::path::Path::new(h).parent());
    match dir.and_then(|d| std::path::Path::new(picked).strip_prefix(d).ok()) {
        Some(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().into_owned(),
        _ => picked.to_string(),
    }
}

/// One xref as the palette lists it.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    name: String,
    status: String,
    overlay: bool,
    path: String,
    references: usize,
    /// The file loaded instead of the saved path, found by its name beside the drawing.
    found_by_name: Option<String>,
}

/// The xrefs of the active drawing (cached per drawing revision: counting references walks it).
fn rows(app: &CadApp, ui: &egui::Ui) -> Vec<Row> {
    let Ok(st) = app.session.state() else { return Vec::new() };
    let key = (st.uid, st.revision);
    let id = egui::Id::new("xref-rows");
    if let Some((k, rows)) = ui.data(|d| d.get_temp::<((u64, u64), Vec<Row>)>(id))
        && k == key
    {
        return rows;
    }
    let d = &st.doc;
    let xrefs: Vec<_> = d.blocks.values().filter(|b| b.xref_path.is_some() && !b.name.contains('|')).collect();
    let mut counts = vec![0usize; xrefs.len()];
    if !xrefs.is_empty() {
        let mut count = |store: &cadcraft_engine::doc::EntityStore| {
            for e in store.iter() {
                if let cadcraft_engine::doc::EntityKind::Insert(i) = &e.kind
                    && let Some(k) = xrefs.iter().position(|b| b.name.eq_ignore_ascii_case(&i.block))
                    && let Some(c) = counts.get_mut(k)
                {
                    *c += 1;
                }
            }
        };
        count(&d.model);
        d.layouts.iter().for_each(|l| count(&l.entities));
        d.blocks.values().filter(|b| !b.name.contains('|')).for_each(|b| count(&b.entities));
    }
    let rows: Vec<Row> = xrefs
        .iter()
        .zip(counts)
        .map(|(b, references)| {
            let loaded = b.xref_status == cadcraft_engine::doc::XrefStatus::Loaded;
            Row {
                name: b.name.clone(),
                status: if loaded && references == 0 { "Unreferenced".into() } else { b.xref_status.label().into() },
                overlay: b.xref_overlay,
                path: b.xref_path.clone().unwrap_or_default(),
                references,
                found_by_name: b.xref_found_at.clone(),
            }
        })
        .collect();
    ui.data_mut(|d| d.insert_temp(id, (key, rows.clone())));
    rows
}

/// What a click in the palette asks for, run once the palette is drawn.
enum Act {
    Start(&'static str),
    Run(&'static str, Value),
    /// Ask the host for the file of this xref (empty: a file to attach as a new xref).
    PickFile(String),
    ClosePanel,
}

/// The Attach menu: what each kind starts, the kinds that can't be shown yet greyed out.
fn attach_menu(ui: &mut egui::Ui, host: Host) -> Option<Act> {
    use crate::xref_controls::AttachKind;
    let mut act = None;
    ui.menu_button(crate::tl!("Attach File"), |ui| {
        for (kind, on) in crate::xref_controls::attach_menu(host) {
            let mut r = ui.add_enabled(on, egui::Button::new(kind.label()));
            if !matches!(kind, AttachKind::Dwg | AttachKind::Image) {
                r = r.on_disabled_hover_text(crate::tl!("Not available yet: UbotCAD can't show this kind of reference yet"));
            }
            if r.clicked() {
                act = match kind {
                    // Without a disk the host's picker reads the file (`xref_pick`).
                    AttachKind::Dwg if host.disk => Some(Act::Start("xattach")),
                    AttachKind::Dwg => Some(Act::PickFile(String::new())),
                    AttachKind::Image => Some(Act::Start("imageattach")),
                    _ => None,
                };
                ui.close();
            }
        }
    });
    act
}

/// The palette body.
pub fn section(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = crate::theme::Tokens::get();
    let rows = rows(app, ui);
    let sel_id = egui::Id::new("xref-selected");
    let path_id = egui::Id::new("xref-path-edit");
    let mut selected: Option<String> = ui.data(|d| d.get_temp(sel_id));
    if !selected.as_ref().is_some_and(|s| rows.iter().any(|r| &r.name == s)) {
        selected = rows.first().map(|r| r.name.clone());
    }
    let mut act = None;
    let host = Host::of(app);
    ui.add_space(6.0);
    // The toolbar, with × on the right: the palette closes without a right-click on its tab.
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        for control in crate::xref_controls::toolbar(host) {
            let clicked = match control {
                Control::Attach => attach_menu(ui, host),
                Control::ReloadAll => ui
                    .add_enabled(!rows.is_empty(), egui::Button::new(crate::tl!("Reload All")))
                    .clicked()
                    .then(|| Act::Run("-xref", json!({ "option": "reload", "names": "*" }))),
                _ => None,
            };
            if clicked.is_some() {
                act = clicked;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if ui.button("×").on_hover_text(crate::tl!("Close panel")).clicked() {
                act = Some(Act::ClosePanel);
            }
        });
    });
    ui.add_space(6.0);
    if rows.is_empty() {
        // Wrapped, not cut, where the palette shares a narrow column (UbotBuild's Layers column).
        egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, ..egui::Margin::ZERO }).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(crate::tl!("No external references are attached.")).color(t.text_dim)).wrap());
        });
    } else {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            egui::Grid::new("xref-grid").num_columns(4).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
                for h in [crate::tl!("Reference Name"), crate::tl!("Status"), crate::tl!("Type"), crate::tl!("Saved Path")] {
                    ui.label(RichText::new(h).color(t.text_dim));
                }
                ui.end_row();
                for r in &rows {
                    let on = selected.as_deref() == Some(r.name.as_str());
                    if ui.selectable_label(on, &r.name).clicked() {
                        selected = Some(r.name.clone());
                        ui.data_mut(|d| d.remove::<String>(path_id));
                    }
                    let bad = matches!(r.status.as_str(), "Not Found" | "Unresolved") || r.found_by_name.is_some();
                    let status = ui.label(RichText::new(crate::i18n::t(&r.status)).color(if bad { t.warn } else { t.text }));
                    if let Some(found) = &r.found_by_name {
                        status.on_hover_text(crate::tf!(
                            "Not at its saved path: the file of the same name beside the drawing was loaded ({path}). Check it is the right drawing.",
                            path = found
                        ));
                    }
                    ui.label(crate::i18n::t(if r.overlay { "Overlay" } else { "Attach" }));
                    ui.label(&r.path).on_hover_text(crate::tf!("References: {n}", n = r.references));
                    ui.end_row();
                }
            });
        });
    }
    ui.data_mut(|d| match &selected {
        Some(s) => {
            d.insert_temp(sel_id, s.clone());
        }
        None => d.remove::<String>(sel_id),
    });
    if let Some(r) = selected.as_ref().and_then(|s| rows.iter().find(|r| &r.name == s)) {
        ui.add_space(8.0);
        ui.separator();
        details(ui, r, path_id, host, &mut act);
    }
    match act {
        Some(Act::Start(id)) => app.start(id),
        Some(Act::Run(id, p)) => {
            if let Err(e) = app.run(id, p) {
                app.set_status(e);
            }
        }
        Some(Act::PickFile(name)) => crate::xref_pick::pick(app, &name),
        Some(Act::ClosePanel) => {
            if let Err(e) = crate::docking::command(app, false, &json!({ "operation": "close", "panel": Panel::ExternalRefs.id() })) {
                app.set_status(e);
            }
        }
        None => {}
    }
}

/// The selected xref: its actions, type and path, as far as `host` can act on them.
fn details(ui: &mut egui::Ui, r: &Row, path_id: egui::Id, host: Host, act: &mut Option<Act>) {
    let name = r.name.clone();
    let loaded = r.status == "Loaded" || r.status == "Unreferenced";
    let op = |option: &str| json!({ "option": option, "names": name });
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        for control in crate::xref_controls::row(host, &r.status) {
            let clicked = match control {
                Control::ChooseFile => ui.button(crate::tl!("Choose file…")).clicked().then(|| Act::PickFile(name.clone())),
                // Without a disk, a file the user picks is the only way to load it.
                Control::Reload => ui
                    .button(crate::tl!("Reload"))
                    .clicked()
                    .then(|| if host.disk { Act::Run("-xref", op("reload")) } else { Act::PickFile(name.clone()) }),
                Control::Unload => {
                    ui.add_enabled(r.status != "Unloaded", egui::Button::new(crate::tl!("Unload"))).clicked().then(|| Act::Run("-xref", op("unload")))
                }
                Control::Detach => ui.button(crate::tl!("Detach")).clicked().then(|| Act::Run("-xref", op("detach"))),
                Control::Bind => ui
                    .add_enabled(loaded, egui::Button::new(crate::tl!("Bind")))
                    .on_hover_text(crate::tl!("Make it a block of this drawing; its layers become NAME$0$LAYER"))
                    .clicked()
                    .then(|| Act::Run("-xref", op("bind"))),
                Control::Insert => ui
                    .add_enabled(loaded, egui::Button::new(crate::tl!("Insert")))
                    .on_hover_text(crate::tl!("Make it a block of this drawing, keeping its layer names"))
                    .clicked()
                    .then(|| Act::Run("-xref", json!({ "option": "bind", "names": name, "insert": true }))),
                Control::Open => ui
                    .add_enabled(r.status != "Not Found", egui::Button::new(crate::tl!("Open")))
                    .clicked()
                    .then(|| Act::Run("xopen", json!({ "name": name }))),
                Control::Attach | Control::ReloadAll => None,
            };
            if clicked.is_some() {
                *act = clicked;
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(crate::tl!("Type"));
        let mut overlay = r.overlay;
        let a = ui.radio_value(&mut overlay, false, crate::tl!("Attach")).clicked();
        let o = ui.radio_value(&mut overlay, true, crate::tl!("Overlay")).clicked();
        if (a || o) && overlay != r.overlay {
            *act = Some(Act::Run("-xref", json!({ "option": "type", "names": name, "overlay": overlay })));
        }
    });
    ui.add_space(4.0);
    if !host.disk {
        saved_path_read_only(ui, &r.path);
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(crate::tl!("Saved Path"));
        let mut text: String = ui.data(|d| d.get_temp(path_id)).unwrap_or_else(|| r.path.clone());
        let w = (ui.available_width() - 70.0).max(60.0);
        let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(w));
        let apply = ui.add_enabled(!text.trim().is_empty() && text != r.path, egui::Button::new(crate::tl!("Apply"))).clicked()
            || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && text != r.path);
        if apply {
            *act = Some(Act::Run("-xref", json!({ "option": "path", "names": name, "path": text.trim() })));
            ui.data_mut(|d| d.remove::<String>(path_id));
        } else if text != r.path {
            ui.data_mut(|d| d.insert_temp(path_id, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(path_id));
        }
    });
}

/// The saved path where it can't be followed (the web): shown, not edited.
fn saved_path_read_only(ui: &mut egui::Ui, path: &str) {
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(crate::tl!("Saved Path"));
        let mut text = path.to_string();
        let w = (ui.available_width() - 8.0).max(60.0);
        ui.add(egui::TextEdit::singleline(&mut text).interactive(false).desired_width(w));
    });
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(crate::tl!("On the web, use Choose file… to load")).color(crate::theme::Tokens::get().text_dim));
    });
}
