//! The places pi-core's AI marked for the user ([`crate::AiMark`]), drawn over the tab of their
//! turn or independent check as numbered pins, boxes and outlined objects with their labels (a
//! check's in the warning colour), and the view a mark row of the assistant panel goes to.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::Bounds2;
use cadcraft_render::DisplayList;
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, vec2};

use super::ai_highlight::{bounds_of, in_model, view_on_tab};
use super::{Look, Xf, draw_highlight};
use crate::theme::Tokens;
use crate::{AiMark, AiMarkShape, CadApp};

const BADGE_RADIUS: f32 = 8.0;
/// Room for a mark's label when deciding whether it is in view.
const LABEL_ROOM: f32 = 240.0;

/// The outlines of the marked objects and each `handles` mark's bounds, rebuilt when the tab, its
/// revision, the marked handles or the zoom band change, as the highlight's are.
#[derive(Clone, Default)]
struct Cache {
    key: (u64, u64, u64, i64),
    bounds: Vec<Bounds2>,
    list: Option<Arc<DisplayList>>,
}

fn id() -> egui::Id {
    egui::Id::new("cadcraft-ai-marks")
}

fn check_id() -> egui::Id {
    egui::Id::new("cadcraft-ai-check-marks")
}

/// Where `mark` is in `doc`; empty for objects no longer there.
pub(crate) fn mark_bounds(doc: &Drawing, mark: &AiMark) -> Bounds2 {
    match &mark.shape {
        AiMarkShape::At(p) => Bounds2::new(*p, *p),
        AiMarkShape::Window(a, b) => Bounds2::new(*a, *b),
        AiMarkShape::Handles(handles) => bounds_of(doc, handles),
    }
}

/// A mark row: make the tab of turn `index` the active one and zoom to its mark `mark`.
pub(crate) fn view_mark(app: &mut CadApp, index: usize, mark: usize) -> Result<(), String> {
    let Some(turn) = app.ai_turns.get(index) else { return Ok(()) };
    let Some(mark) = turn.marks.get(mark).cloned() else { return Ok(()) };
    view_on_tab(app, turn.uid, |doc| mark_bounds(doc, &mark))
}

/// A mark row of a check card: make tab `uid` the active one and zoom to mark `index` of its check.
pub(crate) fn view_check_mark(app: &mut CadApp, uid: u64, index: usize) -> Result<(), String> {
    let Some(mark) = app.ai_checks.get(&uid).and_then(|held| held.marks.get(index)).cloned() else { return Ok(()) };
    view_on_tab(app, uid, |doc| mark_bounds(doc, &mark))
}

/// The marks drawn on tab `uid`, numbered as their cards list them: its turns' marks, then its
/// latest check's.
pub(crate) fn marks_on(app: &CadApp, uid: u64) -> (Vec<(usize, &AiMark)>, Vec<(usize, &AiMark)>) {
    let turns =
        app.ai_turns.iter().filter(|turn| turn.uid == uid).flat_map(|turn| turn.marks.iter().enumerate().map(|(i, mark)| (i + 1, mark))).collect();
    let check = app.ai_checks.get(&uid).into_iter().flat_map(|held| held.marks.iter().enumerate().map(|(i, mark)| (i + 1, mark))).collect();
    (turns, check)
}

pub(crate) fn paint(app: &CadApp, ctx: &egui::Context, painter: &egui::Painter, xf: &Xf, rect: Rect) {
    let Ok(st) = app.session.state() else { return };
    if !in_model(st) {
        return;
    }
    let (turns, check) = marks_on(app, st.uid);
    let t = Tokens::get();
    paint_set(ctx, painter, xf, rect, st, &turns, t.ai_highlight, id());
    paint_set(ctx, painter, xf, rect, st, &check, t.warn, check_id());
}

/// One set of marks in `color`, its outlines cached under `cache_id`.
#[expect(clippy::too_many_arguments, reason = "one paint pass's context, as `paint` takes it, plus the set and its look")]
fn paint_set(
    ctx: &egui::Context,
    painter: &egui::Painter,
    xf: &Xf,
    rect: Rect,
    st: &cadcraft_engine::DocState,
    marks: &[(usize, &AiMark)],
    color: Color32,
    cache_id: egui::Id,
) {
    if marks.is_empty() {
        return;
    }
    let marked: Vec<&[Handle]> = marks
        .iter()
        .filter_map(|(_, mark)| match &mark.shape {
            AiMarkShape::Handles(handles) => Some(handles.as_slice()),
            _ => None,
        })
        .collect();
    let mut shown = DefaultHasher::new();
    marked.hash(&mut shown);
    let band = xf.scale.max(1e-300).log2().round() as i64;
    let key = (st.uid, st.revision, shown.finish(), band);
    let mut cache: Cache = ctx.data_mut(|d| d.get_temp(cache_id)).unwrap_or_default();
    if cache.key != key || cache.list.is_none() {
        let opts = cadcraft_render::Options { tolerance: 0.5 / xf.scale.max(1e-12), ..Default::default() };
        // A handle the user deleted since the mark is simply not there.
        let entities = marked.iter().flat_map(|handles| handles.iter()).filter_map(|h| st.doc.model.get(*h)).map(|e| e.as_ref());
        let list = Arc::new(cadcraft_render::build_entities(&st.doc, entities, &opts));
        let bounds = marked.iter().map(|handles| bounds_of(&st.doc, handles)).collect();
        cache = Cache { key, bounds, list: Some(list) };
        ctx.data_mut(|d| d.insert_temp(cache_id, cache.clone()));
    }
    let t = Tokens::get();
    if let Some(list) = &cache.list {
        let all: Vec<usize> = (0..list.prims.len()).collect();
        draw_highlight(painter, xf, list, &all, color, Look { width: 3.0, dashed: false });
    }
    let mut object_bounds = cache.bounds.iter();
    for &(n, mark) in marks {
        let at = match &mark.shape {
            AiMarkShape::At(p) => xf.to_screen(*p),
            AiMarkShape::Window(a, b) => {
                let r = Rect::from_two_pos(xf.to_screen(*a), xf.to_screen(*b));
                if !r.expand(LABEL_ROOM).intersects(rect) {
                    continue;
                }
                painter.rect_stroke(r, 0.0, Stroke::new(2.0, color), StrokeKind::Middle);
                r.left_top()
            }
            AiMarkShape::Handles(_) => {
                let Some(b) = object_bounds.next().filter(|b| !b.is_empty()) else { continue };
                Rect::from_two_pos(xf.to_screen(b.min), xf.to_screen(b.max)).left_top()
            }
        };
        if rect.expand(LABEL_ROOM).contains(at) {
            badge(painter, at, n, &mark.label, color, t.canvas);
        }
    }
}

/// The mark's number in a disc at `at`, and its label beside it on a backing that keeps it legible
/// over the drawing.
fn badge(painter: &egui::Painter, at: Pos2, n: usize, label: &str, color: Color32, canvas: Color32) {
    painter.circle_filled(at, BADGE_RADIUS, color);
    painter.text(at, Align2::CENTER_CENTER, n.to_string(), FontId::proportional(11.0), canvas);
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), color);
    let corner = at + vec2(BADGE_RADIUS + 4.0, -galley.size().y / 2.0);
    let backing = Rect::from_min_size(corner, galley.size()).expand(2.0);
    painter.rect_filled(backing, 2.0, canvas.gamma_multiply(0.85));
    painter.galley(corner, galley, color);
}

#[cfg(test)]
mod tests {
    use cadcraft_engine::Session;
    use cadcraft_geom::Vec2;
    use serde_json::json;

    use super::*;
    use crate::Services;

    #[test]
    fn mark_bounds_follow_the_shape_and_skip_missing_objects() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        app.session.new_drawing(true);
        app.session.execute("circle", &json!({"center": [10.0, 20.0], "radius": 5.0})).unwrap();
        let doc = app.session.state().unwrap().doc.clone();
        let circle = doc.model.iter().next().unwrap().handle;
        let mark = |shape| AiMark { label: "A".into(), shape };
        let pin = mark_bounds(&doc, &mark(AiMarkShape::At(Vec2::new(1.0, 2.0))));
        assert_eq!((pin.min, pin.max), (Vec2::new(1.0, 2.0), Vec2::new(1.0, 2.0)));
        let window = mark_bounds(&doc, &mark(AiMarkShape::Window(Vec2::new(5.0, 0.0), Vec2::new(0.0, 5.0))));
        assert_eq!((window.min, window.max), (Vec2::new(0.0, 0.0), Vec2::new(5.0, 5.0)));
        let objects = mark_bounds(&doc, &mark(AiMarkShape::Handles(vec![circle, Handle(0xFFFF)])));
        assert!((objects.center().x - 10.0).abs() < 1e-9 && (objects.center().y - 20.0).abs() < 1e-9, "{objects:?}");
        assert!(mark_bounds(&doc, &mark(AiMarkShape::Handles(vec![Handle(0xFFFF)]))).is_empty());
    }

    #[test]
    fn marks_of_another_tab_are_not_painted_here() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        app.session.new_drawing(true);
        let first = app.session.state().unwrap().uid;
        app.session.new_drawing(true);
        let second = app.session.state().unwrap().uid;
        let mark = AiMark { label: "Cửa D1".into(), shape: AiMarkShape::At(Vec2::new(1.0, 2.0)) };
        app.ai_checks.insert(first, crate::AiCheckMarks { check: "k1".into(), marks: vec![mark.clone(), mark.clone()] });
        app.ai_turn_mut(first, "s1").marks.push(mark);
        let (turns, check) = marks_on(&app, second);
        assert!(turns.is_empty() && check.is_empty(), "tab {second} shows none of tab {first}'s marks");
        let (turns, check) = marks_on(&app, first);
        assert_eq!(turns.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1]);
        assert_eq!(check.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1, 2], "the check's marks are numbered on their own");
    }
}
