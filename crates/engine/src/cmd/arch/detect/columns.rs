//! Columns of a drawing as it stands, so pi-core plans structure on the columns drawn rather than
//! on numbers said in a chat: those `arch.apply` drew, and the user's own: closed rectangles and
//! circles of a column's size on a column layer (`COT`, `CỘT`, `S-COLS`, `COLUMN`), or filled
//! solid or hatched with any pattern on any layer but a wall's (a fill counts when it covers the
//! outline, so a level mark's quartered circle is no column). Each comes with a fingerprint of its place, size, angle and layer, so a
//! later batch can prove it left the column alone, and the grid axes it stands on. The spans
//! between the columns along each axis, and between the axes, are measured from the drawing.

use std::collections::BTreeSet;

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, Hatch, entity_bounds};
use cadcraft_geom::{Bounds2, Polyline, Vec2, loop_bounds, point_in_polygon};
use cadcraft_render::paper::insunits_mm;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::column;
use super::super::tag::{has_tag, read_tag};
use super::axes::Axis;
use super::layers::{fold, is_wall_name};
use crate::cmd::inquiry::kind_area;
use crate::cmd::inquiry::leaves::leaves;

/// Smallest and largest side of a column, in mm: smaller is a pipe or a mark, larger a core or a room.
const MIN_SIDE_MM: f64 = 150.0;
const MAX_SIDE_MM: f64 = 1500.0;

/// How far off square a rectangle's corner may be, in degrees.
const SQUARE_DEG: f64 = 0.5;

/// Folded words of a column layer, standing alone in its name (`KC-COT`, `S-COLS`).
const COLUMN_TOKENS: [&str; 6] = ["COT", "COL", "COLS", "COLUMN", "COLUMNS", "COTBTCT"];

/// Folded words that make a layer a column layer wherever they stand in its name.
const COLUMN_WORDS: [&str; 1] = ["COLUMN"];

/// How far beyond a column's half size, in mm, an axis may pass and still be the axis it stands on.
const ON_AXIS_MM: f64 = 50.0;

/// How far apart, in mm, two outlines' centres may be and still be one column drawn twice.
const SAME_MM: f64 = 5.0;

/// Objects the walk visits at most, as `drawing.query` with `blocks: true`.
const VISIT_BUDGET: usize = 200_000;

/// How two axes may differ in direction, in degrees, and still be parallel.
const PARALLEL_DEG: f64 = 0.5;

/// How much of a column's outline its fill must cover: a level mark fills a circle's quarters only.
const FILL_SHARE: f64 = 0.8;

/// One filled loop of a hatch, of a column's size: its bounds, its hatch's handle, its layer a
/// column layer, filled solid rather than with a pattern, and the area it covers. A plan often
/// hatches all its columns with one hatch of many loops.
struct Fill {
    bounds: Bounds2,
    handle: Handle,
    on_layer: bool,
    solid: bool,
    area: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Rect,
    Round,
}

impl Shape {
    fn name(self) -> &'static str {
        match self {
            Shape::Rect => "rect",
            Shape::Round => "round",
        }
    }
}

/// One column as drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    /// The id `arch.apply` gave it; `None` for the user's own.
    pub id: Option<String>,
    /// `arch`, `outline`, `circle` or `hatch`.
    pub source: &'static str,
    pub shape: Shape,
    pub at: Vec2,
    /// Along its own axes: width along `angle`, depth across; a round column's diameter twice.
    pub size: [f64; 2],
    /// Degrees in [0, 90) for a rectangle, 0 for a round column.
    pub angle: f64,
    pub layer: String,
    /// Its outline, its fill and whatever else draws it; a nested one's handles select nothing.
    pub handles: Vec<Handle>,
    pub nested: bool,
    /// Filled solid.
    pub filled: bool,
    /// Another outline lies on this one: two columns drawn in one place, or one drawn twice.
    pub duplicate: bool,
}

impl Column {
    /// A short hash of the column's shape, place, size, angle and layer, to 0.1 drawing unit and
    /// 0.01°: the same column reads the same until it is moved, resized, turned or put on another layer.
    pub(crate) fn fingerprint(&self) -> String {
        let text = format!(
            "{}|{:.1}|{:.1}|{:.1}|{:.1}|{:.2}|{}",
            self.shape.name(),
            self.at.x + 0.0,
            self.at.y + 0.0,
            self.size[0],
            self.size[1],
            self.angle,
            self.layer.to_lowercase()
        );
        short_hash(text.as_bytes(), 12)
    }

    fn half_reach(&self) -> f64 {
        self.size[0].max(self.size[1]) / 2.0
    }
}

/// The first `chars` hex digits of the SHA-256 of `bytes`.
pub(crate) fn short_hash(bytes: &[u8], chars: usize) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(chars);
    for b in digest.iter() {
        if out.len() >= chars {
            break;
        }
        out.push_str(&format!("{b:02x}"));
    }
    out.truncate(chars);
    out
}

/// Whether a layer's name says it holds columns.
pub(crate) fn is_column_layer(name: &str) -> bool {
    let f = fold(name);
    COLUMN_WORDS.iter().any(|w| f.contains(w)) || f.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| COLUMN_TOKENS.contains(&t))
}

/// The columns whose centre lies in `window` (all without one), sorted by place; with `blocks`,
/// also those drawn inside block references.
pub(crate) fn columns(d: &Drawing, window: Option<Bounds2>, blocks: bool) -> Vec<Column> {
    let mm = 1.0 / insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let (min, max) = (MIN_SIDE_MM * mm, MAX_SIDE_MM * mm);
    let mut outlines: Vec<Column> = Vec::new();
    let mut fills: Vec<Fill> = Vec::new();
    let mut visit = |e: &Entity, layer: &str, nested: bool| {
        // Columns `arch.apply` drew are read from their tags below.
        if has_tag(&e.common) {
            return;
        }
        match &e.kind {
            EntityKind::Hatch(h) => {
                let (solid, on_layer) = (h.solid || h.pattern.eq_ignore_ascii_case("SOLID"), is_column_layer(layer));
                let b = entity_bounds(d, e, 0);
                if h.loops.len() <= 1 {
                    if !b.is_empty() && b.width() <= max * 1.5 && b.height() <= max * 1.5 {
                        let area = kind_area(&e.kind).map_or(0.0, |(a, _)| a);
                        fills.push(Fill { bounds: b, handle: e.handle, on_layer, solid, area });
                    }
                } else {
                    for (bounds, area) in filled_loops(h, max * 1.5) {
                        fills.push(Fill { bounds, handle: e.handle, on_layer, solid, area });
                    }
                }
            }
            _ => {
                if let Some(c) = outline(e, layer, nested, min, max) {
                    outlines.push(c);
                }
            }
        }
    };
    if blocks {
        let mut budget = VISIT_BUDGET;
        leaves(d, &d.model, &mut budget, &mut |leaf| visit(&leaf.entity, &leaf.layer, !leaf.path.is_empty()));
    } else {
        for e in d.model.iter() {
            visit(e, &e.common.layer, false);
        }
    }
    let same = SAME_MM * mm;
    let mut found: Vec<Column> = Vec::new();
    // The fills an outline took, by index: one hatch may fill several columns.
    let mut used: BTreeSet<usize> = BTreeSet::new();
    for mut c in outlines {
        let on_layer = is_column_layer(&c.layer);
        let covering: Vec<usize> = (0..fills.len()).filter(|&i| fills_column(&fills[i], &c, same)).collect();
        used.extend(covering.iter().copied());
        let covering: Vec<&Fill> = covering.iter().map(|&i| &fills[i]).collect();
        c.filled = covering.iter().any(|f| f.solid);
        // A patterned fill marks a column the way plans hatch them, but a wall's piece is hatched too.
        let hatched = covering.iter().any(|f| !f.solid) && !is_wall_name(&c.layer);
        if !on_layer && !c.filled && !hatched {
            continue;
        }
        c.handles.extend(covering.iter().map(|f| f.handle));
        match found.iter_mut().find(|f| f.at.dist(c.at) <= same && f.shape == c.shape) {
            Some(f) => {
                f.duplicate = true;
                for h in c.handles {
                    if !f.handles.contains(&h) {
                        f.handles.push(h);
                    }
                }
            }
            None => found.push(c),
        }
    }
    // A solid fill on a column layer with no outline around it is a column of its own, as wide as it is drawn.
    for (i, Fill { bounds: b, handle, on_layer, solid, .. }) in fills.iter().enumerate() {
        let (w, h) = (b.width(), b.height());
        if !on_layer || !solid || used.contains(&i) || !(min..=max).contains(&w) || !(min..=max).contains(&h) {
            continue;
        }
        let at = b.min.mid(b.max);
        if found.iter().any(|c| c.at.dist(at) <= same) {
            continue;
        }
        let layer = d.entity(*handle).map_or_else(String::new, |e| e.common.layer.clone());
        found.push(Column {
            id: None,
            source: "hatch",
            shape: Shape::Rect,
            at,
            size: [w, h],
            angle: 0.0,
            layer,
            handles: vec![*handle],
            nested: d.entity(*handle).is_none(),
            filled: true,
            duplicate: false,
        });
    }
    found.extend(tagged(d));
    if let Some(w) = window {
        found.retain(|c| w.contains(c.at));
    }
    found.sort_by(|p, q| p.at.x.total_cmp(&q.at.x).then(p.at.y.total_cmp(&q.at.y)));
    found
}

/// The loops of a hatch of many that are filled (inside an even number of its other loops) and
/// no wider or taller than `max`: their bounds and the area each fills, its islands taken out.
fn filled_loops(h: &Hatch, max: f64) -> Vec<(Bounds2, f64)> {
    let rings: Vec<Polyline> = h.loops.iter().map(|l| Polyline { vertices: l.vertices.clone(), closed: true }).collect();
    let polys: Vec<Vec<Vec2>> = rings.iter().map(|r| r.tessellate(1e-3)).collect();
    let inside = |i: usize, j: usize| polys[i].first().is_some_and(|p| polys[j].len() >= 3 && point_in_polygon(&polys[j], *p));
    let mut out = Vec::new();
    for (i, ring) in rings.iter().enumerate() {
        let b = loop_bounds(&ring.vertices);
        if b.is_empty() || b.width() > max || b.height() > max || polys[i].len() < 3 {
            continue;
        }
        if (0..rings.len()).filter(|&j| j != i && inside(i, j)).count() % 2 == 1 {
            continue;
        }
        let islands: f64 = (0..rings.len()).filter(|&j| j != i && inside(j, i)).map(|j| rings[j].area().abs()).sum();
        out.push((b, ring.area().abs() - islands));
    }
    out
}

/// A fill whose bounds are the column's and which covers most of it.
fn fills_column(f: &Fill, c: &Column, same: f64) -> bool {
    let (b, at) = (&f.bounds, f.bounds.min.mid(f.bounds.max));
    let area = match c.shape {
        Shape::Rect => c.size[0] * c.size[1],
        Shape::Round => std::f64::consts::PI * c.size[0] * c.size[0] / 4.0,
    };
    at.dist(c.at) <= same.max(c.half_reach() * 0.05)
        && b.width() <= c.half_reach() * 2.0 * std::f64::consts::SQRT_2 + same
        && f.area >= area * FILL_SHARE
}

/// A closed rectangle or circle of a column's size.
fn outline(e: &Entity, layer: &str, nested: bool, min: f64, max: f64) -> Option<Column> {
    let sized = |v: f64| (min..=max).contains(&v);
    match &e.kind {
        EntityKind::Circle(c) => {
            let d = c.radius * 2.0;
            (c.center.xy().is_finite() && sized(d)).then(|| Column {
                id: None,
                source: "circle",
                shape: Shape::Round,
                at: c.center.xy(),
                size: [d, d],
                angle: 0.0,
                layer: layer.to_string(),
                handles: vec![e.handle],
                nested,
                filled: false,
                duplicate: false,
            })
        }
        EntityKind::LwPolyline(pl) if pl.vertices.iter().all(|v| v.bulge == 0.0) => {
            let pts: Vec<Vec2> = pl.vertices.iter().map(|v| v.p).collect();
            rect(&pts, pl.closed, layer, e.handle, nested, &sized)
        }
        EntityKind::Polyline3d(pl) => {
            let pts: Vec<Vec2> = pl.points.iter().map(|p| p.xy()).collect();
            rect(&pts, pl.closed, layer, e.handle, nested, &sized)
        }
        _ => None,
    }
}

fn rect(pts: &[Vec2], closed: bool, layer: &str, handle: Handle, nested: bool, sized: &dyn Fn(f64) -> bool) -> Option<Column> {
    let mut ring: Vec<Vec2> = Vec::with_capacity(5);
    for &p in pts {
        if !p.is_finite() {
            return None;
        }
        if ring.last().is_none_or(|q| q.dist(p) > 1e-9 * (1.0 + p.len())) {
            ring.push(p);
        }
    }
    if ring.len() == 5 && ring[0].dist(ring[4]) <= 1e-9 * (1.0 + ring[0].len()) {
        ring.pop();
    } else if !closed {
        return None;
    }
    let [p0, p1, p2, p3] = ring.as_slice() else { return None };
    let edges = [*p1 - *p0, *p2 - *p1, *p3 - *p2, *p0 - *p3];
    let square = (0..4).all(|i| {
        let (u, v) = (edges[i], edges[(i + 1) % 4]);
        (u.cross(v).abs().atan2(u.dot(v)).to_degrees() - 90.0).abs() <= SQUARE_DEG
    });
    let (w, h) = ((edges[0].len() + edges[2].len()) / 2.0, (edges[1].len() + edges[3].len()) / 2.0);
    if !square || !sized(w) || !sized(h) {
        return None;
    }
    // Measured along the side nearest the x axis, so a column reads the same whichever corner it starts at.
    let first = edges[0].y.atan2(edges[0].x).to_degrees().rem_euclid(180.0);
    // Width runs along `angle` in [0°, 90°): along the first side, or along the next one when the first leans past 90°.
    let (mut angle, mut size) = if first < 90.0 { (first, [w, h]) } else { (first - 90.0, [h, w]) };
    if 90.0 - angle < 1e-6 {
        angle = 0.0;
        size = [size[1], size[0]];
    }
    Some(Column {
        id: None,
        source: "outline",
        shape: Shape::Rect,
        at: p0.mid(*p2),
        size,
        angle: (angle * 100.0).round() / 100.0,
        layer: layer.to_string(),
        handles: vec![handle],
        nested,
        filled: false,
        duplicate: false,
    })
}

/// The columns `arch.apply` drew, read from their tags.
fn tagged(d: &Drawing) -> Vec<Column> {
    column::columns(d)
        .into_iter()
        .filter_map(|c| {
            let handles: Vec<Handle> = d
                .model
                .iter()
                .filter(|e| {
                    read_tag(&e.common).is_some_and(|(k, data)| k == column::KIND && data.get("id").and_then(Value::as_str) == Some(c.id.as_str()))
                })
                .map(|e| e.handle)
                .collect();
            let layer = handles.first().and_then(|h| d.entity(*h)).map(|e| e.common.layer.clone())?;
            let (shape, size, angle) = match c.outline.as_slice() {
                [p0, p1, p2, _] => {
                    let (u, v) = (*p1 - *p0, *p2 - *p1);
                    let deg = u.y.atan2(u.x).to_degrees().rem_euclid(90.0);
                    (Shape::Rect, [u.len(), v.len()], (deg * 100.0).round() / 100.0)
                }
                ring => {
                    let b = Bounds2::from_points(ring.iter().copied());
                    (Shape::Round, [b.width(), b.width()], 0.0)
                }
            };
            Some(Column {
                id: Some(c.id),
                source: "arch",
                shape,
                at: c.at,
                size,
                angle,
                layer,
                handles,
                nested: false,
                filled: true,
                duplicate: false,
            })
        })
        .collect()
}

/// The labelled axes a column stands on: each passes through it, within its half size and
/// [`ON_AXIS_MM`].
pub(crate) fn grid_of(c: &Column, axes: &[Axis], mm: f64) -> Vec<String> {
    let reach = c.half_reach() + ON_AXIS_MM * mm;
    let mut labels: Vec<String> =
        axes.iter().filter(|a| on_axis(c.at, a, reach)).filter_map(|a| a.label.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    // Letters before numbers: `B-3`, as drawings name a grid point.
    labels.sort_by_key(|l| (l.chars().next().is_some_and(|ch| ch.is_ascii_digit()), l.clone()));
    labels
}

/// `p` lies within `reach` of the axis line, between its ends give or take `reach`.
fn on_axis(p: Vec2, a: &Axis, reach: f64) -> bool {
    let u = a.b - a.a;
    let len = u.len();
    if len <= 0.0 {
        return false;
    }
    let dir = u * (1.0 / len);
    let along = (p - a.a).dot(dir);
    let across = (p - a.a).cross(dir).abs();
    across <= reach && (-reach..=len + reach).contains(&along)
}

/// One measured distance: between two columns on an axis, or between two parallel axes.
pub(crate) struct Span {
    pub axis: Option<String>,
    pub from: Value,
    pub to: Value,
    pub length: f64,
}

/// The spans between neighbouring columns on each labelled axis, centre to centre, in drawing units.
pub(crate) fn column_spans(cols: &[Column], axes: &[Axis], mm: f64) -> Vec<Span> {
    let mut out = Vec::new();
    for a in axes {
        let Some(label) = &a.label else { continue };
        let u = a.b - a.a;
        let len = u.len();
        if len <= 0.0 {
            continue;
        }
        let dir = forward(u * (1.0 / len));
        let mut on: Vec<(f64, &Column)> =
            cols.iter().filter(|c| on_axis(c.at, a, c.half_reach() + ON_AXIS_MM * mm)).map(|c| ((c.at - a.a).dot(dir), c)).collect();
        on.sort_by(|p, q| p.0.total_cmp(&q.0));
        for w in on.windows(2) {
            let (p, q) = (w[0].1, w[1].1);
            out.push(Span { axis: Some(label.clone()), from: column_ref(p, axes, mm), to: column_ref(q, axes, mm), length: w[1].0 - w[0].0 });
        }
    }
    out
}

/// `v` turned to run left to right, or upward when it runs straight up or down: spans then read
/// 1 → 2 and A → B however the axes were drawn.
fn forward(v: Vec2) -> Vec2 {
    if v.x < -1e-9 || (v.x.abs() <= 1e-9 && v.y < 0.0) { v * -1.0 } else { v }
}

/// A column named by its grid point, else by its fingerprint.
fn column_ref(c: &Column, axes: &[Axis], mm: f64) -> Value {
    let grid = grid_of(c, axes, mm);
    if grid.len() >= 2 { json!(grid.join("-")) } else { json!(c.fingerprint()) }
}

/// The distances between neighbouring parallel labelled axes, measured square to them.
pub(crate) fn axis_spacing(axes: &[Axis]) -> Vec<Span> {
    let labelled: Vec<(&Axis, f64)> = axes
        .iter()
        .filter(|a| a.label.is_some() && a.a.dist(a.b) > 0.0)
        .map(|a| {
            let u = a.b - a.a;
            (a, u.y.atan2(u.x).to_degrees().rem_euclid(180.0))
        })
        .collect();
    let mut groups: Vec<(f64, Vec<&Axis>)> = Vec::new();
    for (a, deg) in labelled {
        let near = |g: f64| {
            let d = (g - deg).abs();
            d.min(180.0 - d) <= PARALLEL_DEG
        };
        match groups.iter_mut().find(|(g, _)| near(*g)) {
            Some((_, list)) => {
                if !list.iter().any(|b| b.label == a.label) {
                    list.push(a);
                }
            }
            None => groups.push((deg, vec![a])),
        }
    }
    let mut out = Vec::new();
    for (deg, list) in groups {
        let n = forward(Vec2::from_angle(deg.to_radians()).perp());
        let mut placed: Vec<(f64, &Axis)> = list.into_iter().map(|a| (a.a.dot(n), a)).collect();
        placed.sort_by(|p, q| p.0.total_cmp(&q.0));
        for w in placed.windows(2) {
            out.push(Span { axis: None, from: json!(w[0].1.label), to: json!(w[1].1.label), length: w[1].0 - w[0].0 });
        }
    }
    out
}

/// A hash of every column's fingerprint and every labelled axis, so a plan made on this reading
/// can say which reading it was made on.
pub(crate) fn geometry_hash(cols: &[Column], axes: &[Axis]) -> String {
    let mut parts: Vec<String> = cols.iter().map(Column::fingerprint).collect();
    parts.extend(axes.iter().map(|a| format!("{}|{:.1},{:.1}|{:.1},{:.1}", a.label.as_deref().unwrap_or(""), a.a.x, a.a.y, a.b.x, a.b.y)));
    parts.sort();
    short_hash(parts.join("\n").as_bytes(), 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_layers_are_named_in_english_or_vietnamese() {
        for name in ["KC-COT", "S-COLS", "Cột BTCT", "A-COLUMN", "COLUMNS", "LPC_COT"] {
            assert!(is_column_layer(name), "{name}");
        }
        for name in ["COTE", "A-WALL", "TUONG", "S-BEAM", "COLOR"] {
            assert!(!is_column_layer(name), "{name}");
        }
    }

    #[test]
    fn a_turned_rectangle_reads_its_size_along_its_sides() {
        let (c, s) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let at = |x: f64, y: f64| Vec2::new(1000.0 + x * c - y * s, 2000.0 + x * s + y * c);
        let sized = |v: f64| (150.0..=1500.0).contains(&v);
        let col = rect(&[at(0.0, 0.0), at(400.0, 0.0), at(400.0, 220.0), at(0.0, 220.0)], true, "COT", Handle(1), false, &sized).unwrap();
        assert!((col.size[0] - 400.0).abs() < 1e-6 && (col.size[1] - 220.0).abs() < 1e-6);
        assert!((col.angle - 30.0).abs() < 1e-6);
        // The same column, its outline starting at another corner, reads the same.
        let again = rect(&[at(400.0, 0.0), at(400.0, 220.0), at(0.0, 220.0), at(0.0, 0.0)], true, "COT", Handle(2), false, &sized).unwrap();
        assert_eq!(col.fingerprint(), again.fingerprint());
    }
}
