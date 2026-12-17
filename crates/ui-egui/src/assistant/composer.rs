//! The message box under the chat. It grows with what is typed from two lines up to eight (or 40 % of the panel, whichever is
//! less), then scrolls inside, following the cursor; the grip on its top edge sets a height of the user's (two lines up to
//! 60 % of the panel) until it is double-clicked.
//!
//! Its height is decided before the input is laid out, from the text's height the last time it was (the box never takes
//! "what is left", which is last frame's room); the input's panel is given exactly the height it measured last time, changed
//! by as much as the box changed. When the text or the input turns out another height, the frame is drawn again at once, so
//! the chat above shrinks to match and nothing of the input (Gửi, Đính kèm…) is ever cut off at the bottom.

use egui::{
    Context, CursorIcon, Frame, Margin, Response, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, TextStyle, Ui, WidgetInfo, WidgetType, vec2,
};

/// Lines the box shows when empty, and the fewest it is dragged to.
const MIN_ROWS: f32 = 2.0;
/// Lines it grows to by itself before it scrolls inside.
const GROW_ROWS: f32 = 8.0;
/// The most of the panel's height the box grows to by itself, and the most it is dragged to.
const GROW_SHARE: f32 = 0.4;
const SET_SHARE: f32 = 0.6;
/// The grip's height on the box's top edge.
const GRIP_HEIGHT: f32 = 8.0;
/// Room around the text inside the box.
const TEXT_MARGIN: Margin = Margin::symmetric(4, 2);

/// The box's height between frames.
#[derive(Default)]
pub(crate) struct Composer {
    /// The height the user dragged the box to (in points); `None` grows with the text.
    pub(crate) set_height: Option<f32>,
    /// The panel's height this pass: the limits are shares of it.
    panel_height: f32,
    /// The text's height (with its margin) when last laid out.
    content: f32,
    /// The box's height this pass.
    pub(crate) shown: f32,
    /// The input area's height when last laid out (with the panel's margin), and the box's height then.
    area: Option<(f32, f32)>,
    /// Where this pass's input begins and its last row ends.
    top: f32,
    bottom: f32,
    /// The cursor's top and bottom in the text when last drawn, and where the box scrolls next to keep it in view.
    cursor: Option<(f32, f32)>,
    scroll_to: Option<f32>,
}

impl Composer {
    /// Before the panel is laid out: the height the limits are shares of, and the box's height this pass.
    pub(crate) fn begin(&mut self, ui: &Ui) {
        self.panel_height = ui.available_rect_before_wrap().height();
        self.shown = self.height(ui);
    }

    /// The height the input's panel is given: the last one measured, changed by as much as the box changed; `None` before
    /// the input was ever laid out.
    pub(crate) fn area(&self) -> Option<f32> {
        self.area.map(|(area, box_then)| area + self.shown - box_then)
    }

    /// (fewest, grown by itself, most dragged) heights of the box, in points.
    fn limits(&self, ui: &Ui) -> (f32, f32, f32) {
        let row = ui.text_style_height(&TextStyle::Body);
        let margin = TEXT_MARGIN.sum().y;
        let least = MIN_ROWS * row + margin;
        let grown = (GROW_ROWS * row + margin).min(GROW_SHARE * self.panel_height).max(least);
        let most = (SET_SHARE * self.panel_height).max(least);
        (least, grown, most)
    }

    /// The box's height: the user's, else the text's, within the limits.
    fn height(&self, ui: &Ui) -> f32 {
        let (least, grown, most) = self.limits(ui);
        match self.set_height {
            Some(height) => height.clamp(least, most),
            None => self.content.clamp(least, grown),
        }
    }

    /// The thin bar on the box's top edge, first in the input: dragged, it sets the box's height; double-clicked, the box
    /// fits the text again.
    pub(crate) fn grip(&mut self, ui: &mut Ui) {
        self.top = ui.cursor().top();
        let (least, _, most) = self.limits(ui);
        let tip = crate::tl!("Kéo để đổi chiều cao ô nhập · nhấp đúp để tự giãn");
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), GRIP_HEIGHT), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, tip));
        let response = response.on_hover_cursor(CursorIcon::ResizeVertical).on_hover_text(tip);
        if response.double_clicked() {
            self.set_height = None;
        } else if response.dragged() {
            let dy = response.drag_delta().y;
            if dy != 0.0 {
                // Up makes the box taller.
                let from = self.set_height.unwrap_or(self.shown);
                self.set_height = Some((from - dy).clamp(least, most));
            }
        }
        let t = crate::theme::Tokens::get();
        let active = response.hovered() || response.dragged();
        let color = if active { t.accent } else { t.border };
        let half = 14.0_f32.min(rect.width() / 2.0);
        ui.painter()
            .line_segment([rect.center() - vec2(half, 0.0), rect.center() + vec2(half, 0.0)], Stroke::new(if active { 3.0 } else { 2.0 }, color));
    }

    /// The box with `editor` in it (given no frame: the box draws one around what shows), [`Self::shown`] tall, scrolling
    /// inside when the text is taller, to the cursor whenever the text or the cursor changes; its response.
    pub(crate) fn editor(&mut self, ui: &mut Ui, editor: TextEdit<'_>) -> Response {
        let height = self.shown;
        // A height the user set is the text's too, so a click anywhere in the box lands in it.
        let least = if self.set_height.is_some() { height } else { 0.0 };
        let background = ui.painter().add(Shape::Noop);
        let mut area = ScrollArea::vertical().id_salt("assistant-input-box").auto_shrink([false, false]);
        if let Some(offset) = self.scroll_to.take() {
            area = area.vertical_scroll_offset(offset);
        }
        let output = ui
            .allocate_ui(vec2(ui.available_width(), height), |ui| {
                area.show(ui, |ui| {
                    let top = ui.min_rect().top();
                    let shown = editor.frame(Frame::NONE.inner_margin(TEXT_MARGIN)).min_size(vec2(0.0, least)).show(ui);
                    let cursor = shown.cursor_range.filter(|_| shown.response.response.has_focus()).map(|range| {
                        let at = shown.galley.pos_from_cursor(range.primary).translate(shown.galley_pos.to_vec2());
                        (at.top() - top, at.bottom() - top)
                    });
                    (shown.response.response, cursor)
                })
            })
            .inner;
        let (response, cursor) = output.inner;
        self.content = output.content_size.y;
        let next = self.height(ui);
        let mut again = (next - height).abs() > 0.5 || response.changed();
        if let Some((top, bottom)) = cursor
            && (response.changed() || self.cursor != cursor)
        {
            // Typed, or the cursor moved: the box scrolls just enough to show the cursor's line.
            let offset = output.state.offset.y;
            let margin = f32::from(TEXT_MARGIN.top);
            let wanted = if bottom + margin > offset + next {
                bottom + margin - next
            } else if top - margin < offset {
                top - margin
            } else {
                offset
            }
            .max(0.0);
            if (wanted - offset).abs() > 0.5 {
                self.scroll_to = Some(wanted);
                again = true;
            }
        }
        self.cursor = cursor;
        if again {
            // The text, the grip or the cursor changed the box: drawn again at once (or next frame, past egui's passes).
            ui.ctx().request_discard("the assistant's message box changed");
            ui.ctx().request_repaint();
        }
        let rect = output.inner_rect;
        let visuals = ui.style().interact(&response);
        let stroke = if response.has_focus() { ui.visuals().selection.stroke } else { visuals.bg_stroke };
        ui.painter().set(background, Shape::rect_filled(rect, visuals.corner_radius, ui.visuals().text_edit_bg_color()));
        ui.painter().rect_stroke(rect, visuals.corner_radius, stroke, StrokeKind::Inside);
        response
    }

    /// Where the input's last row ends.
    pub(crate) fn ended(&mut self, bottom: f32) {
        self.bottom = bottom;
    }

    /// After the input's panel: its height measured (with the panel's `margin`, top and bottom); when that is not what the
    /// panel was given, the frame is drawn again at once with it.
    pub(crate) fn finish(&mut self, ctx: &Context, margin: f32) {
        let area = (self.bottom - self.top).max(0.0) + margin;
        let given = self.area();
        self.area = Some((area, self.shown));
        if given.is_none_or(|given| (given - area).abs() > 0.5) {
            ctx.request_discard("the assistant's input changed height");
            ctx.request_repaint();
        }
    }

    /// No input this pass (the chat is read-only): its panel fits what it shows, and the next input is measured afresh.
    pub(crate) fn idle(&mut self) {
        self.area = None;
    }
}
