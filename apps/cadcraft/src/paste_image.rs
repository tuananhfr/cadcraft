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

/// Before the app sees this frame's input: a Ctrl+V with a picture on the clipboard starts
/// IMAGEATTACH with it and is taken out of the input; otherwise the key goes on to PASTECLIP.
/// A text field with the focus keeps the key.
pub fn hook(app: &mut cadcraft_ui_egui::CadApp, ctx: &egui::Context, raw: &mut egui::RawInput) {
    let Some(at) = untexted_paste(raw) else { return };
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    let Some(png) = clipboard_png() else { return };
    raw.events.remove(at);
    app.attach_image_bytes("clipboard.png", png);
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
}
