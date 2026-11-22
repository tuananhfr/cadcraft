//! Wall pieces of a drawing the AI did not draw: closed rectangle outlines and pairs of parallel
//! lines on the wall layers, and the other closed outlines there (wall masses).

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, shoelace};
use cadcraft_render::paper::insunits_mm;
use serde_json::Value;

use super::super::check::stale::stale;
use super::super::tag::{has_tag, read_tag};
use super::super::wall;
use crate::cmd::inquiry::kind_area;
use crate::cmd::inquiry::leaves::leaves;

/// Thinnest and thickest wall, in mm: thinner is a frame or a finish line, thicker two walls.
const MIN_THICKNESS_MM: f64 = 50.0;
const MAX_THICKNESS_MM: f64 = 1000.0;

/// Width of a direction bin and the most a rectangle corner may be off square, in degrees.
const ANGLE_STEP: f64 = 0.5;

/// Two parallel lines this close (in mm) lie on one line: a face broken by a gap, not a wall.
const COLLINEAR_MM: f64 = 1.0;

/// Objects `blocks: true` visits at most, as `drawing.query`.
const VISIT_BUDGET: usize = 200_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A closed rectangle outline.
    Rect,
    /// Two parallel face lines.
    Pair,
}

impl Source {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Source::Rect => "rect",
            Source::Pair => "pair",
        }
    }
}

/// A straight run of wall found in the user's lines: its centre line from `a` to `b`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    pub layer: String,
    pub a: Vec2,
    pub b: Vec2,
    pub thickness: f64,
    pub handles: Vec<Handle>,
    pub source: Source,
    /// Inside a block reference: its handles are the definition's and select nothing.
    pub nested: bool,
}

/// A closed outline on a wall layer that is no rectangle: a wall wrapped round a column, a
/// thickened corner.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mass {
    pub layer: String,
    pub bbox: Bounds2,
    /// Square metres.
    pub area: f64,
    pub handles: Vec<Handle>,
}

/// One straight line on a wall layer, from a LINE or an open polyline.
struct Seg {
    a: Vec2,
    b: Vec2,
    handle: Handle,
}

/// The lines of one layer, inside one reference (or none), that can pair.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Group {
    layer: String,
    path: Vec<Handle>,
    bin: i64,
}

/// The wall pieces and masses on `layers` whose band or bounds meet `window`; with `blocks`, also
/// those inside block references. Objects `arch.apply` drew are left out unless edited by hand.
pub(crate) fn pieces(d: &Drawing, layers: &[String], window: Option<Bounds2>, blocks: bool) -> (Vec<Piece>, Vec<Mass>) {
    let mm = 1.0 / insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let sq_m = {
        let metres = 1.0 / mm / 1000.0;
        metres * metres
    };
    let wanted: HashSet<String> = layers.iter().map(|l| l.to_ascii_lowercase()).collect();
    let edited = edited_walls(d);
    let mut found = Found { mm, sq_m, pieces: Vec::new(), masses: Vec::new(), lines: BTreeMap::new() };
    let mut visit = |e: &Entity, layer: &str, path: &[Handle]| {
        if !wanted.contains(&layer.to_ascii_lowercase()) || (has_tag(&e.common) && !edited.contains(&e.handle)) {
            return;
        }
        found.entity(d, e, layer, path);
    };
    if blocks {
        let mut budget = VISIT_BUDGET;
        leaves(d, &d.model, &mut budget, &mut |leaf| visit(&leaf.entity, &leaf.layer, &leaf.path));
    } else {
        for e in d.model.iter() {
            visit(e, &e.common.layer, &[]);
        }
    }
    let Found { mut pieces, mut masses, lines, .. } = found;
    for (group, segs) in lines {
        pair(&group, &segs, mm, &mut pieces);
    }
    if let Some(w) = window {
        pieces.retain(|p| Bounds2::from_points([p.a, p.b]).expand(p.thickness / 2.0).intersects(&w));
        masses.retain(|m| m.bbox.intersects(&w));
    }
    (pieces, masses)
}

/// Every line of the walls edited by hand, those still where their tag puts them too: a wall the
/// user dragged partly off its tag is theirs again, whole.
pub(crate) fn edited_walls(d: &Drawing) -> HashSet<Handle> {
    let ids: HashSet<String> = stale(d, wall::KIND).into_keys().collect();
    if ids.is_empty() {
        return HashSet::new();
    }
    d.model
        .iter()
        .filter(|e| {
            read_tag(&e.common)
                .is_some_and(|(kind, data)| kind == wall::KIND && data.get("id").and_then(Value::as_str).is_some_and(|id| ids.contains(id)))
        })
        .map(|e| e.handle)
        .collect()
}

struct Found {
    /// Drawing units per mm.
    mm: f64,
    /// Square metres per square drawing unit.
    sq_m: f64,
    pieces: Vec<Piece>,
    masses: Vec<Mass>,
    lines: BTreeMap<Group, Vec<Seg>>,
}

impl Found {
    fn entity(&mut self, d: &Drawing, e: &Entity, layer: &str, path: &[Handle]) {
        match &e.kind {
            EntityKind::Line(l) => self.line(l.a.xy(), l.b.xy(), e.handle, layer, path),
            EntityKind::LwPolyline(pl) => {
                let pts: Vec<Vec2> = pl.vertices.iter().map(|v| v.p).collect();
                match outline(&pts, pl.closed) {
                    Some(ring) => self.outline(d, e, &ring, layer, path),
                    None => {
                        let n = pl.vertices.len();
                        let spans = if pl.closed { n } else { n.saturating_sub(1) };
                        for i in 0..spans {
                            if pl.vertices[i].bulge == 0.0 {
                                self.line(pts[i], pts[(i + 1) % n], e.handle, layer, path);
                            }
                        }
                    }
                }
            }
            EntityKind::Polyline3d(pl) => {
                let pts: Vec<Vec2> = pl.points.iter().map(|p| p.xy()).collect();
                match outline(&pts, pl.closed) {
                    Some(ring) => self.outline(d, e, &ring, layer, path),
                    None => {
                        for w in pts.windows(2) {
                            self.line(w[0], w[1], e.handle, layer, path);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn line(&mut self, a: Vec2, b: Vec2, handle: Handle, layer: &str, path: &[Handle]) {
        if !(a.is_finite() && b.is_finite()) || a.dist(b) <= self.mm * COLLINEAR_MM {
            return;
        }
        let group = Group { layer: layer.to_string(), path: path.to_vec(), bin: bin(b - a) };
        self.lines.entry(group).or_default().push(Seg { a, b, handle });
    }

    /// A closed outline: a wall piece when it is a wall-sized rectangle, a mass when it is no
    /// rectangle at all; a small rectangle (a door frame, a column) is neither.
    fn outline(&mut self, d: &Drawing, e: &Entity, ring: &[Vec2], layer: &str, path: &[Handle]) {
        let (straight, area) = match &e.kind {
            EntityKind::LwPolyline(pl) => (pl.vertices.iter().all(|v| v.bulge == 0.0), kind_area(&e.kind).map_or(0.0, |(a, _)| a)),
            _ => (true, shoelace(ring).abs()),
        };
        if straight && let Some((a, b, t)) = rectangle(ring) {
            if (MIN_THICKNESS_MM * self.mm..=MAX_THICKNESS_MM * self.mm).contains(&t) && a.dist(b) >= 2.0 * t {
                let (a, b) = ordered(a, b);
                self.pieces.push(Piece {
                    layer: layer.to_string(),
                    a,
                    b,
                    thickness: t,
                    handles: vec![e.handle],
                    source: Source::Rect,
                    nested: !path.is_empty(),
                });
            }
            return;
        }
        // Arcs bulge past the corners.
        let bbox = if straight { Bounds2::from_points(ring.iter().copied()) } else { entity_bounds(d, e, 0) };
        self.masses.push(Mass { layer: layer.to_string(), bbox, area: area * self.sq_m, handles: vec![e.handle] });
    }
}

/// The corners of a closed outline without repeats, the closing one included; `None` for an open
/// one or fewer than three corners.
fn outline(pts: &[Vec2], closed: bool) -> Option<Vec<Vec2>> {
    let mut ring: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.is_finite() {
            return None;
        }
        if ring.last().is_none_or(|q| !same(*q, p)) {
            ring.push(p);
        }
    }
    let shut = ring.len() > 3 && same(ring[0], ring[ring.len() - 1]);
    if shut {
        ring.pop();
    }
    ((closed || shut) && ring.len() >= 3).then_some(ring)
}

fn same(p: Vec2, q: Vec2) -> bool {
    p.dist(q) <= 1e-9 * (1.0 + p.len().max(q.len()))
}

/// A four-corner outline whose corners are square: the centre line along its long sides and its
/// short side.
fn rectangle(ring: &[Vec2]) -> Option<(Vec2, Vec2, f64)> {
    let [p0, p1, p2, p3] = ring else { return None };
    let edges = [*p1 - *p0, *p2 - *p1, *p3 - *p2, *p0 - *p3];
    let square = (0..4).all(|i| {
        let (u, v) = (edges[i], edges[(i + 1) % 4]);
        (u.cross(v).abs().atan2(u.dot(v)).to_degrees() - 90.0).abs() <= ANGLE_STEP
    });
    if !square {
        return None;
    }
    let (first, second) = ((edges[0].len() + edges[2].len()) / 2.0, (edges[1].len() + edges[3].len()) / 2.0);
    // The centre line joins the middles of the short sides.
    Some(if first >= second { (p3.mid(*p0), p1.mid(*p2), second) } else { (p0.mid(*p1), p2.mid(*p3), first) })
}

/// The direction bin of `v`: its angle in [0°, 180°) to the nearest [`ANGLE_STEP`].
fn bin(v: Vec2) -> i64 {
    let deg = v.y.atan2(v.x).to_degrees().rem_euclid(180.0);
    let bins = (180.0 / ANGLE_STEP) as i64;
    ((deg / ANGLE_STEP).round() as i64).rem_euclid(bins)
}

/// The unit direction of a bin.
fn unit(bin: i64) -> Vec2 {
    Vec2::from_angle((bin as f64 * ANGLE_STEP).to_radians())
}

/// `a` and `b` running the way of their bin, so one wall reads the same from either end.
fn ordered(a: Vec2, b: Vec2) -> (Vec2, Vec2) {
    if (b - a).dot(unit(bin(b - a))) < 0.0 { (b, a) } else { (a, b) }
}

/// A line measured across and along its bin's direction.
struct Placed<'a> {
    seg: &'a Seg,
    offset: f64,
    from: f64,
    to: f64,
}

/// Pairs each line with the nearest parallel line beside it that it overlaps, when they are a
/// wall's thickness apart and overlap enough to be its two faces.
fn pair(group: &Group, segs: &[Seg], mm: f64, out: &mut Vec<Piece>) {
    let u = unit(group.bin);
    let n = u.perp();
    let mut placed: Vec<Placed> = segs
        .iter()
        .map(|seg| {
            let (s, t) = (seg.a.dot(u), seg.b.dot(u));
            Placed { seg, offset: seg.a.mid(seg.b).dot(n), from: s.min(t), to: s.max(t) }
        })
        .collect();
    placed.sort_by(|p, q| p.offset.total_cmp(&q.offset));
    let (collinear, min_t, max_t) = (COLLINEAR_MM * mm, MIN_THICKNESS_MM * mm, MAX_THICKNESS_MM * mm);
    let overlap = |p: &Placed, q: &Placed| p.to.min(q.to) - p.from.max(q.from);
    for (i, p) in placed.iter().enumerate() {
        let beside = placed[i + 1..].iter().take_while(|q| q.offset - p.offset <= max_t + collinear);
        let Some(nearest) = beside.clone().find(|q| q.offset - p.offset > collinear && overlap(p, q) > 0.0).map(|q| q.offset) else {
            continue;
        };
        for q in beside.filter(|q| (q.offset - nearest).abs() <= collinear) {
            let (t, shared) = (q.offset - p.offset, overlap(p, q));
            let shorter = (p.to - p.from).min(q.to - q.from);
            if !(min_t..=max_t).contains(&t) || shared <= 0.0 || shared < (2.0 * t).max(shorter / 2.0) {
                continue;
            }
            let centre = n * ((p.offset + q.offset) / 2.0);
            let (from, to) = (p.from.max(q.from), p.to.min(q.to));
            let mut handles = vec![p.seg.handle];
            if q.seg.handle != p.seg.handle {
                handles.push(q.seg.handle);
            }
            out.push(Piece {
                layer: group.layer.clone(),
                a: centre + u * from,
                b: centre + u * to,
                thickness: t,
                handles,
                source: Source::Pair,
                nested: !group.path.is_empty(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilted_rectangle_is_measured_along_its_sides() {
        let (c, s) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let at = |x: f64, y: f64| Vec2::new(x * c - y * s, x * s + y * c);
        let (a, b, t) = rectangle(&[at(0.0, 0.0), at(3000.0, 0.0), at(3000.0, 200.0), at(0.0, 200.0)]).unwrap();
        assert!((t - 200.0).abs() < 1e-6 && (a.dist(b) - 3000.0).abs() < 1e-6);
    }
}
