//! The record of one AI turn on a tab ([`TurnLedger`]) and its discard
//! ([`Session::ai_turn_discard`]): the turn's own edits go, the user's edits made in between stay.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use cadcraft_doc::{Drawing, Entity, HVal, Handle, Header};

use crate::{EngineError, Result, Session, Snapshot};

/// The undo step label of a discard that cannot simply undo the turn.
pub const DISCARD_LABEL: &str = "Discard AI Turn";
const BUSY: &str = "Finish the running command, then discard.";
const OTHER_TURN: &str = "Another AI turn is drawing in this drawing.";

/// Model-space handles an edit added, changed and erased, each in handle order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelDiff {
    pub added: Vec<Handle>,
    pub changed: Vec<Handle>,
    pub erased: Vec<Handle>,
}

impl ModelDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.erased.is_empty()
    }
    pub fn len(&self) -> usize {
        self.added.len() + self.changed.len() + self.erased.len()
    }
}

fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

/// What changed in model space from `before` to `after`.
pub fn model_diff(before: &Drawing, after: &Drawing) -> ModelDiff {
    let mut diff = ModelDiff::default();
    if before.model.same_as(&after.model) {
        return diff;
    }
    // Undo snapshots share every chunk an edit did not touch; only the others are looked into.
    let after_chunks: HashSet<usize> = after.model.chunk_slices().map(|(key, _)| key).collect();
    let shared: HashSet<usize> = before.model.chunk_slices().map(|(key, _)| key).filter(|key| after_chunks.contains(key)).collect();
    let old: HashMap<Handle, &Arc<Entity>> =
        before.model.chunk_slices().filter(|(key, _)| !shared.contains(key)).flat_map(|(_, items)| items).map(|e| (e.handle, e)).collect();
    let mut kept = HashSet::new();
    for e in after.model.chunk_slices().filter(|(key, _)| !shared.contains(key)).flat_map(|(_, items)| items) {
        match old.get(&e.handle) {
            None => diff.added.push(e.handle),
            Some(was) => {
                kept.insert(e.handle);
                if !same(was, e) {
                    diff.changed.push(e.handle);
                }
            }
        }
    }
    diff.erased = old.keys().filter(|h| !kept.contains(h)).copied().collect();
    diff.added.sort_unstable();
    diff.changed.sort_unstable();
    diff.erased.sort_unstable();
    diff
}

/// `after`'s records are `before`'s plus ones it added by name.
fn only_added<T: PartialEq>(before: &[T], after: &[T], name: impl Fn(&T) -> &str) -> bool {
    let known = |r: &&T| before.iter().any(|b| name(b).eq_ignore_ascii_case(name(r)));
    before.iter().eq(after.iter().filter(known))
}

/// Whether `before` and `after` differ in anything but model-space entities, `handseed`, the
/// layer, linetype, text style, dimension style, block and annotation scale records `after` added,
/// and `CANNOSCALE`, which the turn's drafting sets to the scale it draws at.
pub fn outside_model(before: &Drawing, after: &Drawing) -> bool {
    if std::ptr::eq(before, after) {
        return false;
    }
    // Exhaustive, so a field added to `Drawing` must be placed here.
    let Drawing {
        header,
        foreign,
        layers,
        linetypes,
        text_styles,
        dim_styles,
        mleader_styles,
        table_styles,
        mline_styles,
        blocks,
        model: _,
        layouts,
        model_page,
        views,
        vports,
        ucss,
        layer_states,
        groups,
        fields,
        images,
        plot_style_tables,
        constraints,
        parametric,
        scales,
        handseed: _,
        hidden_objects,
        read_notes,
        refedit,
        skipped_records,
        agent,
    } = before;
    let blocks_kept = blocks.iter().all(|(name, block)| after.blocks.get(name).is_some_and(|now| same(block, now)));
    let same_tables = only_added(layers, &after.layers, |r| r.name.as_str())
        && only_added(linetypes, &after.linetypes, |r| r.name.as_str())
        && only_added(text_styles, &after.text_styles, |r| r.name.as_str())
        && only_added(dim_styles, &after.dim_styles, |r| r.name.as_str())
        && only_added(scales, &after.scales, |r| r.name.as_str())
        && blocks_kept;
    let same_rest = same_header(header, &after.header)
        && same(foreign, &after.foreign)
        && *mleader_styles == after.mleader_styles
        && *table_styles == after.table_styles
        && *mline_styles == after.mline_styles
        && *layouts == after.layouts
        && *model_page == after.model_page
        && *views == after.views
        && *vports == after.vports
        && *ucss == after.ucss
        && *layer_states == after.layer_states
        && *groups == after.groups
        && *fields == after.fields
        && *images == after.images
        && *plot_style_tables == after.plot_style_tables
        && *constraints == after.constraints
        && *parametric == after.parametric
        && *hidden_objects == after.hidden_objects
        && *read_notes == after.read_notes
        && *refedit == after.refedit
        && *skipped_records == after.skipped_records
        && *agent == after.agent;
    !(same_tables && same_rest)
}

/// The headers are the same but for `CANNOSCALE`.
fn same_header(before: &Header, after: &Header) -> bool {
    fn rest(h: &Header) -> impl Iterator<Item = (&String, &HVal)> {
        h.vars.iter().filter(|(name, _)| name.as_str() != CANNOSCALE)
    }
    rest(before).eq(rest(after))
}

const CANNOSCALE: &str = "CANNOSCALE";

/// The record of one AI turn on one tab, built from each of its edits. It holds no session, so
/// the host keeps it for as long as the turn awaits Keep or Discard.
#[derive(Clone, Debug)]
pub struct TurnLedger {
    base: Arc<Drawing>,
    base_depth: usize,
    last: Arc<Drawing>,
    interleaved: bool,
    outside_model: bool,
    created: BTreeSet<Handle>,
    before: BTreeMap<Handle, Arc<Entity>>,
    after: BTreeMap<Handle, Option<Arc<Entity>>>,
    added_layers: BTreeSet<String>,
}

impl TurnLedger {
    /// A turn starting on `base`, the tab's drawing when its undo stack was `base_depth` deep.
    pub fn new(base: Arc<Drawing>, base_depth: usize) -> Self {
        TurnLedger {
            last: base.clone(),
            base,
            base_depth,
            interleaved: false,
            outside_model: false,
            created: BTreeSet::new(),
            before: BTreeMap::new(),
            after: BTreeMap::new(),
            added_layers: BTreeSet::new(),
        }
    }

    /// One edit of the turn, from the tab's drawing `before` it to the one `after`.
    pub fn record(&mut self, before: &Arc<Drawing>, after: &Arc<Drawing>) {
        if !Arc::ptr_eq(before, &self.last) {
            self.interleaved = true;
        }
        self.last = after.clone();
        if Arc::ptr_eq(before, after) {
            return;
        }
        self.outside_model |= outside_model(before, after);
        let diff = model_diff(before, after);
        for h in diff.added {
            // A pre-existing object the turn erased and put back is a change, not a creation.
            if !self.before.contains_key(&h) {
                self.created.insert(h);
            }
            self.after.insert(h, after.model.get(h).cloned());
        }
        for h in diff.changed {
            if !self.created.contains(&h)
                && let Some(was) = before.model.get(h)
            {
                self.before.entry(h).or_insert_with(|| was.clone());
            }
            self.after.insert(h, after.model.get(h).cloned());
        }
        for h in diff.erased {
            if self.created.remove(&h) {
                self.after.remove(&h);
                continue;
            }
            if let Some(was) = before.model.get(h) {
                self.before.entry(h).or_insert_with(|| was.clone());
            }
            self.after.insert(h, None);
        }
        for layer in &after.layers {
            if before.layer(&layer.name).is_none() {
                self.added_layers.insert(layer.name.clone());
            }
        }
    }

    /// The net effect of the turn on model space.
    pub fn summary(&self) -> ModelDiff {
        let changed = |h: &&Handle| matches!((self.before.get(*h), self.after.get(*h)), (Some(was), Some(Some(now))) if !same(was, now));
        let erased = |h: &&Handle| matches!(self.after.get(*h), Some(None));
        ModelDiff {
            added: self.created.iter().copied().collect(),
            changed: self.before.keys().filter(changed).copied().collect(),
            erased: self.before.keys().filter(erased).copied().collect(),
        }
    }

    /// The turn's objects whose state in `current` is no longer the one the turn left.
    pub fn conflicts(&self, current: &Drawing) -> Vec<Handle> {
        self.after
            .iter()
            .filter(|(h, left)| match (current.model.get(**h), left) {
                (None, None) => false,
                (Some(now), Some(left)) => !same(now, left),
                _ => true,
            })
            .map(|(h, _)| *h)
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.summary().is_empty() && !self.outside_model && self.added_layers.is_empty()
    }

    /// The tab's drawing before the turn's first edit.
    pub fn base(&self) -> &Arc<Drawing> {
        &self.base
    }
    /// The tab's undo depth at [`Self::base`].
    pub fn base_depth(&self) -> usize {
        self.base_depth
    }
    /// The drawing the turn's latest edit left.
    pub fn last(&self) -> &Arc<Drawing> {
        &self.last
    }
    /// Someone changed the tab between two of the turn's edits.
    pub fn interleaved(&self) -> bool {
        self.interleaved
    }
    /// The turn changed something an entity-level discard does not put back (layouts, blocks,
    /// settings).
    pub fn outside_model(&self) -> bool {
        self.outside_model
    }
    /// Model-space objects the turn made and did not erase again.
    pub fn created(&self) -> &BTreeSet<Handle> {
        &self.created
    }
    /// Each pre-existing object the turn changed or erased, as it was before the turn's first edit
    /// of it.
    pub fn before(&self) -> &BTreeMap<Handle, Arc<Entity>> {
        &self.before
    }
    /// Each object the turn touched as its latest edit left it (`None`: erased).
    pub fn after(&self) -> &BTreeMap<Handle, Option<Arc<Entity>>> {
        &self.after
    }
    /// Layers the turn's edits added.
    pub fn added_layers(&self) -> &BTreeSet<String> {
        &self.added_layers
    }
}

/// The undo step label of a partial apply of a draft (AI Draft v2).
pub const APPLY_PART_LABEL: &str = "Apply Part of AI Draft";

/// How a partial apply went: what it took back and which objects it took back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartReport {
    /// Objects put back as the turn found them (an added one gone, a changed or removed one as it
    /// was).
    pub reverted: Vec<Handle>,
}

/// Puts back in `doc` each object of `ledger` that `revert` names, as the turn found it.
fn put_back(doc: &mut Drawing, ledger: &TurnLedger, revert: impl Fn(&Handle) -> bool) {
    for h in ledger.created.iter().filter(|h| revert(h)) {
        doc.model.remove(*h);
    }
    for (h, was) in ledger.before.iter().filter(|(h, _)| revert(h)) {
        if !doc.model.replace((**was).clone()) {
            // CHSPACE may have moved it to a layout; a handle lives in one space only.
            doc.remove_entity(*h);
            doc.model.push((**was).clone());
        }
    }
}

/// Drops the layers the turn added that nothing uses any more (never `0` or the current one).
fn drop_unused_layers(doc: &mut Drawing, ledger: &TurnLedger) {
    let used = crate::cmd::used_layers(doc);
    let current = doc.header.str("CLAYER", "0");
    doc.layers.retain(|l| {
        !ledger.added_layers.contains(&l.name)
            || l.name == "0"
            || l.name.eq_ignore_ascii_case(&current)
            || used.contains(&l.name.to_ascii_lowercase())
    });
}

/// `doc` becomes tab `st`'s drawing as one undo step `label` back to `previous`.
fn set_with_undo(st: &mut crate::DocState, label: &str, previous: Arc<Drawing>, doc: Drawing) {
    let selection = st.selection.clone();
    st.push_undo(Snapshot { label: label.into(), doc: previous, selection });
    let doc = Arc::new(doc);
    st.selection.retain(|h| doc.entity(*h).is_some());
    st.doc = doc;
    st.revision += 1;
}

/// How a discard went: `exact` when it undid the turn's own undo steps, `partial` when the turn
/// changed things outside model space that stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscardReport {
    pub exact: bool,
    pub objects: usize,
    pub partial: bool,
}

thread_local! {
    static GIVEN: RefCell<Option<TurnLedger>> = const { RefCell::new(None) };
}

/// Run `run` with `ledger` as the turn the `ai.discard` command discards.
pub fn with_turn<R>(ledger: &TurnLedger, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<TurnLedger>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            GIVEN.with_borrow_mut(|given| *given = previous);
        }
    }
    let _restore = Restore(GIVEN.with_borrow_mut(|given| given.replace(ledger.clone())));
    run()
}

/// The turn [`with_turn`] gave.
pub(crate) fn given_turn() -> Option<TurnLedger> {
    GIVEN.with_borrow(Clone::clone)
}

fn refused(why: &str) -> EngineError {
    EngineError::Disabled("ai.discard".into(), why.into())
}

impl Session {
    /// Why the turn on tab `uid` cannot be taken back now, in part or whole: a command or routine
    /// runs there, the Block Editor holds its drawing, or an AI turn draws in it.
    pub fn ai_turn_busy(&self, uid: u64) -> Result<usize> {
        let index = self.docs.iter().position(|d| d.uid == uid).ok_or(EngineError::NoDocument)?;
        if index == self.active && (self.running.is_some() || self.lisp_running() || self.lisp_waiting()) {
            return Err(refused(BUSY));
        }
        let st = self.docs.get(index).ok_or(EngineError::NoDocument)?;
        // The tab's drawing is then the editor's, not the one the turn drew in.
        if let Some(name) = st.block_editor() {
            return Err(refused(&crate::cmd::blocks::bedit::in_editor_refusal(name)));
        }
        if st.ai_group.is_some() {
            return Err(refused(OTHER_TURN));
        }
        Ok(index)
    }

    /// Keeps the objects `keep` names of the turn `ledger` recorded on tab `uid` and takes the
    /// turn's other objects back, as one step the user can undo (AI Draft v2 "Áp dụng phần đã
    /// chọn"). `keep` should be closed over what its objects need
    /// ([`crate::live_draft::scope::Scope::close`]). The person's own edits stay, as for a discard;
    /// so do the turn's changes outside model space (blocks, layers in use, styles), but a group
    /// loses the members taken back and gets back the ones put back.
    pub fn ai_turn_apply_part(&mut self, uid: u64, ledger: &TurnLedger, keep: &BTreeSet<Handle>) -> Result<PartReport> {
        let index = self.ai_turn_busy(uid)?;
        let summary = ledger.summary();
        let reverted: BTreeSet<Handle> =
            summary.added.iter().chain(&summary.changed).chain(&summary.erased).filter(|h| !keep.contains(h)).copied().collect();
        if reverted.is_empty() {
            return Ok(PartReport::default());
        }
        let gone: BTreeSet<Handle> = summary.added.iter().filter(|h| !keep.contains(h)).copied().collect();
        let back: BTreeSet<Handle> = summary.erased.iter().filter(|h| !keep.contains(h)).copied().collect();
        let st = self.docs.get_mut(index).ok_or(EngineError::NoDocument)?;
        let previous = st.doc.clone();
        let mut doc = (*previous).clone();
        put_back(&mut doc, ledger, |h| reverted.contains(h));
        // A group follows its members: those taken back leave it, those put back return to it.
        for group in &mut doc.groups {
            group.members.retain(|h| !gone.contains(h));
            if let Some(was) = ledger.base.groups.iter().find(|g| g.name.eq_ignore_ascii_case(&group.name)) {
                let returning: Vec<Handle> = was.members.iter().filter(|h| back.contains(h) && !group.members.contains(h)).copied().collect();
                group.members.extend(returning);
            }
        }
        let base_groups = &ledger.base.groups;
        doc.groups.retain(|g| !g.members.is_empty() || base_groups.iter().any(|was| was.name.eq_ignore_ascii_case(&g.name)));
        drop_unused_layers(&mut doc, ledger);
        set_with_undo(st, APPLY_PART_LABEL, previous, doc);
        Ok(PartReport { reverted: reverted.into_iter().collect() })
    }

    /// Takes back the turn `ledger` recorded on tab `uid`, as one step the user can undo.
    pub fn ai_turn_discard(&mut self, uid: u64, ledger: &TurnLedger) -> Result<DiscardReport> {
        let index = self.ai_turn_busy(uid)?;
        let st = self.docs.get(index).ok_or(EngineError::NoDocument)?;
        let objects = ledger.summary().len();
        let exact = !ledger.interleaved
            && Arc::ptr_eq(&st.doc, &ledger.last)
            && st.undo.get(ledger.base_depth).is_some_and(|snap| Arc::ptr_eq(&snap.doc, &ledger.base))
            && st.undo_ctl.group.is_none();
        if exact {
            let steps = st.undo.len() - ledger.base_depth;
            let active = std::mem::replace(&mut self.active, index);
            let undone = (0..steps).try_for_each(|_| self.undo().map(drop));
            self.active = active;
            undone?;
            return Ok(DiscardReport { exact: true, objects, partial: false });
        }
        let st = self.docs.get_mut(index).ok_or(EngineError::NoDocument)?;
        let previous = st.doc.clone();
        let mut doc = (*previous).clone();
        put_back(&mut doc, ledger, |_| true);
        // Drafting at a scale is the turn's; the base's annotation scale comes back with the rest.
        match ledger.base.header.get(CANNOSCALE) {
            Some(v) => doc.header.set(CANNOSCALE, v.clone()),
            None => drop(doc.header.vars.remove(CANNOSCALE)),
        }
        drop_unused_layers(&mut doc, ledger);
        set_with_undo(st, DISCARD_LABEL, previous, doc);
        Ok(DiscardReport { exact: false, objects, partial: ledger.outside_model })
    }
}
