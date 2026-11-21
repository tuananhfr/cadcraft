//! Grid axes of a drawing: the long centre lines (or lines on an axis layer) a customer drew, each
//! labelled by the short text or bubble attribute just past one of its ends; and the axis lines of
//! the grids `arch.apply` drew, named by their grid.

use std::collections::{HashMap, HashSet};

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, Text, VAlign};
use cadcraft_geom::{Bounds2, Vec2};
use cadcraft_render::paper::insunits_mm;
use serde_json::Value;

use super::super::grid::GRID_KIND;
use super::super::names::{Axis as Dir, upright_or_level};
use super::super::tag::{ADOPTED, read_tag};
use super::layers::fold;
use crate::cmd::inquiry::leaves::{Leaf, leaves};
use crate::cmd::inquiry::readable::{readable, readable_mtext};

/// Shortest axis, in mm: shorter centre lines are door swings, symmetry marks, column centres.
const MIN_LENGTH_MM: f64 = 3000.0;

/// How far past an axis end, in mm, its label may sit.
const LABEL_REACH_MM: f64 = 1500.0;

/// Labels are axis names (`B`, `12`, `C'`), never words.
const MAX_LABEL_CHARS: usize = 3;

/// Folded words of the layers that hold axes, whatever their linetype.
const AXIS_WORDS: [&str; 3] = ["GRID", "TRUC", "AXIS"];

const CENTRE_LINETYPES: [&str; 3] = ["CENTER", "DASHDOT", "PHANTOM"];
const HIDDEN_LINETYPES: [&str; 2] = ["HIDDEN", "DASHED"];

/// How far a grid axis line may be off its tag, as a part of its largest coordinate: the scale
/// 1 ± 1e-9 the follow pass keeps through a rigid move.
const REL_TOL: f64 = 1e-9;

/// Objects the walk visits at most, as `drawing.query` with `blocks: true`.
const VISIT_BUDGET: usize = 200_000;

/// One grid axis, from `a` to `b` as drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Axis {
    /// `<grid id>:<label>` for an axis of a grid `arch.apply` drew.
    pub id: Option<String>,
    pub label: Option<String>,
    pub a: Vec2,
    pub b: Vec2,
    pub layer: String,
    /// A nested axis keeps its definition's handle, which selects nothing.
    pub handle: Handle,
    pub nested: bool,
}

/// A short text that may name an axis.
struct Label {
    at: Vec2,
    text: String,
}

/// The axes whose line meets `window`, nested ones included (`nested: true`). Axis lines of an
/// `arch.apply` grid are listed once, with their id; those of a grid edited by hand are detected
/// like the user's.
pub(crate) fn axes(d: &Drawing, window: Option<Bounds2>) -> Vec<Axis> {
    let mm = 1.0 / insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let mut out = tagged(d);
    let listed: HashSet<Handle> = out.iter().map(|a| a.handle).collect();
    let mut found: Vec<Axis> = Vec::new();
    let mut labels: Vec<Label> = Vec::new();
    // The effective linetype of each reference walked, for the BYBLOCK objects inside it.
    let mut byblock: HashMap<Handle, String> = HashMap::new();
    let mut budget = VISIT_BUDGET;
    leaves(d, &d.model, &mut budget, &mut |leaf| {
        let e = &*leaf.entity;
        match &e.kind {
            EntityKind::Line(l) => {
                let (a, b) = (l.a.xy(), l.b.xy());
                let tagged_here = leaf.path.is_empty() && listed.contains(&e.handle);
                if !tagged_here
                    && a.is_finite()
                    && b.is_finite()
                    && a.dist(b) >= MIN_LENGTH_MM * mm
                    && is_axis(&leaf.layer, &effective_linetype(d, &leaf, &byblock))
                {
                    found.push(Axis { id: None, label: None, a, b, layer: leaf.layer.clone(), handle: e.handle, nested: !leaf.path.is_empty() });
                }
            }
            EntityKind::Insert(ins) => {
                for at in ins.attribs.iter().filter(|at| !at.invisible) {
                    push_label(&mut labels, anchor(&at.text), &readable(d, &at.text.value, Some(&at.text.style)).text);
                }
                let linetype = effective_linetype(d, &leaf, &byblock);
                byblock.insert(e.handle, linetype);
            }
            EntityKind::Text(t) => push_label(&mut labels, anchor(t), &readable(d, &t.value, Some(&t.style)).text),
            EntityKind::MText(t) => push_label(&mut labels, t.insert.xy(), &readable_mtext(d, &t.contents, Some(&t.style)).text),
            _ => {}
        }
    });
    let reach = LABEL_REACH_MM * mm;
    for axis in &mut found {
        axis.label = label_of(axis.a, axis.b, &labels, reach);
    }
    out.extend(found);
    if let Some(w) = window {
        out.retain(|a| Bounds2::new(a.a, a.b).intersects(&w));
    }
    out
}

/// The axis lines of the grids `arch.apply` drew that still lie where their tags put them.
fn tagged(d: &Drawing) -> Vec<Axis> {
    let mut lines: Vec<(String, Axis)> = Vec::new();
    let mut edited: HashSet<String> = HashSet::new();
    for e in d.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        // Only the axis lines carry `axis`; the grid's bubbles, labels and dimensions share its tag without one.
        let (true, Some(grid), Some(label)) = (kind == GRID_KIND, data.get("id").and_then(Value::as_str), data.get("axis").and_then(Value::as_str))
        else {
            continue;
        };
        match &e.kind {
            EntityKind::Line(l) if in_place(&data, l.a.xy(), l.b.xy()) => {
                let axis = Axis {
                    id: Some(format!("{grid}:{label}")),
                    label: Some(label.to_string()),
                    a: l.a.xy(),
                    b: l.b.xy(),
                    layer: e.common.layer.clone(),
                    handle: e.handle,
                    nested: false,
                };
                lines.push((grid.to_string(), axis));
            }
            _ => {
                edited.insert(grid.to_string());
            }
        }
    }
    lines.into_iter().filter(|(grid, _)| !edited.contains(grid)).map(|(_, axis)| axis).collect()
}

/// Whether the line from `a` to `b` is the line x = `at` (`dir` x) or y = `at` (`dir` y) its tag says.
/// A user's axis `adopt` tagged may lean a little: its mean coordinate is `at`.
fn in_place(data: &Value, a: Vec2, b: Vec2) -> bool {
    let (Some(dir), Some(at)) = (data.get("dir").and_then(Value::as_str), data.get("at").and_then(Value::as_f64)) else { return false };
    let tol = REL_TOL * (1.0 + at.abs().max(a.x.abs()).max(a.y.abs()).max(b.x.abs()).max(b.y.abs()));
    if data.get(ADOPTED) == Some(&Value::Bool(true)) {
        return upright_or_level(a, b).is_some_and(|(axis, mean)| {
            let along = matches!((dir, axis), ("x", Dir::X) | ("y", Dir::Y));
            along && (mean - at).abs() <= tol
        });
    }
    match dir {
        "x" => (a.x - at).abs() <= tol && (b.x - at).abs() <= tol,
        "y" => (a.y - at).abs() <= tol && (b.y - at).abs() <= tol,
        _ => false,
    }
}

/// An object's linetype as drawn: its own, else its layer's (BYLAYER), else its reference's (BYBLOCK).
fn effective_linetype(d: &Drawing, leaf: &Leaf, byblock: &HashMap<Handle, String>) -> String {
    let own = leaf.entity.common.linetype.trim();
    if own.eq_ignore_ascii_case("ByLayer") || own.is_empty() {
        d.layer(&leaf.layer).map_or_else(|| "Continuous".to_string(), |l| l.linetype.clone())
    } else if own.eq_ignore_ascii_case("ByBlock") {
        // At the top level BYBLOCK draws continuous.
        leaf.path.last().and_then(|h| byblock.get(h)).cloned().unwrap_or_else(|| "Continuous".to_string())
    } else {
        own.to_string()
    }
}

/// A line in a centre-line type, or on an axis layer in any type but a hidden one.
fn is_axis(layer: &str, linetype: &str) -> bool {
    let lt = linetype.trim().to_ascii_uppercase();
    if HIDDEN_LINETYPES.iter().any(|h| lt.starts_with(h)) {
        return false;
    }
    is_centre_linetype(linetype) || {
        let name = fold(layer);
        AXIS_WORDS.iter().any(|w| name.contains(w))
    }
}

/// `CENTER*`, `DASHDOT*`, `PHANTOM*` and the ISO dash-dot types `ACAD_ISO04W100`…`ACAD_ISO10W100`.
fn is_centre_linetype(name: &str) -> bool {
    let n = name.trim().to_ascii_uppercase();
    let iso = n.strip_prefix("ACAD_ISO").and_then(|r| r.strip_suffix("W100")).and_then(|k| k.parse::<u32>().ok());
    CENTRE_LINETYPES.iter().any(|p| n.starts_with(p)) || iso.is_some_and(|k| (4..=10).contains(&k))
}

/// Where a text sits: its alignment point once justified, else its insertion point.
pub(super) fn anchor(t: &Text) -> Vec2 {
    match (t.halign, t.valign, t.align_pt) {
        (HAlign::Left, VAlign::Baseline, _) | (_, _, None) => t.insert.xy(),
        (HAlign::Aligned | HAlign::Fit, _, Some(p)) => t.insert.xy().mid(p.xy()),
        (_, _, Some(p)) => p.xy(),
    }
}

fn push_label(labels: &mut Vec<Label>, at: Vec2, text: &str) {
    let text = text.trim();
    if at.is_finite() && (1..=MAX_LABEL_CHARS).contains(&text.chars().count()) {
        labels.push(Label { at, text: text.to_string() });
    }
}

/// The label nearest an end of the axis from `a` to `b` among those past that end within `reach`.
fn label_of(a: Vec2, b: Vec2, labels: &[Label], reach: f64) -> Option<String> {
    let len = a.dist(b);
    let u = (b - a) * (1.0 / len);
    labels
        .iter()
        .filter_map(|l| {
            let s = (l.at - a).dot(u);
            let gap = if s < 0.0 {
                l.at.dist(a)
            } else if s > len {
                l.at.dist(b)
            } else {
                return None;
            };
            (gap <= reach).then_some((gap, l))
        })
        .min_by(|p, q| p.0.total_cmp(&q.0))
        .map(|(_, l)| l.text.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centre_linetypes_are_told_from_hidden_ones() {
        for name in ["CENTER", "center2", "CENTERX2", "DASHDOT", "PHANTOM2", "ACAD_ISO04W100", "ACAD_ISO10W100"] {
            assert!(is_centre_linetype(name), "{name}");
        }
        for name in ["HIDDEN", "DASHED", "Continuous", "ACAD_ISO02W100", "ACAD_ISO11W100"] {
            assert!(!is_centre_linetype(name), "{name}");
        }
        assert!(!is_axis("A-GRID", "HIDDEN2"));
        assert!(is_axis("Lưới trục", "Continuous"));
    }

    #[test]
    fn a_label_beside_the_axis_is_not_past_its_end() {
        let labels = [Label { at: Vec2::new(500.0, 5000.0), text: "C".into() }];
        assert_eq!(label_of(Vec2::new(0.0, 0.0), Vec2::new(0.0, 10000.0), &labels, 1500.0), None);
    }
}
