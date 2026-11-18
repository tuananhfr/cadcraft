//! WALL_GAP and WALL_OVERLAP over the tagged walls.

use std::collections::BTreeMap;

use cadcraft_geom::{Bounds2, Vec2};

use super::super::joins::clip;
use super::super::wall::{Face, Shape, VALID_TOL};
use super::{Report, Rule, num};

/// A wall end closer than this to another wall touches it.
const GAP_MIN_MM: f64 = 1.0;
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
pub(super) fn gaps(shapes: &BTreeMap<String, Shape>, faces: &[Face], per_mm: f64, report: &mut Report) {
    let (min_gap, max_gap) = (GAP_MIN_MM * per_mm, GAP_MAX_MM * per_mm);
    for shape in shapes.values().filter(|s| !s.closed) {
        let tol = (shape.thickness * 0.05).min(VALID_TOL);
        for (p, q, out) in free_ends(shape) {
            let caps: Vec<&Face> =
                faces.iter().filter(|f| f.wall == shape.id && near_segment(f.a, p, q, tol) && near_segment(f.b, p, q, tol)).collect();
            if caps.is_empty() {
                continue;
            }
            let mid = p.mid(q);
            // What lies ahead of the end, as wide as the wall.
            let ahead = [p, q, q + out * max_gap, p + out * max_gap];
            let nearest = faces
                .iter()
                .filter(|f| f.wall != shape.id)
                .filter_map(|f| {
                    let (t0, t1) = clip(f.a, f.b, &ahead, tol)?;
                    let d = [t0, t1].map(|t| (f.a.lerp(f.b, t) - mid).dot(out)).into_iter().fold(f64::INFINITY, f64::min);
                    Some((d, f))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0));
            let Some((d, other)) = nearest else { continue };
            if d < min_gap || d > max_gap {
                continue;
            }
            let handles: Vec<_> = caps.iter().map(|f| f.handle).chain([other.handle]).collect();
            report.add(Rule::WallGap, mid, &handles, || {
                format!(
                    "the end of wall `{}` at [{}, {}] stops {} short of wall `{}` and does not join it; extend the wall into `{}`",
                    shape.id,
                    num(mid.x),
                    num(mid.y),
                    num(d),
                    other.wall,
                    other.wall
                )
            });
        }
    }
}

/// The two face points across each end of an open wall, and the direction out of the wall there.
fn free_ends(shape: &Shape) -> Vec<(Vec2, Vec2, Vec2)> {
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

fn near_segment(p: Vec2, a: Vec2, b: Vec2, tol: f64) -> bool {
    let d = b - a;
    let t = if d.len2() > 0.0 { ((p - a).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t) <= tol
}
