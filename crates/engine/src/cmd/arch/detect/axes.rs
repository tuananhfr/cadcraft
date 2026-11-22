//! Grid axes of a drawing: the long centre lines (or lines on an axis layer) a customer drew, each
//! labelled by the short text or bubble attribute just past one of its ends, and the shorter ones
//! that end at a bubble, labelled by it; and the axis lines of the grids `arch.apply` drew, named
//! by their grid.

use std::collections::{HashMap, HashSet};

use cadcraft_doc::{DashElement, Drawing, EntityKind, HAlign, Handle, Text, VAlign, entity_bounds};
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

/// A folded word of a layer name that marks axes only standing alone (`KT-AX`), since many
/// names hold the letters.
const AXIS_TOKEN: &str = "AX";

/// A bubble's label: one or two characters (`B`, `12`, `C'`).
const MAX_BUBBLE_CHARS: usize = 2;

/// Largest bubble radius, in mm: a bigger reference is a plan or a title block, not a bubble.
const MAX_BUBBLE_MM: f64 = 1500.0;

/// How far from a bubble's centre an axis end may stop, in bubble radii: inside it, on its edge or
/// just short of it.
const BUBBLE_REACH: f64 = 2.0;

/// Shortest axis ending at a bubble, in bubble radii, so the strokes of a bubble drawn on the axis
/// layer are not axes of their own.
const BUBBLE_MIN_LENGTH: f64 = 3.0;

/// How far from a circle's centre its label may sit, in radii.
const CIRCLE_LABEL_REACH: f64 = 1.25;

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

/// A short text that may name an axis, and the reference it is an attribute or a text of.
struct Label {
    at: Vec2,
    text: String,
    of: Option<usize>,
}

/// A circle or a small block reference holding a label: the end an axis is drawn to.
struct Bubble {
    at: Vec2,
    radius: f64,
    label: String,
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
    let mut circles: Vec<(Vec2, f64)> = Vec::new();
    // The bounds of each reference walked, and which one the contents on a path belong to: the
    // walk visits a reference just before its contents.
    let mut refs: Vec<Bounds2> = Vec::new();
    let mut opened: HashMap<Vec<Handle>, usize> = HashMap::new();
    // The effective linetype of each reference walked, for the BYBLOCK objects inside it.
    let mut byblock: HashMap<Handle, String> = HashMap::new();
    let mut budget = VISIT_BUDGET;
    leaves(d, &d.model, &mut budget, &mut |leaf| {
        let e = &*leaf.entity;
        let of = opened.get(&leaf.path).copied();
        match &e.kind {
            EntityKind::Line(l) => {
                let (a, b) = (l.a.xy(), l.b.xy());
                let tagged_here = leaf.path.is_empty() && listed.contains(&e.handle);
                if !tagged_here
                    && a.is_finite()
                    && b.is_finite()
                    && a.dist(b) > 0.0
                    && is_axis(d, &leaf.layer, &effective_linetype(d, &leaf, &byblock))
                {
                    found.push(Axis { id: None, label: None, a, b, layer: leaf.layer.clone(), handle: e.handle, nested: !leaf.path.is_empty() });
                }
            }
            EntityKind::Circle(c) if c.center.xy().is_finite() && c.radius.is_finite() && c.radius > 0.0 => circles.push((c.center.xy(), c.radius)),
            EntityKind::Insert(ins) => {
                let own = refs.len();
                refs.push(entity_bounds(d, e, 0));
                opened.insert([leaf.path.as_slice(), &[e.handle]].concat(), own);
                for at in ins.attribs.iter().filter(|at| !at.invisible) {
                    push_label(&mut labels, anchor(&at.text), &readable(d, &at.text.value, Some(&at.text.style)).text, Some(own));
                }
                let linetype = effective_linetype(d, &leaf, &byblock);
                byblock.insert(e.handle, linetype);
            }
            EntityKind::Text(t) => push_label(&mut labels, anchor(t), &readable(d, &t.value, Some(&t.style)).text, of),
            EntityKind::MText(t) => push_label(&mut labels, t.insert.xy(), &readable_mtext(d, &t.contents, Some(&t.style)).text, of),
            _ => {}
        }
    });
    let bubbles = bubbles(&labels, &circles, &refs, MAX_BUBBLE_MM * mm);
    let reach = LABEL_REACH_MM * mm;
    found.retain_mut(|axis| match bubble_at(axis.a, axis.b, &bubbles) {
        Some(bubble) => {
            axis.label = Some(bubble.label.clone());
            true
        }
        None if axis.a.dist(axis.b) >= MIN_LENGTH_MM * mm => {
            axis.label = label_of(axis.a, axis.b, &labels, reach);
            true
        }
        None => false,
    });
    out.extend(found);
    if let Some(w) = window {
        out.retain(|a| Bounds2::new(a.a, a.b).intersects(&w));
    }
    out
}

/// The bubbles: each circle up to `max_radius` with a label of one or two characters at its
/// centre, and each reference that small holding such a label as an attribute or a text.
fn bubbles(labels: &[Label], circles: &[(Vec2, f64)], refs: &[Bounds2], max_radius: f64) -> Vec<Bubble> {
    let short = |l: &&Label| l.text.chars().count() <= MAX_BUBBLE_CHARS;
    let mut out: Vec<Bubble> = circles
        .iter()
        .filter(|(_, r)| *r <= max_radius)
        .filter_map(|(at, radius)| {
            let label = labels
                .iter()
                .filter(short)
                .filter(|l| l.at.dist(*at) <= radius * CIRCLE_LABEL_REACH)
                .min_by(|p, q| p.at.dist(*at).total_cmp(&q.at.dist(*at)))?;
            Some(Bubble { at: *at, radius: *radius, label: label.text.clone() })
        })
        .collect();
    for (i, b) in refs.iter().enumerate().filter(|(_, b)| !b.is_empty()) {
        let radius = b.width().max(b.height()) / 2.0;
        if !(radius > 0.0 && radius <= max_radius) {
            continue;
        }
        if let Some(label) = labels.iter().filter(short).find(|l| l.of == Some(i)) {
            out.push(Bubble { at: b.center(), radius, label: label.text.clone() });
        }
    }
    out
}

/// The bubble nearest an end of the line from `a` to `b` that the end stops at, when the line is
/// long enough to be an axis drawn to it.
fn bubble_at(a: Vec2, b: Vec2, bubbles: &[Bubble]) -> Option<&Bubble> {
    let len = a.dist(b);
    bubbles
        .iter()
        .filter(|bub| len >= bub.radius * BUBBLE_MIN_LENGTH)
        .filter_map(|bub| {
            let gap = bub.at.dist(a).min(bub.at.dist(b));
            (gap <= bub.radius * BUBBLE_REACH).then_some((gap / bub.radius, bub))
        })
        .min_by(|p, q| p.0.total_cmp(&q.0))
        .map(|(_, bub)| bub)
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

/// A line in a centre-line or dash-dot type, or on an axis layer in any type but a hidden one.
fn is_axis(d: &Drawing, layer: &str, linetype: &str) -> bool {
    let lt = linetype.trim().to_ascii_uppercase();
    if HIDDEN_LINETYPES.iter().any(|h| lt.starts_with(h)) {
        return false;
    }
    is_centre_linetype(linetype) || is_dash_dot(d, linetype) || is_axis_layer(layer)
}

pub(super) fn is_axis_layer(layer: &str) -> bool {
    let name = fold(layer);
    AXIS_WORDS.iter().any(|w| name.contains(w)) || name.split(|c: char| !c.is_alphanumeric()).any(|t| t == AXIS_TOKEN)
}

/// A linetype of the drawing whose pattern holds a dot and a dash, whatever it is called: customers
/// name their axis linetypes freely.
fn is_dash_dot(d: &Drawing, name: &str) -> bool {
    d.linetype(name.trim()).is_some_and(|lt| {
        let plain = |e: &&DashElement| e.text.is_none() && e.shape.is_none();
        let dot = lt.pattern.iter().filter(plain).any(|e| e.length.abs() < 1e-9);
        let dash = lt.pattern.iter().filter(plain).any(|e| e.length > 1e-9);
        dot && dash
    })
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

fn push_label(labels: &mut Vec<Label>, at: Vec2, text: &str, of: Option<usize>) {
    let text = text.trim();
    if at.is_finite() && (1..=MAX_LABEL_CHARS).contains(&text.chars().count()) {
        labels.push(Label { at, text: text.to_string(), of });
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
        let d = Drawing::default();
        assert!(!is_axis(&d, "A-GRID", "HIDDEN2"));
        assert!(is_axis(&d, "Lưới trục", "Continuous"));
        assert!(is_axis(&d, "KT-AX", "Continuous") && is_axis(&d, "ax", "Continuous"));
        assert!(!is_axis(&d, "MAX-HEIGHT", "Continuous") && !is_axis(&d, "TAXI", "Continuous"));
    }

    #[test]
    fn a_label_beside_the_axis_is_not_past_its_end() {
        let labels = [Label { at: Vec2::new(500.0, 5000.0), text: "C".into(), of: None }];
        assert_eq!(label_of(Vec2::new(0.0, 0.0), Vec2::new(0.0, 10000.0), &labels, 1500.0), None);
    }
}
