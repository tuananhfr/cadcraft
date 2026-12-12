//! While files are dragged over the window, where letting go puts them: the Pi Cad panel's chat
//! (the next message) or the window (drawings open, a PDF is imported as lines). PIH V06 G15.

use crate::CadApp;

/// The words and the area of the window they are for, or `None` while nothing is dragged over it.
pub fn target(app: &CadApp, ctx: &egui::Context) -> Option<(egui::Rect, &'static str)> {
    if ctx.input(|i| i.raw.hovered_files.is_empty()) {
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(rect) = crate::assistant::panel::drop_target(app, ctx) {
        return Some((rect, crate::tl!("Thả vào đây để đính kèm cho trợ lý")));
    }
    #[cfg(target_arch = "wasm32")]
    let _ = app;
    Some((ctx.content_rect(), crate::tl!("Thả để mở bản vẽ hoặc nhập nét PDF")))
}

pub(crate) fn show(app: &CadApp, ctx: &egui::Context) {
    let Some((rect, words)) = target(app, ctx) else { return };
    let t = crate::theme::Tokens::get();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("cc_drop_zone")));
    let zone = rect.shrink(6.0);
    painter.rect(zone, 8.0, t.accent.gamma_multiply(0.12), egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    painter.text(zone.center(), egui::Align2::CENTER_CENTER, words, egui::FontId::proportional(18.0), t.text);
    // Drag-over events stop when the pointer leaves; repainting keeps the zone in step with it.
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use cadcraft_engine::Session;

    fn frame_with(hovered: bool, app: &CadApp) -> Option<(egui::Rect, &'static str)> {
        let ctx = egui::Context::default();
        let mut raw =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        if hovered {
            raw.hovered_files.push(egui::HoveredFile { path: Some("plan.pdf".into()), mime: String::new() });
        }
        let mut found = None;
        let mut output = ctx.run_ui(raw, |ui| found = target(app, ui.ctx()));
        // A frame's font atlas is never uploaded here; dropping it unread trips epaint's check.
        output.textures_delta.clear();
        found
    }

    #[test]
    fn nothing_dragged_shows_no_zone() {
        let app = CadApp::new(Session::new(), Services::default());
        assert!(frame_with(false, &app).is_none());
    }

    #[test]
    fn a_file_dragged_over_the_drawing_says_it_opens() {
        let app = CadApp::new(Session::new(), Services::default());
        let (rect, words) = frame_with(true, &app).unwrap();
        assert_eq!(words, "Thả để mở bản vẽ hoặc nhập nét PDF");
        assert!(rect.width() >= 799.0 && rect.height() >= 599.0, "{rect:?}");
    }
}
