//! The user's walls around what `arch.apply` draws: the straight lines of untagged objects on the
//! wall layers (and of AI walls edited by hand, which are the user's again), and the closed
//! outlines a point can lie inside. A new wall ends against them; checks measure gaps to them.
//! They are never edited.

use std::collections::HashSet;

use cadcraft_doc::{Drawing, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, point_in_polygon};

use super::detect::{self, Source};
use super::tag::has_tag;

/// A straight line of the user's.
pub(crate) struct Seg {
    pub a: Vec2,
    pub b: Vec2,
    pub handle: Handle,
}

/// The user's wall lines and closed wall outlines near a place, each with its layer.
pub(crate) struct Context {
    pub faces: Vec<(Seg, String)>,
    pub outlines: Vec<(Vec<Vec2>, String)>,
}

/// Where a ray first meets one of the user's faces.
pub(crate) struct Hit<'a> {
    pub distance: f64,
    pub face: &'a Seg,
    pub layer: &'a str,
}

/// The user's wall lines on `layers` whose bounds meet `near`, the closed outlines among them and
/// the bands between the two faces of each wall `drawing.detect` pairs there. Top-level objects
/// only: a block's contents are left to `adopt`.
pub(crate) fn context(d: &Drawing, layers: &[String], near: Bounds2) -> Context {
    let mut cx = Context { faces: Vec::new(), outlines: Vec::new() };
    if layers.is_empty() || near.is_empty() {
        return cx;
    }
    let wanted: HashSet<String> = layers.iter().map(|l| l.to_ascii_lowercase()).collect();
    let edited = detect::edited_walls(d);
    for e in d.model.iter() {
        if !wanted.contains(&e.common.layer.to_ascii_lowercase()) || (has_tag(&e.common) && !edited.contains(&e.handle)) {
            continue;
        }
        let (points, closed, straight): (Vec<Vec2>, bool, Vec<bool>) = match &e.kind {
            EntityKind::Line(l) => (vec![l.a.xy(), l.b.xy()], false, vec![true]),
            EntityKind::LwPolyline(p) => (p.vertices.iter().map(|v| v.p).collect(), p.closed, p.vertices.iter().map(|v| v.bulge == 0.0).collect()),
            EntityKind::Polyline3d(p) => (p.points.iter().map(|q| q.xy()).collect(), p.closed, vec![true; p.points.len()]),
            _ => continue,
        };
        if points.len() < 2 || !points.iter().all(|p| p.is_finite()) || !entity_bounds(d, e, 0).intersects(&near) {
            continue;
        }
        let n = points.len();
        let spans = if closed { n } else { n - 1 };
        for i in 0..spans {
            let (a, b) = (points[i], points[(i + 1) % n]);
            if straight.get(i).copied().unwrap_or(true) && a != b {
                cx.faces.push((Seg { a, b, handle: e.handle }, e.common.layer.clone()));
            }
        }
        if closed && n >= 3 && straight.iter().all(|s| *s) {
            cx.outlines.push((points, e.common.layer.clone()));
        }
    }
    let (pieces, _) = detect::pieces(d, layers, Some(near), false);
    for p in pieces.into_iter().filter(|p| p.source == Source::Pair) {
        let half = (p.b - p.a).normalized().perp() * (p.thickness / 2.0);
        cx.outlines.push((vec![p.a - half, p.b - half, p.b + half, p.a + half], p.layer));
    }
    cx
}

impl Context {
    pub(crate) fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The nearest face the ray from `at` along the unit `dir` crosses at `min_sin` (the sine of
    /// the angle) or more, from `-eps` to `reach` along it.
    pub(crate) fn hit(&self, at: Vec2, dir: Vec2, reach: f64, min_sin: f64, eps: f64) -> Option<Hit<'_>> {
        self.faces
            .iter()
            .filter_map(|(f, layer)| {
                let along = f.b - f.a;
                let len = along.len();
                let denom = dir.cross(along);
                if len <= 0.0 || (denom / len).abs() < min_sin {
                    return None;
                }
                let s = (f.a - at).cross(along) / denom;
                let t = (f.a - at).cross(dir) / denom;
                let slack = eps / len;
                ((-eps..=reach).contains(&s) && (-slack..=1.0 + slack).contains(&t)).then_some(Hit { distance: s.max(0.0), face: f, layer })
            })
            .min_by(|x, y| x.distance.total_cmp(&y.distance))
    }

    /// Whether `p` lies inside one of the user's closed wall outlines, more than `eps` from its edge.
    pub(crate) fn holds(&self, p: Vec2, eps: f64) -> bool {
        self.outlines.iter().any(|(ring, _)| point_in_polygon(ring, p) && edge_distance(ring, p) > eps)
    }
}

fn edge_distance(ring: &[Vec2], p: Vec2) -> f64 {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| {
            let d = *b - *a;
            let t = if d.len2() > 0.0 { ((p - *a).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
            p.dist(*a + d * t)
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: [f64; 2], b: [f64; 2]) -> (Seg, String) {
        (Seg { a: Vec2::new(a[0], a[1]), b: Vec2::new(b[0], b[1]), handle: Handle(1) }, "W".into())
    }

    #[test]
    fn a_ray_meets_the_nearest_crossing_face() {
        let cx = Context {
            faces: vec![seg([0.0, 0.0], [100.0, 0.0]), seg([0.0, -50.0], [100.0, -50.0]), seg([60.0, -200.0], [60.0, 200.0])],
            outlines: Vec::new(),
        };
        let hit = cx.hit(Vec2::new(50.0, 30.0), Vec2::new(0.0, -1.0), 100.0, 0.5, 1e-6).unwrap();
        assert!((hit.distance - 30.0).abs() < 1e-9);
        assert!(cx.hit(Vec2::new(50.0, 30.0), Vec2::new(0.0, -1.0), 20.0, 0.5, 1e-6).is_none());
        assert!(cx.hit(Vec2::new(50.0, 30.0), Vec2::new(0.0, 1.0), 100.0, 0.5, 1e-6).is_none());
    }

    #[test]
    fn a_point_on_the_edge_is_not_inside() {
        let ring = vec![Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(100.0, 10.0), Vec2::new(0.0, 10.0)];
        let cx = Context { faces: Vec::new(), outlines: vec![(ring, "W".into())] };
        assert!(cx.holds(Vec2::new(50.0, 5.0), 1e-6));
        assert!(!cx.holds(Vec2::new(50.0, 10.0), 1e-6));
        assert!(!cx.holds(Vec2::new(50.0, 20.0), 1e-6));
    }
}
