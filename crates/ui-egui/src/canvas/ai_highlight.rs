//! What pi-core agent turns created, changed or erased ([`CadApp::ai_turns`]), drawn over the tab
//! they were drawn in (erased objects dashed), and the tab and view the assistant panel's "Xem"
//! and its rows go to.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use cadcraft_doc::{Drawing, Entity, Handle, Space, entity_bounds};
use cadcraft_engine::View;
use cadcraft_geom::Bounds2;
use cadcraft_render::DisplayList;
use egui::Rect;
use serde_json::json;

use super::{Look, Xf, draw_highlight};
use crate::theme::Tokens;
use crate::{AiTurn, CadApp};

/// Room left around the highlight when "Xem" zooms to it, as a share of its size on each side.
const ZOOM_MARGIN: f64 = 0.1;

/// The bounds and display lists of the highlighted entities, rebuilt when the tab, its revision,
/// what is highlighted or the zoom band changes: measuring thousands of texts and dimensions on
/// every repaint, mouse moves included, would slow the canvas.
#[derive(Clone, Default)]
struct Cache {
    key: (u64, u64, u64, i64),
    bounds: Bounds2,
    list: Option<Arc<DisplayList>>,
    erased: Option<Arc<DisplayList>>,
}

fn id() -> egui::Id {
    egui::Id::new("cadcraft-ai-highlight")
}

/// What a turn shows: the handles it added or changed, and the objects it erased as they were.
fn drawn(turn: &AiTurn) -> (Vec<Handle>, Vec<Arc<Entity>>) {
    let summary = turn.ledger.summary();
    let erased = summary.erased.iter().filter_map(|h| turn.ledger.before().get(h).cloned()).collect();
    (summary.added.into_iter().chain(summary.changed).collect(), erased)
}

/// The tab an agent's group is open in, while one is.
pub(crate) fn group_tab_title(app: &CadApp) -> Option<&str> {
    app.session.docs.iter().find(|doc| doc.ai_group.is_some()).map(|doc| doc.title.as_str())
}

/// Draw the highlight of every turn with "Tô sáng" on when the tab in view is the one it belongs to.
pub(crate) fn paint(app: &CadApp, ctx: &egui::Context, painter: &egui::Painter, xf: &Xf, rect: Rect) {
    let Ok(st) = app.session.state() else { return };
    if !in_model(st) {
        return;
    }
    let (mut handles, mut erased) = (Vec::new(), Vec::new());
    // A draft that waits on the person has its own marks (`ai_draft_marks`).
    let waiting = |turn: &AiTurn| turn.draft_pending() && turn.status != crate::AiTurnStatus::Open;
    for turn in app.ai_turns.iter().filter(|turn| turn.uid == st.uid && turn.highlight && !waiting(turn)) {
        let (more, gone) = drawn(turn);
        handles.extend(more);
        erased.extend(gone);
    }
    if handles.is_empty() && erased.is_empty() {
        return;
    }
    let mut shown = DefaultHasher::new();
    handles.hash(&mut shown);
    erased.iter().for_each(|e| e.handle.hash(&mut shown));
    let band = xf.scale.max(1e-300).log2().round() as i64;
    let key = (st.uid, st.revision, shown.finish(), band);
    let mut cache: Cache = ctx.data_mut(|d| d.get_temp(id())).unwrap_or_default();
    if cache.key != key || cache.list.is_none() {
        // A handle the user deleted since the turn is simply not there.
        let bounds = bounds_of(&st.doc, &handles).union(&erased_bounds(&st.doc, &erased));
        let opts = cadcraft_render::Options { tolerance: 0.5 / xf.scale.max(1e-12), ..Default::default() };
        let entities = handles.iter().filter_map(|h| st.doc.entity(*h)).map(|e| e.as_ref());
        let list = Arc::new(cadcraft_render::build_entities(&st.doc, entities, &opts));
        let gone = Arc::new(cadcraft_render::build_entities(&st.doc, erased.iter().map(|e| e.as_ref()), &opts));
        cache = Cache { key, bounds, list: Some(list), erased: Some(gone) };
        ctx.data_mut(|d| d.insert_temp(id(), cache.clone()));
    }
    let bounds = cache.bounds;
    if bounds.is_empty() || !Rect::from_two_pos(xf.to_screen(bounds.min), xf.to_screen(bounds.max)).expand(4.0).intersects(rect) {
        return;
    }
    let color = Tokens::get().ai_highlight;
    for (list, dashed) in [(&cache.list, false), (&cache.erased, true)] {
        if let Some(list) = list {
            let all: Vec<usize> = (0..list.prims.len()).collect();
            draw_highlight(painter, xf, list, &all, color, Look { width: 2.0, dashed });
        }
    }
}

/// Model space in view, with no viewport active: where the highlight and the batch are.
pub(super) fn in_model(st: &cadcraft_engine::DocState) -> bool {
    st.space == Space::Model && st.mspace.is_none()
}

pub(super) fn bounds_of(doc: &Drawing, handles: &[Handle]) -> Bounds2 {
    handles.iter().filter_map(|h| doc.entity(*h)).fold(Bounds2::EMPTY, |all, e| all.union(&entity_bounds(doc, e, 0)))
}

fn erased_bounds(doc: &Drawing, erased: &[Arc<Entity>]) -> Bounds2 {
    erased.iter().fold(Bounds2::EMPTY, |all, e| all.union(&entity_bounds(doc, e, 0)))
}

/// "Xem": make the tab of turn `index` the active one and zoom to what the turn drew and marked
/// there, or to the objects `only` of it. The app never does this by itself; only the user's click
/// does.
pub(crate) fn view_turn(app: &mut CadApp, index: usize, only: Option<&[Handle]>) -> Result<(), String> {
    let Some(turn) = app.ai_turns.get(index) else { return Ok(()) };
    let (mut handles, mut erased) = drawn(turn);
    let marks = if only.is_some() { Vec::new() } else { turn.marks.clone() };
    if let Some(only) = only {
        handles.retain(|h| only.contains(h));
        erased.retain(|e| only.contains(&e.handle));
    }
    view_on_tab(app, turn.uid, |doc| {
        let marked = marks.iter().fold(Bounds2::EMPTY, |all, mark| all.union(&super::ai_marks::mark_bounds(doc, mark)));
        bounds_of(doc, &handles).union(&erased_bounds(doc, &erased)).union(&marked)
    })
}

/// Make tab `uid` the active one and zoom to what `bounds` finds in its drawing.
pub(crate) fn view_on_tab(app: &mut CadApp, uid: u64, bounds: impl FnOnce(&Drawing) -> Bounds2) -> Result<(), String> {
    let Some(at) = app.session.docs.iter().position(|doc| doc.uid == uid) else { return Ok(()) };
    if app.session.active != at {
        app.run("document.switch", json!({ "index": at }))?;
    }
    let bounds = app.session.docs.get(at).map(|doc| bounds(&doc.doc));
    if let Some(bounds) = bounds.filter(|b| !b.is_empty() && b.min.is_finite() && b.max.is_finite()) {
        zoom_to(app, &bounds);
    }
    Ok(())
}

fn zoom_to(app: &mut CadApp, batch: &Bounds2) {
    let (width, height) = app.session.viewport_px;
    let Ok(tab) = app.session.state_mut() else { return };
    // The highlight is in model space; a sheet in view keeps the view the user gave it.
    if !in_model(tab) {
        return;
    }
    let aspect = tab.zoom_aspect(width / height.max(1.0)).max(1e-6);
    let grow = 1.0 + 2.0 * ZOOM_MARGIN;
    // A single point has no size to fit: keep the zoom and centre on it.
    let fitted = (batch.height() * grow).max(batch.width() * grow / aspect);
    let height = if fitted > 1e-9 { fitted } else { tab.zoom_frame().height };
    tab.set_zoom_frame(View { center: batch.center(), height });
}
