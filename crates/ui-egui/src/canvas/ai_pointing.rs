//! The points and regions the user points the AI at ([`crate::assistant::pointing`]), drawn over
//! the tab they were picked on as numbered pins and dashed boxes.

use cadcraft_doc::Space;
use cadcraft_engine::AiPick;
use egui::{Align2, FontId, Rect, Shape, Stroke, vec2};

use super::Xf;
use crate::CadApp;
use crate::theme::Tokens;

const PIN_RADIUS: f32 = 5.0;
/// Room for a pin's label when deciding whether it is in view.
const LABEL_ROOM: f32 = 40.0;

pub(crate) fn paint(app: &CadApp, painter: &egui::Painter, xf: &Xf, rect: Rect) {
    let pointing = &app.assistant.pointing;
    if pointing.items.is_empty() {
        return;
    }
    let Ok(st) = app.session.state() else { return };
    if st.space != Space::Model || st.mspace.is_some() || pointing.tab() != Some(st.uid) {
        return;
    }
    let t = Tokens::get();
    let stroke = Stroke::new(1.5, t.ai_pointing);
    let font = FontId::proportional(12.0);
    for (i, item) in pointing.items.iter().enumerate() {
        let n = pointing.number(i);
        match item {
            AiPick::Point(q) => {
                let at = xf.to_screen(*q);
                if !rect.expand(LABEL_ROOM).contains(at) {
                    continue;
                }
                painter.circle(at, PIN_RADIUS, t.ai_pointing, Stroke::new(1.0, t.canvas));
                painter.text(at + vec2(PIN_RADIUS + 2.0, -PIN_RADIUS), Align2::LEFT_BOTTOM, crate::tf!("P{n}", n = n), font.clone(), t.ai_pointing);
            }
            AiPick::Region(a, b) => {
                let r = Rect::from_two_pos(xf.to_screen(*a), xf.to_screen(*b));
                if !r.expand(LABEL_ROOM).intersects(rect) {
                    continue;
                }
                let outline = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                painter.extend(Shape::dashed_line(&outline, stroke, 6.0, 4.0));
                painter.text(r.left_top() + vec2(2.0, -2.0), Align2::LEFT_BOTTOM, crate::tf!("V{n}", n = n), font.clone(), t.ai_pointing);
            }
        }
    }
}
