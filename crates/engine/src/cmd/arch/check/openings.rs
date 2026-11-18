//! OPENING_OFF_WALL and DOOR_SWING_CLASH over the tagged openings.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use cadcraft_doc::{Drawing, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, angle_in_sweep};
use serde_json::Value;

use super::super::joins::inside;
use super::super::opening::KIND;
use super::super::tag::read_tag;
use super::super::wall::{Face, Shape, VALID_TOL};
use super::{Report, Rule};

fn text<'a>(data: &'a Value, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Openings whose objects carry a tag but none of them is where the tag puts it, and none of
/// whose lines lies in a tagged wall: the wall they were cut in was erased, moved or redrawn.
/// The tags are read directly here, since the openings that count as members are exactly the
/// ones on their wall. A copy that sits in another wall is left alone, like any untagged object.
pub(super) fn off_wall(doc: &Drawing, shapes: &BTreeMap<String, Shape>, members: &[(Handle, Value)], report: &mut Report) {
    let placed: HashSet<&str> = members.iter().map(|(_, data)| text(data, "id")).collect();
    let mut strays: BTreeMap<String, Vec<(Handle, Bounds2, Option<Vec2>, Value)>> = BTreeMap::new();
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let b = entity_bounds(doc, e, 0);
        report.examine(e.handle, &b);
        let id = text(&data, "id");
        if placed.contains(id) {
            continue;
        }
        let mid = match &e.kind {
            EntityKind::Line(l) => Some(l.a.xy().mid(l.b.xy())),
            _ => None,
        };
        strays.entry(id.to_string()).or_default().push((e.handle, b, mid, data));
    }
    if strays.is_empty() {
        return;
    }
    let bands = bands(shapes);
    for (id, objects) in strays {
        let in_wall = objects.iter().filter_map(|o| o.2).any(|p| bands.iter().any(|(band, tol)| inside(p, band, -tol)));
        if in_wall {
            continue;
        }
        let bounds = objects.iter().fold(Bounds2::EMPTY, |b, o| b.union(&o.1));
        let handles: Vec<Handle> = objects.iter().map(|o| o.0).collect();
        let Some((_, _, _, data)) = objects.first() else { continue };
        let (kind, wall) = (text(data, "type"), text(data, "wall"));
        report.add(Rule::OpeningOffWall, bounds.center(), &handles, || {
            format!(
                "{kind} `{id}` is not on a wall drawn by arch.apply: wall `{wall}` it was cut in is gone or has moved; erase the {kind} and add it again on a wall"
            )
        });
    }
}

/// Each segment of each tagged wall as the quad between its faces, with the tolerance of that wall.
fn bands(shapes: &BTreeMap<String, Shape>) -> Vec<([Vec2; 4], f64)> {
    let mut out = Vec::new();
    for s in shapes.values() {
        let (l, r) = s.offsets();
        let tol = (s.thickness * 0.05).min(VALID_TOL);
        for (a, b) in s.face(l).into_iter().zip(s.face(r)) {
            out.push(([a.0, a.1, b.1, b.0], tol));
        }
    }
    out
}

/// A door's swing, from the arc of a tagged door.
struct Swing {
    handle: Handle,
    id: String,
    centre: Vec2,
    radius: f64,
    start: f64,
    end: f64,
}

impl Swing {
    fn ends(&self) -> [Vec2; 2] {
        [Vec2::polar(self.centre, self.radius, self.start), Vec2::polar(self.centre, self.radius, self.end)]
    }

    fn bounds(&self) -> Bounds2 {
        let r = Vec2::new(self.radius, self.radius);
        Bounds2 { min: self.centre - r, max: self.centre + r }
    }

    /// Whether `p`, on the swing's circle, is on the arc and not at either end of it: the arc
    /// ends on its own wall's face and at its leaf.
    fn crossed_at(&self, p: Vec2) -> bool {
        let tol = (self.radius * 0.01).min(VALID_TOL);
        angle_in_sweep((p - self.centre).angle(), self.start, self.end) && self.ends().iter().all(|e| e.dist(p) > tol)
    }
}

/// Door arcs that cross a wall face or another door's arc.
pub(super) fn swing_clashes(doc: &Drawing, members: &[(Handle, Value)], faces: &[Face], report: &mut Report) {
    let swings: Vec<Swing> = members
        .iter()
        .filter(|(_, data)| text(data, "type") == "door")
        .filter_map(|(h, data)| match &doc.entity(*h)?.kind {
            EntityKind::Arc(a) if a.radius.is_finite() && a.radius > 0.0 => {
                Some(Swing { handle: *h, id: text(data, "id").to_string(), centre: a.center.xy(), radius: a.radius, start: a.start, end: a.end })
            }
            _ => None,
        })
        .collect();
    for s in &swings {
        report.examine(s.handle, &s.bounds());
    }
    for s in &swings {
        if !report.meets(&s.bounds()) {
            continue;
        }
        let mut walls = BTreeSet::new();
        for f in faces.iter().filter(|f| Bounds2::new(f.a, f.b).intersects(&s.bounds())) {
            if walls.contains(&f.wall) {
                continue;
            }
            let Some(p) = segment_circle(f.a, f.b, s.centre, s.radius).into_iter().find(|p| s.crossed_at(*p)) else { continue };
            walls.insert(f.wall.clone());
            report.add(Rule::DoorSwingClash, p, &[s.handle, f.handle], || {
                format!("the swing of door `{}` crosses wall `{}`; flip its `side` or `hinge`, or move the door", s.id, f.wall)
            });
        }
    }
    for (i, a) in swings.iter().enumerate() {
        for b in swings.iter().skip(i + 1).filter(|b| b.bounds().intersects(&a.bounds())) {
            let Some(p) = circle_circle(a.centre, a.radius, b.centre, b.radius).into_iter().find(|p| a.crossed_at(*p) && b.crossed_at(*p)) else {
                continue;
            };
            report.add(Rule::DoorSwingClash, p, &[a.handle, b.handle], || {
                format!("the swings of doors `{}` and `{}` cross; flip the `side` or `hinge` of one, or move it", a.id, b.id)
            });
        }
    }
}

/// Where the segment `a`–`b` meets the circle.
fn segment_circle(a: Vec2, b: Vec2, c: Vec2, r: f64) -> Vec<Vec2> {
    let d = b - a;
    let f = a - c;
    let qa = d.dot(d);
    if qa <= 0.0 {
        return Vec::new();
    }
    let qb = 2.0 * f.dot(d);
    let disc = qb * qb - 4.0 * qa * (f.dot(f) - r * r);
    if disc.is_nan() || disc < 0.0 {
        return Vec::new();
    }
    let root = disc.sqrt();
    [(-qb - root) / (2.0 * qa), (-qb + root) / (2.0 * qa)].into_iter().filter(|t| (-1e-9..=1.0 + 1e-9).contains(t)).map(|t| a + d * t).collect()
}

/// Where two circles meet.
fn circle_circle(c1: Vec2, r1: f64, c2: Vec2, r2: f64) -> Vec<Vec2> {
    let d = c1.dist(c2);
    if d.is_nan() || d <= 0.0 || d > r1 + r2 || d < (r1 - r2).abs() {
        return Vec::new();
    }
    let along = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - along * along).max(0.0).sqrt();
    let u = (c2 - c1) * (1.0 / d);
    let m = c1 + u * along;
    vec![m + u.perp() * h, m - u.perp() * h]
}
