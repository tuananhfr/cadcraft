//! The `dims` op, and the dimension chains grids draw too: linear dimensions made the way
//! DIMLINEAR makes them (in the batch's dimension style, associative under DIMASSOC). The batch
//! tags them with the op that drew them, so `drawing.check` judges them and leaves the user's own
//! dimensions alone. A `dims` chain's tag also keeps its points and what each one sat on.

use std::collections::BTreeSet;

use cadcraft_doc::{Dimension, Drawing, EntityKind, Handle, Space};
use cadcraft_geom::{EPS, Vec2, Vec3};
use serde_json::{Map, Value, json};

use super::ops::Dims;
use super::wall::{self, VALID_TOL};
use super::{Build, Ctx, Role, invalid, opening, point, positive, tag, units};
use crate::Result;
use crate::assoc::SnapIndex;
use crate::cmd::annotate::linear_kind;

pub(crate) const KIND: &str = "dims";

/// Most points one chain dimensions.
const MAX_POINTS: usize = 500;

/// What a chain point sat on: a wall's path vertex or the corner of one of its faces there, or
/// an opening's jamb on the path or on a face.
#[derive(Clone, Debug)]
pub(crate) enum Ref {
    Wall { wall: String, vertex: usize, side: &'static str },
    Opening { opening: String, jamb: &'static str, side: &'static str },
}

impl Ref {
    fn json(&self) -> Value {
        match self {
            Ref::Wall { wall, vertex, side } => json!({"wall": wall, "vertex": vertex, "side": side}),
            Ref::Opening { opening, jamb, side } => json!({"opening": opening, "jamb": jamb, "side": side}),
        }
    }
}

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
        let id = tag::new_id(None, "d", &tag::ids(cx.doc, KIND), KIND)?;
        let refs: Vec<Value> = refs_for(cx, &pts).iter().map(|r| r.as_ref().map_or(Value::Null, Ref::json)).collect();
        let data = json!({
            "id": id,
            "points": pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "offset": self.offset,
            "overall": self.overall,
            "text_height": text_height,
            "refs": refs,
        });
        let made = chain(cx, &pts, self.offset, self.overall, text_height)?;
        for h in &made {
            cx.doc.modify_entity(*h, |e| tag::tag(&mut e.common, KIND, &data))?;
        }
        cx.id = Some(id);
        Ok(made)
    }
}

/// The dimensions of the tagged `dims` chains, with their tags, that still measure between two
/// points of their chain. A MOVE of one keeps the tag but not the place.
pub(crate) fn members(doc: &Drawing) -> Vec<(Handle, Value)> {
    doc.model
        .iter()
        .filter_map(|e| {
            let EntityKind::Dimension(dm) = &e.kind else { return None };
            let (kind, data) = tag::read_tag(&e.common)?;
            if kind != KIND {
                return None;
            }
            let points: Vec<Vec2> =
                data.get("points")?.as_array()?.iter().map(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect::<Option<_>>()?;
            let on = |q: Vec2| points.iter().any(|p| p.dist(q) <= VALID_TOL);
            (on(dm.p13.xy()) && on(dm.p14.xy())).then_some((e.handle, data))
        })
        .collect()
}

/// What each of `pts` sits on, within [`VALID_TOL`]: the tagged walls' path vertices and face
/// corners and the tagged openings' jambs, the earliest drawn first.
pub(crate) fn refs_for(cx: &Ctx, pts: &[Vec2]) -> Vec<Option<Ref>> {
    let doc = &*cx.doc;
    let walls = wall::shapes(doc);
    let mut spots: Vec<(u64, Vec2, Ref)> = Vec::new();
    for shape in walls.values() {
        let (l, r) = shape.offsets();
        let faces = [("left", shape.face(l)), ("right", shape.face(r))];
        for (vertex, at) in shape.path.iter().enumerate() {
            spots.push((shape.seq, *at, Ref::Wall { wall: shape.id.clone(), vertex, side: "path" }));
            for (side, face) in &faces {
                // A closed wall's vertex starts a segment; an open wall's last one ends the last.
                let corner = face.get(vertex).map(|f| f.0).or_else(|| face.last().map(|f| f.1));
                if let Some(c) = corner {
                    spots.push((shape.seq, c, Ref::Wall { wall: shape.id.clone(), vertex, side }));
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    for (_, data) in opening::members(doc, &walls) {
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let Some((shape, at, width)) = opening::placed(&data, &walls) else { continue };
        let Some(spot) = opening::nearest(std::iter::once(shape), at) else { continue };
        let (l, r) = shape.offsets();
        let seq = tag::seq_of(&data);
        for (jamb, t) in [("start", spot.along - width / 2.0), ("end", spot.along + width / 2.0)] {
            for (side, off) in [("path", 0.0), ("left", l), ("right", r)] {
                spots.push((seq, spot.at(t, off), Ref::Opening { opening: id.to_string(), jamb, side }));
            }
        }
    }
    spots.sort_by_key(|(seq, ..)| *seq);
    pts.iter().map(|p| spots.iter().find(|(_, at, _)| at.dist(*p) <= VALID_TOL).map(|(.., r)| r.clone())).collect()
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
        out.push(cx.add(Role::Dims, EntityKind::Dimension(dm))?);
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
