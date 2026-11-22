//! GRID_LABEL: grid axes of one grid and direction that share a label, and axis labels holding a
//! letter the drafting standard skips.

use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::Bounds2;
use serde_json::Value;

use super::super::covers;
use super::super::grid::GRID_KIND;
use super::super::tag::read_tag;
use super::{Report, Rule, quote};

/// The letters left out of grid labels when the standard names none: they read as 1 and 0.
pub(crate) const DEFAULT_SKIP: [&str; 2] = ["I", "O"];

struct Axis {
    handle: Handle,
    bounds: Bounds2,
    label: String,
}

/// Every axis line a grid tags, the ones `adopt` took included, judged within its own grid: plans
/// side by side may each have a grid labelled 1, 2, 3.
pub(super) fn labels(doc: &Drawing, skip: &[String], report: &mut Report) {
    let mut grids: BTreeMap<(String, String), Vec<Axis>> = BTreeMap::new();
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        let text = |key: &str| data.get(key).and_then(Value::as_str).map(str::to_string);
        // Only the axis lines carry `axis`; the grid's bubbles, labels and dimensions share its tag without one.
        let (true, Some(id), Some(dir), Some(label)) = (kind == GRID_KIND, text("id"), text("dir"), text("axis")) else { continue };
        let b = covers(doc, e);
        report.examine(e.handle, &b);
        grids.entry((id, dir)).or_default().push(Axis { handle: e.handle, bounds: b, label: label.trim().to_string() });
    }
    for axes in grids.values() {
        let mut by_label: BTreeMap<&str, Vec<&Axis>> = BTreeMap::new();
        for a in axes {
            by_label.entry(a.label.as_str()).or_default().push(a);
        }
        for (label, same) in by_label.into_iter().filter(|(_, same)| same.len() > 1) {
            let handles: Vec<Handle> = same.iter().map(|a| a.handle).collect();
            let at = report.anchor(&same.iter().fold(Bounds2::EMPTY, |b, a| b.union(&a.bounds)));
            report.add(Rule::GridLabel, at, &handles, || format!("grid label `{}` is used twice", quote(label)));
        }
        for a in axes {
            let Some(letter) = skipped_letter(&a.label, skip) else { continue };
            let at = report.anchor(&a.bounds);
            report.add(Rule::GridLabel, at, &[a.handle], || {
                format!("grid label `{}` uses the letter {}, which the standard skips", quote(&a.label), quote(letter))
            });
        }
    }
}

/// The letter of `skip` that `label` holds, compared without case; a blank entry skips nothing.
pub(crate) fn skipped_letter<'a, S: AsRef<str>>(label: &str, skip: &'a [S]) -> Option<&'a str> {
    let upper = label.to_uppercase();
    skip.iter().map(|s| s.as_ref().trim()).filter(|s| !s.is_empty()).find(|s| upper.contains(&s.to_uppercase()))
}
