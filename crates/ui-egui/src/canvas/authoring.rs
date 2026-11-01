//! A dynamic block's parameters and actions in the Block Editor (BPARAMETER, BACTION): a linear
//! parameter as a dimension with its name and length, a point or visibility parameter as a marker
//! with its name, their grips, and each action's name (a stretch action with its frame), so what
//! the block does can be seen while it is edited.

use cadcraft_engine::doc::dynblock::{ActionKind, ParameterKind, dynamic_block};
use cadcraft_engine::geom::Vec2;
use egui::{Align2, Color32, Pos2, Stroke, vec2};

use super::Xf;
use crate::CadApp;
use crate::theme::Tokens;

/// Most elements drawn (a block from a file could have very many).
const MAX_ELEMENTS: usize = 200;

/// Paint the authoring elements of the block the Block Editor is editing.
pub(super) fn paint(app: &CadApp, p: &egui::Painter, xf: &Xf) {
    let Ok(st) = app.session.state() else { return };
    let Some(be) = st.block_edit.as_ref().filter(|b| !b.current) else { return };
    let Some(m) = dynamic_block(&st.doc, &be.name) else { return };
    let base = be.base();
    let at = |v: Vec2| xf.to_screen(v - base);
    let t = Tokens::get();
    let param = Color32::from_rgb(64, 160, 255);
    let action = t.warn;
    let font = crate::theme::small();
    let grip = |q: Pos2| p.rect_filled(egui::Rect::from_center_size(q, vec2(7.0, 7.0)), 1.0, param);
    for q in m.parameters.iter().take(MAX_ELEMENTS) {
        let label = q.kind.label().unwrap_or_default();
        match &q.kind {
            ParameterKind::Linear { base: b, end: e, .. } => {
                let (a, z) = (at(b.xy()), at(e.xy()));
                p.line_segment([a, z], Stroke::new(1.2, param));
                let d = z - a;
                let n = if d.length() > 1e-3 { vec2(-d.y, d.x) / d.length() } else { vec2(0.0, -1.0) };
                for end in [a, z] {
                    p.line_segment([end - n * 6.0, end + n * 6.0], Stroke::new(1.2, param));
                    grip(end);
                }
                let len = b.xy().dist(e.xy());
                let text = format!("{label} = {}", trim(len));
                p.text(a + d * 0.5 - n * 4.0, Align2::CENTER_BOTTOM, text, font.clone(), param);
            }
            ParameterKind::Point { at: c, .. } => {
                let c = at(c.xy());
                p.circle_stroke(c, 5.0, Stroke::new(1.2, param));
                grip(c);
                p.text(c + vec2(8.0, -8.0), Align2::LEFT_BOTTOM, label, font.clone(), param);
            }
            ParameterKind::Visibility { at: c, states, .. } => {
                let c = at(c.xy());
                p.rect_stroke(egui::Rect::from_center_size(c, vec2(12.0, 9.0)), 1.0, Stroke::new(1.2, param), egui::StrokeKind::Middle);
                let current = be.vis_state.clone().or_else(|| states.first().map(|s| s.name.clone())).unwrap_or_default();
                p.text(c + vec2(10.0, 0.0), Align2::LEFT_CENTER, format!("{label}: {current}"), font.clone(), param);
            }
            _ => {}
        }
    }
    for a in m.actions.iter().take(MAX_ELEMENTS) {
        if let ActionKind::Stretch { frame, .. } = &a.kind
            && frame.len() >= 2
        {
            let pts: Vec<Pos2> = if frame.len() == 2 {
                let (lo, hi) = (frame[0], frame[1]);
                [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)].into_iter().map(at).collect()
            } else {
                frame.iter().copied().map(at).collect()
            };
            for (i, q) in pts.iter().enumerate() {
                let r = pts[(i + 1) % pts.len()];
                p.extend(egui::Shape::dashed_line(&[*q, r], Stroke::new(1.0, action), 6.0, 4.0));
            }
        }
        let c = at(a.at.xy());
        p.text(c, Align2::CENTER_CENTER, a.name.clone(), font.clone(), action);
    }
}

/// A length without trailing zeros.
fn trim(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
