//! SECTION_STALE: a section or elevation drawn before the plans it was built from changed (its
//! tag's `inputs` hash no longer matches the building's). SECTION_UNPLACED: a tagged wall, opening,
//! stair, column, beam, slab or footing that lies on no plan, so sections leave it out.

use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, EntityKind, Handle};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::Value;

use super::super::section::model;
use super::super::section::{ELEVATION_KIND, KIND as SECTION_KIND};
use super::super::tag::read_tag;
use super::super::{beam, column, covers, footing, opening, plan, slab, stair, wall};
use super::{Report, Rule};

/// The view titles start so; the title's insertion is where a stale view is reported.
const TITLES: [&str; 2] = ["MẶT CẮT", "MẶT ĐỨNG"];

pub(super) fn stale(doc: &Drawing, report: &mut Report) {
    let views = tagged(doc, &[SECTION_KIND, ELEVATION_KIND]);
    if views.is_empty() {
        return;
    }
    // A building the plans cannot describe cannot be redrawn either; there is nothing to compare.
    let Ok(building) = model::building(doc) else { return };
    let now = format!("{:016x}", building.inputs);
    for ((kind, id), handles) in views {
        examine(doc, &handles, report);
        let drawn =
            handles.iter().find_map(|h| read_tag(&doc.model.get(*h)?.common)).and_then(|(_, d)| d.get("inputs")?.as_str().map(str::to_string));
        if drawn.as_deref() == Some(now.as_str()) {
            continue;
        }
        let at = title_at(doc, &handles);
        report.add(Rule::SectionStale, at, &handles, || format!("{kind} `{id}` was drawn before the plans changed; redraw it with `replace: true`"));
    }
}

pub(super) fn unplaced(doc: &Drawing, report: &mut Report) {
    let plans = plan::ordered(doc);
    if plans.is_empty() {
        return;
    }
    let on_a_plan = |given: Option<&str>, first: Vec2| match given {
        Some(id) => plans.iter().any(|p| p.id == id),
        None => plans.iter().any(|p| p.extent.contains(first)),
    };
    let shapes = wall::shapes(doc);
    let mut lost: Vec<(&str, String, Vec2)> = Vec::new();
    for shape in shapes.values() {
        let first = shape.path.first().copied().unwrap_or_default();
        if !on_a_plan(shape.plan.as_deref(), first) {
            lost.push((wall::KIND, shape.id.clone(), first));
        }
    }
    for (_, data) in opening::members(doc, &shapes) {
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        let Some((shape, at, _)) = opening::placed(&data, &shapes) else { continue };
        let first = shape.path.first().copied().unwrap_or_default();
        if !on_a_plan(shape.plan.as_deref(), first) && !lost.iter().any(|(k, i, _)| *k == opening::KIND && i == id) {
            lost.push((opening::KIND, id.to_string(), at));
        }
    }
    for st in stair::stairs(doc) {
        let first = st.layout.runs.first().map_or(Vec2::ZERO, |r| r.start);
        if !on_a_plan(st.plan.as_deref(), first) {
            lost.push((stair::KIND, st.id, first));
        }
    }
    for c in column::columns(doc) {
        if !on_a_plan(c.plan.as_deref(), c.at) {
            lost.push((column::KIND, c.id, c.at));
        }
    }
    for b in beam::beams(doc) {
        if !on_a_plan(b.plan.as_deref(), b.a) {
            lost.push((beam::KIND, b.id, b.a));
        }
    }
    for sl in slab::slabs(doc) {
        let first = sl.boundary.first().copied().unwrap_or_default();
        if !on_a_plan(sl.plan.as_deref(), first) {
            lost.push((slab::KIND, sl.id, first));
        }
    }
    for f in footing::footings(doc) {
        if !on_a_plan(f.plan.as_deref(), f.at) {
            lost.push((footing::KIND, f.id, f.at));
        }
    }
    if lost.is_empty() {
        return;
    }
    let handles = tagged(doc, &[wall::KIND, opening::KIND, stair::KIND, column::KIND, beam::KIND, slab::KIND, footing::KIND]);
    for (kind, id, at) in lost {
        let Some(of) = handles.get(&(kind.to_string(), id.clone())) else { continue };
        examine(doc, of, report);
        report.add(Rule::SectionUnplaced, at, of, || {
            format!("{kind} `{id}` belongs to no plan and is left out of sections; draw a `plan` that covers it")
        });
    }
}

/// The entities tagged as one of `kinds`, by kind and id.
pub(super) fn tagged(doc: &Drawing, kinds: &[&str]) -> BTreeMap<(String, String), Vec<Handle>> {
    let mut out: BTreeMap<(String, String), Vec<Handle>> = BTreeMap::new();
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if !kinds.contains(&kind.as_str()) {
            continue;
        }
        if let Some(id) = data.get("id").and_then(Value::as_str) {
            out.entry((kind, id.to_string())).or_default().push(e.handle);
        }
    }
    out
}

pub(super) fn examine(doc: &Drawing, handles: &[Handle], report: &mut Report) {
    for h in handles {
        if let Some(e) = doc.model.get(*h) {
            report.examine(*h, &covers(doc, e));
        }
    }
}

/// Where the view's title is inserted: its built-in title text, else the lowest INSERT (a
/// standard's title block stands under the view), else the middle of the view.
fn title_at(doc: &Drawing, handles: &[Handle]) -> Vec2 {
    let entities: Vec<_> = handles.iter().filter_map(|h| doc.model.get(*h)).collect();
    let text = entities.iter().find_map(|e| match &e.kind {
        EntityKind::Text(t) if TITLES.iter().any(|title| t.value.starts_with(title)) => Some(t.insert.xy()),
        _ => None,
    });
    let block = || {
        entities
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Insert(i) => Some(i.insert.xy()),
                _ => None,
            })
            .min_by(|a, b| a.y.total_cmp(&b.y))
    };
    text.or_else(block).unwrap_or_else(|| entities.iter().fold(Bounds2::EMPTY, |b, e| b.union(&covers(doc, e))).center())
}
