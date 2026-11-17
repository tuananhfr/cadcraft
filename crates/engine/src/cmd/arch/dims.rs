//! The `dims` op, and the dimension chains grids draw too: linear dimensions made the way
//! DIMLINEAR makes them (current dimension style and overrides, associative under DIMASSOC).

use cadcraft_doc::{Dimension, Drawing, EntityKind, Handle, Space};
use cadcraft_geom::{EPS, Vec2, Vec3};

use super::ops::Dims;
use super::{Build, Ctx, Role, invalid, point};
use crate::Result;
use crate::assoc::SnapIndex;
use crate::cmd::annotate::linear_kind;

/// Most points one chain dimensions.
const MAX_POINTS: usize = 500;

impl Build for Dims {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        if self.points.len() < 2 {
            return Err(invalid("`points` needs at least two points"));
        }
        if self.points.len() > MAX_POINTS {
            return Err(invalid(format!("`points` holds more than {MAX_POINTS} points")));
        }
        let pts = self.points.iter().map(|p| point("points", *p)).collect::<Result<Vec<_>>>()?;
        if !(self.offset.is_finite() && self.offset.abs() <= super::LIMIT) {
            return Err(invalid("`offset` must be a finite number"));
        }
        chain(cx, &pts, self.offset, self.overall)
    }
}

/// Linear dimensions between consecutive `pts` along first → last, their line `offset` from the
/// points (positive to the left of that direction), plus one first-to-last dimension further out
/// when `overall`.
pub(crate) fn chain(cx: &mut Ctx, pts: &[Vec2], offset: f64, overall: bool) -> Result<Vec<Handle>> {
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { return Err(invalid("`points` needs at least two points")) };
    let length = first.dist(last);
    if length <= EPS {
        return Err(invalid("the first and last points are at the same place"));
    }
    let along = (last - first).normalized();
    let normal = along.perp();
    let mut previous = 0.0;
    for (i, p) in pts.iter().enumerate().skip(1) {
        let t = (*p - first).dot(along);
        if t <= previous + EPS {
            return Err(invalid(format!("point {i} does not lie further along first → last than point {}", i - 1)));
        }
        previous = t;
    }
    let rotation = along.angle();
    // Dimensions add no snap candidates, so one index serves the whole chain.
    let snaps = assoc(cx.doc).then(|| SnapIndex::new(cx.doc, &Space::Model));
    let mut pairs: Vec<(Vec2, Vec2, f64)> = pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?, offset))).collect();
    if overall {
        // Out by half the offset (at least a twentieth of the chain), on the offset's side.
        let further = (offset.abs() * 0.5).max(length * 0.05);
        pairs.push((first, last, offset + further.copysign(offset)));
    }
    let mut out = Vec::with_capacity(pairs.len());
    for (a, b, off) in pairs {
        // The dimension line passes through `at`, `off` from the first point.
        let at = b + normal * (off - (b - first).dot(normal));
        let mut dm = linear(cx.doc, a, b, at, rotation);
        if let Some(snaps) = &snaps {
            dm.assoc = snaps.auto_assoc(&[("p13", a), ("p14", b)]);
        }
        out.push(cx.add(Role::Dims, EntityKind::Dimension(dm))?);
    }
    Ok(out)
}

fn assoc(d: &Drawing) -> bool {
    d.header.i64("DIMASSOC", 2) != 0
}

/// A rotated linear dimension of `p1`–`p2` with its line through `at`, as DIMLINEAR builds it.
fn linear(d: &Drawing, p1: Vec2, p2: Vec2, at: Vec2, rotation: f64) -> Dimension {
    Dimension {
        kind: linear_kind(p1, p2, at, Some(rotation), false),
        defpt: at.to3(0.0),
        text_mid: Vec3::ZERO,
        p13: p1.to3(0.0),
        p14: p2.to3(0.0),
        p15: Vec3::ZERO,
        p16: Vec3::ZERO,
        text: String::new(),
        style: d.header.str("DIMSTYLE", "Standard"),
        measurement: 0.0,
        text_rotation: 0.0,
        user_text_pos: false,
        block: None,
        overrides: d.dim_overrides(),
        assoc: Vec::new(),
        marks: Default::default(),
    }
}
