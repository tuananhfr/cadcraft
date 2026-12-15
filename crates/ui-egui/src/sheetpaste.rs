//! Paste Special for spreadsheet cells (Master V2 §C1): the first Ctrl+V of cells copied from
//! Excel, Google Sheets or LibreOffice asks what they become — a TABLE keeping their formatting,
//! CAD objects (a block of lines, fills and texts that every CAD program draws the same), or a
//! table of the text only — and how large. The choice is remembered per user and device (the
//! host's preferences); PASTESPEC asks again and pastes the last cells the new way.

use crate::popup::Centered as _;
use cadcraft_engine::cmd::clipboard::rich::{PasteAs, PastePrefs, PasteScale};
use egui::RichText;
use serde_json::json;

use crate::CadApp;

pub const DIALOG: &str = "pastespec";

/// egui memory: the choice being edited, and whether a Ctrl+V waits for it.
fn draft_id() -> egui::Id {
    egui::Id::new("cc_sheetpaste_draft")
}
fn pending_id() -> egui::Id {
    egui::Id::new("cc_sheetpaste_pending")
}

/// Ask before pasting cells (`pending`: a Ctrl+V waits for the answer).
pub fn open(app: &mut CadApp, ctx: &egui::Context, pending: bool) {
    let mut draft = app.session.sheet_paste.clone();
    draft.asked = true;
    ctx.data_mut(|d| {
        d.insert_temp(draft_id(), draft);
        d.insert_temp(pending_id(), pending);
    });
    app.ui.dialog = Some(DIALOG.into());
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut draft: PastePrefs = ctx.data(|d| d.get_temp(draft_id())).unwrap_or_else(|| app.session.sheet_paste.clone());
    let pending = ctx.data(|d| d.get_temp::<bool>(pending_id())).unwrap_or(false);
    let t = crate::theme::Tokens::get();
    let mut decided: Option<bool> = None;
    egui::Window::new(crate::tl!("Paste Spreadsheet Cells"))
        .id(egui::Id::new("Paste Spreadsheet Cells"))
        .open(open)
        .resizable(false)
        .collapsible(false)
        .centered(ctx)
        .show(ctx, |ui| {
            if let Some((text, _)) = &app.session.sheet_source {
                let rows = text.lines().count();
                ui.label(RichText::new(crate::tf!("Cells on the clipboard: {rows} rows.", rows = rows)).color(t.text_dim));
            }
            ui.heading(crate::tl!("Paste as"));
            ui.small(crate::tl!("Keep the saved workbook open in ERPCons Sheets. Double-click a linked table cell to edit it or open the workbook."));
            ui.radio_value(
                &mut draft.paste_as,
                PasteAs::Table,
                crate::tl!("Table keeping its formatting (cells stay editable: double-click a cell)"),
            );
            ui.radio_value(
                &mut draft.paste_as,
                PasteAs::Block,
                crate::tl!("CAD objects: a block of lines, fills and texts (looks the same in AutoCAD and other CAD programs)"),
            );
            ui.radio_value(&mut draft.paste_as, PasteAs::Text, crate::tl!("Table of the text only, in the current table style"));
            ui.separator();
            ui.heading(crate::tl!("Size"));
            let mut kind = match draft.scale {
                PasteScale::TableStyle => 0,
                PasteScale::TextHeight { .. } => 1,
                PasteScale::Paper { .. } => 2,
            };
            let mut height = match draft.scale {
                PasteScale::TextHeight { height } => height,
                _ => 2.5,
            };
            let mut scale = match draft.scale {
                PasteScale::Paper { scale } => scale,
                _ => 100.0,
            };
            ui.radio_value(&mut kind, 0, crate::tl!("Main text as high as the current table style's text"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut kind, 1, crate::tl!("Main text height"));
                ui.add_enabled(kind == 1, egui::DragValue::new(&mut height).speed(0.1).range(0.001..=1e6));
            });
            ui.horizontal(|ui| {
                ui.radio_value(&mut kind, 2, crate::tl!("Printed size (as in the spreadsheet) at scale 1:"));
                ui.add_enabled(kind == 2, egui::DragValue::new(&mut scale).speed(1.0).range(0.001..=1e6));
            });
            draft.scale = match kind {
                1 => PasteScale::TextHeight { height },
                2 => PasteScale::Paper { scale },
                _ => PasteScale::TableStyle,
            };
            ui.label(
                RichText::new(crate::tl!("Formulas paste as their values. The choice is remembered on this computer; PASTESPEC changes it."))
                    .small()
                    .color(t.text_dim),
            );
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(if pending { crate::tl!("Paste") } else { crate::tl!("OK") }).clicked() {
                    decided = Some(true);
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    decided = Some(false);
                }
            });
        });
    ctx.data_mut(|d| d.insert_temp(draft_id(), draft.clone()));
    match decided {
        Some(true) => {
            let params = json!({ "as": draft.paste_as, "scale": draft.scale });
            match app.run("pastespec", params) {
                Ok(r) if pending && r.get("reloaded").and_then(serde_json::Value::as_bool) == Some(true) => {
                    crate::sheetlink::attach(app);
                    app.start("pasteclip");
                }
                Ok(_) => {}
                Err(e) => app.session.echo(e),
            }
            *open = false;
        }
        Some(false) => *open = false,
        None => {}
    }
    if !*open {
        ctx.data_mut(|d| {
            d.remove_temp::<PastePrefs>(draft_id());
            d.remove_temp::<bool>(pending_id());
        });
    }
}
