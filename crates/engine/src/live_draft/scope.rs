//! Choosing part of a draft (AI Draft v2, pi-core's ADR-V3-02 §2 "Scope"): each model-space object
//! a draft added, changed or removed is an [`Item`]; a person keeps some and leaves the rest out.
//!
//! What binds objects in a drawing, as the engine models it: an associative dimension's definition
//! points ([`cadcraft_doc::DimAssoc`]) and an associative hatch's boundary objects
//! ([`cadcraft_doc::HatchLoop::sources`]). One relation, "keeping X needs keeping Y"
//! ([`Scope::needs`]), covers it: a dimension or hatch the draft added or changed needs the draft's
//! change of the geometry it is bound to (an added dimension on an added line needs the line); a
//! changed binding and the changed geometry it follows go together both ways (leaving the line's
//! move out leaves the dimension's update out, and the other way round); keeping the removal of
//! geometry keeps the removal (or the change) of what was bound to it, or that would come back bound
//! to nothing. Checking X checks all it needs; unchecking Y unchecks all that need it; applying
//! closes the kept set ([`Scope::close`]).
//!
//! Block definitions, layers, styles and groups are not items: they are drawing tables, which a
//! partial apply keeps as the draft left them (an insert kept always finds its block), but for a
//! group's members, which follow the objects ([`crate::Session::ai_turn_apply_part`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadcraft_doc::{AssocSnap, Drawing, Entity, EntityKind, Handle};

use super::Applied;
use crate::ai_turn::TurnLedger;

/// What a draft did to an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    Added,
    Changed,
    Removed,
}

impl Mark {
    pub const ALL: [Mark; 3] = [Mark::Added, Mark::Changed, Mark::Removed];

    /// The sign drawn beside it, so it never reads by colour alone.
    pub fn symbol(self) -> &'static str {
        match self {
            Mark::Added => "+",
            Mark::Changed => "~",
            Mark::Removed => "−",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mark::Added => "added",
            Mark::Changed => "changed",
            Mark::Removed => "removed",
        }
    }
}

/// One change of a draft: the object's handle, what happened to it and its entity type
/// ([`EntityKind::type_name`]: "Line", "Dimension"…).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub handle: Handle,
    pub mark: Mark,
    pub kind: &'static str,
}

/// A draft's changes, and what keeping each needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    /// Added, then changed, then removed; each in handle order.
    pub items: Vec<Item>,
    at: HashMap<Handle, usize>,
    /// Keeping the key needs keeping each of these.
    needs: BTreeMap<Handle, BTreeSet<Handle>>,
    /// The other way: leaving the key out leaves each of these out.
    needed_by: BTreeMap<Handle, BTreeSet<Handle>>,
}

/// The objects `e` is bound to: an associative dimension's definition points' objects (and the
/// other line of an intersection), an associative hatch's boundary objects.
pub fn bound_to(e: &Entity) -> Vec<Handle> {
    let mut out = Vec::new();
    match &e.kind {
        EntityKind::Dimension(dim) => {
            for assoc in &dim.assoc {
                out.push(assoc.handle);
                if let AssocSnap::Intersection { other } = &assoc.snap {
                    out.push(*other);
                }
            }
        }
        EntityKind::Hatch(hatch) if hatch.associative => {
            out.extend(hatch.loops.iter().flat_map(|l| l.sources.iter().copied()));
        }
        _ => {}
    }
    out.retain(|h| *h != e.handle);
    out.sort_unstable();
    out.dedup();
    out
}

impl Scope {
    /// The items of the draft `ledger` recorded, with `now` the tab's drawing as it is, and the
    /// needs between them.
    pub fn of(ledger: &TurnLedger, now: &Drawing) -> Scope {
        let diff = ledger.summary();
        let mut scope = Scope::default();
        let current = |h: &Handle| now.model.get(*h).cloned().or_else(|| ledger.after().get(h).cloned().flatten());
        let was = |h: &Handle| ledger.before().get(h).cloned();
        for (mark, list) in [(Mark::Added, &diff.added), (Mark::Changed, &diff.changed), (Mark::Removed, &diff.erased)] {
            for h in list {
                let e = if mark == Mark::Removed { was(h) } else { current(h).or_else(|| was(h)) };
                let kind = e.map_or("Proxy", |e| e.kind.type_name());
                scope.at.insert(*h, scope.items.len());
                scope.items.push(Item { handle: *h, mark, kind });
            }
        }
        let mark_of = |h: &Handle, scope: &Scope| scope.at.get(h).and_then(|&i| scope.items.get(i)).map(|item| item.mark);
        let mut edges: Vec<(Handle, Handle)> = Vec::new();
        for item in &scope.items {
            if matches!(item.mark, Mark::Added | Mark::Changed)
                && let Some(e) = current(&item.handle)
            {
                for target in bound_to(&e) {
                    match mark_of(&target, &scope) {
                        Some(Mark::Added) => edges.push((item.handle, target)),
                        Some(Mark::Changed) => {
                            edges.push((item.handle, target));
                            // A changed binding follows the changed geometry both ways.
                            if item.mark == Mark::Changed {
                                edges.push((target, item.handle));
                            }
                        }
                        _ => {}
                    }
                }
            }
            if matches!(item.mark, Mark::Changed | Mark::Removed)
                && let Some(e) = was(&item.handle)
            {
                for target in bound_to(&e) {
                    if mark_of(&target, &scope) == Some(Mark::Removed) {
                        edges.push((target, item.handle));
                    }
                }
            }
        }
        for (from, to) in edges {
            if from != to {
                scope.needs.entry(from).or_default().insert(to);
                scope.needed_by.entry(to).or_default().insert(from);
            }
        }
        scope
    }

    pub fn item(&self, handle: Handle) -> Option<&Item> {
        self.at.get(&handle).and_then(|&i| self.items.get(i))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every item's handle.
    pub fn all(&self) -> BTreeSet<Handle> {
        self.items.iter().map(|item| item.handle).collect()
    }

    fn reach(edges: &BTreeMap<Handle, BTreeSet<Handle>>, from: &BTreeSet<Handle>) -> BTreeSet<Handle> {
        let mut seen = from.clone();
        let mut todo: Vec<Handle> = from.iter().copied().collect();
        while let Some(h) = todo.pop() {
            for next in edges.get(&h).into_iter().flatten() {
                if seen.insert(*next) {
                    todo.push(*next);
                }
            }
        }
        seen
    }

    /// What keeping `handle` keeps besides: all it needs, through what they need.
    pub fn needs(&self, handle: Handle) -> BTreeSet<Handle> {
        let mut all = Scope::reach(&self.needs, &BTreeSet::from([handle]));
        all.remove(&handle);
        all
    }

    /// What leaving `handle` out leaves out besides: all that needs it, through what needs them.
    pub fn needed_by(&self, handle: Handle) -> BTreeSet<Handle> {
        let mut all = Scope::reach(&self.needed_by, &BTreeSet::from([handle]));
        all.remove(&handle);
        all
    }

    /// `keep` (only handles of items count) and all it needs; the second, what the closure added,
    /// in the items' order.
    pub fn close(&self, keep: &BTreeSet<Handle>) -> (BTreeSet<Handle>, Vec<Handle>) {
        let wanted: BTreeSet<Handle> = keep.iter().filter(|h| self.at.contains_key(h)).copied().collect();
        let closed = Scope::reach(&self.needs, &wanted);
        let added = self.items.iter().map(|item| item.handle).filter(|h| closed.contains(h) && !wanted.contains(h)).collect();
        (closed, added)
    }

    /// How many of each kind `keep` holds.
    pub fn applied(&self, keep: &BTreeSet<Handle>) -> Applied {
        let mut applied = Applied::default();
        for item in self.items.iter().filter(|item| keep.contains(&item.handle)) {
            match item.mark {
                Mark::Added => applied.added += 1,
                Mark::Changed => applied.changed += 1,
                Mark::Removed => applied.removed += 1,
            }
        }
        applied
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use cadcraft_doc::{Common, DimAssoc, DimKind, DimMarks, Dimension, Line, Space};
    use cadcraft_geom::Vec3;

    use super::*;

    fn line(d: &mut Drawing, x: f64) -> Handle {
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x + 10.0, 0.0, 0.0) })).unwrap()
    }

    fn dim_on(d: &mut Drawing, target: Handle) -> Handle {
        let dim = Dimension {
            kind: DimKind::Aligned,
            defpt: Vec3::new(0.0, 5.0, 0.0),
            text_mid: Vec3::new(5.0, 5.0, 0.0),
            p13: Vec3::ZERO,
            p14: Vec3::new(10.0, 0.0, 0.0),
            p15: Vec3::ZERO,
            p16: Vec3::ZERO,
            text: String::new(),
            style: "Standard".into(),
            measurement: 10.0,
            text_rotation: 0.0,
            user_text_pos: false,
            block: None,
            overrides: serde_json::Map::new(),
            assoc: vec![DimAssoc { point: "p13".into(), handle: target, snap: AssocSnap::Start }],
            marks: DimMarks::default(),
        };
        d.add(&Space::Model, Common::default(), EntityKind::Dimension(dim)).unwrap()
    }

    fn ledger_of(base: &Arc<Drawing>, edit: impl FnOnce(&mut Drawing)) -> (TurnLedger, Arc<Drawing>) {
        let mut now = (**base).clone();
        edit(&mut now);
        let now = Arc::new(now);
        let mut ledger = TurnLedger::new(base.clone(), 0);
        ledger.record(base, &now);
        (ledger, now)
    }

    #[test]
    fn an_added_dimension_needs_the_added_line_it_is_bound_to() {
        let base = Arc::new(Drawing::default());
        let (mut l, mut dm) = (Handle(0), Handle(0));
        let (ledger, now) = ledger_of(&base, |d| {
            l = line(d, 0.0);
            dm = dim_on(d, l);
        });
        let scope = Scope::of(&ledger, &now);
        assert_eq!(scope.len(), 2);
        assert_eq!(scope.item(dm).unwrap().kind, "Dimension");
        assert_eq!(scope.needs(dm), BTreeSet::from([l]));
        assert!(scope.needs(l).is_empty(), "a line stands without its dimension");
        assert_eq!(scope.needed_by(l), BTreeSet::from([dm]));
        let (closed, added) = scope.close(&BTreeSet::from([dm]));
        assert_eq!((closed, added), (BTreeSet::from([l, dm]), vec![l]));
        assert_eq!(scope.applied(&BTreeSet::from([l, dm])), Applied { added: 2, changed: 0, removed: 0 });
    }

    #[test]
    fn a_changed_binding_and_its_changed_geometry_go_together() {
        let mut base = Drawing::default();
        let l = line(&mut base, 0.0);
        let dm = dim_on(&mut base, l);
        let base = Arc::new(base);
        let (ledger, now) = ledger_of(&base, |d| {
            let mut moved = (**d.model.get(l).unwrap()).clone();
            if let EntityKind::Line(line) = &mut moved.kind {
                line.b = Vec3::new(20.0, 0.0, 0.0);
            }
            d.model.replace(moved);
            let mut dim = (**d.model.get(dm).unwrap()).clone();
            if let EntityKind::Dimension(dim) = &mut dim.kind {
                dim.measurement = 20.0;
            }
            d.model.replace(dim);
        });
        let scope = Scope::of(&ledger, &now);
        assert_eq!(scope.needs(l), BTreeSet::from([dm]));
        assert_eq!(scope.needs(dm), BTreeSet::from([l]));
    }

    #[test]
    fn keeping_a_removed_line_keeps_its_dimension_removed() {
        let mut base = Drawing::default();
        let l = line(&mut base, 0.0);
        let dm = dim_on(&mut base, l);
        let other = line(&mut base, 50.0);
        let base = Arc::new(base);
        let (ledger, now) = ledger_of(&base, |d| {
            d.model.remove(l);
            d.model.remove(dm);
            d.model.remove(other);
        });
        let scope = Scope::of(&ledger, &now);
        assert!(scope.items.iter().all(|item| item.mark == Mark::Removed));
        assert_eq!(scope.needs(l), BTreeSet::from([dm]), "the dimension would come back bound to nothing");
        assert!(scope.needs(other).is_empty());
        assert_eq!(scope.close(&BTreeSet::from([l])).1, vec![dm]);
    }
}
