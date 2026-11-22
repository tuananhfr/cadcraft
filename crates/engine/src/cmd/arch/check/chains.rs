//! DIM_CHAIN_SUM: an overall linear dimension whose value is not the sum of the chain of linear
//! dimensions that runs from its first to its last point on a line parallel to it.

use std::f64::consts::PI;

use cadcraft_doc::{DimKind, Dimension, Drawing, EntityKind, Handle};
use cadcraft_geom::{Bounds2, Vec2};

use super::super::covers;
use super::dims::numbers;
use super::{Report, Rule, num};

/// Rotations this close, in radians, measure along one direction.
const SAME_ROTATION: f64 = 1e-6;

/// A linear dimension as a chain sees it.
struct Measured {
    handle: Handle,
    bounds: Bounds2,
    rotation: f64,
    value: f64,
    p13: Vec2,
    p14: Vec2,
    defpt: Vec2,
}

/// A dimension of one direction: it measures from `start` to `end` along that direction, and its
/// dimension line is the `line`-th across it.
struct Placed {
    at: usize,
    across: f64,
    line: usize,
    start: f64,
    end: f64,
}

/// Every model-space overall dimension that differs by more than 1 mm from the chain beside it.
/// User dimensions are judged too: a wrong overall misleads whoever reads the drawing.
pub(super) fn sums(doc: &Drawing, per_mm: f64, report: &mut Report) {
    let mut dims = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        let DimKind::Linear { rotation } = dm.kind else { continue };
        let b = covers(doc, e);
        report.examine(e.handle, &b);
        let Some(value) = displayed(doc, dm) else { continue };
        if rotation.is_finite() {
            dims.push(Measured {
                handle: e.handle,
                bounds: b,
                rotation: folded(rotation),
                value,
                p13: dm.p13.xy(),
                p14: dm.p14.xy(),
                defpt: dm.defpt.xy(),
            });
        }
    }
    dims.sort_by(|a, b| a.rotation.total_cmp(&b.rotation));
    let mut from = 0;
    while from < dims.len() {
        let mut to = from + 1;
        while dims.get(to).zip(dims.get(to - 1)).is_some_and(|(d, prev)| d.rotation - prev.rotation <= SAME_ROTATION) {
            to += 1;
        }
        if let Some(group) = dims.get(from..to) {
            judge(group, per_mm, report);
        }
        from = to;
    }
}

/// A rotation as a direction without sense, from −[`SAME_ROTATION`] up to π − [`SAME_ROTATION`].
fn folded(rotation: f64) -> f64 {
    let r = rotation.rem_euclid(PI);
    if r >= PI - SAME_ROTATION { r - PI } else { r }
}

/// The overalls among dimensions measuring along one direction.
fn judge(group: &[Measured], tol: f64, report: &mut Report) {
    let Some(first) = group.first() else { return };
    let along = Vec2::from_angle(first.rotation);
    let across = along.perp();
    let mut placed: Vec<Placed> = group
        .iter()
        .enumerate()
        .map(|(at, d)| {
            let (a, b) = (d.p13.dot(along), d.p14.dot(along));
            Placed { at, across: d.defpt.dot(across), line: 0, start: a.min(b), end: a.max(b) }
        })
        .collect();
    // Dimension lines closer than the tolerance are one line.
    placed.sort_by(|p, q| p.across.total_cmp(&q.across));
    let (mut line, mut previous) = (0, None);
    for p in &mut placed {
        if previous.is_some_and(|q: f64| p.across - q > tol) {
            line += 1;
        }
        p.line = line;
        previous = Some(p.across);
    }
    placed.sort_by(|p, q| p.line.cmp(&q.line).then(p.start.total_cmp(&q.start)));
    let mut by_start: Vec<&Placed> = placed.iter().collect();
    by_start.sort_by(|p, q| p.start.total_cmp(&q.start));
    for overall in &placed {
        let from = by_start.partition_point(|p| p.start < overall.start - tol);
        let mut lines: Vec<usize> = by_start
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(|p| p.start <= overall.start + tol)
            .map(|p| p.line)
            .filter(|l| *l != overall.line)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        for l in lines {
            let members = placed.get(placed.partition_point(|p| p.line < l)..placed.partition_point(|p| p.line <= l)).unwrap_or_default();
            let (Some(chain), Some(o)) = (chain(members, overall, tol), group.get(overall.at)) else { continue };
            let dims: Vec<&Measured> = chain.iter().filter_map(|p| group.get(p.at)).collect();
            let sum: f64 = dims.iter().map(|d| d.value).sum();
            if (o.value - sum).abs() <= tol {
                continue;
            }
            let handles: Vec<Handle> = std::iter::once(o.handle).chain(dims.iter().map(|d| d.handle)).collect();
            let at = report.anchor(&o.bounds);
            report.add(Rule::DimChainSum, at, &handles, || {
                format!("the chain of {} dimensions sums to {}, but the overall dimension reads {}", dims.len(), num(sum), num(o.value))
            });
        }
    }
}

/// The dimensions of one line (sorted by start) that run end to end from the overall's first
/// point to its last, joins within `tol`; none when they leave a gap or overlap on the way, or
/// when one dimension alone spans it.
fn chain<'a>(members: &'a [Placed], overall: &Placed, tol: f64) -> Option<Vec<&'a Placed>> {
    let from = members.partition_point(|p| p.start < overall.start - tol);
    let mut reached = overall.start;
    let mut out = Vec::new();
    for p in members.get(from..)? {
        if (p.start - reached).abs() > tol || p.end > overall.end + tol {
            return None;
        }
        out.push(p);
        reached = p.end;
        if (reached - overall.end).abs() <= tol {
            return (out.len() > 1).then_some(out);
        }
    }
    None
}

/// The value a dimension shows: its text override when that is a plain number, else what it
/// measures.
fn displayed(doc: &Drawing, dm: &Dimension) -> Option<f64> {
    let style = doc.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
    let measured = cadcraft_render::dimension_geometry(dm, &style, 1.0).measurement * style.linear_factor;
    if !measured.is_finite() {
        return None;
    }
    let written = cadcraft_fonts::plain_mtext(&dm.text);
    let written = written.trim();
    let plain = written.chars().any(|c| c.is_ascii_digit()) && written.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
    if !plain {
        return Some(measured);
    }
    // "9.100" reads as 9100 or 9.1: the reading nearer the measurement is the one meant.
    numbers(written).into_iter().min_by(|a, b| (a - measured).abs().total_cmp(&(b - measured).abs())).or(Some(measured))
}
