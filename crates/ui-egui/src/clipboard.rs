//! The system clipboard: Cut/Copy/Paste key presses, and the drawing clipboard mirrored as DXF
//! text so it can be pasted into another CADCraft window.
//!
//! egui turns Cmd/Ctrl+C, X and V into `Copy`, `Cut` and `Paste(text)` events instead of key
//! presses, so the clipboard shortcuts are read from those. A `Paste` arrives only when the system
//! clipboard holds text; every copy therefore puts its DXF text there. Cells copied from a
//! spreadsheet (tab-separated text) paste as a table; a desktop host also hands over the
//! clipboard's HTML ([`offer_html`]) for their merged cells and column widths.

use std::hash::{DefaultHasher, Hash, Hasher};

use cadcraft_engine::cmd::clipboard;

use crate::CadApp;

/// egui memory: the clipboard copy last mirrored, and the hash of the text it became.
fn serial_id() -> egui::Id {
    egui::Id::new("cc_clipboard_serial")
}
fn text_id() -> egui::Id {
    egui::Id::new("cc_clipboard_text")
}

/// egui memory: the clipboard's HTML for this frame's paste.
fn html_id() -> egui::Id {
    egui::Id::new("cc_clipboard_html")
}

/// A host that can read the system clipboard's HTML hands it over before a paste is handled
/// (egui reports only the text).
pub fn offer_html(ctx: &egui::Context, html: String) {
    ctx.data_mut(|d| d.insert_temp(html_id(), html));
}

/// Line endings normalised (pasted text arrives with `\n`), so our own text is recognised.
fn hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.replace("\r\n", "\n").hash(&mut h);
    h.finish()
}

/// Put a new copy (COPYCLIP, CUTCLIP, COPYBASE from anywhere) on the system clipboard, once.
pub fn mirror(app: &CadApp, ctx: &egui::Context) {
    let Some(src) = &app.session.clipboard_source else { return };
    if src.uid.is_none() || ctx.data(|d| d.get_temp::<u64>(serial_id())) == Some(src.serial) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(serial_id(), src.serial));
    if let Some(text) = clipboard::system_text(&app.session) {
        ctx.data_mut(|d| d.insert_temp(text_id(), hash(&text)));
        ctx.copy_text(text);
    }
}

/// The commands the Cut/Copy/Paste events of this frame ask for. Pasted DXF text that isn't our
/// own last copy (another CADCraft's) becomes the clipboard first.
pub fn shortcut_commands(app: &mut CadApp, ctx: &egui::Context) -> Vec<&'static str> {
    let (events, shift) = ctx.input(|i| {
        let ev: Vec<egui::Event> =
            i.events.iter().filter(|e| matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_))).cloned().collect();
        (ev, i.modifiers.shift)
    });
    let mut out = Vec::new();
    for e in events {
        match e {
            egui::Event::Copy => out.push(if shift { "copybase" } else { "copyclip" }),
            egui::Event::Cut => out.push("cutclip"),
            egui::Event::Paste(text) => {
                let h = hash(&text);
                let html = ctx.data_mut(|d| d.remove_temp::<String>(html_id()));
                let ours = ctx.data(|d| d.get_temp::<u64>(text_id())) == Some(h);
                // Typing at the command line or answering a prompt: the text is typed there
                // (Master V3 V3-IN-10), as AutoCAD pastes into its command line.
                if !ours && !shift && crate::cmdline::takes_paste(app, &text) {
                    crate::cmdline::paste(app, &text);
                    continue;
                }
                if !ours && clipboard::load_system_text(&mut app.session, &text) {
                    ctx.data_mut(|d| d.insert_temp(text_id(), h));
                } else if !ours && !app.session.sheet_paste.asked && clipboard::stash_sheet_text(&mut app.session, &text, html.as_deref()) {
                    // The first spreadsheet paste asks how (Master V2 §C1); the dialog pastes.
                    crate::sheetpaste::open(app, ctx, true);
                    continue;
                } else if !ours {
                    // Equal text can have different formatting on the next Excel copy.
                    if clipboard::load_sheet_text(&mut app.session, &text, html.as_deref()) && !shift {
                        crate::sheetlink::attach(app);
                    }
                }
                out.push(if shift { "pasteblock" } else { "pasteclip" });
            }
            _ => {}
        }
    }
    out
}

/// Whether pasted `text` may be spreadsheet cells, so a host fetches the clipboard's HTML.
pub fn looks_like_sheet(text: &str) -> bool {
    text.contains('\t') || text.ends_with('\n')
}
