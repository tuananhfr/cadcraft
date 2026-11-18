//! What a pi-core agent's turn created or changed ([`CadApp::ai_highlight`]), drawn over the tab it
//! was drawn in, and the tab and view the assistant panel's "Xem" goes to.

use std::sync::Arc;

use cadcraft_doc::{Handle, Space, entity_bounds};
use cadcraft_engine::View;
use cadcraft_geom::Bounds2;
use cadcraft_render::DisplayList;
use egui::Rect;
use serde_json::json;

use super::{Look, Xf, draw_highlight};
use crate::CadApp;
use crate::theme::Tokens;

/// Room left around the highlight when "Xem" zooms to it, as a share of its size on each side.
const ZOOM_MARGIN: f64 = 0.1;

/// The bounds and display list of the highlighted entities, rebuilt when the tab, its revision or
/// the zoom band changes: measuring thousands of texts and dimensions on every repaint, mouse
/// moves included, would slow the canvas.
#[derive(Clone, Default)]
struct Cache {
    key: (u64, u64, usize, i64),
    bounds: Bounds2,
    list: Option<Arc<DisplayList>>,
}

fn id() -> egui::Id {
    egui::Id::new("cadcraft-ai-highlight")
}

/// The tab an agent is drawing in: the one holding an open AI group, else the last turn's
/// highlighted one. Its position in the session, `DocState::uid` and title.
pub(crate) fn drawing_tab(app: &CadApp) -> Option<(usize, u64, &str)> {
    let docs = &app.session.docs;
    let open = docs.iter().position(|doc| doc.ai_group.is_some());
    let at = open.or_else(|| app.ai_highlight.as_ref().and_then(|h| docs.iter().position(|doc| doc.uid == h.uid)))?;
    docs.get(at).map(|doc| (at, doc.uid, doc.title.as_str()))
}

/// The tab an agent's group is open in, while one is.
pub(crate) fn group_tab_title(app: &CadApp) -> Option<&str> {
    app.session.docs.iter().find(|doc| doc.ai_group.is_some()).map(|doc| doc.title.as_str())
}

/// Draw the highlight over the canvas when the tab in view is the one it belongs to.
pub(crate) fn paint(app: &CadApp, ctx: &egui::Context, painter: &egui::Painter, xf: &Xf, rect: Rect) {
    let Some(highlight) = app.ai_highlight.as_ref() else { return };
    let Ok(st) = app.session.state() else { return };
    if !in_model(st) || st.uid != highlight.uid {
        return;
    }
    let band = xf.scale.max(1e-300).log2().round() as i64;
    let key = (st.uid, st.revision, highlight.handles.len(), band);
    let mut cache: Cache = ctx.data_mut(|d| d.get_temp(id())).unwrap_or_default();
    if cache.key != key || cache.list.is_none() {
        // A handle the user deleted since the turn is simply not there.
        let bounds = bounds_of(&st.doc, &highlight.handles);
        let opts = cadcraft_render::Options { tolerance: 0.5 / xf.scale.max(1e-12), ..Default::default() };
        let entities = highlight.handles.iter().filter_map(|h| st.doc.entity(*h)).map(|e| e.as_ref());
        cache = Cache { key, bounds, list: Some(Arc::new(cadcraft_render::build_entities(&st.doc, entities, &opts))) };
        ctx.data_mut(|d| d.insert_temp(id(), cache.clone()));
    }
    let bounds = cache.bounds;
    if bounds.is_empty() || !Rect::from_two_pos(xf.to_screen(bounds.min), xf.to_screen(bounds.max)).expand(4.0).intersects(rect) {
        return;
    }
    if let Some(list) = &cache.list {
        let all: Vec<usize> = (0..list.prims.len()).collect();
        draw_highlight(painter, xf, list, &all, Tokens::get().ai_highlight, Look { width: 2.0, dashed: false });
    }
}

/// Model space in view, with no viewport active: where the highlight and the batch are.
fn in_model(st: &cadcraft_engine::DocState) -> bool {
    st.space == Space::Model && st.mspace.is_none()
}

fn bounds_of(doc: &cadcraft_doc::Drawing, handles: &[Handle]) -> Bounds2 {
    handles.iter().filter_map(|h| doc.entity(*h)).fold(Bounds2::EMPTY, |all, e| all.union(&entity_bounds(doc, e, 0)))
}

/// "Xem": make the tab the agent draws in the active one and zoom to what the turn drew there. The
/// app never does this by itself; only the user's click does.
pub(crate) fn view(app: &mut CadApp) -> Result<(), String> {
    let Some((at, uid, _)) = drawing_tab(app) else { return Ok(()) };
    if app.session.active != at {
        app.run("document.switch", json!({ "index": at }))?;
    }
    let bounds = app.ai_highlight.as_ref().filter(|h| h.uid == uid).map(|h| h.handles.clone()).and_then(|handles| {
        let doc = app.session.docs.get(at)?;
        Some(bounds_of(&doc.doc, &handles))
    });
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
