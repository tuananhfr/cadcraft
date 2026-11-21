//! The erase guard: during an AI turn, a pi-core request may not take away what was in the drawing
//! before the turn (erase, purge, explode, trim, break…) unless the user approved it for that
//! request. The turn's snapshot is [`crate::DocState::ai_base`].

use std::collections::BTreeMap;
use std::sync::Arc;

use cadcraft_doc::{Drawing, Handle};

use super::{confirmed, remote_input};
use crate::ai_turn::model_diff;
use crate::cmd::arch::is_adopted;
use crate::{DocState, EngineError, Session};

/// The approval a request carries to take away what was there before the turn.
pub const ERASE: &str = "erase";

const PREFIX: &str = "ERASE_GUARD: ";

/// Items named in a message before the rest is cut to `…`.
const LISTED: usize = 5;

/// The guard's error text; pi-core reads it to ask the user for approval.
pub(crate) fn is_guard(message: &str) -> bool {
    message.starts_with(PREFIX)
}

/// The snapshot a pi-core request on `st` is held to: none outside an AI turn, for the user's own
/// commands, and once the user approved erasing.
pub(crate) fn turn_base(st: &DocState) -> Option<Arc<Drawing>> {
    if !remote_input() || confirmed(ERASE) {
        return None;
    }
    st.ai_base.clone()
}

/// The guard's message when going from `before` to `after` takes away an object or a named record
/// that was in `base` (or that `adopt` made of the user's objects) and still in `before`.
pub(crate) fn guard_removal(base: &Drawing, before: &Drawing, after: &Drawing) -> Option<String> {
    message(before, &removed_objects(base, before, after), &removed_records(base, before, after))
}

/// The guard's message when erasing `handles` from `before` takes away something that was in
/// `base`, or that `adopt` made of the user's objects.
pub(crate) fn guard_objects(base: &Drawing, before: &Drawing, handles: &[Handle]) -> Option<String> {
    let mut objects: Vec<Handle> = handles.iter().copied().filter(|h| users(base, before, *h)).collect();
    objects.sort_unstable();
    objects.dedup();
    message(before, &objects, &[])
}

impl Session {
    /// After a pi-core command changed tab `uid` (or the active one) from `before`: when it took
    /// away what was there before the AI turn without the user's approval, put the drawing and
    /// selection back and return the error to report.
    pub(crate) fn refuse_removal(&mut self, uid: Option<u64>, before: &Arc<Drawing>, selection: &[Handle]) -> crate::Result<()> {
        let st = match uid {
            Some(uid) => self.docs.iter_mut().find(|d| d.uid == uid),
            None => self.state_mut().ok(),
        };
        // The Block Editor's drawing is not the one the snapshot holds.
        let Some(st) = st.filter(|st| !Arc::ptr_eq(before, &st.doc) && st.block_edit.is_none()) else { return Ok(()) };
        let Some(base) = turn_base(st) else { return Ok(()) };
        let Some(message) = guard_removal(&base, before, &st.doc) else { return Ok(()) };
        st.doc = before.clone();
        st.selection = selection.to_vec();
        Err(EngineError::Other(message))
    }
}

/// Objects of `before` in model space or a layout that `after` has nowhere and `base` had.
fn removed_objects(base: &Drawing, before: &Drawing, after: &Drawing) -> Vec<Handle> {
    let mut gone = model_diff(before, after).erased;
    for layout in &before.layouts {
        let now = after.layout(&layout.name).map(|l| &l.entities);
        if now.is_some_and(|now| now.same_as(&layout.entities)) {
            continue;
        }
        gone.extend(layout.entities.iter().map(|e| e.handle).filter(|h| now.is_none_or(|now| !now.contains(*h))));
    }
    // CHSPACE moves an object to another space; it is not taken away.
    gone.retain(|h| after.entity(*h).is_none() && users(base, before, *h));
    gone.sort_unstable();
    gone.dedup();
    gone
}

/// Whether `h` of `before` is the user's: in the turn's snapshot `base`, or redrawn from the
/// user's objects by `adopt`, even this turn (its handles are new, the drawing is theirs).
fn users(base: &Drawing, before: &Drawing, h: Handle) -> bool {
    before.entity(h).is_some_and(|e| base.entity(h).is_some() || is_adopted(&e.common))
}

type Names = for<'a> fn(&'a Drawing) -> Vec<&'a str>;

/// The named records the guard covers, in the order a message lists them.
fn tables() -> [(&'static str, Names); 8] {
    [
        ("layer", |d| d.layers.iter().map(|r| r.name.as_str()).collect()),
        // Anonymous blocks (dimensions, tables, dynamic block states) come and go with their objects.
        ("block", |d| d.blocks.keys().map(String::as_str).filter(|n| !n.starts_with('*')).collect()),
        ("text style", |d| d.text_styles.iter().map(|r| r.name.as_str()).collect()),
        ("dim style", |d| d.dim_styles.iter().map(|r| r.name.as_str()).collect()),
        ("linetype", |d| d.linetypes.iter().map(|r| r.name.as_str()).collect()),
        ("mleader style", |d| d.mleader_styles.iter().map(|r| r.name.as_str()).collect()),
        ("table style", |d| d.table_styles.iter().map(|r| r.name.as_str()).collect()),
        ("layout", |d| d.layouts.iter().map(|r| r.name.as_str()).collect()),
    ]
}

/// `<table> "<name>"` for each record of `before` that `after` lacks and `base` had; names
/// compare without case, as in a DWG. A renamed record counts as taken away.
fn removed_records(base: &Drawing, before: &Drawing, after: &Drawing) -> Vec<String> {
    let has = |names: &[&str], name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
    let mut out = Vec::new();
    for (table, names) in tables() {
        let (base_names, after_names) = (names(base), names(after));
        for name in names(before) {
            if has(&base_names, name) && !has(&after_names, name) {
                out.push(format!("{table} \"{name}\""));
            }
        }
    }
    out
}

fn message(before: &Drawing, objects: &[Handle], records: &[String]) -> Option<String> {
    let mut what = Vec::new();
    if !objects.is_empty() {
        what.push(format!("erase or replace {} object(s) ({})", objects.len(), by_layer(before, objects)));
    }
    if !records.is_empty() {
        what.push(format!("remove {} record(s) ({})", records.len(), listed(records.iter().cloned())));
    }
    if what.is_empty() {
        return None;
    }
    Some(format!(
        "{PREFIX}this would {} that were in the drawing before your turn; nothing was changed. Only if the user asked for this, \
         call the same tool again with confirm_erase: true; the user will be asked to approve.",
        what.join(" and ")
    ))
}

/// `layer "<name>": <count>` items, by count descending then name.
fn by_layer(before: &Drawing, objects: &[Handle]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for e in objects.iter().filter_map(|h| before.entity(*h)) {
        *counts.entry(e.common.layer.as_str()).or_default() += 1;
    }
    let mut counts: Vec<(&str, usize)> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    listed(counts.into_iter().map(|(layer, n)| format!("layer \"{layer}\": {n}")))
}

fn listed(items: impl ExactSizeIterator<Item = String>) -> String {
    let more = items.len() > LISTED;
    let mut text = items.take(LISTED).collect::<Vec<_>>().join(", ");
    if more {
        text.push_str(", …");
    }
    text
}
