//! WALL_GAP, WALL_OVERLAP, WALL_END_FREE, WALL_ANGLE and WALL_OPEN_END over the tagged walls. A
//! wall of the user's ahead of a free end counts for WALL_GAP; the user's walls are not checked.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Common, Drawing, EntityKind, Handle};
use cadcraft_geom::{Bounds2, Vec2};

use super::super::context::{Seg, context};
use super::super::joins::clip;
use super::super::tag::read_tag;
use super::super::wall::{Face, Shape, VALID_TOL, end_caps, free_ends};
use super::super::{column, detect, opening};
use super::{Report, Rule, num};

/// A wall end closer than this to another wall touches it.
pub(super) const GAP_MIN_MM: f64 = 1.0;
/// A wall end further than this from any other wall is meant to stand free.
const GAP_MAX_MM: f64 = 500.0;
/// Two walls whose directions differ by less than this sine (5°) run along each other.
const PARALLEL_SIN: f64 = 0.087;

pub(super) fn examine(faces: &[Face], report: &mut Report) {
    for f in faces {
        report.examine(f.handle, &Bounds2::new(f.a, f.b));
    }
}

/// A free end of an open wall, one that still has the line across it, with another wall ahead
/// of it within [`GAP_MAX_MM`]: the wall was meant to reach that wall and stops short.
pub(super) fn gaps(shapes: &BTreeMap<String, Shape>, faces: &[Face], existing: &[(Seg, String)], per_mm: f64, report: &mut Report) {
    let (min_gap, max_gap) = (GAP_MIN_MM * per_mm, GAP_MAX_MM * per_mm);
    for shape in shapes.values().filter(|s| !s.closed) {
        let tol = (shape.thickness * 0.05).min(VALID_TOL);
        for (p, q, out) in free_ends(shape) {
            let caps = end_caps(shape, faces, p, q, tol);
            if caps.is_empty() {
                continue;
            }
            let mid = p.mid(q);
            let Some((d, other)) = gap_ahead(shape, faces, existing, (p, q, out), (min_gap, max_gap), tol) else { continue };
            let handles: Vec<_> = caps.iter().map(|f| f.handle).chain([other.handle()]).collect();
            report.add(Rule::WallGap, mid, &handles, || match other {
                Ahead::Wall(other) => format!(
                    "the end of wall `{}` at [{}, {}] stops {} short of wall `{}` and does not join it; extend the wall into `{}`",
                    shape.id,
                    num(mid.x),
                    num(mid.y),
                    num(d),
                    other.wall,
                    other.wall
                ),
                Ahead::Existing(_, layer) => format!(
                    "the end of wall `{}` at [{}, {}] stops {} short of the existing wall on layer {layer}; extend the wall to it",
                    shape.id,
                    num(mid.x),
                    num(mid.y),
                    num(d)
                ),
            });
        }
    }
}

/// What a free end stops short of: a line of another tagged wall, or one of the user's walls.
#[derive(Clone, Copy)]
enum Ahead<'a> {
    Wall(&'a Face),
    Existing(&'a Seg, &'a str),
}

impl Ahead<'_> {
    fn handle(self) -> Handle {
        match self {
            Ahead::Wall(f) => f.handle,
            Ahead::Existing(s, _) => s.handle,
        }
    }
}

/// The user's wall lines a free end of the tagged walls may stop short of.
pub(super) fn existing(doc: &Drawing, shapes: &BTreeMap<String, Shape>, per_mm: f64) -> Vec<(Seg, String)> {
    let near =
        shapes.values().fold(Bounds2::EMPTY, |b, s| b.union(&Bounds2::from_points(s.path.iter().copied()).expand(s.thickness + GAP_MAX_MM * per_mm)));
    if near.is_empty() {
        return Vec::new();
    }
    context(doc, &detect::wall_layers(doc, None), near).faces
}

/// The nearest line of another wall, or of the user's walls, ahead of the end `p`-`q`, with its
/// distance, when that distance is a gap worth reporting.
fn gap_ahead<'a>(
    shape: &Shape,
    faces: &'a [Face],
    existing: &'a [(Seg, String)],
    end: (Vec2, Vec2, Vec2),
    (min_gap, max_gap): (f64, f64),
    tol: f64,
) -> Option<(f64, Ahead<'a>)> {
    let (p, q, out) = end;
    let mid = p.mid(q);
    // What lies ahead of the end, as wide as the wall.
    let ahead = [p, q, q + out * max_gap, p + out * max_gap];
    let distance = |a: Vec2, b: Vec2| {
        let (t0, t1) = clip(a, b, &ahead, tol)?;
        Some([t0, t1].map(|t| (a.lerp(b, t) - mid).dot(out)).into_iter().fold(f64::INFINITY, f64::min))
    };
    let walls = faces.iter().filter(|f| f.wall != shape.id).filter_map(|f| Some((distance(f.a, f.b)?, Ahead::Wall(f))));
    // A wall edited by hand counts as the user's, but its own end line is not ahead of it.
    let own: HashSet<Handle> = faces.iter().filter(|f| f.wall == shape.id).map(|f| f.handle).collect();
    let theirs = existing
        .iter()
        .filter(|(s, _)| !own.contains(&s.handle))
        .filter_map(|(s, layer)| Some((distance(s.a, s.b)?, Ahead::Existing(s, layer.as_str()))));
    let (d, other) = walls.chain(theirs).min_by(|x, y| x.0.total_cmp(&y.0))?;
    (d >= min_gap && d <= max_gap).then_some((d, other))
}

/// Two walls whose segments run along each other with their bands overlapping, both along the
/// length and across the thickness, by more than a millimetre.
pub(super) fn overlaps(shapes: &BTreeMap<String, Shape>, faces: &[Face], per_mm: f64, report: &mut Report) {
    let tol = GAP_MIN_MM * per_mm;
    // The overlap is measured on bands a thickness either side of the path at most.
    let walls: Vec<(&Shape, Bounds2)> = shapes.values().map(|s| (s, Bounds2::from_points(s.path.iter().copied()).expand(s.thickness))).collect();
    for (i, (a, abox)) in walls.iter().enumerate() {
        for (b, _) in walls.iter().skip(i + 1).filter(|(_, bbox)| bbox.intersects(abox)) {
            for (pa, qa) in a.segments() {
                let len = pa.dist(qa);
                if len <= tol {
                    continue;
                }
                let da = (qa - pa).normalized();
                let na = da.perp();
                for (pb, qb) in b.segments() {
                    let db = (qb - pb).normalized();
                    if da.cross(db).abs() > PARALLEL_SIN {
                        continue;
                    }
                    let (u, v) = ((pb - pa).dot(da), (qb - pa).dot(da));
                    let (s0, s1) = (u.min(v).max(0.0), u.max(v).min(len));
                    if s1 - s0 <= tol {
                        continue;
                    }
                    let mid = pa + da * ((s0 + s1) / 2.0);
                    let on_b = pb + db * (mid - pb).dot(db);
                    let cb = (on_b + db.perp() * b.centre() - pa).dot(na);
                    let ca = a.centre();
                    let lo = (ca - a.thickness / 2.0).max(cb - b.thickness / 2.0);
                    let hi = (ca + a.thickness / 2.0).min(cb + b.thickness / 2.0);
                    if hi - lo <= tol {
                        continue;
                    }
                    let at = |s: f64, c: f64| pa + da * s + na * c;
                    let area = [at(s0, lo), at(s1, lo), at(s1, hi), at(s0, hi)];
                    let handles: Vec<_> = faces
                        .iter()
                        .filter(|f| f.wall == a.id || f.wall == b.id)
                        .filter(|f| clip(f.a, f.b, &area, tol).is_some_and(|(t0, t1)| (t1 - t0) * f.a.dist(f.b) > tol))
                        .map(|f| f.handle)
                        .collect();
                    report.add(Rule::WallOverlap, at((s0 + s1) / 2.0, (lo + hi) / 2.0), &handles, || {
                        format!(
                            "walls `{}` and `{}` overlap for {} along their length; erase the doubled part or redraw one wall to end at the other",
                            a.id,
                            b.id,
                            num(s1 - s0)
                        )
                    });
                }
            }
        }
    }
}

pub(super) fn near_segment(p: Vec2, a: Vec2, b: Vec2, tol: f64) -> bool {
    let d = b - a;
    let t = if d.len2() > 0.0 { ((p - a).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t) <= tol
}

/// Walls this long or longer are checked for an odd angle; a short stub is often a detail.
const ANGLE_MIN_MM: f64 = 1000.0;
/// A wall within this many degrees of the dominant angle is square with the others.
const ANGLE_TOL_DEG: i64 = 2;
/// Fewer wall segments than this have no dominant direction worth comparing to.
const ANGLE_MIN_SEGMENTS: usize = 3;

/// A free end of an open wall that touches no other wall, line or polyline, and has no wall
/// ahead of it for [`gaps`] to report.
pub(super) fn free_ends_alone(
    doc: &Drawing,
    shapes: &BTreeMap<String, Shape>,
    faces: &[Face],
    existing: &[(Seg, String)],
    per_mm: f64,
    report: &mut Report,
) {
    let (min_gap, max_gap) = (GAP_MIN_MM * per_mm, GAP_MAX_MM * per_mm);
    let reach = shapes.values().map(|s| s.thickness).fold(per_mm, f64::max);
    let strokes = strokes(doc, reach, report);
    for shape in shapes.values().filter(|s| !s.closed) {
        let tol = (shape.thickness * 0.05).min(VALID_TOL);
        for (p, q, out) in free_ends(shape) {
            let caps = end_caps(shape, faces, p, q, tol);
            if caps.is_empty() || gap_ahead(shape, faces, existing, (p, q, out), (min_gap, max_gap), tol).is_some() {
                continue;
            }
            let mid = p.mid(q);
            let near = |a: Vec2, b: Vec2| near_segment(mid, a, b, shape.thickness.max(per_mm));
            let touches_wall = faces.iter().any(|f| f.wall != shape.id && near(f.a, f.b));
            if touches_wall || strokes.iter().any(|(a, b)| near(*a, *b)) {
                continue;
            }
            let handles: Vec<_> = caps.iter().map(|f| f.handle).collect();
            report.add(Rule::WallEndFree, mid, &handles, || {
                format!(
                    "the end of wall `{}` at [{}, {}] touches no other wall; extend it to the wall it should meet, or leave it if the wall stands free",
                    shape.id,
                    num(mid.x),
                    num(mid.y)
                )
            });
        }
    }
}

/// An end point of a tagged wall line that comes within [`GAP_MIN_MM`] of no other wall line,
/// opening line, column outline or plain line: the wall's outline is open there.
pub(super) fn open_ends(doc: &Drawing, shapes: &BTreeMap<String, Shape>, faces: &[Face], per_mm: f64, report: &mut Report) {
    let tol = GAP_MIN_MM * per_mm;
    let mut connectors = strokes(doc, tol, report);
    connectors.extend(opening::members(doc, shapes).into_iter().filter_map(|(h, _)| match &doc.entity(h)?.kind {
        EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
        _ => None,
    }));
    // A column cuts the walls it stands in, and its outline closes their faces, as fill and rooms read it.
    connectors.extend(column::edges(doc));
    let mut reported = HashSet::new();
    for f in faces {
        for p in [f.a, f.b] {
            if !report.scope.holds(p, &[f.handle]) {
                continue;
            }
            let meets = |a: Vec2, b: Vec2| near_segment(p, a, b, tol);
            if faces.iter().any(|g| g.handle != f.handle && meets(g.a, g.b)) || connectors.iter().any(|(a, b)| meets(*a, *b)) {
                continue;
            }
            if !reported.insert((num(p.x).to_bits(), num(p.y).to_bits())) {
                continue;
            }
            report.add(Rule::WallOpenEnd, p, &[f.handle], || {
                format!(
                    "the outline of wall `{}` is open at [{}, {}]: a wall line ends there and meets nothing; redraw the joint",
                    f.wall,
                    num(p.x),
                    num(p.y)
                )
            });
        }
    }
}

/// The straight pieces of the model-space lines and polylines on any layer that come within `reach` of the checked
/// scope, other than arch objects and broken (axis-like) lines.
fn strokes(doc: &Drawing, reach: f64, report: &Report) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    // Walls count through their faces; grid axes and dashed lines (a customer's axes) are not something a wall ends on.
    for e in doc.model.iter().filter(|e| read_tag(&e.common).is_none() && !has_gaps(doc, &e.common)) {
        let points: Vec<Vec2> = match &e.kind {
            EntityKind::Line(l) => vec![l.a.xy(), l.b.xy()],
            EntityKind::LwPolyline(p) => closed_ring(p.vertices.iter().map(|v| v.p).collect(), p.closed),
            EntityKind::Polyline3d(p) => closed_ring(p.points.iter().map(|q| q.xy()).collect(), p.closed),
            _ => continue,
        };
        if !report.meets(&Bounds2::from_points(points.iter().copied()).expand(reach)) {
            continue;
        }
        out.extend(points.iter().zip(points.iter().skip(1)).map(|(a, b)| (*a, *b)));
    }
    out
}

/// Whether the entity's linetype, its own or its layer's when `ByLayer`, has a gap in its pattern.
fn has_gaps(doc: &Drawing, common: &Common) -> bool {
    let name = if common.linetype.eq_ignore_ascii_case("ByLayer") {
        match doc.layer(&common.layer) {
            Some(layer) => layer.linetype.as_str(),
            None => return false,
        }
    } else {
        common.linetype.as_str()
    };
    doc.linetype(name).is_some_and(|lt| lt.pattern.iter().any(|d| d.length < 0.0))
}

pub(super) fn closed_ring(mut points: Vec<Vec2>, closed: bool) -> Vec<Vec2> {
    if closed && let Some(first) = points.first().copied() {
        points.push(first);
    }
    points
}

/// A wall segment of at least [`ANGLE_MIN_MM`] whose angle, modulo 90 degrees, differs by more
/// than [`ANGLE_TOL_DEG`] from the one most wall length runs at: a wall drawn a little off square.
pub(super) fn odd_angles(shapes: &BTreeMap<String, Shape>, faces: &[Face], per_mm: f64, report: &mut Report) {
    let mut segments = Vec::new();
    for shape in shapes.values() {
        for (a, b) in shape.segments() {
            let len = a.dist(b);
            if len > 0.0 && report.meets(&Bounds2::new(a, b).expand(shape.thickness)) {
                segments.push((shape, a, b, len, quarter_turn_degrees(b - a)));
            }
        }
    }
    if segments.len() < ANGLE_MIN_SEGMENTS {
        return;
    }
    let mut length_at: BTreeMap<i64, f64> = BTreeMap::new();
    for (_, _, _, len, angle) in &segments {
        *length_at.entry(*angle).or_insert(0.0) += len;
    }
    let Some((&dominant, _)) = length_at.iter().max_by(|x, y| x.1.total_cmp(y.1)) else { return };
    for (shape, a, b, len, angle) in &segments {
        let off = (angle - dominant).rem_euclid(90);
        let off = off.min(90 - off);
        if off <= ANGLE_TOL_DEG || *len < ANGLE_MIN_MM * per_mm {
            continue;
        }
        let reach = shape.thickness * 1.01;
        let handles: Vec<_> = faces
            .iter()
            .filter(|f| f.wall == shape.id && near_segment(f.a, *a, *b, reach) && near_segment(f.b, *a, *b, reach))
            .map(|f| f.handle)
            .collect();
        report.add(Rule::WallAngle, a.mid(*b), &handles, || {
            format!("wall `{}` runs at {off}\u{b0} to the other walls; check that it is meant to", shape.id)
        });
    }
}

/// The direction's angle modulo 90 degrees, in whole degrees.
fn quarter_turn_degrees(d: Vec2) -> i64 {
    (d.y.atan2(d.x).to_degrees().rem_euclid(90.0).round() as i64) % 90
}
