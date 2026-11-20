//! ARCH_STALE: every entity tagged as a wall, opening, room or dimension chain that no longer lies
//! where its tag puts it (a face stretched, a door leaf dragged), so joins, cuts and checks leave
//! it out; one finding per object.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::Value;

use super::super::modify::coord;
use super::super::tag::read_tag;
use super::super::{covers, dims, opening, room, wall};
use super::{Report, Rule};

/// The kinds whose tag says where the object lies, so an entity can be judged out of place.
const KINDS: [&str; 4] = [wall::KIND, opening::KIND, room::KIND, dims::KIND];

/// The entities tagged as `kind` that do not lie where their tag puts them, by object id.
pub(crate) fn stale(doc: &Drawing, kind: &str) -> BTreeMap<String, Vec<Handle>> {
    let placed: HashSet<Handle> = match kind {
        wall::KIND => wall::wall_faces(doc).into_iter().map(|f| f.handle).collect(),
        opening::KIND => opening::members(doc, &wall::shapes(doc)).into_iter().map(|(h, _)| h).collect(),
        room::KIND => room::members(doc).into_iter().map(|(h, _)| h).collect(),
        dims::KIND => dims::members(doc).into_iter().map(|(h, _)| h).collect(),
        _ => return BTreeMap::new(),
    };
    let mut out: BTreeMap<String, Vec<Handle>> = BTreeMap::new();
    for e in doc.model.iter() {
        if placed.contains(&e.handle) {
            continue;
        }
        let Some((k, data)) = read_tag(&e.common) else { continue };
        if k != kind {
            continue;
        }
        if let Some(id) = data.get("id").and_then(Value::as_str) {
            out.entry(id.to_string()).or_default().push(e.handle);
        }
    }
    out
}

/// The middle of what `handles` cover: the point an `adopt` takes them back at.
pub(crate) fn centre(doc: &Drawing, handles: &[Handle]) -> Vec2 {
    bounds(doc, handles).center()
}

fn bounds(doc: &Drawing, handles: &[Handle]) -> Bounds2 {
    handles.iter().filter_map(|h| doc.model.get(*h)).fold(Bounds2::EMPTY, |b, e| b.union(&covers(doc, e)))
}

pub(super) fn report(doc: &Drawing, report: &mut Report) {
    for kind in KINDS {
        for (id, handles) in stale(doc, kind) {
            for h in &handles {
                if let Some(e) = doc.model.get(*h) {
                    report.examine(*h, &covers(doc, e));
                }
            }
            let at = bounds(doc, &handles).center();
            report.add(Rule::ArchStale, at, &handles, || {
                format!(
                    "{kind} `{id}` no longer lies where arch.apply drew it (edited by hand), so it is not joined, cut or checked; take it back with {{\"op\": \"adopt\", \"at\": [{}, {}]}} or redraw it",
                    coord(at.x),
                    coord(at.y)
                )
            });
        }
    }
}
