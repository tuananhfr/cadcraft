//! The Enhanced Attribute Editor (EATTEDIT, ATTEDIT, double-click): one block reference's
//! attribute values in a table, applied with ATTEDIT so the change is one undo step.

use crate::popup::Centered as _;
use std::sync::atomic::{AtomicU64, Ordering};

use cadcraft_engine::doc::{EntityKind, Handle};
use egui::{RichText, vec2};
use serde_json::{Map, Value, json};

use super::{Action, set_temp, temp};
use crate::CadApp;
use crate::theme::Tokens;

/// The block reference the dialog edits (0: none).
static TARGET: AtomicU64 = AtomicU64::new(0);

/// Longest value typed in the dialog (characters).
const MAX_VALUE_CHARS: usize = 4096;

/// The one selected block reference with attributes to fill in, if that is the selection.
fn selected_insert(app: &CadApp) -> Option<Handle> {
    let st = app.session.state().ok()?;
    let [h] = st.selection.as_slice() else { return None };
    match &st.doc.entity(*h)?.kind {
        EntityKind::Insert(i) if i.attribs.iter().any(|a| !a.constant) => Some(*h),
        _ => None,
    }
}

/// Typed ATTEDIT/EATTEDIT with one such block reference selected opens the dialog on it; with
/// anything else selected the command asks for a block at the command line.
pub(super) fn open(app: &mut CadApp) -> bool {
    let Some(h) = selected_insert(app) else { return false };
    TARGET.store(h.0, Ordering::Relaxed);
    true
}

pub(super) fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let t = Tokens::get();
    let h = Handle(TARGET.load(Ordering::Relaxed));
    let Ok(st) = app.session.state() else {
        *open = false;
        return None;
    };
    let Some(EntityKind::Insert(insert)) = st.doc.entity(h).map(|e| &e.kind) else {
        // Erased or undone away: nothing left to edit.
        *open = false;
        return None;
    };
    let rows: Vec<(String, String, String)> =
        insert.attribs.iter().filter(|a| !a.constant).map(|a| (a.tag.clone(), a.prompt.clone(), a.text.value.clone())).collect();
    // Edits in progress, kept per block reference and drawing revision.
    let key = format!("eattedit_{}_{}", h.0, st.revision);
    let mut values: Vec<String> =
        temp::<Vec<String>>(ctx, &key).filter(|v| v.len() == rows.len()).unwrap_or_else(|| rows.iter().map(|r| r.2.clone()).collect());
    let block = insert.block.clone();
    let mut action = None;
    let mut close = false;
    egui::Window::new(crate::tl!("Enhanced Attribute Editor"))
        .id(egui::Id::new("Enhanced Attribute Editor"))
        .open(open)
        .default_size(vec2(460.0, 320.0))
        .resizable(true)
        .centered(ctx)
        .show(ctx, |ui| {
            ui.label(RichText::new(crate::tf!("Block: {name}", name = block)).strong());
            ui.separator();
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("eattedit_grid").num_columns(3).striped(true).show(ui, |ui| {
                    ui.label(RichText::new(crate::tl!("Tag")).color(t.text_dim));
                    ui.label(RichText::new(crate::tl!("Prompt")).color(t.text_dim));
                    ui.label(RichText::new(crate::tl!("Value")).color(t.text_dim));
                    ui.end_row();
                    for ((tag, prompt, _), value) in rows.iter().zip(values.iter_mut()) {
                        ui.label(tag);
                        ui.label(prompt);
                        ui.add(egui::TextEdit::singleline(value).char_limit(MAX_VALUE_CHARS).desired_width(200.0));
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            let changed: Map<String, Value> =
                rows.iter().zip(&values).filter(|((_, _, old), new)| old != *new).map(|((tag, _, _), new)| (tag.clone(), json!(new))).collect();
            ui.horizontal(|ui| {
                let apply = |changed: &Map<String, Value>| Some(("attedit", json!({ "handle": h.hex(), "values": changed })));
                if ui.button(crate::tl!("OK")).clicked() {
                    if !changed.is_empty() {
                        action = apply(&changed);
                    }
                    close = true;
                }
                if ui.add_enabled(!changed.is_empty(), egui::Button::new(crate::tl!("Apply"))).clicked() {
                    action = apply(&changed);
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    close = true;
                }
            });
        });
    if close {
        *open = false;
        ctx.data_mut(|d| d.remove::<Vec<String>>(egui::Id::new(&key)));
    } else {
        set_temp(ctx, &key, values);
    }
    action
}
