//! The model extent a sheet's view shows: the window asked for, plus the annotation `arch.apply`
//! drew around what is in it (grid bubbles and dimension chains, a plan's title), which lies
//! outside a region's bounds and would be cut off at the viewport's edge.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Drawing, entity_bounds};
use cadcraft_geom::Bounds2;
use cadcraft_render::paper::insunits_mm;

use super::super::arch::names::tag_ref;
use super::super::arch::plans;

/// Kinds whose objects all belong with any one of them in the window: a grid's axes, bubbles,
/// labels and dimensions share its id, as a dimension chain's parts share theirs.
const GROUPED: [&str; 2] = ["grid", "dims"];

const PLAN: &str = "plan";

/// How far, in mm, annotation may reach past the window and still be drawn with it, beside a
/// quarter of the window's larger side: an axis running on to another plan is cut there.
const REACH_MM: f64 = 3000.0;

pub(super) fn annotated(d: &Drawing, window: Bounds2) -> Bounds2 {
    let mm = 1.0 / insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let reach = window.expand(REACH_MM * mm + window.width().max(window.height()) / 4.0);
    let titled: BTreeSet<String> = plans(d).into_values().filter(|p| overlaps(&p.extent, &window)).map(|p| p.id).collect();
    let mut groups: BTreeMap<(String, String), (bool, Bounds2)> = BTreeMap::new();
    let mut out = window;
    for e in d.model.iter() {
        let Some(tag) = tag_ref(e) else { continue };
        if tag.kind == PLAN {
            if titled.contains(&tag.id) {
                out = out.union(&clipped(entity_bounds(d, e, 0), &reach));
            }
            continue;
        }
        if !GROUPED.contains(&tag.kind.as_str()) || tag.id.is_empty() {
            continue;
        }
        let b = entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let group = groups.entry((tag.kind, tag.id)).or_insert((false, Bounds2::EMPTY));
        group.0 |= b.intersects(&window);
        group.1 = group.1.union(&clipped(b, &reach));
    }
    groups.into_values().filter(|(meets, _)| *meets).fold(out, |acc, (_, b)| acc.union(&b))
}

/// Whether two boxes share some area; touching edges do not count.
fn overlaps(a: &Bounds2, b: &Bounds2) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

fn clipped(b: Bounds2, to: &Bounds2) -> Bounds2 {
    if b.is_empty() || !b.intersects(to) {
        return Bounds2::EMPTY;
    }
    Bounds2 { min: b.min.max(to.min), max: b.max.min(to.max) }
}
