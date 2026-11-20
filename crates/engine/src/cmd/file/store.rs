//! Drawing saves the host settles later: the web app hands the bytes to its page, which confirms
//! once they are durably stored (UbotCAD Cloud). Until then the drawing keeps its unsaved state.

use std::sync::{Arc, OnceLock};

use cadcraft_doc::Drawing;
use serde_json::Value;

use crate::Session;

/// A drawing file the host is asked to store; `report` is the Cloud `SaveReport` (snake_case).
pub struct StoreRequest<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub report: &'a Value,
}

pub enum Stored {
    /// The host stored it already.
    Done,
    /// The host took it and answers later through [`finish_store`] under this id.
    Pending(u64),
}

pub type StoreDrawingHook = fn(&StoreRequest<'_>) -> std::result::Result<Stored, String>;

static STORE: OnceLock<StoreDrawingHook> = OnceLock::new();

/// Install the host's drawing store. Only drawing files use it; images and PDFs keep going through
/// the plain file delivery.
pub fn set_store_drawing(h: StoreDrawingHook) {
    let _ = STORE.set(h);
}

pub(crate) fn store_drawing() -> Option<StoreDrawingHook> {
    STORE.get().copied()
}

/// How long the host has to answer before a pending save is given up.
const EXPIRY_MS: f64 = 180_000.0;

/// A save the host accepted but has not confirmed.
#[derive(Debug, Clone)]
pub struct PendingStore {
    pub id: u64,
    pub uid: u64,
    /// The drawing as saved: what the drawing counts as saved once the host confirms, even if it
    /// was edited meanwhile.
    pub(crate) snapshot: Arc<Drawing>,
    pub(crate) path: String,
    pub(crate) title: String,
    /// Stamped by the first [`expire_pending_stores`] that sees it: the engine has no clock of its
    /// own on the web.
    pub(crate) started_ms: Option<f64>,
}

impl Session {
    pub(crate) fn begin_pending_store(&mut self, uid: u64, id: u64, path: &str, title: String, snapshot: Arc<Drawing>) {
        self.pending_stores.retain(|p| p.uid != uid);
        self.pending_stores.push(PendingStore { id, uid, snapshot, path: path.to_string(), title, started_ms: None });
    }

    /// A closed drawing has nobody left to tell about its save, so its entry must not expire into a failure.
    pub(crate) fn forget_orphan_pending_stores(&mut self) {
        let docs = &self.docs;
        self.pending_stores.retain(|p| docs.iter().any(|d| d.uid == p.uid));
    }

    pub(crate) fn clear_pending_store(&mut self, uid: u64) {
        self.pending_stores.retain(|p| p.uid != uid);
    }
}

/// Settles a save the host accepted earlier; unknown ids and closed drawings are ignored (`None`).
/// Returns the drawing's title so the caller can report a failure.
pub fn finish_store(session: &mut Session, id: u64, result: std::result::Result<(), String>) -> Option<String> {
    let at = session.pending_stores.iter().position(|p| p.id == id)?;
    let pending = session.pending_stores.remove(at);
    let st = session.docs.iter_mut().find(|d| d.uid == pending.uid)?;
    if result.is_ok() {
        st.saved = pending.snapshot;
        st.agent_key_saved = true;
        st.path = Some(pending.path);
        st.title = pending.title.clone();
    }
    Some(pending.title)
}

/// The id of the save still waiting for the host for the drawing `uid`.
pub fn pending_store(session: &Session, uid: u64) -> Option<u64> {
    session.pending_stores.iter().find(|p| p.uid == uid).map(|p| p.id)
}

/// Whether any save still waits for the host.
pub fn has_pending_stores(session: &Session) -> bool {
    !session.pending_stores.is_empty()
}

/// Gives up the saves the host has not answered within three minutes; returns `(id, title)` of each.
pub fn expire_pending_stores(session: &mut Session, now_ms: f64) -> Vec<(u64, String)> {
    let mut expired = Vec::new();
    session.pending_stores.retain_mut(|p| {
        let started = *p.started_ms.get_or_insert(now_ms);
        let keep = now_ms - started <= EXPIRY_MS;
        if !keep {
            expired.push((p.id, p.title.clone()));
        }
        keep
    });
    expired
}
