//! The `slab` op: a floor slab's outline, from a boundary or from the outer faces of a plan's walls,
//! with its holes drawn dashed and crossed. On an architecture plan the slab layer does not plot;
//! on a structure plan the slab goes on its own plotted layer.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Drawing, EntityKind, Handle, LwPolyline};
use cadcraft_geom::{Bounds2, PolyVertex, Vec2, point_in_polygon, shoelace};
use serde_json::{Value, json};

use super::joins::{self, Band, line};
use super::layers::ensure_linetype;
use super::ops::{Discipline, Loc, ScheduleKind, Slab};
use super::plan::{self, PlanRec};
use super::tag::{self, read_tag};
use super::wall::{self, Shape, VALID_TOL};
use super::{Build, Ctx, LIMIT, Layers, Role, calc_schedule, column, invalid, loops, opening, positive, room, units};
use crate::Result;

pub(crate) const KIND: &str = "slab";

/// A concept slab panel: its outline with no thickness; the engineer sizes it.
pub(crate) const CONCEPT_KIND: &str = "concept_slab";

/// The label inside a concept slab panel.
const CONCEPT_LABEL: &str = "Ô SÀN SƠ BỘ";

/// Most points of a boundary and its holes together.
const MAX_POINTS: usize = 400;

const THICKNESS_MM: f64 = 120.0;

/// The slab layer of a structure plan.
const STRUCTURE_LAYER: &str = "S-SLAB";

/// A slab whose outline lies where its tag puts it.
pub(crate) struct SlabRec {
    pub id: String,
    pub plan: Option<String>,
    pub boundary: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
    pub thickness: f64,
    pub top: f64,
    /// The flat-slab schedule row it was drawn by.
    pub mark: Option<String>,
}

impl Build for Slab {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let (on, outline) = match (&self.boundary, self.from_walls) {
            (Some(b), false) => {
                let outline = room::boundary(b)?;
                (plan::plan_for(cx.doc, self.plan.as_deref(), outline[0])?, outline)
            }
            (None, true) => {
                let on = match self.plan.as_deref() {
                    Some(id) => plan::plan_for(cx.doc, Some(id), Vec2::ZERO)?,
                    None => newest_wall_plan(cx.doc),
                };
                let outline = outer_faces(cx.doc, on.as_ref()).ok_or_else(|| {
                    invalid(match &on {
                        Some(p) => format!("no closed loop of walls around plan `{}` to take as the slab", p.id),
                        None => "no closed loop of walls to take as the slab".to_string(),
                    })
                })?;
                (on, outline)
            }
            _ => return Err(invalid("give either `boundary` or `from_walls`")),
        };
        let holes = self.holes.iter().map(|h| hole(h)).collect::<Result<Vec<_>>>()?;
        if outline.len() + holes.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
            return Err(invalid(format!("a slab takes at most {MAX_POINTS} points; simplify the boundary")));
        }
        for (i, h) in holes.iter().enumerate() {
            if !inside(h, &outline) {
                return Err(invalid(format!("hole {i} is not inside the slab")));
            }
        }
        if self.concept {
            return concept(cx, self, on, &outline, &holes);
        }
        let mark = self.mark.as_deref();
        let thickness = match (mark, self.thickness) {
            (Some(_), Some(_)) => return Err(invalid("give `thickness` or `mark`, not both: a slab drawn by mark takes its row's h")),
            (Some(m), None) => units::mm(cx.doc, marked_thickness(cx.doc, m)?),
            (None, Some(t)) => positive("thickness", t)?,
            (None, None) => units::mm(cx.doc, THICKNESS_MM),
        };
        let top = self.top.unwrap_or(0.0);
        if !(top.is_finite() && top.abs() <= LIMIT) {
            return Err(invalid(format!("`top` must be a number within ±{LIMIT:e}")));
        }
        let structure = on.as_ref().is_some_and(|p| p.discipline == Discipline::Structure);
        let id = tag::new_id(self.id.as_deref(), "s", &tag::ids(cx.doc, KIND), KIND)?;
        let ring = |r: &[Vec2]| r.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "boundary": ring(&outline),
            "holes": holes.iter().map(|h| ring(h)).collect::<Vec<_>>(),
            "thickness": thickness,
            "top": top,
            "mark": mark,
        });

        let base: &Layers = cx.layers;
        let structure_layers = structure.then(|| base.with(Role::Slab, STRUCTURE_LAYER));
        let layers = structure_layers.as_ref().unwrap_or(base);
        let name = layers.name(Role::Slab).to_string();
        let created = cx.doc.layer(&name).is_none();
        let ltscale = units::linetype_scale(cx.doc, cx.scale.k);
        let mut made = Vec::with_capacity(1 + holes.len() * 3);
        {
            let mut on_layer = cx.on_layers(layers);
            made.push(on_layer.add_tagged(Role::Slab, closed(&outline), KIND, &data)?);
            for h in &holes {
                let edge = on_layer.add_tagged(Role::Slab, closed(h), KIND, &data)?;
                ensure_linetype(on_layer.doc, "DASHED");
                on_layer.doc.modify_entity(edge, |e| {
                    e.common.linetype = "DASHED".into();
                    e.common.ltscale = ltscale;
                })?;
                made.push(edge);
                for (a, b) in diagonals(h) {
                    made.push(on_layer.add_tagged(Role::Slab, line(a, b), KIND, &data)?);
                }
            }
        }
        if let Some(m) = mark {
            let h = calc_schedule::mm_text(thickness / units::mm(cx.doc, 1.0));
            let at = label_point(&outline, &holes);
            let text = super::text::label(
                cx,
                at,
                &format!("SÀN {m} h={h}"),
                units::mm(cx.doc, column::MARK_TEXT_MM),
                cadcraft_doc::HAlign::Center,
                cadcraft_doc::VAlign::Middle,
            );
            made.push(cx.add_tagged(Role::Mark, EntityKind::Text(text), KIND, &data)?);
        }
        // A slab outline on an architecture plan is a reference for the other disciplines, not
        // printed with the plan.
        if created
            && !structure
            && let Some(l) = cx.doc.layer_mut(&name)
        {
            l.plot = false;
        }
        cx.id = Some(id);
        Ok(made)
    }
}

/// A concept panel: its outline and holes on the concept layer and its label, no thickness.
fn concept(cx: &mut Ctx, op: &Slab, on: Option<PlanRec>, outline: &[Vec2], holes: &[Vec<Vec2>]) -> Result<Vec<Handle>> {
    if op.thickness.is_some() || op.top.is_some() || op.mark.is_some() {
        return Err(invalid("a concept slab takes no `thickness`, `mark` or `top`: it shows a slab panel, not its size"));
    }
    let id = tag::new_id(op.id.as_deref(), "cs", &tag::ids(cx.doc, CONCEPT_KIND), CONCEPT_KIND)?;
    let ring = |r: &[Vec2]| r.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
    let data = json!({
        "id": id,
        "plan": on.map(|p| p.id),
        "boundary": ring(outline),
        "holes": holes.iter().map(|h| ring(h)).collect::<Vec<_>>(),
        "concept": true,
    });
    let ltscale = units::linetype_scale(cx.doc, cx.scale.k);
    let mut made = Vec::with_capacity(2 + holes.len());
    for r in std::iter::once(outline).chain(holes.iter().map(Vec::as_slice)) {
        let edge = cx.add_tagged(Role::Concept, closed(r), CONCEPT_KIND, &data)?;
        cx.doc.modify_entity(edge, |e| e.common.ltscale = ltscale)?;
        made.push(edge);
    }
    let at = label_point(outline, holes);
    let text = super::text::label(
        cx,
        at,
        CONCEPT_LABEL,
        units::mm(cx.doc, column::MARK_TEXT_MM),
        cadcraft_doc::HAlign::Center,
        cadcraft_doc::VAlign::Middle,
    );
    made.push(cx.add_tagged(Role::Concept, EntityKind::Text(text), CONCEPT_KIND, &data)?);
    cx.id = Some(id);
    cx.facts.insert("engineering".into(), json!("CONCEPT_ONLY"));
    Ok(made)
}

/// The middle of the panel's bounds when it lies inside the panel and outside its holes, else the
/// middle of its first side moved a little inward.
fn label_point(outline: &[Vec2], holes: &[Vec<Vec2>]) -> Vec2 {
    let b = Bounds2::from_points(outline.iter().copied());
    let mid = b.min.mid(b.max);
    if point_in_polygon(outline, mid) && !holes.iter().any(|h| point_in_polygon(h, mid)) {
        return mid;
    }
    match outline {
        [a, c, ..] => {
            let m = a.mid(*c);
            let step = (*c - *a).perp().normalized() * (a.dist(*c) * 0.1);
            if point_in_polygon(outline, m + step) { m + step } else { m - step }
        }
        _ => mid,
    }
}

/// The thickness in mm of row `mark` of the flat-slab schedule.
fn marked_thickness(doc: &Drawing, mark: &str) -> Result<f64> {
    let rows = calc_schedule::rows(doc, ScheduleKind::Flatslab);
    let Some(row) = rows.get(mark) else {
        let known: Vec<&str> = rows.keys().map(String::as_str).collect();
        return Err(invalid(if known.is_empty() {
            format!("slab mark `{mark}`: the drawing has no flat-slab schedule; draw it first with cad_schedule kind flatslab")
        } else {
            format!("slab mark `{mark}` is not in the flat-slab schedule; its rows are {}", known.join(", "))
        }));
    };
    row.cells
        .get("h")
        .and_then(calc_schedule::length_of)
        .ok_or_else(|| invalid(format!("row `{mark}` of the flat-slab schedule has no thickness `h`")))
}

fn closed(ring: &[Vec2]) -> EntityKind {
    EntityKind::LwPolyline(LwPolyline {
        vertices: ring.iter().copied().map(PolyVertex::new).collect(),
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    })
}

/// The "ô trống" cross: corner to opposite corner, of a four-cornered hole or else of its bbox.
fn diagonals(h: &[Vec2]) -> [(Vec2, Vec2); 2] {
    if let [a, b, c, d] = h {
        return [(*a, *c), (*b, *d)];
    }
    let bb = Bounds2::from_points(h.iter().copied());
    [(bb.min, bb.max), (Vec2::new(bb.max.x, bb.min.y), Vec2::new(bb.min.x, bb.max.y))]
}

fn hole(points: &[Loc]) -> Result<Vec<Vec2>> {
    let mut pts = points.iter().map(|p| p.point("holes")).collect::<Result<Vec<_>>>()?;
    if pts.len() > 3 && pts.first() == pts.last() {
        pts.pop();
    }
    let span = Bounds2::from_points(pts.iter().copied());
    if pts.len() < 3 || shoelace(&pts).abs() <= span.width() * span.height() * 1e-12 {
        return Err(invalid("each of `holes` needs at least 3 points enclosing an area"));
    }
    Ok(pts)
}

/// Whether `ring` lies strictly inside `outline`: every corner inside, no edge meeting its edges.
fn inside(ring: &[Vec2], outline: &[Vec2]) -> bool {
    let edges = |r: &[Vec2]| r.iter().zip(r.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect::<Vec<_>>();
    let theirs = edges(outline);
    ring.iter().all(|p| point_in_polygon(outline, *p)) && edges(ring).iter().all(|(a, b)| theirs.iter().all(|(c, d)| !meets(*a, *b, *c, *d)))
}

/// Whether segments `a`-`b` and `c`-`d` cross or touch.
fn meets(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let on =
        |p: Vec2, q: Vec2, r: Vec2| side(p, q, r) == 0.0 && r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y);
    let (d1, d2, d3, d4) = (side(c, d, a), side(c, d, b), side(a, b, c), side(a, b, d));
    ((d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0)
        || on(c, d, a)
        || on(c, d, b)
        || on(a, b, c)
        || on(a, b, d)
}

/// The plan of the wall drawn last, the walls a `from_walls` slab without `plan` stands on.
fn newest_wall_plan(doc: &Drawing) -> Option<PlanRec> {
    let newest = wall::shapes(doc).into_values().max_by_key(|s| s.seq)?;
    plan_of(doc, &newest).and_then(|id| plan::plans(doc).remove(&id))
}

/// A wall's plan: its tag's, else, for a wall tagged before walls had plans, the one holding its
/// first point.
fn plan_of(doc: &Drawing, s: &Shape) -> Option<String> {
    s.plan.clone().or_else(|| s.path.first().and_then(|p| plan::plan_for(doc, None, *p).ok().flatten()).map(|p| p.id))
}

/// The outer face loop, counter-clockwise, of the tagged walls on plan `on` (on no plan when
/// `None`): the outline of their faces, opening gaps and the columns among them, traced from just
/// outside their bbox.
fn outer_faces(doc: &Drawing, on: Option<&PlanRec>) -> Option<Vec<Vec2>> {
    let want = on.map(|p| p.id.clone());
    let shapes: BTreeMap<String, Shape> = wall::shapes(doc).into_iter().filter(|(_, s)| plan_of(doc, s) == want).collect();
    let ids: BTreeSet<&str> = shapes.keys().map(String::as_str).collect();
    let mut segments: Vec<(Vec2, Vec2)> = wall::wall_faces(doc).into_iter().filter(|f| ids.contains(f.wall.as_str())).map(|f| (f.a, f.b)).collect();
    if segments.is_empty() {
        return None;
    }
    segments.extend(opening::gaps(doc, &shapes));
    let span = segments.iter().fold(Bounds2::EMPTY, |b, (p, q)| b.union(&Bounds2::new(*p, *q)));
    // Columns cut the wall faces they stand in; their outlines close those faces again.
    segments.extend(room::island_segments(doc).into_iter().filter(|(p, q)| Bounds2::new(*p, *q).intersects(&span)));
    let span = segments.iter().fold(Bounds2::EMPTY, |b, (p, q)| b.union(&Bounds2::new(*p, *q)));
    if segments.len() > loops::MAX_SEGMENTS || !encloses_a_floor(&segments, &shapes, doc) {
        return None;
    }
    let step = units::mm(doc, 1.0);
    let (lo, hi) = (span.min - Vec2::new(2.0 * step, 2.0 * step), span.max + Vec2::new(2.0 * step, 2.0 * step));
    let frame = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
    segments.extend(frame.iter().zip(frame.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)));
    let face = loops::face_around(&segments, span.min - Vec2::new(step, step))?;
    let mut outer = face.holes.into_iter().max_by(|a, b| shoelace(a).abs().total_cmp(&shoelace(b).abs()))?;
    if shoelace(&outer) < 0.0 {
        outer.reverse();
    }
    Some(without_straight_corners(outer))
}

/// Whether the walls close round some floor: a face of their lines that is neither inside a wall
/// nor a column. Open walls only make faces of their own poché, whose outline is no slab.
fn encloses_a_floor(segments: &[(Vec2, Vec2)], shapes: &BTreeMap<String, Shape>, doc: &Drawing) -> bool {
    let bands: Vec<Band> = shapes.values().flat_map(|s| joins::bands(s, &[None, None])).collect();
    let columns: Vec<Vec<Vec2>> = column::columns(doc).into_iter().map(|c| c.outline).collect();
    let eps = shapes.values().map(|s| s.thickness).fold(f64::INFINITY, f64::min) * 1e-3;
    loops::bounded_faces(segments).iter().any(|f| {
        let ring = &f.outer;
        let edges = ring.iter().zip(ring.iter().cycle().skip(1));
        let Some((a, b)) = edges.max_by(|(a, b), (c, d)| a.dist(**b).total_cmp(&c.dist(**d))) else { return false };
        // Just inside the face (left of its counter-clockwise loop), off its longest edge.
        let p = a.mid(*b) + (*b - *a).normalized().perp() * eps;
        !bands.iter().any(|band| joins::inside(p, &band.corners, 0.0)) && !columns.iter().any(|c| joins::inside(p, c, 0.0))
    })
}

/// The ring without the corners where it runs straight on, which the traced faces keep where
/// other lines met it.
fn without_straight_corners(ring: Vec<Vec2>) -> Vec<Vec2> {
    let n = ring.len();
    let size = Bounds2::from_points(ring.iter().copied());
    let tol = (size.width().max(size.height()) * 1e-9).max(f64::MIN_POSITIVE);
    let kept: Vec<Vec2> = (0..n)
        .filter(|&i| {
            let (prev, p, next) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            let (u, v) = (p - prev, next - p);
            u.cross(v).abs() > tol * (u.len() + v.len()) || u.dot(v) < 0.0
        })
        .map(|i| ring[i])
        .collect();
    if kept.len() >= 3 { kept } else { ring }
}

/// The slabs whose outline lies where their tag puts it; the first of a repeated id wins.
pub(crate) fn slabs(doc: &Drawing) -> Vec<SlabRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND || !p.closed {
            continue;
        }
        let Some(rec) = from_tag(&data) else { continue };
        let placed = p.vertices.len() == rec.boundary.len() && p.vertices.iter().zip(&rec.boundary).all(|(v, w)| v.p.near(*w, VALID_TOL));
        if placed && seen.insert(rec.id.clone()) {
            out.push(rec);
        }
    }
    out
}

fn from_tag(data: &Value) -> Option<SlabRec> {
    let ring = |v: &Value| -> Option<Vec<Vec2>> { v.as_array()?.iter().map(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect() };
    let boundary = ring(data.get("boundary")?).filter(|b| b.len() >= 3)?;
    let holes = match data.get("holes").and_then(Value::as_array) {
        Some(hs) => hs.iter().map(ring).collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    Some(SlabRec {
        id: data.get("id")?.as_str()?.to_string(),
        plan: data.get("plan").and_then(Value::as_str).map(str::to_string),
        boundary,
        holes,
        thickness: data.get("thickness").and_then(Value::as_f64).filter(|t| *t > 0.0 && *t <= LIMIT)?,
        top: data.get("top").and_then(Value::as_f64).unwrap_or(0.0),
        mark: data.get("mark").and_then(Value::as_str).map(str::to_string),
    })
}
