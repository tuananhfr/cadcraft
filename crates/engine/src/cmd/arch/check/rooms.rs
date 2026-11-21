//! ROOM_TOO_SMALL and ROOM_BOUNDARY_MISMATCH over the tagged rooms.

use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, point_in_polygon, polygon_centroid, shoelace};
use serde_json::Value;

use super::super::wall::{Face, Shape};
use super::super::{loops, opening, room};
use super::{Report, Rule, num, quote};

pub(super) struct Labels {
    pub handles: Vec<Handle>,
    pub bounds: Bounds2,
    pub name: String,
    pub area: Option<f64>,
    boundary: Vec<Vec2>,
    close: Vec<(Vec2, Vec2)>,
}

/// The tagged rooms by id, each label counted as checked when in scope.
pub(super) fn labelled(doc: &Drawing, report: &mut Report) -> BTreeMap<String, Labels> {
    let mut rooms: BTreeMap<String, Labels> = BTreeMap::new();
    for (h, data) in room::members(doc) {
        let Some(e) = doc.entity(h) else { continue };
        let b = entity_bounds(doc, e, 0);
        report.examine(h, &b);
        let id = data.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let r = rooms.entry(id).or_insert_with(|| Labels {
            handles: Vec::new(),
            bounds: Bounds2::EMPTY,
            name: data.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
            area: data.get("area").and_then(Value::as_f64).filter(|a| a.is_finite()),
            boundary: tagged_boundary(&data),
            close: tagged_close(&data),
        });
        r.handles.push(h);
        r.bounds = r.bounds.union(&b);
    }
    rooms
}

fn tagged_boundary(data: &Value) -> Vec<Vec2> {
    let points = data.get("boundary").and_then(Value::as_array);
    points.and_then(|ps| ps.iter().map(corner).collect()).unwrap_or_default()
}

/// The `close` lines the room was picked with; a tag from before they were recorded has none.
fn tagged_close(data: &Value) -> Vec<(Vec2, Vec2)> {
    let line = |l: &Value| Some((corner(l.get(0)?)?, corner(l.get(1)?)?));
    let lines = data.get("close").and_then(Value::as_array);
    lines.and_then(|ls| ls.iter().map(line).collect()).unwrap_or_default()
}

fn corner(p: &Value) -> Option<Vec2> {
    Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))
}

/// A room whose area, as its tag records it in m², is under `room_min`.
pub(super) fn too_small(doc: &Drawing, room_min: f64, report: &mut Report) {
    for (id, r) in labelled(doc, report) {
        let Some(area) = r.area.filter(|a| *a < room_min) else { continue };
        report.add(Rule::RoomTooSmall, r.bounds.center(), &r.handles, || {
            format!(
                "room \"{}\" (`{id}`) is {} m², under the {} m² a room needs; check its boundary and the walls around it",
                quote(&r.name),
                num(area),
                num(room_min)
            )
        });
    }
}

/// A room whose tagged area is not what the walls around it enclose, as a `pick` there would
/// measure it: a boundary drawn on the wall centre lines, or at a size the walls were not drawn to.
pub(super) fn boundary_mismatches(doc: &Drawing, shapes: &BTreeMap<String, Shape>, faces: &[Face], per_mm: f64, report: &mut Report) {
    let rooms: Vec<(String, Labels)> =
        labelled(doc, report).into_iter().filter(|(_, r)| r.area.is_some() && report.covers(&r.handles, &r.bounds)).collect();
    if rooms.is_empty() {
        return;
    }
    let mut segments: Vec<(Vec2, Vec2)> = faces.iter().map(|f| (f.a, f.b)).collect();
    segments.extend(opening::gaps(doc, shapes));
    segments.extend(room::island_segments(doc));
    // A pick refuses this many too, so no room here was measured by the walls.
    if segments.len() > loops::MAX_SEGMENTS {
        return;
    }
    let metres = 1.0 / (per_mm * 1000.0);
    for (id, r) in rooms {
        let Some(tagged) = r.area else { continue };
        let at = anchor(&r);
        // Only the room's own `close` lines: a neighbour picked without them spans the passage.
        let face = if r.close.is_empty() {
            loops::face_around(&segments, at)
        } else {
            loops::face_around(&[segments.as_slice(), r.close.as_slice()].concat(), at)
        };
        let Some(face) = face else { continue };
        let walls = (shoelace(&face.outer).abs() - face.holes.iter().map(|h| shoelace(h).abs()).sum::<f64>()) * metres * metres;
        if (walls - tagged).abs() <= (0.01 * walls).max(0.05) {
            continue;
        }
        report.add(Rule::RoomBoundaryMismatch, at, &r.handles, || {
            format!(
                "room \"{}\" (`{id}`) is {} m² by its boundary but the walls around it enclose {} m²; draw it with `pick` at a point inside the room",
                quote(&r.name),
                square_metres(tagged),
                square_metres(walls)
            )
        });
    }
}

/// The centroid of the room's tagged boundary when it lies inside it, else the middle of its labels.
fn anchor(r: &Labels) -> Vec2 {
    polygon_centroid(&r.boundary).filter(|c| c.is_finite() && point_in_polygon(&r.boundary, *c)).unwrap_or_else(|| r.bounds.center())
}

/// An area as the room labels write it: one decimal, a decimal comma.
fn square_metres(v: f64) -> String {
    format!("{v:.1}").replace('.', ",")
}
