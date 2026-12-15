//! Ctrl+V with a picture on the system clipboard (a screenshot, an image copied from a browser or
//! an office document) places it with IMAGEATTACH, as AutoCAD pastes one. egui reports only text
//! pastes; with no text on the clipboard our egui-winit passes Ctrl+V on as a key press (see
//! `vendor/egui-winit`), which is the cue to look for an image before PASTECLIP gets the key.

use std::io::Cursor;

/// Largest picture taken from the clipboard, in pixels (a 8K screenshot is about 33 million).
const MAX_PIXELS: usize = 64 * 1024 * 1024;

/// Whether this frame's input has a Ctrl+V (Cmd+V) key press that egui didn't turn into a text paste.
fn untexted_paste(raw: &egui::RawInput) -> Option<usize> {
    if raw.events.iter().any(|e| matches!(e, egui::Event::Paste(_))) {
        return None;
    }
    raw.events.iter().position(|e| {
        matches!(e, egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if modifiers.command && !modifiers.shift && !modifiers.alt)
    })
}

/// The picture on the system clipboard as PNG bytes; `None` when there is none or it can't be read.
fn clipboard_png() -> Option<Vec<u8>> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let img = clipboard.get_image().ok()?;
    if img.width == 0 || img.height == 0 || img.width.checked_mul(img.height)? > MAX_PIXELS {
        return None;
    }
    let (w, h) = (u32::try_from(img.width).ok()?, u32::try_from(img.height).ok()?);
    let rgba = image::RgbaImage::from_raw(w, h, img.bytes.into_owned())?;
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(rgba).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// Where a pasted picture goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PasteTarget {
    /// IMAGEATTACH on the drawing.
    Canvas,
    /// The assistant panel's next message.
    Panel,
    /// Another text field has the keys and keeps the key press.
    Ignore,
}

fn paste_target(wants_keyboard: bool, panel_focused: bool) -> PasteTarget {
    match (wants_keyboard, panel_focused) {
        (true, true) => PasteTarget::Panel,
        (true, false) => PasteTarget::Ignore,
        (false, _) => PasteTarget::Canvas,
    }
}

/// Before the app sees this frame's input: a Ctrl+V with a picture on the clipboard starts
/// IMAGEATTACH with it, or adds it to the assistant's next message when the panel's input has the
/// keys, and is taken out of the input; otherwise the key goes on to PASTECLIP.
pub fn hook(app: &mut cadcraft_ui_egui::CadApp, ctx: &egui::Context, raw: &mut egui::RawInput) {
    offer_sheet_html(ctx, raw);
    let Some(at) = untexted_paste(raw) else { return };
    let target = paste_target(ctx.egui_wants_keyboard_input(), cadcraft_ui_egui::assistant::panel::input_focused(app));
    if target == PasteTarget::Ignore {
        return;
    }
    let Some(png) = clipboard_png() else { return };
    raw.events.remove(at);
    match target {
        PasteTarget::Panel => cadcraft_ui_egui::assistant::panel::paste_image(app, png),
        _ => app.attach_image_bytes("clipboard.png", png),
    }
}

/// A text paste of spreadsheet cells: Excel's HTML on the clipboard tells their merged cells and
/// column widths, which the tab-separated text egui hands over doesn't.
fn offer_sheet_html(ctx: &egui::Context, raw: &egui::RawInput) {
    let Some(text) = raw.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t) } else { None }) else { return };
    if ctx.egui_wants_keyboard_input() || !cadcraft_ui_egui::clipboard::looks_like_sheet(text) {
        return;
    }
    if let Some(html) = clipboard_html() {
        cadcraft_ui_egui::clipboard::offer_html(ctx, html);
    }
}

/// The clipboard's HTML document. On Windows the whole "HTML Format" entry is read: arboard (and
/// clipboard-win's `get_html`) cut it to the copied fragment, which drops the `<style>` sheet with
/// Excel's cell classes, so every pasted cell lost its fill, font and borders.
#[cfg(target_os = "windows")]
fn clipboard_html() -> Option<String> {
    let full = (|| {
        let _open = clipboard_win::Clipboard::new_attempts(10).ok()?;
        let format = clipboard_win::register_format("HTML Format")?;
        let mut raw = Vec::new();
        clipboard_win::raw::get_vec(format.get(), &mut raw).ok()?;
        // Excel's "Link" entry says where the copied cells are on their sheet, so the formulas
        // of the HTML can be moved into the pasted table.
        let mut link = Vec::new();
        let link = clipboard_win::register_format("Link")
            .filter(|f| clipboard_win::raw::get_vec(f.get(), &mut link).is_ok() && link.len() < 4096)
            .map(|_| link.as_slice());
        cadcraft_engine::cmd::clipboard::rich::cf_html_with_source(&raw, link)
    })();
    full.or_else(|| arboard::Clipboard::new().ok().and_then(|mut c| c.get().html().ok()))
}

#[cfg(not(target_os = "windows"))]
fn clipboard_html() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get().html().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: egui::Key, command: bool) -> egui::Event {
        let modifiers = egui::Modifiers { ctrl: command, command, ..Default::default() };
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn only_a_ctrl_v_without_a_text_paste_is_an_image_paste() {
        let mut raw = egui::RawInput::default();
        assert_eq!(untexted_paste(&raw), None);
        raw.events = vec![key(egui::Key::A, false), key(egui::Key::V, true)];
        assert_eq!(untexted_paste(&raw), Some(1));
        raw.events = vec![key(egui::Key::V, false)];
        assert_eq!(untexted_paste(&raw), None);
        raw.events = vec![key(egui::Key::V, true), egui::Event::Paste("LINE".into())];
        assert_eq!(untexted_paste(&raw), None);
    }

    #[test]
    fn paste_target_routes_the_key() {
        assert_eq!(paste_target(true, true), PasteTarget::Panel);
        assert_eq!(paste_target(true, false), PasteTarget::Ignore);
        assert_eq!(paste_target(false, true), PasteTarget::Canvas);
        assert_eq!(paste_target(false, false), PasteTarget::Canvas);
    }
}
