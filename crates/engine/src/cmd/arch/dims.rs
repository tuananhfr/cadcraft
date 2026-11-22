//! The `dims` op, and the dimension chains grids draw too: linear dimensions made the way
//! DIMLINEAR makes them (in the batch's dimension style, associative under DIMASSOC). The batch
//! tags them with the op that drew them, so `drawing.check` judges them and leaves the user's own
//! dimensions alone. A `dims` chain's tag also keeps its points and what each one sat on, so the
//! chain is drawn again when those walls and openings change.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Dimension, Drawing, EntityKind, Handle, Space};
use cadcraft_geom::{EPS, Vec2, Vec3};
use serde_json::{Map, Value, json};

use super::modify::coord;
use super::ops::Dims;
use super::styles::DimSize;
use super::wall::{self, Shape, VALID_TOL};
use super::{Build, Ctx, LIMIT, Role, invalid, opening, point, positive, tag, units};
use crate::assoc::SnapIndex;
use crate::cmd::annotate::linear_kind;
use crate::{EngineError, Result};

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
        let pts = self.points.iter().map(|p| p.point("points")).collect::<Result<Vec<_>>>()?;
        if !(self.offset.is_finite() && self.offset.abs() <= super::LIMIT) {
            return Err(invalid("`offset` must be a finite number"));
        }
        let text_height = match self.text_height {
            Some(h) => Some(positive("text_height", h)?),
            None => default_text_height(cx)?,
        };
        let id = tag::new_id(None, "d", &tag::ids(cx.doc, KIND), KIND)?;
        let refs: Vec<Value> = refs_for(cx, &pts).iter().map(|r| r.as_ref().map_or(Value::Null, Ref::json)).collect();
        let mut data = json!({
            "id": id,
            "points": pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "offset": self.offset,
            "overall": self.overall,
            "refs": refs,
        });
        // Without it the chain is redrawn at the scale and in the style of the batch that redraws it.
        if let Some(h) = text_height {
            data["text_height"] = json!(h);
        }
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
                if let Some(c) = face_corner(face, vertex) {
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
        let seq = tag::seq_of(&data);
        for jamb in ["start", "end"] {
            for side in ["path", "left", "right"] {
                if let Some(p) = jamb_point(shape, at, width, jamb, side) {
                    spots.push((seq, p, Ref::Opening { opening: id.to_string(), jamb, side }));
                }
            }
        }
    }
    spots.sort_by_key(|(seq, ..)| *seq);
    pts.iter().map(|p| spots.iter().find(|(_, at, _)| at.dist(*p) <= VALID_TOL).map(|(.., r)| r.clone())).collect()
}

/// The corner of a face (from [`Shape::face`]) at path vertex `vertex`: a closed wall's vertex
/// starts a segment; an open wall's last one ends the last.
fn face_corner(face: &[(Vec2, Vec2)], vertex: usize) -> Option<Vec2> {
    face.get(vertex).map(|f| f.0).or_else(|| face.last().map(|f| f.1))
}

/// How far `side` of a ref lies from the wall's path.
fn side_offset(shape: &Shape, side: &str) -> Option<f64> {
    let (l, r) = shape.offsets();
    match side {
        "path" => Some(0.0),
        "left" => Some(l),
        "right" => Some(r),
        _ => None,
    }
}

/// Path vertex `vertex` of `shape`, or the corner of its `side` face there.
fn wall_point(shape: &Shape, vertex: usize, side: &str) -> Option<Vec2> {
    if side == "path" || vertex >= shape.path.len() {
        return shape.path.get(vertex).copied();
    }
    face_corner(&shape.face(side_offset(shape, side)?), vertex)
}

/// The `jamb` (`start` or `end`, along the wall) of an opening `width` wide at `at` on `shape`,
/// on the path or on a face.
fn jamb_point(shape: &Shape, at: Vec2, width: f64, jamb: &str, side: &str) -> Option<Vec2> {
    let spot = opening::nearest(std::iter::once(shape), at)?;
    let t = match jamb {
        "start" => spot.along - width / 2.0,
        "end" => spot.along + width / 2.0,
        _ => return None,
    };
    Some(spot.at(t, side_offset(shape, side)?))
}

/// Walls and openings by kind name and id, as a chain's `refs` name them.
pub(crate) type Named = BTreeSet<(&'static str, String)>;

/// What a ref names, by kind name and id.
fn named(r: &Value) -> Option<(&'static str, String)> {
    if let Some(w) = r.get("wall").and_then(Value::as_str) {
        return Some((wall::KIND, w.to_string()));
    }
    r.get("opening").and_then(Value::as_str).map(|o| (opening::KIND, o.to_string()))
}

/// Where the thing a ref names puts that point now; `None` when it is not there.
fn locate(r: &Value, walls: &BTreeMap<String, Shape>, openings: &BTreeMap<String, Value>) -> Option<Vec2> {
    let side = r.get("side")?.as_str()?;
    if let Some(w) = r.get("wall").and_then(Value::as_str) {
        let vertex = usize::try_from(r.get("vertex")?.as_u64()?).ok()?;
        return wall_point(walls.get(w)?, vertex, side);
    }
    let (shape, at, width) = opening::placed(openings.get(r.get("opening")?.as_str()?)?, walls)?;
    jamb_point(shape, at, width, r.get("jamb")?.as_str()?, side)
}

fn points_of(data: &Value) -> Option<Vec<Vec2>> {
    data.get("points")?.as_array()?.iter().map(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect()
}

/// The tagged chains still in place, by id: the tag and the dimensions.
fn chains(doc: &Drawing) -> BTreeMap<String, (Value, Vec<Handle>)> {
    let mut out: BTreeMap<String, (Value, Vec<Handle>)> = BTreeMap::new();
    for (h, data) in members(doc) {
        let Some(id) = data.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
        out.entry(id).or_insert_with(|| (data, Vec::new())).1.push(h);
    }
    out
}

/// Draw again every chain with a point on a wall or an opening in `redrawn` or `gone`, from where
/// those points are now. A point on something `gone` is dropped with `DIMS_POINT_DROPPED`, and a
/// chain left with fewer than two points is taken out.
pub(crate) fn follow(cx: &mut Ctx, redrawn: &Named, gone: &Named) -> Result<Vec<Handle>> {
    let walls = wall::shapes(cx.doc);
    let mut openings: BTreeMap<String, Value> = BTreeMap::new();
    for (_, data) in opening::members(cx.doc, &walls) {
        if let Some(id) = data.get("id").and_then(Value::as_str) {
            openings.entry(id.to_string()).or_insert(data);
        }
    }
    let mut made = Vec::new();
    for (id, (data, handles)) in chains(cx.doc) {
        let (Some(points), Some(refs)) = (points_of(&data), data.get("refs").and_then(Value::as_array)) else { continue };
        let touched = |r: &Value| named(r).is_some_and(|n| redrawn.contains(&n) || gone.contains(&n));
        if refs.len() != points.len() || !refs.iter().any(touched) {
            continue;
        }
        let (mut kept, mut kept_refs, mut dropped) = (Vec::new(), Vec::new(), Vec::new());
        for (p, r) in points.iter().zip(refs) {
            match named(r) {
                Some(n) if gone.contains(&n) => {
                    dropped.push((*p, n));
                    continue;
                }
                Some(_) => kept.push(locate(r, &walls, &openings).unwrap_or(*p)),
                None => kept.push(*p),
            }
            kept_refs.push(r.clone());
        }
        let moved = kept.len() != points.len() || kept.iter().zip(&points).any(|(a, b)| a.dist(*b) > EPS);
        if !moved {
            continue;
        }
        for (p, (kind, what)) in dropped {
            let message = format!("dimension chain `{id}` lost the point at [{}, {}] because {kind} `{what}` was deleted", coord(p.x), coord(p.y));
            cx.warn("DIMS_POINT_DROPPED", message);
        }
        if kept.len() < 2 {
            for h in handles {
                cx.doc.remove_entity(h);
            }
            continue;
        }
        let mut data = data.clone();
        data["points"] = json!(kept.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>());
        data["refs"] = Value::Array(kept_refs);
        let cannot = |e: EngineError| invalid(format!("dimension chain `{id}` cannot follow the change: {}", reason(e)));
        made.extend(redraw(cx, &handles, &data).map_err(cannot)?);
    }
    Ok(made)
}

fn reason(e: EngineError) -> String {
    match e {
        EngineError::BadParams { msg, .. } => msg,
        other => other.to_string(),
    }
}

/// Move chain `data` by `by`. Across the chain its line moves (its offset changes); along it the
/// points move only when none of them sits on a wall or an opening, since those hold them there.
pub(crate) fn shift(cx: &mut Ctx, old: &[Handle], data: &Value, by: Vec2) -> Result<Vec<Handle>> {
    let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
    let unreadable = || invalid(format!("dimension chain `{id}` cannot be drawn again from its tag"));
    let points = points_of(data).ok_or_else(unreadable)?;
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else { return Err(unreadable()) };
    let along = (last - first).normalized();
    let offset = data.get("offset").and_then(Value::as_f64).ok_or_else(unreadable)? + by.dot(along.perp());
    if !(offset.is_finite() && offset.abs() <= LIMIT) {
        return Err(invalid("`by` moves the dimension line beyond the drawing's limits"));
    }
    let mut data = data.clone();
    data["offset"] = json!(offset);
    let free = data.get("refs").and_then(Value::as_array).is_none_or(|refs| refs.iter().all(Value::is_null));
    if free {
        let slide = along * by.dot(along);
        let moved = points.iter().map(|p| point("by", [p.x + slide.x, p.y + slide.y])).collect::<Result<Vec<_>>>()?;
        data["points"] = json!(moved.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>());
    }
    redraw(cx, old, &data)
}

/// Draw chain `data` in place of its dimensions `old`, on the layer and with the properties they had.
fn redraw(cx: &mut Ctx, old: &[Handle], data: &Value) -> Result<Vec<Handle>> {
    let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
    let unreadable = || invalid(format!("dimension chain `{id}` cannot be drawn again from its tag"));
    let points = points_of(data).ok_or_else(unreadable)?;
    let offset = data.get("offset").and_then(Value::as_f64).ok_or_else(unreadable)?;
    let overall = data.get("overall").and_then(Value::as_bool).unwrap_or(false);
    let text_height = match data.get("text_height").and_then(Value::as_f64) {
        Some(h) => Some(positive("text_height", h)?),
        None => None,
    };
    let look = old.first().and_then(|h| cx.doc.entity(*h)).map(|e| e.common.clone());
    for h in old {
        cx.doc.remove_entity(*h);
    }
    let made = chain(cx, &points, offset, overall, text_height)?;
    for h in &made {
        cx.doc.modify_entity(*h, |e| {
            if let Some(look) = &look {
                e.common = look.clone();
            }
            tag::tag(&mut e.common, KIND, data);
        })?;
    }
    Ok(made)
}

/// The text height a chain gets when its op gives none: the default paper height at the batch's
/// scale, unless the standard's style sizes its text itself.
fn default_text_height(cx: &Ctx) -> Result<Option<f64>> {
    match cx.styles.dim_size {
        DimSize::Text => Ok(Some(positive("text_height", cx.scale.size(units::DIM_TEXT_MM))?)),
        DimSize::Style | DimSize::Scaled(_) => Ok(None),
    }
}

/// Linear dimensions between consecutive `pts` along first → last, their line `offset` from the
/// points (positive to the left of that direction), plus one first-to-last dimension further out
/// when `overall`. Their text is `text_height` tall in drawing units; `None`: as the batch's
/// dimension style sizes it.
pub(crate) fn chain(cx: &mut Ctx, pts: &[Vec2], offset: f64, overall: bool, text_height: Option<f64>) -> Result<Vec<Handle>> {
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
    let text_height = match text_height {
        Some(h) => Some(h),
        None => default_text_height(cx)?,
    };
    let scale = match (text_height, styles.dim_size) {
        (Some(h), _) => Some(dim_scale(cx.doc, style, h)),
        (None, DimSize::Scaled(k)) => {
            if !cx.warnings.iter().any(|w| w.code == "DIMSTYLE_SCALED") {
                let message = format!("the standard has no dimension style for {}; dimensions use `{style}` with DIMSCALE {k}", cx.scale.name);
                cx.warn("DIMSTYLE_SCALED", message);
            }
            Some(k)
        }
        (None, _) => None,
    };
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
        if let Some(scale) = scale {
            dm.overrides.insert("scale".into(), json!(scale));
        }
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
