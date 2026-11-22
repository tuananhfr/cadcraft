//! The `column` op: a column's outline and its solid fill (poché), on the column layer, or the
//! structure column layer on a structure plan, where its size comes from its mark's schedule row.
//! The tagged wall lines under it lose the part inside its outline, as an opening cuts its gap.

use std::collections::BTreeSet;

use cadcraft_doc::{Circle, Drawing, EntityKind, HAlign, Handle, Hatch, HatchLoop, LwPolyline, VAlign, entity_bounds};
use cadcraft_geom::{Bounds2, PolyVertex, Vec2};
use serde_json::{Value, json};

use super::joins::{clip, edit};
use super::member::{self, Member};
use super::ops::{Column, ColumnShape, Discipline};
use super::tag::{self, read_tag};
use super::text::label;
use super::wall::{self, VALID_TOL};
use super::{Build, Ctx, LIMIT, Role, invalid, plan, positive, units};
use crate::Result;

pub(crate) const KIND: &str = "column";

/// Sides of the polygon a round column stands as where walls, fills and rooms meet it.
const ROUND_SIDES: usize = 32;

const SIZE_SHAPES: &str = "`size` takes [width, depth] or [diameter]";

/// A member mark's text height and its gap from the outline's corner.
pub(crate) const MARK_TEXT_MM: f64 = 250.0;
const MARK_GAP_MM: f64 = 100.0;

/// A column whose outline lies where its tag puts it.
pub(crate) struct ColumnRec {
    pub id: String,
    pub plan: Option<String>,
    pub at: Vec2,
    pub outline: Vec<Vec2>,
    pub base: f64,
    pub height: Option<f64>,
    pub mark: Option<String>,
}

impl Build for Column {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), at)?;
        let structure = on.as_ref().is_some_and(|p| p.discipline == Discipline::Structure);
        let mark = self.mark.as_deref();
        member::one_source(self.size.is_some(), mark, structure, "size")?;
        let marked = mark.map(|m| member::member_size(cx.doc, m, Member::Column)).transpose()?;
        let (shape, size) = sized(marked.as_ref().map(|s| s.0.as_slice()).or(self.size.as_deref()), self.shape)?;
        let angle = self.angle.unwrap_or(0.0);
        if !(angle.is_finite() && angle.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a number of degrees"));
        }
        let base = self.base.unwrap_or(0.0);
        if !(base.is_finite() && base.abs() <= LIMIT) {
            return Err(invalid(format!("`base` must be a number within ±{LIMIT:e}")));
        }
        let height = self.height.map(|h| positive("height", h)).transpose()?;
        let role = if structure { Role::StructColumn } else { Role::Column };
        let id = tag::new_id(self.id.as_deref(), "c", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "at": [at.x, at.y],
            "shape": shape_name(shape),
            "size": size,
            "angle": angle,
            "base": base,
            "height": height,
            "mark": mark,
        });
        let outline = outline_of(shape, at, &size, angle);
        let mut made = cut_walls(cx, &outline)?;
        if !made.is_empty() {
            cx.swept = cx.swept.union(&Bounds2::from_points(outline.iter().copied()));
        }
        let (edge, ring) = match shape {
            ColumnShape::Rect => {
                let vertices: Vec<PolyVertex> = outline.iter().copied().map(PolyVertex::new).collect();
                let edge = EntityKind::LwPolyline(LwPolyline {
                    vertices: vertices.clone(),
                    closed: true,
                    const_width: 0.0,
                    elevation: 0.0,
                    plinegen: false,
                });
                (edge, vertices)
            }
            ColumnShape::Round => {
                let r = size[0] / 2.0;
                // Two half circles: a bulge of 1 is a 180° arc.
                let half = |p: Vec2| PolyVertex { bulge: 1.0, ..PolyVertex::new(p) };
                let ring = vec![half(at + Vec2::new(r, 0.0)), half(at - Vec2::new(r, 0.0))];
                (EntityKind::Circle(Circle { center: at.to3(0.0), radius: r }), ring)
            }
        };
        made.push(cx.add_tagged(role, edge, KIND, &data)?);
        let poche = Hatch {
            pattern: "SOLID".into(),
            solid: true,
            loops: vec![HatchLoop { vertices: ring, outer: true, sources: Vec::new() }],
            scale: 1.0,
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        };
        made.push(cx.add_tagged(role, EntityKind::Hatch(poche), KIND, &data)?);
        if let Some(mark) = mark {
            made.push(mark_text(cx, &outline, mark, KIND, &data)?);
        }
        cx.id = Some(id);
        Ok(made)
    }
}

/// The shape and the checked size: two values make a rectangle unless `shape` says round, one a
/// circle.
fn sized(size: Option<&[f64]>, shape: Option<ColumnShape>) -> Result<(ColumnShape, Vec<f64>)> {
    let size = size.ok_or_else(|| invalid(SIZE_SHAPES))?;
    let shape = match (size.len(), shape) {
        (2, None | Some(ColumnShape::Rect)) => ColumnShape::Rect,
        (2, Some(ColumnShape::Round)) => return Err(invalid("`shape` round needs one `size` value")),
        (1, None | Some(ColumnShape::Round)) => ColumnShape::Round,
        (1, Some(ColumnShape::Rect)) => return Err(invalid("`shape` rect needs two `size` values")),
        _ => return Err(invalid(SIZE_SHAPES)),
    };
    let size = size.iter().map(|v| positive("size", *v)).collect::<Result<Vec<_>>>()?;
    Ok((shape, size))
}

fn shape_name(shape: ColumnShape) -> &'static str {
    match shape {
        ColumnShape::Rect => "rect",
        ColumnShape::Round => "round",
    }
}

/// `mark` on the mark layer, beyond the upper-right corner of `outline`'s bounds.
pub(crate) fn mark_text(cx: &mut Ctx, outline: &[Vec2], mark: &str, kind: &str, data: &Value) -> Result<Handle> {
    let gap = units::mm(cx.doc, MARK_GAP_MM);
    let corner = Bounds2::from_points(outline.iter().copied()).max + Vec2::new(gap, gap);
    let text = label(cx, corner, mark, units::mm(cx.doc, MARK_TEXT_MM), HAlign::Left, VAlign::Baseline);
    cx.add_tagged(Role::Mark, EntityKind::Text(text), kind, data)
}

/// The outline counter-clockwise: a rectangle's four corners, or a round column's polygon.
pub(crate) fn outline_of(shape: ColumnShape, at: Vec2, size: &[f64], angle_deg: f64) -> Vec<Vec2> {
    match (shape, size) {
        (ColumnShape::Rect, [b, h]) => {
            let (sin, cos) = angle_deg.to_radians().sin_cos();
            let turn = |x: f64, y: f64| at + Vec2::new(x * cos - y * sin, x * sin + y * cos);
            let (x, y) = (b / 2.0, h / 2.0);
            vec![turn(-x, -y), turn(x, -y), turn(x, y), turn(-x, y)]
        }
        (_, [d, ..]) => (0..ROUND_SIDES).map(|i| Vec2::polar(at, d / 2.0, std::f64::consts::TAU * i as f64 / ROUND_SIDES as f64)).collect(),
        _ => Vec::new(),
    }
}

/// Take the part inside `outline` (convex) out of every tagged wall line, face or end cap, that
/// crosses it. Returns the lines left of those it changed.
pub(crate) fn cut_walls(cx: &mut Ctx, outline: &[Vec2]) -> Result<Vec<Handle>> {
    let mut made = Vec::new();
    if outline.len() < 3 {
        return Ok(made);
    }
    let area = Bounds2::from_points(outline.iter().copied());
    for f in wall::wall_faces(cx.doc) {
        if !Bounds2::new(f.a, f.b).intersects(&area) {
            continue;
        }
        let Some((t0, t1)) = clip(f.a, f.b, outline, 0.0) else { continue };
        let len = f.a.dist(f.b);
        let eps = 1e-9 * len.max(1.0);
        if (t1 - t0) * len <= eps {
            continue;
        }
        let mut rest = Vec::with_capacity(2);
        if t0 * len > eps {
            rest.push((f.a, f.a.lerp(f.b, t0)));
        }
        if (1.0 - t1) * len > eps {
            rest.push((f.a.lerp(f.b, t1), f.b));
        }
        edit(cx.doc, f.handle, rest, None, &mut made)?;
    }
    Ok(made)
}

/// Cut the tagged walls at every column the lines in `made` reach, adding the lines left to `made`.
pub(crate) fn cut_reached(cx: &mut Ctx, made: &mut Vec<Handle>) -> Result<()> {
    let reach = made.iter().filter_map(|h| cx.doc.entity(*h)).fold(Bounds2::EMPTY, |b, e| b.union(&entity_bounds(cx.doc, e, 0)));
    for c in columns(cx.doc).into_iter().filter(|c| Bounds2::from_points(c.outline.iter().copied()).intersects(&reach)) {
        let cut = cut_walls(cx, &c.outline)?;
        if !cut.is_empty() {
            cx.swept = cx.swept.union(&Bounds2::from_points(c.outline.iter().copied()));
        }
        made.extend(cut);
    }
    Ok(())
}

/// The columns whose outline lies where their tag puts it; the first of a repeated id wins.
pub(crate) fn columns(doc: &Drawing) -> Vec<ColumnRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let Some((rec, shape, size)) = from_tag(&data) else { continue };
        let placed = match (&e.kind, shape) {
            (EntityKind::LwPolyline(p), ColumnShape::Rect) => {
                p.closed && p.vertices.len() == rec.outline.len() && p.vertices.iter().zip(&rec.outline).all(|(v, w)| v.p.near(*w, VALID_TOL))
            }
            (EntityKind::Circle(c), ColumnShape::Round) => c.center.xy().near(rec.at, VALID_TOL) && (c.radius - size[0] / 2.0).abs() <= VALID_TOL,
            _ => false,
        };
        if placed && seen.insert(rec.id.clone()) {
            out.push(rec);
        }
    }
    out
}

fn from_tag(data: &Value) -> Option<(ColumnRec, ColumnShape, Vec<f64>)> {
    let at = data.get("at")?;
    let at = Vec2::new(at.get(0)?.as_f64()?, at.get(1)?.as_f64()?);
    let shape: ColumnShape = serde_json::from_value(data.get("shape")?.clone()).ok()?;
    let size: Vec<f64> = data.get("size")?.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
    if size.len() != if shape == ColumnShape::Rect { 2 } else { 1 } || size.iter().any(|v| !(*v > 0.0 && *v <= LIMIT)) {
        return None;
    }
    let angle = data.get("angle").and_then(Value::as_f64).unwrap_or(0.0);
    let rec = ColumnRec {
        id: data.get("id")?.as_str()?.to_string(),
        plan: data.get("plan").and_then(Value::as_str).map(str::to_string),
        outline: outline_of(shape, at, &size, angle),
        at,
        base: data.get("base").and_then(Value::as_f64).unwrap_or(0.0),
        height: data.get("height").and_then(Value::as_f64),
        mark: data.get("mark").and_then(Value::as_str).map(str::to_string),
    };
    Some((rec, shape, size))
}

/// The outline segments of the columns that lie where their tag puts them.
pub(crate) fn edges(doc: &Drawing) -> Vec<(Vec2, Vec2)> {
    columns(doc).iter().flat_map(|c| c.outline.iter().zip(c.outline.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect::<Vec<_>>()).collect()
}
