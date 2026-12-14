//! The `wall` op and the wall model the other ops share: a path, a thickness and a justification,
//! drawn as two face lines per segment meeting in mitred corners, plus a line across each free
//! end of an open wall. A closed loop that runs along walls already drawn (a room beside another)
//! draws only the rest of itself, as open walls joined to them.

use std::collections::{BTreeMap, HashMap};

use cadcraft_doc::{Drawing, EntityKind, Handle};
use cadcraft_geom::{Vec2, shoelace};
use serde_json::{Value, json};

use super::ops::{Justify, Wall};
use super::tag::{self, read_tag};
use super::{Build, Ctx, LIMIT, invalid, joins, plan, positive, wall_share};
use crate::Result;

pub(crate) const KIND: &str = "wall";

/// Most points one wall path takes.
const MAX_POINTS: usize = 1000;

/// Past this turn (the cosine between two segment directions) the mitre point lies more than
/// ten thicknesses from the corner.
const MIN_TURN_COS: f64 = -0.98;

/// Lengths below this part of the thickness count as zero.
const TOL: f64 = 1e-6;

/// How far a face at an open end may run past the square end, to an L corner, in thicknesses
/// (the mitre limit of the joins).
const END_REACH: f64 = 10.0;

/// A wall as its tag describes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    pub id: String,
    pub path: Vec<Vec2>,
    pub thickness: f64,
    pub justify: Justify,
    pub closed: bool,
    /// The drawing-wide creation number, the order a rebuild re-adds walls in.
    pub seq: u64,
    pub plan: Option<String>,
    /// Bottom above the plan's level, and height (`None`: up to the next level).
    pub base: f64,
    pub height: Option<f64>,
}

/// One line of a tagged wall: a face, or the line across a free end.
pub(crate) struct Face {
    pub wall: String,
    pub handle: Handle,
    pub a: Vec2,
    pub b: Vec2,
}

impl Build for Wall {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let before = self.fill.map(|_| tag::ids(cx.doc, KIND));
        let id = tag::new_id(self.id.as_deref(), "w", &tag::ids(cx.doc, KIND), KIND)?;
        let mut shape = Shape::from_op(self, id.clone(), tag::next_seq(cx.doc))?;
        let first = shape.path.first().copied().unwrap_or_default();
        shape.plan = plan::plan_for(cx.doc, self.plan.as_deref(), first)?.map(|p| p.id);
        if shape.closed {
            let drawn = shapes(cx.doc);
            let others: Vec<&Shape> = drawn.values().collect();
            if let Some(paths) = wall_share::unshared(&shape, &others) {
                let made = draw_unshared(cx, shape, paths)?;
                remember_fill(cx.doc, before.as_ref(), self.fill)?;
                return Ok(made);
            }
        }
        let made = joins::join(cx, shape)?;
        remember_fill(cx.doc, before.as_ref(), self.fill)?;
        cx.id = Some(id);
        Ok(made)
    }
}

fn remember_fill(doc: &mut Drawing, before: Option<&std::collections::BTreeSet<String>>, fill: Option<bool>) -> Result<()> {
    let (Some(before), Some(fill)) = (before, fill) else { return Ok(()) };
    let handles: Vec<Handle> = wall_faces(doc).into_iter().filter(|f| !before.contains(&f.wall)).map(|f| f.handle).collect();
    for h in handles {
        doc.modify_entity(h, |e| tag::set_field(&mut e.common, tag::FILL, json!(fill)))?;
    }
    Ok(())
}

/// Change one wall's fill choice, keeping it on every face through later recuts.
pub(crate) fn set_fill(doc: &mut Drawing, id: &str, fill: bool) -> Result<()> {
    let handles: Vec<Handle> = wall_faces(doc).into_iter().filter(|f| f.wall == id).map(|f| f.handle).collect();
    for h in handles {
        doc.modify_entity(h, |e| tag::set_field(&mut e.common, tag::FILL, json!(fill)))?;
    }
    Ok(())
}

/// The parts of the closed `shape` that no wall draws yet, as open walls: the first keeps the op's
/// id, the others take the next free ones.
fn draw_unshared(cx: &mut Ctx, shape: Shape, paths: Vec<Vec<Vec2>>) -> Result<Vec<Handle>> {
    let justify = wall_share::open_justify(&shape);
    let mut made = Vec::new();
    let mut ids = Vec::with_capacity(paths.len());
    for path in paths {
        let id = if ids.is_empty() { shape.id.clone() } else { tag::new_id(None, "w", &tag::ids(cx.doc, KIND), KIND)? };
        let part = Shape { id: id.clone(), path, justify, closed: false, seq: tag::next_seq(cx.doc), ..shape.clone() };
        part.check().map_err(|e| invalid(format!("the part of the loop no other wall draws: {e}")))?;
        made.extend(joins::join(cx, part)?);
        ids.push(id);
    }
    let message = match ids.as_slice() {
        [] => format!("wall `{}` runs only along walls already drawn; nothing was added", shape.id),
        [one] => format!("wall `{one}` leaves out the edges walls already drawn share with its loop and joins them"),
        many => format!("walls {} draw the loop of `{}` without the edges walls already drawn share with it", quoted(many), shape.id),
    };
    cx.warn("WALL_SHARED", message);
    cx.id = ids.first().cloned();
    Ok(made)
}

fn quoted(ids: &[String]) -> String {
    ids.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ")
}

impl Shape {
    pub(crate) fn from_op(w: &Wall, id: String, seq: u64) -> Result<Shape> {
        let thickness = positive("thickness", w.thickness)?;
        if w.path.len() > MAX_POINTS {
            return Err(invalid(format!("`path` holds more than {MAX_POINTS} points")));
        }
        let mut path = w.path.iter().map(|p| p.point("path")).collect::<Result<Vec<_>>>()?;
        let mut closed = w.closed;
        // A path that comes back to its start is a closed wall, without a doubled corner.
        if path.len() > 3 && path.first().zip(path.last()).is_some_and(|(a, b)| a.near(*b, thickness * TOL)) {
            path.pop();
            closed = true;
        }
        let need = if closed { 3 } else { 2 };
        if path.len() < need {
            return Err(invalid(format!("`path` needs at least {need} points for {} wall", if closed { "a closed" } else { "a" })));
        }
        if matches!(w.justify, Justify::Inside | Justify::Outside) && !closed {
            return Err(invalid("`justify` inside and outside need a closed wall"));
        }
        let base = w.base.unwrap_or(0.0);
        if !(base.is_finite() && base.abs() <= LIMIT) {
            return Err(invalid(format!("`base` must be a number within ±{LIMIT:e}")));
        }
        let height = w.height.map(|h| positive("height", h)).transpose()?;
        let shape = Shape { id, path, thickness, justify: w.justify, closed, seq, plan: w.plan.clone(), base, height };
        shape.check().map_err(invalid)?;
        Ok(shape)
    }

    /// The shape in a tag, when it is one `arch.apply` could have drawn.
    fn from_tag(data: &Value) -> Option<Shape> {
        let id = data.get("id")?.as_str()?.to_string();
        let thickness = data.get("thickness")?.as_f64().filter(|t| *t > 0.0 && *t <= LIMIT)?;
        let points = data.get("path")?.as_array()?;
        if points.len() > MAX_POINTS {
            return None;
        }
        let path = points
            .iter()
            .map(|p| {
                let (x, y) = (p.get(0)?.as_f64()?, p.get(1)?.as_f64()?);
                (x.abs() <= LIMIT && y.abs() <= LIMIT).then_some(Vec2::new(x, y))
            })
            .collect::<Option<Vec<_>>>()?;
        let justify = serde_json::from_value::<Justify>(data.get("justify")?.clone()).ok()?;
        let closed = data.get("closed")?.as_bool()?;
        if path.len() < if closed { 3 } else { 2 } || (!closed && matches!(justify, Justify::Inside | Justify::Outside)) {
            return None;
        }
        // Tags written before walls had heights read with the defaults.
        let plan = data.get("plan").and_then(Value::as_str).map(str::to_string);
        let base = data.get("base").and_then(Value::as_f64).filter(|b| b.abs() <= LIMIT).unwrap_or(0.0);
        let height = data.get("height").and_then(Value::as_f64).filter(|h| *h > 0.0 && *h <= LIMIT);
        let shape = Shape { id, path, thickness, justify, closed, seq: tag::seq_of(data), plan, base, height };
        shape.check().ok().map(|()| shape)
    }

    fn check(&self) -> std::result::Result<(), String> {
        let min = self.thickness * TOL;
        let segments = self.segments();
        for (i, (a, b)) in segments.iter().enumerate() {
            if a.dist(*b) <= min {
                return Err(format!("`path` point {} is the same as the point before it", (i + 1) % self.path.len()));
            }
        }
        let dirs: Vec<Vec2> = segments.iter().map(|(a, b)| (*b - *a).normalized()).collect();
        for (k, (u, v)) in self.turns(&dirs).into_iter().enumerate() {
            if u.dot(v) < MIN_TURN_COS {
                return Err(format!("`path` turns back on itself at point {}", (k + 1) % self.path.len()));
            }
        }
        if self.closed && shoelace(&self.path).abs() <= min * min {
            return Err("the closed `path` encloses no area".into());
        }
        let (left, right) = self.offsets();
        for off in [left, right] {
            for (i, ((s, e), d)) in self.face(off).iter().zip(&dirs).enumerate() {
                if (*e - *s).dot(*d) <= min {
                    return Err(format!("segment {i} of `path` is too short for the wall thickness at its corners"));
                }
            }
        }
        Ok(())
    }

    /// The segment direction pairs meeting at each corner.
    fn turns(&self, dirs: &[Vec2]) -> Vec<(Vec2, Vec2)> {
        let mut pairs: Vec<(Vec2, Vec2)> = dirs.iter().zip(dirs.iter().skip(1)).map(|(u, v)| (*u, *v)).collect();
        if self.closed
            && let (Some(u), Some(v)) = (dirs.last(), dirs.first())
        {
            pairs.push((*u, *v));
        }
        pairs
    }

    pub(crate) fn segments(&self) -> Vec<(Vec2, Vec2)> {
        let mut v: Vec<(Vec2, Vec2)> = self.path.iter().zip(self.path.iter().skip(1)).map(|(a, b)| (*a, *b)).collect();
        if self.closed
            && let (Some(a), Some(b)) = (self.path.last(), self.path.first())
        {
            v.push((*a, *b));
        }
        v
    }

    pub(crate) fn is_ccw(&self) -> bool {
        shoelace(&self.path) > 0.0
    }

    /// The offsets of the two faces from the path, along the left normal of each segment:
    /// the left face first.
    pub(crate) fn offsets(&self) -> (f64, f64) {
        let t = self.thickness;
        let left = match self.justify {
            Justify::Center => return (t / 2.0, -t / 2.0),
            Justify::Left => true,
            Justify::Right => false,
            Justify::Inside => self.is_ccw(),
            Justify::Outside => !self.is_ccw(),
        };
        if left { (t, 0.0) } else { (0.0, -t) }
    }

    pub(crate) fn centre(&self) -> f64 {
        let (l, r) = self.offsets();
        (l + r) / 2.0
    }

    /// The face at `off` from the path: one line per segment, meeting the next one at the mitre.
    pub(crate) fn face(&self, off: f64) -> Vec<(Vec2, Vec2)> {
        let segments = self.segments();
        let lines: Vec<(Vec2, Vec2)> = segments
            .iter()
            .map(|(a, b)| {
                let u = (*b - *a).normalized();
                (*a + u.perp() * off, u)
            })
            .collect();
        let n = lines.len();
        let corner = |i: usize, k: usize, at: Vec2| match (lines.get(i), lines.get(k)) {
            (Some(&(p, u)), Some(&(q, v))) => meet(p, u, q, v).unwrap_or(at + u.perp() * off),
            _ => at,
        };
        segments
            .iter()
            .enumerate()
            .map(|(i, (a, b))| {
                let normal = (*b - *a).normalized().perp() * off;
                let start = if i > 0 {
                    corner(i - 1, i, *a)
                } else if self.closed {
                    corner(n - 1, 0, *a)
                } else {
                    *a + normal
                };
                let end = if i + 1 < n {
                    corner(i, i + 1, *b)
                } else if self.closed {
                    corner(i, 0, *b)
                } else {
                    *b + normal
                };
                (start, end)
            })
            .collect()
    }

    pub(crate) fn data(&self) -> Value {
        let justify = match self.justify {
            Justify::Center => "center",
            Justify::Left => "left",
            Justify::Right => "right",
            Justify::Inside => "inside",
            Justify::Outside => "outside",
        };
        json!({
            "id": self.id,
            "thickness": self.thickness,
            "path": self.path.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "justify": justify,
            "closed": self.closed,
            "seq": self.seq,
            "plan": self.plan,
            "base": self.base,
            "height": self.height,
        })
    }
}

/// Where the line through `p` along `u` meets the line through `q` along `v`; `None` when they
/// are parallel.
pub(crate) fn meet(p: Vec2, u: Vec2, q: Vec2, v: Vec2) -> Option<Vec2> {
    let c = u.cross(v);
    if c.abs() < 1e-9 {
        return None;
    }
    Some(p + u * ((q - p).cross(v) / c))
}

/// Where a wall's lines may lie: along its faces, or across its free ends.
struct Outline {
    /// Each face line, and whether it may run on past its start or its end (an open end).
    faces: Vec<((Vec2, Vec2), bool, bool)>,
    ends: Vec<(Vec2, Vec2)>,
    reach: f64,
    tol: f64,
}

impl Shape {
    fn outline(&self) -> Outline {
        let (l, r) = self.offsets();
        let (fa, fb) = (self.face(l), self.face(r));
        let last = fa.len().saturating_sub(1);
        let open = !self.closed;
        let faces = fa.iter().chain(&fb).enumerate().map(|(k, f)| (*f, open && k % (last + 1) == 0, open && k % (last + 1) == last)).collect();
        let mut ends = Vec::new();
        if open {
            if let (Some(a), Some(b)) = (fa.first(), fb.first()) {
                ends.push((a.0, b.0));
            }
            if let (Some(a), Some(b)) = (fa.last(), fb.last()) {
                ends.push((a.1, b.1));
            }
        }
        Outline { faces, ends, reach: self.thickness * END_REACH, tol: (self.thickness * 0.05).min(VALID_TOL) }
    }
}

/// How far, in drawing units at most, a tagged object may lie from where its tag puts it.
pub(crate) const VALID_TOL: f64 = 1.0;

impl Outline {
    fn holds(&self, a: Vec2, b: Vec2) -> bool {
        let tol = self.tol;
        let on_face = self.faces.iter().any(|((s, e), run_back, run_on)| {
            let u = (*e - *s).normalized();
            let lo = -tol - if *run_back { self.reach } else { 0.0 };
            let hi = s.dist(*e) + tol + if *run_on { self.reach } else { 0.0 };
            [a, b].iter().all(|p| u.cross(*p - *s).abs() <= tol && (lo..=hi).contains(&(*p - *s).dot(u)))
        });
        on_face || self.ends.iter().any(|(f, g)| near_segment(a, *f, *g, tol) && near_segment(b, *f, *g, tol))
    }
}

/// The two face points across each end of an open wall, and the direction out of the wall there.
pub(crate) fn free_ends(shape: &Shape) -> Vec<(Vec2, Vec2, Vec2)> {
    let (l, r) = shape.offsets();
    let (fa, fb) = (shape.face(l), shape.face(r));
    let segments = shape.segments();
    let mut ends = Vec::with_capacity(2);
    if let (Some(a), Some(b), Some((p, q))) = (fa.first(), fb.first(), segments.first()) {
        ends.push((a.0, b.0, (*p - *q).normalized()));
    }
    if let (Some(a), Some(b), Some((p, q))) = (fa.last(), fb.last(), segments.last()) {
        ends.push((a.1, b.1, (*q - *p).normalized()));
    }
    ends
}

/// The lines of `shape` that cap its free end `p`-`q`.
pub(crate) fn end_caps<'a>(shape: &Shape, faces: &'a [Face], p: Vec2, q: Vec2, tol: f64) -> Vec<&'a Face> {
    faces.iter().filter(|f| f.wall == shape.id && near_segment(f.a, p, q, tol) && near_segment(f.b, p, q, tol)).collect()
}

/// The two face points across each free end of an open wall that still has a line across it:
/// an end no other wall was joined to.
pub(crate) fn free_end_caps(shape: &Shape, faces: &[Face]) -> Vec<(Vec2, Vec2)> {
    if shape.closed {
        return Vec::new();
    }
    let tol = (shape.thickness * 0.05).min(VALID_TOL);
    free_ends(shape).into_iter().filter(|(p, q, _)| !end_caps(shape, faces, *p, *q, tol).is_empty()).map(|(p, q, _)| (p, q)).collect()
}

fn near_segment(p: Vec2, a: Vec2, b: Vec2, tol: f64) -> bool {
    let d = b - a;
    let t = if d.len2() > 0.0 { ((p - a).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t) <= tol
}

/// The tagged walls and their lines. A line counts only while it lies on the faces or across a
/// free end of the wall its tag describes: a COPY, MOVE or MIRROR keeps the tag but not the place,
/// and such a line is treated as an untagged one.
fn tagged(doc: &Drawing) -> (BTreeMap<String, Shape>, Vec<Face>) {
    let mut shapes: BTreeMap<String, Shape> = BTreeMap::new();
    let mut outlines: HashMap<String, Option<(Shape, Outline)>> = HashMap::new();
    let mut faces = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Line(l) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let Some((shape, outline)) = outlines
            .entry(data.to_string())
            .or_insert_with(|| {
                Shape::from_tag(&data).map(|s| {
                    let o = s.outline();
                    (s, o)
                })
            })
            .as_ref()
        else {
            continue;
        };
        let (a, b) = (l.a.xy(), l.b.xy());
        if !outline.holds(a, b) || shapes.get(&shape.id).is_some_and(|s| s != shape) {
            continue;
        }
        shapes.entry(shape.id.clone()).or_insert_with(|| shape.clone());
        faces.push(Face { wall: shape.id.clone(), handle: e.handle, a, b });
    }
    (shapes, faces)
}

/// The shapes of the tagged walls that have a line where their tag puts it, by id.
pub(crate) fn shapes(doc: &Drawing) -> BTreeMap<String, Shape> {
    tagged(doc).0
}

/// The lines of the tagged walls with their wall id, only those lying where their tag puts them.
pub(crate) fn wall_faces(doc: &Drawing) -> Vec<Face> {
    tagged(doc).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_without_heights_still_read() {
        let tag = json!({"id": "w1", "thickness": 200.0, "path": [[0, 0], [1000, 0]], "justify": "center", "closed": false});
        let shape = Shape::from_tag(&tag).expect("an old tag reads");
        assert_eq!(shape.height, None);
        assert_eq!(shape.base, 0.0);
        assert_eq!(shape.plan, None);
    }
}
