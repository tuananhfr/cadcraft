//! The names a user and pi-core point at a drawing by: the grid axes and rooms `arch.apply` drew,
//! then those `drawing.detect` finds in the user's own lines and texts, and the tag any object
//! `arch.apply` drew carries.

use std::collections::HashSet;

use cadcraft_doc::{Drawing, Entity, Handle};
use cadcraft_geom::Vec2;
use serde_json::Value;

use super::detect::{self, pieces, wall_layers, walls};
use super::grid::GRID_KIND;
use super::room;
use super::tag::read_tag;

/// A detected axis is named as the line x = at (or y = at) when this close to upright (or level).
const MAX_TILT_DEG: f64 = 0.5;

/// A detected room is a tagged one when every corner of each lies this close to a corner of the
/// other, in drawing units.
const SAME_CORNER: f64 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct GridAxis {
    pub label: String,
    pub axis: Axis,
    pub at: f64,
    pub handle: Handle,
}

/// `X` is the line x = `at`, `Y` the line y = `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Axis {
    X,
    Y,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoomName {
    pub id: String,
    pub name: String,
    /// Square metres.
    pub area: f64,
    pub boundary: Vec<Vec2>,
}

/// An object's `PICORE_ARCH` tag as pi-core names it. `id` is empty for the wall fills, which
/// carry none because every batch redraws them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagRef {
    pub kind: String,
    pub id: String,
    pub name: Option<String>,
    pub region: Option<String>,
}

/// The grid axes, one per label and direction: the tagged ones in model space in drawing order,
/// then the labelled upright or level axes `drawing.detect` finds (nested ones too).
pub fn grid_axes(doc: &Drawing) -> Vec<GridAxis> {
    let mut out = tagged_axes(doc);
    for axis in detect::axes(doc, None).iter().filter(|a| a.id.is_none()).filter_map(placed) {
        if !out.iter().any(|a| a.label == axis.label && a.axis == axis.axis) {
            out.push(axis);
        }
    }
    out
}

fn tagged_axes(doc: &Drawing) -> Vec<GridAxis> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != GRID_KIND {
            continue;
        }
        // Only the axis lines carry `axis`; the grid's bubbles, labels and dimensions share its tag without one.
        let (Some(label), Some(dir), Some(at)) =
            (data.get("axis").and_then(Value::as_str), data.get("dir").and_then(Value::as_str), data.get("at").and_then(Value::as_f64))
        else {
            continue;
        };
        let axis = match dir {
            "x" => Axis::X,
            "y" => Axis::Y,
            _ => continue,
        };
        if seen.insert((label.to_string(), axis)) {
            out.push(GridAxis { label: label.to_string(), axis, at, handle: e.handle });
        }
    }
    out
}

/// A detected axis as a grid axis: only a labelled one, since a name needs its label, and only
/// upright or level, since `GridAxis` is a line x = at or y = at.
pub(super) fn placed(a: &detect::Axis) -> Option<GridAxis> {
    let label = a.label.clone()?;
    let (axis, at) = upright_or_level(a.a, a.b)?;
    Some(GridAxis { label, axis, at, handle: a.handle })
}

/// The line x = at (`X`) or y = at (`Y`) the line from `a` to `b` stands for, when it is within
/// [`MAX_TILT_DEG`] of upright or level: `at` is its mean x or y.
pub(super) fn upright_or_level(a: Vec2, b: Vec2) -> Option<(Axis, f64)> {
    let d = b - a;
    let off_upright = d.x.abs().atan2(d.y.abs());
    let tilt = MAX_TILT_DEG.to_radians();
    if off_upright <= tilt {
        Some((Axis::X, (a.x + b.x) / 2.0))
    } else if std::f64::consts::FRAC_PI_2 - off_upright <= tilt {
        Some((Axis::Y, (a.y + b.y) / 2.0))
    } else {
        None
    }
}

/// The rooms: the tagged ones still in place, one per room id, then the rooms `drawing.detect`
/// finds with a boundary, under an empty id. A detected room on a tagged room's boundary is left out.
pub fn rooms(doc: &Drawing) -> Vec<RoomName> {
    let mut out = tagged_rooms(doc);
    let tagged = out.len();
    // The layers, blocks and walls `drawing.detect` reads by default.
    let layers = wall_layers(doc, None);
    let found = if layers.is_empty() { Vec::new() } else { pieces(doc, &layers, None, false).0 };
    for r in detect::rooms(doc, &walls(found, doc), &layers, None) {
        let (None, Some(boundary), Some(area)) = (r.id, r.boundary, r.area) else { continue };
        if !out[..tagged].iter().any(|t| same_corners(&t.boundary, &boundary)) {
            out.push(RoomName { id: String::new(), name: r.name, area, boundary });
        }
    }
    out
}

fn same_corners(p: &[Vec2], q: &[Vec2]) -> bool {
    let covered = |p: &[Vec2], q: &[Vec2]| p.iter().all(|a| q.iter().any(|b| a.dist(*b) <= SAME_CORNER));
    !p.is_empty() && !q.is_empty() && covered(p, q) && covered(q, p)
}

fn tagged_rooms(doc: &Drawing) -> Vec<RoomName> {
    let mut seen = HashSet::new();
    room::members(doc)
        .into_iter()
        .filter_map(|(_, data)| {
            let id = data.get("id")?.as_str()?;
            let name = data.get("name")?.as_str()?;
            let area = data.get("area")?.as_f64()?;
            let boundary = room::tagged_boundary(&data)?;
            seen.insert(id.to_string()).then(|| RoomName { id: id.to_string(), name: name.to_string(), area, boundary })
        })
        .collect()
}

/// The tag of an object `arch.apply` drew; `None` for anything else.
pub fn tag_ref(e: &Entity) -> Option<TagRef> {
    let (kind, data) = read_tag(&e.common)?;
    let field = |key: &str| data.get(key).and_then(Value::as_str).map(str::to_string);
    Some(TagRef { kind, id: field("id").unwrap_or_default(), name: field("name"), region: field("region") })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Session;

    fn drawn(ops: Value) -> Session {
        let mut s = Session::new();
        s.new_drawing(true);
        s.execute("arch.apply", &json!({ "ops": ops })).unwrap();
        s
    }

    #[test]
    fn grid_axes_lists_one_axis_per_label() {
        let s = drawn(json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4000]}]));
        let mut got: Vec<(String, Axis, f64)> = grid_axes(s.doc().unwrap()).into_iter().map(|a| (a.label, a.axis, a.at)).collect();
        got.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let want =
            [("1", Axis::X, 0.0), ("2", Axis::X, 6000.0), ("A", Axis::Y, 0.0), ("B", Axis::Y, 4000.0)].map(|(l, a, at)| (l.to_string(), a, at));
        assert_eq!(got, want);
    }

    #[test]
    fn rooms_lists_each_room_once() {
        let s = drawn(json!([
            {"op": "room", "id": "r1", "name": "Bếp", "boundary": [[0, 0], [3000, 4000]]},
            {"op": "room", "id": "r2", "name": "Phòng ngủ 2", "boundary": [[3000, 0], [7000, 4000]]}
        ]));
        let doc = s.doc().unwrap();
        let rooms = rooms(doc);
        assert_eq!(rooms.len(), 2, "{rooms:?}");
        let r2 = rooms.iter().find(|r| r.id == "r2").unwrap();
        assert_eq!(r2.name, "Phòng ngủ 2");
        let tagged = doc.model.iter().filter_map(|e| read_tag(&e.common)).find(|(k, d)| k == "room" && d["id"] == "r2").unwrap().1;
        assert!((r2.area - tagged["area"].as_f64().unwrap()).abs() < 1e-9, "{} vs {tagged}", r2.area);
    }
}
