//! Drop-down lists a tool bar can hold beside its buttons, as AutoCAD's Layers and Styles tool
//! bars do: the current layer, text style, dimension style, table style and multileader style.
//! Each shows the current value and sets another through the same command the Properties
//! palette uses.

use egui::{Rect, Sense, pos2, vec2};
use serde_json::{Value, json};

use crate::CadApp;
use crate::icons::{self, Icon};
use crate::theme::Tokens;

pub const LAYER: &str = "ui.combo.layer";
pub const TEXT_STYLE: &str = "ui.combo.textstyle";
pub const DIM_STYLE: &str = "ui.combo.dimstyle";
pub const TABLE_STYLE: &str = "ui.combo.tablestyle";
pub const MLEADER_STYLE: &str = "ui.combo.mleaderstyle";

/// Whether a tool bar item is a drop-down list rather than a button.
pub fn is_combo(id: &str) -> bool {
    [LAYER, TEXT_STYLE, DIM_STYLE, TABLE_STYLE, MLEADER_STYLE].contains(&id)
}

/// The width of a list on a horizontal bar.
pub fn width(id: &str) -> f32 {
    if id == LAYER { 200.0 } else { 150.0 }
}

/// The command a list stands for where it can't be drawn (a vertical bar, the overflow menu):
/// the manager of what it lists.
pub fn fallback(id: &str) -> &'static str {
    match id {
        LAYER => "ui.dialog.layers",
        TEXT_STYLE => "style",
        DIM_STYLE => "dimstyle",
        TABLE_STYLE => "tablestyle",
        _ => "mleaderstyle",
    }
}

/// The list run as a command: `{name}` makes that one current; without parameters (a click where
/// the list can't be drawn) it opens the manager of what it lists.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Result<Value, String> {
    match params.get("name").and_then(Value::as_str) {
        Some(name) => {
            let (cmd, p) = set_current(id, name);
            app.run(cmd, p)
        }
        None if params.is_null() || params.as_object().is_some_and(|o| o.is_empty()) => {
            app.start(fallback(id));
            Ok(Value::Null)
        }
        None => Err(crate::tl!("name is required").into()),
    }
}

/// The list's current value and its choices.
fn choices(app: &CadApp, id: &str) -> Option<(String, Vec<String>)> {
    let d = app.session.doc().ok()?;
    let h = &d.header;
    Some(match id {
        LAYER => (h.str("CLAYER", "0"), d.layers.iter().map(|l| l.name.clone()).collect()),
        TEXT_STYLE => (h.str("TEXTSTYLE", "Standard"), d.text_styles.iter().map(|s| s.name.clone()).collect()),
        DIM_STYLE => {
            // AutoCAD marks a current style with overrides.
            let mut cur = h.str("DIMSTYLE", "Standard");
            if !d.dim_overrides().is_empty() {
                cur = crate::tf!("{style} + overrides", style = cur);
            }
            (cur, d.dim_styles.iter().map(|s| s.name.clone()).collect())
        }
        TABLE_STYLE => (h.str("CTABLESTYLE", "Standard"), d.table_styles.iter().map(|s| s.name.clone()).collect()),
        _ => (h.str("CMLEADERSTYLE", "Standard"), d.mleader_styles.iter().map(|s| s.name.clone()).collect()),
    })
}

fn set_current(id: &str, name: &str) -> (&'static str, Value) {
    match id {
        LAYER => ("layer.current", json!({ "name": name })),
        TEXT_STYLE => ("style.current", json!({ "name": name })),
        DIM_STYLE => ("dimstyle.current", json!({ "name": name })),
        TABLE_STYLE => ("tablestyle", json!({ "name": name, "current": true })),
        _ => ("mleaderstyle", json!({ "name": name, "current": true })),
    }
}

fn icon(id: &str) -> Icon {
    match id {
        LAYER => Icon::Layers,
        TEXT_STYLE => Icon::Text,
        DIM_STYLE => Icon::DimLinear,
        TABLE_STYLE => Icon::Table,
        _ => Icon::MLeader,
    }
}

/// The layer's colour swatch beside its name.
fn layer_color(app: &CadApp, name: &str) -> Option<egui::Color32> {
    let d = app.session.doc().ok()?;
    let l = d.layers.iter().find(|l| l.name.eq_ignore_ascii_case(name))?;
    let c = l.color.resolve(cadcraft_color::Color::Index(7), cadcraft_color::Color::Index(7));
    Some(egui::Color32::from_rgb(c.0, c.1, c.2))
}

/// Draw the list `id` in `rect`; picking a value makes it current.
pub fn show(app: &mut CadApp, ui: &mut egui::Ui, rect: Rect, widget: egui::Id, id: &str, label: &str) -> egui::Response {
    let t = Tokens::get();
    let resp = ui.interact(rect, widget, Sense::click());
    let Some((current, names)) = choices(app, id) else { return resp };
    let p = ui.painter();
    p.rect_filled(rect, 3.0, if resp.hovered() { t.control_hover } else { t.control });
    let mut x = rect.left() + 4.0;
    icons::paint(p, Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(16.0, 16.0)), icon(id), false);
    x += 20.0;
    if id == LAYER
        && let Some(c) = layer_color(app, &current)
    {
        p.rect_filled(Rect::from_min_size(pos2(x, rect.center().y - 5.0), vec2(10.0, 10.0)), 1.0, c);
        x += 14.0;
    }
    let text_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(rect.right() - 18.0, rect.bottom()));
    p.with_clip_rect(text_rect).text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, &current, crate::theme::small(), t.text);
    icons::paint(p, Rect::from_center_size(pos2(rect.right() - 10.0, rect.center().y), vec2(10.0, 10.0)), Icon::ChevronDown, false);
    let resp = resp.on_hover_text(label);
    let mut pick = None;
    egui::Popup::from_toggle_button_response(&resp)
        .width(rect.width().max(180.0))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for n in &names {
                    let chosen = n.eq_ignore_ascii_case(current.split(" + ").next().unwrap_or(&current));
                    if ui.selectable_label(chosen, n).clicked() {
                        pick = Some(n.clone());
                        ui.close();
                    }
                }
            });
        });
    if let Some(name) = pick {
        let (cmd, params) = set_current(id, &name);
        if let Err(e) = app.run(cmd, params) {
            app.set_status(e);
        }
    }
    resp
}
