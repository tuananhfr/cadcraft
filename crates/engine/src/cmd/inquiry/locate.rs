//! `drawing.locate`: the rooms, walls and grid axes near a point, a window or a selection, by the
//! names a user and pi-core speak of them: those `arch.apply` drew, and the axes and rooms
//! `drawing.detect` finds in the user's drawing.

use cadcraft_doc::{Drawing, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, point_in_polygon};
use serde::Serialize;
use serde_json::Value;

use super::query::num;
use crate::cmd::arch::names::{self, Axis, GridAxis};
use crate::cmd::arch::wall::wall_faces;
use crate::cmd::{bad, point_value};
use crate::{Result, Session};

const CMD: &str = "drawing.locate";
pub(super) const PARAMS: &str = "{point: [x,y]} | {window: [[x,y],[x,y]]} | {handles: [hex]} (exactly one) → {rooms: [{id, name, area (m²)}] (≤ 5), \
                                 walls: [{id, distance}] (≤ 5, nearest first; 0 when a face is inside the window), \
                                 grids: [{label, axis: x|y, at, offset (point or window centre − at)}] (≤ 4), objects? (window only: \
                                 model-space objects whose box meets it)}: the tagged rooms, walls and grid axes near a point, \
                                 a window or the selection's box, then the labelled upright or level axes and the rooms with a \
                                 boundary that drawing.detect finds (a detected room's id is empty)";

const MAX_ROOMS: usize = 5;
const MAX_WALLS: usize = 5;
/// A point names walls whose nearest face is this close, in drawing units.
const WALL_REACH: f64 = 2000.0;
/// A point names the nearest axis each way when it is this close, in drawing units.
const GRID_REACH: f64 = 5000.0;
/// A window or selection names at most this many crossing axes each way.
const GRIDS_PER_DIR: usize = 2;

pub enum LocateQuery {
    Point(Vec2),
    Window(Vec2, Vec2),
    Handles(Vec<Handle>),
}

#[derive(Serialize)]
pub struct Located {
    pub rooms: Vec<NearRoom>,
    pub walls: Vec<NearWall>,
    pub grids: Vec<NearGrid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objects: Option<usize>,
}

#[derive(Serialize)]
pub struct NearRoom {
    pub id: String,
    pub name: String,
    /// Square metres.
    pub area: f64,
}

#[derive(Serialize)]
pub struct NearWall {
    pub id: String,
    pub distance: f64,
}

#[derive(Serialize)]
pub struct NearGrid {
    pub label: String,
    pub axis: &'static str,
    pub at: f64,
    pub offset: f64,
}

pub fn locate(doc: &Drawing, q: &LocateQuery) -> Located {
    match q {
        LocateQuery::Point(p) => near_point(doc, *p),
        LocateQuery::Window(a, b) => {
            let window = Bounds2::new(*a, *b);
            let objects = doc.model.iter().filter(|e| entity_bounds(doc, e, 0).intersects(&window)).count();
            Located { objects: Some(objects), ..in_box(doc, &window) }
        }
        LocateQuery::Handles(handles) => {
            let selected = handles.iter().filter_map(|h| doc.entity(*h)).fold(Bounds2::EMPTY, |b, e| b.union(&entity_bounds(doc, e, 0)));
            if selected.is_empty() {
                Located { rooms: Vec::new(), walls: Vec::new(), grids: Vec::new(), objects: None }
            } else {
                in_box(doc, &selected)
            }
        }
    }
}

fn near_point(doc: &Drawing, p: Vec2) -> Located {
    let rooms = names::rooms(doc).into_iter().filter(|r| point_in_polygon(&r.boundary, p)).take(MAX_ROOMS).map(near_room).collect();
    let mut walls: Vec<NearWall> = Vec::new();
    for face in wall_faces(doc) {
        let distance = segment_distance(p, face.a, face.b);
        match walls.iter_mut().find(|w| w.id == face.wall) {
            Some(w) => w.distance = w.distance.min(distance),
            None => walls.push(NearWall { id: face.wall, distance }),
        }
    }
    walls.retain(|w| w.distance <= WALL_REACH);
    walls.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    walls.truncate(MAX_WALLS);
    let axes = names::grid_axes(doc);
    let grids = [Axis::X, Axis::Y]
        .into_iter()
        .filter_map(|dir| {
            axes.iter()
                .filter(|a| a.axis == dir)
                .map(|a| (a, along(p, dir) - a.at))
                .filter(|(_, offset)| offset.abs() <= GRID_REACH)
                .min_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
                .map(|(a, offset)| near_grid(a, offset))
        })
        .collect();
    Located { rooms, walls, grids, objects: None }
}

fn in_box(doc: &Drawing, bx: &Bounds2) -> Located {
    let rooms = names::rooms(doc).into_iter().filter(|r| polygon_meets_box(&r.boundary, bx)).take(MAX_ROOMS).map(near_room).collect();
    let mut walls: Vec<NearWall> = Vec::new();
    for face in wall_faces(doc) {
        if walls.len() < MAX_WALLS && !walls.iter().any(|w| w.id == face.wall) && segment_meets_box(face.a, face.b, bx) {
            walls.push(NearWall { id: face.wall, distance: 0.0 });
        }
    }
    let centre = bx.center();
    let axes = names::grid_axes(doc);
    let mut grids = Vec::new();
    for dir in [Axis::X, Axis::Y] {
        let (lo, hi) = (along(bx.min, dir), along(bx.max, dir));
        let mut crossing: Vec<(&GridAxis, f64)> =
            axes.iter().filter(|a| a.axis == dir && (lo..=hi).contains(&a.at)).map(|a| (a, along(centre, dir) - a.at)).collect();
        crossing.sort_by(|x, y| x.1.abs().total_cmp(&y.1.abs()));
        grids.extend(crossing.into_iter().take(GRIDS_PER_DIR).map(|(a, offset)| near_grid(a, offset)));
    }
    Located { rooms, walls, grids, objects: None }
}

fn near_room(r: names::RoomName) -> NearRoom {
    NearRoom { id: r.id, name: r.name, area: r.area }
}

fn near_grid(a: &GridAxis, offset: f64) -> NearGrid {
    NearGrid { label: a.label.clone(), axis: if a.axis == Axis::X { "x" } else { "y" }, at: a.at, offset }
}

/// The coordinate an axis of this direction is placed by: x for the line x = at.
fn along(p: Vec2, dir: Axis) -> f64 {
    if dir == Axis::X { p.x } else { p.y }
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let t = if d.len2() > 0.0 { ((p - a).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

/// Liang–Barsky: whether any part of the segment lies in the box.
fn segment_meets_box(a: Vec2, b: Vec2, bx: &Bounds2) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [(-d.x, a.x - bx.min.x), (d.x, bx.max.x - a.x), (-d.y, a.y - bx.min.y), (d.y, bx.max.y - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
            continue;
        }
        let t = q / p;
        if p < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// An edge in the box, or the box wholly inside the polygon.
fn polygon_meets_box(poly: &[Vec2], bx: &Bounds2) -> bool {
    let mut edges = poly.iter().zip(poly.iter().cycle().skip(1));
    edges.any(|(a, b)| segment_meets_box(*a, *b, bx)) || point_in_polygon(poly, bx.center())
}

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let query = query_of(p)?;
    let found = locate(s.doc()?, &query);
    let v = serde_json::to_value(&found).map_err(|e| bad(CMD, e.to_string()))?;
    Ok(rounded(v))
}

fn query_of(p: &Value) -> Result<LocateQuery> {
    let none = serde_json::Map::new();
    let fields = match p {
        Value::Null => &none,
        Value::Object(o) => o,
        _ => return Err(bad(CMD, "the parameters must be an object")),
    };
    if let Some(k) = fields.keys().find(|k| !["point", "window", "handles"].contains(&k.as_str())) {
        return Err(bad(CMD, format!("unknown parameter `{k}`")));
    }
    let given: Vec<(&str, &Value)> =
        ["point", "window", "handles"].into_iter().filter_map(|k| fields.get(k).filter(|v| !v.is_null()).map(|v| (k, v))).collect();
    let [(key, v)] = given[..] else { return Err(bad(CMD, "give exactly one of `point`, `window` and `handles`")) };
    match key {
        "point" => point_value(v).map(LocateQuery::Point).ok_or_else(|| bad(CMD, "`point` must be [x, y]")),
        "window" => {
            let corners: Option<Vec<Vec2>> = v.as_array().filter(|a| a.len() == 2).and_then(|a| a.iter().map(point_value).collect());
            match corners.as_deref() {
                Some([a, b]) => Ok(LocateQuery::Window(*a, *b)),
                _ => Err(bad(CMD, "`window` must be two corner points [[x0, y0], [x1, y1]]")),
            }
        }
        _ => {
            let list = v.as_array().filter(|a| !a.is_empty()).ok_or_else(|| bad(CMD, "`handles` must be a list of handles"))?;
            list.iter()
                .map(|h| h.as_str().and_then(Handle::parse_hex).ok_or_else(|| bad(CMD, format!("`handles` holds {h}, which is not a handle"))))
                .collect::<Result<Vec<_>>>()
                .map(LocateQuery::Handles)
        }
    }
}

/// Every fractional number to the inquiry's three decimals.
fn rounded(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => n.as_f64().map_or(Value::Null, num),
        Value::Array(a) => Value::Array(a.into_iter().map(rounded).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, rounded(v))).collect()),
        other => other,
    }
}
