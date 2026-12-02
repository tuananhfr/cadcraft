//! A chat picture in its own window: wheel zoom about the cursor, drag to pan, "Vừa khung",
//! "Lưu ảnh…" and "Đặt làm ảnh nền".

use crate::popup::Centered as _;
use egui::{Color32, Pos2, Rect, Sense, Vec2, vec2};

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;
/// Wheel points per e-fold of zoom.
const WHEEL_SCALE: f32 = 200.0;
const MIN_AREA: Vec2 = vec2(160.0, 120.0);

/// Where the picture sits in the view: a picture pixel `p` shows at `offset + p * zoom` from the
/// view's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ViewerView {
    pub zoom: f32,
    pub offset: Vec2,
}

/// Zooms by `factor`, keeping the picture point under `cursor` (from the view's top left) in place.
pub(super) fn zoom_about(view: ViewerView, cursor: Vec2, factor: f32) -> ViewerView {
    let zoom = (view.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    let point = (cursor - view.offset) / view.zoom;
    ViewerView { zoom, offset: cursor - point * zoom }
}

/// The zoom that shows the whole `picture` in `area`, centred.
pub(super) fn fit(picture: Vec2, area: Vec2) -> ViewerView {
    let zoom = if picture.x > 0.0 && picture.y > 0.0 { (area.x / picture.x).min(area.y / picture.y) } else { 1.0 };
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    ViewerView { zoom, offset: (area - picture * zoom) / 2.0 }
}

/// The picture the window shows.
pub(super) struct Viewer {
    /// pi-core's file id.
    pub id: String,
    pub name: String,
    pub mime: String,
    /// `None` until the first frame fits the picture.
    pub view: Option<ViewerView>,
}

pub(super) enum ViewerAction {
    Save,
    Underlay,
    Close,
}

/// UNDERLAY reads PNG and JPEG only.
fn underlay_ready(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg")
}

/// The window; `texture` is `None` while the bytes are fetched again.
pub(super) fn show(ctx: &egui::Context, viewer: &mut Viewer, texture: Option<&egui::TextureHandle>) -> Option<ViewerAction> {
    let mut action = None;
    let mut open = true;
    egui::Window::new(viewer.name.as_str())
        .id(egui::Id::new("assistant-viewer"))
        .open(&mut open)
        .default_size(vec2(640.0, 480.0))
        .resizable(true)
        .collapsible(false)
        .centered(ctx)
        .show(ctx, |ui| {
            let mut refit = false;
            ui.horizontal_wrapped(|ui| {
                refit = ui.button(crate::tl!("Vừa khung")).clicked();
                if ui.button(crate::tl!("Lưu ảnh…")).clicked() {
                    action = Some(ViewerAction::Save);
                }
                if underlay_ready(&viewer.mime) && ui.button(crate::tl!("Đặt làm ảnh nền")).clicked() {
                    action = Some(ViewerAction::Underlay);
                }
            });
            let Some(texture) = texture else {
                ui.label(crate::tl!("Đang tải ảnh…"));
                return;
            };
            let (rect, response) = ui.allocate_exact_size(ui.available_size().max(MIN_AREA), Sense::click_and_drag());
            let picture = texture.size_vec2();
            let mut view = match viewer.view {
                Some(view) if !refit => view,
                _ => fit(picture, rect.size()),
            };
            if response.dragged() {
                view.offset += response.drag_delta();
            }
            if let Some(cursor) = response.hover_pos() {
                let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                let factor = pinch * (scroll / WHEEL_SCALE).exp();
                if factor != 1.0 {
                    view = zoom_about(view, cursor - rect.min, factor);
                }
            }
            viewer.view = Some(view);
            let shown = Rect::from_min_size(rect.min + view.offset, picture * view.zoom);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            ui.painter().with_clip_rect(rect).image(texture.id(), shown, uv, Color32::WHITE);
        });
    if !open {
        action = Some(ViewerAction::Close);
    }
    action
}

#[cfg(test)]
mod tests {
    use egui::{Vec2, vec2};

    use super::*;

    /// The picture point (in pixels) shown under `cursor`.
    fn picture_point(view: ViewerView, cursor: Vec2) -> Vec2 {
        (cursor - view.offset) / view.zoom
    }

    #[test]
    fn zoom_about_keeps_the_point_under_the_cursor() {
        let view = ViewerView { zoom: 1.0, offset: Vec2::ZERO };
        let cursor = vec2(100.0, 50.0);
        let zoomed = zoom_about(view, cursor, 2.0);
        assert_eq!(zoomed.zoom, 2.0);
        assert!((picture_point(view, cursor) - picture_point(zoomed, cursor)).length() < 1e-3);
    }

    #[test]
    fn zoom_is_clamped() {
        let view = ViewerView { zoom: 1.0, offset: Vec2::ZERO };
        assert_eq!(zoom_about(view, Vec2::ZERO, 100.0).zoom, 8.0);
        assert_eq!(zoom_about(view, Vec2::ZERO, 0.0001).zoom, 0.1);
    }

    #[test]
    fn fit_shows_the_whole_picture_centred() {
        let view = fit(vec2(2000.0, 1000.0), vec2(400.0, 400.0));
        assert_eq!(view.zoom, 0.2);
        assert_eq!(view.offset, vec2(0.0, 100.0));
    }
}
