//! The names a user and pi-core point at a drawing by: the grid axes and rooms `arch.apply` drew,
//! and the tag any object it drew carries.

use std::collections::HashSet;

use cadcraft_doc::{Drawing, Entity, Handle};
use cadcraft_geom::Vec2;
use serde_json::Value;

use super::grid::GRID_KIND;
use super::room;
use super::tag::read_tag;

#[cfg_attr(not(test), expect(dead_code, reason = "read by drawing.locate"))]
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

#[cfg_attr(not(test), expect(dead_code, reason = "read by drawing.locate"))]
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

/// The tagged grid axes in model space, one per label and direction, in drawing order.
#[cfg_attr(not(test), expect(dead_code, reason = "read by drawing.locate"))]
pub fn grid_axes(doc: &Drawing) -> Vec<GridAxis> {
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

/// The tagged rooms still in place, one per room id.
#[cfg_attr(not(test), expect(dead_code, reason = "read by drawing.locate"))]
pub fn rooms(doc: &Drawing) -> Vec<RoomName> {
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
