//! What an agent turn leaves on a tab on protocol 3: the view zoomed to the batch it drew, and the
//! highlight of the handles it created or changed ([`CadApp::ai_highlight`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cadcraft_engine::View;
use cadcraft_engine::doc::{Drawing, Entity, Handle, Space};
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_ui_egui::{AiHighlight, CadApp};
use serde_json::Value;

use crate::picore::protocol::Reply;

/// Room left around a batch the view zooms to, as a share of its size on each side.
const ZOOM_MARGIN: f64 = 0.1;

/// A request of the highlight's session this long after its last one starts a new turn, even
/// without the `turn_end` between them (pi-core does not resend a lost one). One step of a turn
/// (a model answer, a tool run) stays well under it; the user reading a reply and writing the
/// next message usually does not.
pub const TURN_GAP: Duration = Duration::from_secs(300);

/// The handles of `after`'s model space that `before` lacks or holds as a different entity.
pub fn touched(before: &Arc<Drawing>, after: &Arc<Drawing>) -> Vec<Handle> {
    if Arc::ptr_eq(before, after) {
        return Vec::new();
    }
    let old: HashMap<Handle, &Arc<Entity>> = before.model.iter().map(|entity| (entity.handle, entity)).collect();
    // Undo snapshots share every untouched entity, so the pointer settles almost all of them; the
    // comparison is only for an entity written back unchanged.
    after
        .model
        .iter()
        .filter(|entity| old.get(&entity.handle).is_none_or(|was| !Arc::ptr_eq(was, entity) && ***was != ***entity))
        .map(|entity| entity.handle)
        .collect()
}

/// The `bbox` an `execute` of `arch.apply` reports, `[[x, y], [x, y]]`.
pub fn batch_bounds(reply: &Reply) -> Option<Bounds2> {
    let Reply::Done { result, .. } = reply else { return None };
    let text = result.get("content")?.as_array()?.first()?.get("text")?.as_str()?;
    let value: Value = serde_json::from_str(text).ok()?;
    let corner = |i: usize| {
        let point = value.get("bbox")?.get(i)?;
        Some(Vec2::new(point.get(0)?.as_f64()?, point.get(1)?.as_f64()?))
    };
    let bounds = Bounds2::new(corner(0)?, corner(1)?);
    (bounds.min.is_finite() && bounds.max.is_finite()).then_some(bounds)
}

/// Zooms the active tab so `batch` and a margin around it fill the view, unless the view already
/// shows all of it. `batch` is in model space: a sheet in view, or the viewport the user works
/// in on it, keeps its view.
pub fn zoom_to_batch(app: &mut CadApp, batch: &Bounds2) {
    let (width, height) = app.session.viewport_px;
    let Ok(tab) = app.session.state_mut() else { return };
    if tab.space != Space::Model || tab.mspace.is_some() {
        return;
    }
    let aspect = tab.zoom_aspect(width / height.max(1.0)).max(1e-6);
    let frame = tab.zoom_frame();
    let half = Vec2::new(frame.height * aspect / 2.0, frame.height / 2.0);
    if Bounds2::new(frame.center - half, frame.center + half).contains_box(batch) {
        return;
    }
    let grow = 1.0 + 2.0 * ZOOM_MARGIN;
    let view_height = (batch.height() * grow).max(batch.width() * grow / aspect).max(1e-6);
    tab.set_zoom_frame(View { center: batch.center(), height: view_height });
}

/// The highlight's place in its turn, next to [`CadApp::ai_highlight`].
#[derive(Default)]
pub struct Highlighting {
    /// No `turn_end` yet for the highlight's session: its next edit adds to the highlight.
    open: bool,
    /// When the highlight's session last edited.
    last: Option<Instant>,
    /// The highlighted tab's revision after the last request; a later one is the user's doing.
    revision: Option<u64>,
}

impl Highlighting {
    /// After an edit request of `session` on tab `uid` at `now`, whose drawing was `before`.
    pub fn record(&mut self, app: &mut CadApp, session: &str, uid: u64, before: &Arc<Drawing>, now: Instant) {
        let Some(after) = app.session.docs.iter().find(|doc| doc.uid == uid).map(|doc| doc.doc.clone()) else { return };
        let touched = touched(before, &after);
        let ours = app.ai_highlight.as_ref().is_some_and(|highlight| highlight.uid == uid && highlight.session == session);
        let late = self.last.is_some_and(|last| now.saturating_duration_since(last) > TURN_GAP);
        if self.open && ours && !late {
            if let Some(highlight) = app.ai_highlight.as_mut() {
                let mut seen: HashSet<Handle> = highlight.handles.iter().copied().collect();
                highlight.handles.extend(touched.into_iter().filter(|handle| seen.insert(*handle)));
            }
            self.last = Some(now);
        } else if !touched.is_empty() {
            app.ai_highlight = Some(AiHighlight { uid, session: session.to_owned(), handles: touched });
            self.open = true;
            self.last = Some(now);
        }
        // A later request may erase what an earlier one drew.
        if let Some(highlight) = app.ai_highlight.as_mut().filter(|highlight| highlight.uid == uid) {
            highlight.handles.retain(|handle| after.model.contains(*handle));
        }
    }

    /// `turn_end` for `session`, or for every session (`None`: the connection was replaced).
    pub fn turn_ended(&mut self, app: &CadApp, session: Option<&str>) {
        if app.ai_highlight.as_ref().is_some_and(|highlight| session.is_none_or(|session| highlight.session == session)) {
            self.open = false;
        }
    }

    /// After every request: what the tab looks like now is the agent's, not the user's.
    pub fn seen(&mut self, app: &CadApp) {
        let tab = app.ai_highlight.as_ref().and_then(|highlight| app.session.docs.iter().find(|doc| doc.uid == highlight.uid));
        self.revision = tab.map(|doc| doc.revision);
    }

    /// Each frame: the highlight goes once its tab is closed, or once the user changed the tab or
    /// works in it (`users_work` on the active tab).
    pub fn observe(&mut self, app: &mut CadApp, users_work: bool) {
        let Some(highlight) = &app.ai_highlight else { return };
        let active = app.session.state().ok().map(|doc| doc.uid);
        let gone = match app.session.docs.iter().find(|doc| doc.uid == highlight.uid) {
            None => true,
            Some(doc) => Some(doc.revision) != self.revision || (active == Some(doc.uid) && users_work),
        };
        if gone {
            app.ai_highlight = None;
            self.open = false;
        }
    }
}
