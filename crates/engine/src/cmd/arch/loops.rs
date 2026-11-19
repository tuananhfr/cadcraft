//! The smallest closed loop of segments around a point, with the separate parts standing inside
//! it: the segments are split where they meet into a planar graph, and its faces are traced with
//! the face kept on the left.

use std::collections::{HashMap, HashSet};

use cadcraft_geom::{Bounds2, Vec2, point_in_polygon, shoelace};

/// Most segments one search takes: splitting them is quadratic where they crowd together.
pub(crate) const MAX_SEGMENTS: usize = 20_000;

/// Points closer than this part of the segments' extent are one point.
const TOL: f64 = 1e-7;

/// The face of a planar graph around a point.
pub(crate) struct RoomFace {
    /// Its loop, counter-clockwise.
    pub outer: Vec<Vec2>,
    /// The outlines, clockwise, of the parts not joined to the loop that stand inside it.
    pub holes: Vec<Vec<Vec2>>,
}

/// The loop, as its corner points counter-clockwise, of the smallest face of the segments'
/// planar graph that holds `p`; `None` when `p` lies in no closed loop.
#[allow(dead_code, reason = "for callers that need only the ring; rooms take the holes too")]
pub(crate) fn smallest_loop(segments: &[(Vec2, Vec2)], p: Vec2) -> Option<Vec<Vec2>> {
    face_around(segments, p).map(|f| f.outer)
}

/// The smallest face of the segments' planar graph that holds `p`, with the outlines of the
/// other parts inside it that do not hold `p` and stand inside no other such part; `None` when
/// `p` lies in no closed loop.
pub(crate) fn face_around(segments: &[(Vec2, Vec2)], p: Vec2) -> Option<RoomFace> {
    let segments: Vec<(Vec2, Vec2)> = segments.iter().copied().filter(|(a, b)| a.is_finite() && b.is_finite()).collect();
    let extent = Bounds2::from_points(segments.iter().flat_map(|(a, b)| [*a, *b]));
    if extent.is_empty() || !extent.contains(p) {
        return None;
    }
    let eps = (extent.width().max(extent.height()) * TOL).max(1e-9);
    let segments: Vec<(Vec2, Vec2)> = segments.iter().copied().filter(|(a, b)| a.dist(*b) > eps).collect();
    let cuts = split(&segments, eps);
    let mut nodes = Nodes::new(eps);
    let mut edges = HashSet::new();
    for ((a, b), mut ts) in segments.iter().zip(cuts) {
        ts.sort_by(f64::total_cmp);
        let ids: Vec<usize> = ts.iter().map(|t| nodes.id(a.lerp(*b, *t))).collect();
        for (u, v) in ids.iter().zip(ids.iter().skip(1)) {
            if u != v {
                edges.insert((*u.min(v), *u.max(v)));
            }
        }
    }
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); nodes.points.len()];
    for (u, v) in &edges {
        if let Some(n) = around.get_mut(*u) {
            n.push(*v);
        }
        if let Some(n) = around.get_mut(*v) {
            n.push(*u);
        }
    }
    let pts = &nodes.points;
    let angle = |from: usize, to: usize| match (pts.get(from), pts.get(to)) {
        (Some(a), Some(b)) => (*b - *a).angle(),
        _ => 0.0,
    };
    for (u, n) in around.iter_mut().enumerate() {
        n.sort_by(|x, y| angle(u, *x).total_cmp(&angle(u, *y)));
    }

    let mut seen = HashSet::new();
    let mut faces: Vec<(f64, Vec<Vec2>)> = Vec::new();
    for (u, n) in around.iter().enumerate() {
        for &v in n {
            if seen.contains(&(u, v)) {
                continue;
            }
            let ring = trace(&around, (u, v), &mut seen);
            let poly: Vec<Vec2> = ring.iter().filter_map(|i| pts.get(*i).copied()).collect();
            faces.push((shoelace(&poly), poly));
        }
    }
    // Bounded faces trace counter-clockwise; the outside of each part clockwise.
    let min_area = eps * eps;
    let (_, outer) = faces.iter().filter(|(area, poly)| *area > min_area && point_in_polygon(poly, p)).min_by(|x, y| x.0.total_cmp(&y.0))?;
    let inside: Vec<&Vec<Vec2>> = faces
        .iter()
        .filter(|(area, poly)| *area < -min_area && !point_in_polygon(poly, p) && poly.iter().all(|q| point_in_polygon(outer, *q)))
        .map(|(_, poly)| poly)
        .collect();
    let holes = inside
        .iter()
        .enumerate()
        .filter(|(i, h)| !inside.iter().enumerate().any(|(j, g)| j != *i && h.iter().all(|q| point_in_polygon(g, *q))))
        .map(|(_, h)| (*h).clone())
        .collect();
    Some(RoomFace { outer: outer.clone(), holes })
}

/// The face to the left of the half-edge `start`: at each node it leaves by the edge just
/// clockwise of the one it came in on.
fn trace(around: &[Vec<usize>], start: (usize, usize), seen: &mut HashSet<(usize, usize)>) -> Vec<usize> {
    let mut ring = Vec::new();
    let (mut u, mut v) = start;
    while seen.insert((u, v)) {
        ring.push(u);
        let Some(n) = around.get(v) else { break };
        let Some(back) = n.iter().position(|w| *w == u) else { break };
        let Some(&next) = n.get((back + n.len() - 1) % n.len()) else { break };
        (u, v) = (v, next);
    }
    ring
}

/// For each segment, the parameters where it starts, ends and meets another segment.
fn split(segments: &[(Vec2, Vec2)], eps: f64) -> Vec<Vec<f64>> {
    let mut cuts: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; segments.len()];
    let boxes: Vec<Bounds2> = segments.iter().map(|(a, b)| Bounds2::new(*a, *b).expand(eps)).collect();
    let mut order: Vec<usize> = (0..segments.len()).collect();
    order.sort_by(|i, j| boxes.get(*i).map_or(0.0, |b| b.min.x).total_cmp(&boxes.get(*j).map_or(0.0, |b| b.min.x)));
    for (k, &i) in order.iter().enumerate() {
        let (Some(bi), Some(si)) = (boxes.get(i), segments.get(i)) else { continue };
        for &j in order.iter().skip(k + 1) {
            let (Some(bj), Some(sj)) = (boxes.get(j), segments.get(j)) else { continue };
            if bj.min.x > bi.max.x {
                break;
            }
            if !bi.intersects(bj) {
                continue;
            }
            let (on_i, on_j) = meetings(*si, *sj, eps);
            if let Some(c) = cuts.get_mut(i) {
                c.extend(on_i);
            }
            if let Some(c) = cuts.get_mut(j) {
                c.extend(on_j);
            }
        }
    }
    cuts
}

/// Where two segments meet, as parameters along each: a crossing, an end on the other one, or
/// the ends of an overlap.
fn meetings((a, b): (Vec2, Vec2), (c, d): (Vec2, Vec2), eps: f64) -> (Vec<f64>, Vec<f64>) {
    let (r, q) = (b - a, d - c);
    let (lr, lq) = (r.len(), q.len());
    let denom = r.cross(q);
    if denom.abs() > 1e-12 * lr * lq {
        let s = (c - a).cross(q) / denom;
        let u = (c - a).cross(r) / denom;
        let (es, eu) = (eps / lr, eps / lq);
        if (-es..=1.0 + es).contains(&s) && (-eu..=1.0 + eu).contains(&u) {
            return (vec![s.clamp(0.0, 1.0)], vec![u.clamp(0.0, 1.0)]);
        }
        return (Vec::new(), Vec::new());
    }
    if (r / lr).cross(c - a).abs() > eps {
        return (Vec::new(), Vec::new());
    }
    let on = |p: Vec2, from: Vec2, dir: Vec2, len: f64| {
        let t = (p - from).dot(dir) / (len * len);
        (-eps / len..=1.0 + eps / len).contains(&t).then_some(t.clamp(0.0, 1.0))
    };
    ([c, d].into_iter().filter_map(|p| on(p, a, r, lr)).collect(), [a, b].into_iter().filter_map(|p| on(p, c, q, lq)).collect())
}

/// Points merged within a tolerance, found through a grid of cells.
struct Nodes {
    points: Vec<Vec2>,
    cells: HashMap<(i64, i64), Vec<usize>>,
    eps: f64,
}

impl Nodes {
    fn new(eps: f64) -> Nodes {
        Nodes { points: Vec::new(), cells: HashMap::new(), eps }
    }

    fn cell(&self, p: Vec2) -> (i64, i64) {
        let size = self.eps * 4.0;
        ((p.x / size).floor() as i64, (p.y / size).floor() as i64)
    }

    fn id(&mut self, p: Vec2) -> usize {
        let (cx, cy) = self.cell(p);
        for x in cx.saturating_sub(1)..=cx.saturating_add(1) {
            for y in cy.saturating_sub(1)..=cy.saturating_add(1) {
                if let Some(found) =
                    self.cells.get(&(x, y)).and_then(|ids| ids.iter().find(|i| self.points.get(**i).is_some_and(|q| q.near(p, self.eps))))
                {
                    return *found;
                }
            }
        }
        let id = self.points.len();
        self.points.push(p);
        self.cells.entry((cx, cy)).or_default().push(id);
        id
    }
}
