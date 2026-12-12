//! AI Draft v2 marks over the tab in view while its draft waits on the person (pi-core's ADR-V3-02
//! §2 "Highlight"): what the draft added in its colour with a solid line, what it changed dashed,
//! what it removed as a faint dashed ghost from the draft's base; each with its sign (+ ~ −) in a
//! badge, so no mark reads by colour alone, and a legend in words at the lower left. While Trước is
//! shown the drawing drawn is the base: the changes and removals are marked on it, the additions
//! are the ghosts.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use cadcraft_doc::{Drawing, Entity, Handle, entity_bounds};
use cadcraft_engine::live_draft::scope::Mark;
use cadcraft_geom::Bounds2;
use cadcraft_render::DisplayList;
use egui::{Rect, RichText, Stroke, vec2};

use super::ai_highlight::in_model;
use super::{Look, Xf, draw_highlight};
use crate::CadApp;
use crate::ai_draft::panel::{legend_body, mark_color};
use crate::theme::Tokens;

/// Badges drawn at most; the outlines cover every change.
const MAX_BADGES: usize = 400;

/// One mark's outlines: what is drawn, how, and the badges' places in drawing units.
#[derive(Clone)]
struct Layer {
    mark: Mark,
    ghost: bool,
    list: Arc<DisplayList>,
    badges: Vec<(Handle, Bounds2)>,
}

#[derive(Clone, Default)]
struct Cache {
    key: u64,
    layers: Vec<Layer>,
}

fn id() -> egui::Id {
    egui::Id::new("cadcraft-ai-draft-marks")
}

/// The drawing the canvas shows for the tab in view: the draft's base while Trước is on.
pub(crate) fn shown_drawing(app: &CadApp) -> Option<Arc<Drawing>> {
    let st = app.session.state().ok()?;
    if !app.draft_before_shown(st.uid) {
        return None;
    }
    let index = app.pending_draft(st.uid, false)?;
    app.ai_turns.get(index).map(|turn| turn.ledger.base().clone())
}

/// The draft's marks over the tab in view, and the focused removed row's ring.
pub(crate) fn paint(app: &CadApp, ctx: &egui::Context, painter: &egui::Painter, xf: &Xf, rect: Rect) {
    let Ok(st) = app.session.state() else { return };
    if !in_model(st) {
        return;
    }
    let Some(index) = app.pending_draft(st.uid, true) else { return };
    let Some(turn) = app.ai_turns.get(index) else { return };
    let Some(scope) = app.ai_draft_scope(index) else { return };
    let before = app.draft_before_shown(st.uid);
    let band = xf.scale.max(1e-300).log2().round() as i64;
    let mut hasher = DefaultHasher::new();
    (st.uid, st.revision, Arc::as_ptr(&st.doc) as usize, before, band).hash(&mut hasher);
    scope.items.iter().for_each(|item| (item.handle, item.mark).hash(&mut hasher));
    let key = hasher.finish();
    let mut cache: Cache = ctx.data_mut(|d| d.get_temp(id())).unwrap_or_default();
    if cache.key != key || cache.layers.is_empty() {
        let base = turn.ledger.base().clone();
        let now = st.doc.clone();
        let opts = cadcraft_render::Options { tolerance: 0.5 / xf.scale.max(1e-12), ..Default::default() };
        let mut layers = Vec::new();
        for mark in Mark::ALL {
            let handles: Vec<Handle> = scope.items.iter().filter(|item| item.mark == mark).map(|item| item.handle).collect();
            if handles.is_empty() {
                continue;
            }
            // Where each change is in the drawing shown, and whether it is a ghost there.
            let (from_base, ghost) = match (mark, before) {
                (Mark::Added, false) => (false, false),
                (Mark::Added, true) => (false, true),
                (Mark::Changed, false) => (false, false),
                (Mark::Changed, true) => (true, false),
                (Mark::Removed, false) => (true, true),
                (Mark::Removed, true) => (true, false),
            };
            let entities: Vec<Arc<Entity>> =
                handles.iter().filter_map(|h| if from_base { turn.ledger.before().get(h).cloned() } else { now.model.get(*h).cloned() }).collect();
            let doc: &Drawing = if from_base { &base } else { &now };
            let list = Arc::new(cadcraft_render::build_entities(doc, entities.iter().map(|e| e.as_ref()), &opts));
            let badges = entities.iter().take(MAX_BADGES).map(|e| (e.handle, entity_bounds(doc, e, 0))).filter(|(_, b)| !b.is_empty()).collect();
            layers.push(Layer { mark, ghost, list, badges });
        }
        cache = Cache { key, layers };
        ctx.data_mut(|d| d.insert_temp(id(), cache.clone()));
    }
    let t = Tokens::get();
    let focus = app.ai_draft_panel.focus.filter(|(tab, _)| *tab == st.uid).map(|(_, h)| h);
    for layer in &cache.layers {
        let color = mark_color(layer.mark, &t);
        let (color, look) = match (layer.mark, layer.ghost) {
            (_, true) => (color.gamma_multiply(0.55), Look { width: 1.0, dashed: true }),
            (Mark::Added, false) => (color, Look { width: 2.0, dashed: false }),
            (_, false) => (color, Look { width: 2.0, dashed: true }),
        };
        let all: Vec<usize> = (0..layer.list.prims.len()).collect();
        draw_highlight(painter, xf, &layer.list, &all, color, look);
        for (h, bounds) in &layer.badges {
            let corner = xf.to_screen(bounds.max);
            let box_ = Rect::from_two_pos(xf.to_screen(bounds.min), corner);
            if !box_.expand(10.0).intersects(rect) {
                continue;
            }
            if focus == Some(*h) {
                painter.rect_stroke(box_.expand(4.0), 2.0, Stroke::new(1.5, t.ai_highlight), egui::StrokeKind::Outside);
            }
            let at = corner + vec2(6.0, -6.0);
            painter.circle_filled(at, 7.0, mark_color(layer.mark, &t));
            painter.text(at, egui::Align2::CENTER_CENTER, layer.mark.symbol(), egui::FontId::monospace(11.0), egui::Color32::BLACK);
        }
    }
}

/// The legend's contents: each mark in words, and which drawing is shown.
pub fn legend_contents(ui: &mut egui::Ui, before: bool) {
    let t = Tokens::get();
    ui.label(RichText::new(crate::tl!("Bản nháp AI")).strong().color(t.ai_highlight));
    legend_body(ui);
    let shown =
        if before { crate::tl!("Đang xem: Trước (bản vẽ trước bản nháp)") } else { crate::tl!("Đang xem: Sau (có bản nháp)") };
    ui.label(RichText::new(shown).color(t.text_dim));
}

/// The legend at the lower left of the drawing, above the coordinate-system icon.
pub(crate) fn legend(app: &CadApp, ctx: &egui::Context, rect: Rect) {
    let Ok(st) = app.session.state() else { return };
    if !in_model(st) || app.pending_draft(st.uid, true).is_none() {
        return;
    }
    let before = app.draft_before_shown(st.uid);
    let t = Tokens::get();
    let at = rect.left_bottom() + vec2(8.0, -96.0);
    egui::Area::new(egui::Id::new("cc_ai_draft_legend"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(at)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t.cmd_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(4.0)
                .inner_margin(6.0)
                .show(ui, |ui| legend_contents(ui, before));
        });
}
