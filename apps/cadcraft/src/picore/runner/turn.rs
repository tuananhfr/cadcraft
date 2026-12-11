//! What an agent turn leaves on a tab from protocol 3: the view zoomed to the batch it drew, and the
//! turn itself ([`CadApp::ai_turns`]) until the user keeps or discards it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cadcraft_engine::View;
use cadcraft_engine::doc::{Drawing, Space};
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_ui_egui::{AiMark, AiTurnStatus, CadApp};
use serde_json::Value;

use crate::picore::protocol::Reply;

/// Room left around a batch the view zooms to, as a share of its size on each side.
const ZOOM_MARGIN: f64 = 0.1;

/// A request of a turn's chat this long after its last edit starts a new turn, even without the
/// `turn_end` between them (pi-core does not resend a lost one). One step of a turn
/// (a model answer, a tool run) stays well under it; the user reading a reply and writing the
/// next message usually does not.
pub const TURN_GAP: Duration = Duration::from_secs(300);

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

/// Before an edit of `root`'s turn on tab `uid` at `now`, once nothing refuses it: the turn it adds
/// to, made from the tab as it is now when there is none. An open turn whose `turn_end` never
/// came ends after [`TURN_GAP`], undo group and all; a draft's does not, since its run names it
/// (Live Draft v1: another run of the chat ends it, [`super::draft`]).
pub fn begin_edit(app: &mut CadApp, uid: u64, root: &str, from_turn: bool, now: Instant) {
    let stale = app.ai_turns.iter_mut().find(|turn| {
        turn.uid == uid
            && turn.root == root
            && turn.status == AiTurnStatus::Open
            && turn.draft.is_none()
            && now.saturating_duration_since(turn.last_edit) > TURN_GAP
    });
    if let Some(turn) = stale {
        turn.status = AiTurnStatus::Completed;
        app.session.ai_group_end(uid, root);
    }
    app.ai_turn_mut(uid, root).from_turn |= from_turn;
}

/// After that edit, whose tab held `before`.
pub fn record_edit(app: &mut CadApp, uid: u64, root: &str, before: &Arc<Drawing>, now: Instant) {
    let Some(after) = app.session.docs.iter().find(|doc| doc.uid == uid).map(|doc| doc.doc.clone()) else { return };
    if let Some(turn) = app.ai_turns.iter_mut().find(|turn| turn.uid == uid && turn.root == root && turn.status == AiTurnStatus::Open) {
        turn.ledger.record(before, &after);
        turn.last_edit = now;
    }
}

/// `ai.mark` for `root`'s turn on tab `uid`, found as for an edit (an open turn past [`TURN_GAP`]
/// ends first); a turn that has drawn nothing is one that only marks.
pub fn add_marks(app: &mut CadApp, uid: u64, root: &str, from_turn: bool, marks: Vec<AiMark>, now: Instant) {
    begin_edit(app, uid, root, from_turn, now);
    app.ai_turn_mut(uid, root).marks.extend(marks);
}

/// `turn_end` for `root`, or for every chat (`None`: no `turn_end` comes any more): its open turns
/// end with `status`. An ended turn that drew and marked nothing has nothing to keep or discard.
pub fn end_turns(app: &mut CadApp, root: Option<&str>, status: AiTurnStatus) {
    for turn in app.ai_turns.iter_mut().filter(|turn| turn.status == AiTurnStatus::Open && root.is_none_or(|root| turn.root == root)) {
        turn.status = status;
    }
    app.ai_turns.retain(|turn| turn.status == AiTurnStatus::Open || !turn.ledger.is_empty() || !turn.marks.is_empty());
}

/// Each frame: the turns and the check marks of closed tabs go. The user's own work keeps them.
pub fn drop_closed(app: &mut CadApp) {
    let docs = &app.session.docs;
    app.ai_turns.retain(|turn| docs.iter().any(|doc| doc.uid == turn.uid));
    app.ai_checks.retain(|uid, _| docs.iter().any(|doc| doc.uid == *uid));
}
