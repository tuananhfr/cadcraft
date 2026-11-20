//! The `dims` op, and the dimension chains grids draw too: linear dimensions made the way
//! DIMLINEAR makes them (in the batch's dimension style, associative under DIMASSOC), tagged so
//! `drawing.check` judges them and leaves the user's own dimensions alone.

use cadcraft_doc::{Dimension, Drawing, EntityKind, Handle, Space};
use cadcraft_geom::{EPS, Vec2, Vec3};
use serde_json::{Map, Value, json};

use super::ops::Dims;
use super::{Build, Ctx, Role, invalid, point, positive, units};
use crate::Result;
use crate::assoc::SnapIndex;
use crate::cmd::annotate::linear_kind;

pub(crate) const KIND: &str = "dim";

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
        let text_height = positive("text_height", self.text_height.unwrap_or(units::DIM_TEXT_MM * cx.paper))?;
        chain(cx, &pts, self.offset, self.overall, text_height)
    }
}

/// Linear dimensions between consecutive `pts` along first → last, their line `offset` from the
/// points (positive to the left of that direction), plus one first-to-last dimension further out
/// when `overall`. Their text is `text_height` tall in drawing units.
pub(crate) fn chain(cx: &mut Ctx, pts: &[Vec2], offset: f64, overall: bool, text_height: f64) -> Result<Vec<Handle>> {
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
    let styles = cx.styles;
    let style = styles.dims.as_str();
    let scale = dim_scale(cx.doc, style, text_height);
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
        let mut dm = linear(cx.doc, style, a, b, at, rotation);
        dm.overrides.insert("scale".into(), json!(scale));
        if let Some(snaps) = &snaps {
            dm.assoc = snaps.auto_assoc(&[("p13", a), ("p14", b)]);
        }
        out.push(cx.add_tagged(Role::Dims, EntityKind::Dimension(dm), KIND, &json!({}))?);
    }
    Ok(out)
}

/// DIMSCALE that makes the text of `style` `text_height` tall, so the text keeps its size on
/// paper whatever the units of the drawing.
fn dim_scale(d: &Drawing, style: &str, text_height: f64) -> f64 {
    let style_base = d.dim_style(style).map_or(0.0, |s| s.text_height);
    let base = overrides(d, style).get("textHeight").and_then(|v| v.as_f64()).unwrap_or(style_base);
    let base = if base.is_finite() && base > 0.0 { base } else { 2.5 };
    text_height / base
}

/// The drawing's dimension overrides a new dimension in `style` takes: AutoCAD's SETVAR overrides
/// belong to the current style only.
fn overrides(d: &Drawing, style: &str) -> Map<String, Value> {
    if d.header.str("DIMSTYLE", "Standard").eq_ignore_ascii_case(style) { d.dim_overrides() } else { Map::new() }
}

fn assoc(d: &Drawing) -> bool {
    d.header.i64("DIMASSOC", 2) != 0
}

/// A rotated linear dimension of `p1`–`p2` in `style` with its line through `at`, as DIMLINEAR
/// builds it.
fn linear(d: &Drawing, style: &str, p1: Vec2, p2: Vec2, at: Vec2, rotation: f64) -> Dimension {
    Dimension {
        kind: linear_kind(p1, p2, at, Some(rotation), false),
        defpt: at.to3(0.0),
        text_mid: Vec3::ZERO,
        p13: p1.to3(0.0),
        p14: p2.to3(0.0),
        p15: Vec3::ZERO,
        p16: Vec3::ZERO,
        text: String::new(),
        style: style.to_string(),
        measurement: 0.0,
        text_rotation: 0.0,
        user_text_pos: false,
        block: None,
        overrides: overrides(d, style),
        assoc: Vec::new(),
        marks: Default::default(),
    }
}
