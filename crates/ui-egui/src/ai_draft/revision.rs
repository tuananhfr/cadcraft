//! The revision of a tab's drawing as pi-core sees it (device protocol 6, Live Draft v1). It moves
//! only when the drawing itself changes (the tab holds another `Arc<Drawing>`), not when the user
//! zooms or changes a setting that only redraws, which `DocState::revision` counts too. Undo back to
//! the drawing last numbered keeps its number: what pi-core read is what is there.
//!
//! Numbers come from one counter that starts at the clock in milliseconds, so a revision pi-core
//! remembers from before the app restarted is not taken for one of this run.

use std::collections::HashMap;
use std::sync::Arc;

use cadcraft_engine::DocState;
use cadcraft_engine::doc::Drawing;

/// Largest integer a JSON number carries exactly.
const MAX_SAFE: u64 = (1 << 53) - 1;

#[derive(Default)]
pub struct Revisions {
    last: u64,
    /// `DocState::uid` -> the drawing last numbered and its number; held, so its address is not
    /// reused by another drawing while it is compared.
    tabs: HashMap<u64, (Arc<Drawing>, u64)>,
}

impl Revisions {
    /// The revision of tab `uid` among `docs` now, or None when no open tab has it.
    pub fn of(&mut self, docs: &[DocState], uid: u64) -> Option<u64> {
        self.tabs.retain(|tab, _| docs.iter().any(|doc| doc.uid == *tab));
        let doc = docs.iter().find(|doc| doc.uid == uid)?;
        if let Some((seen, revision)) = self.tabs.get(&uid)
            && Arc::ptr_eq(seen, &doc.doc)
        {
            return Some(*revision);
        }
        let revision = self.next();
        self.tabs.insert(uid, (doc.doc.clone(), revision));
        Some(revision)
    }

    fn next(&mut self) -> u64 {
        if self.last == 0 {
            self.last = crate::now_ms().max(1.0) as u64;
        }
        self.last = (self.last + 1).min(MAX_SAFE);
        self.last
    }
}
