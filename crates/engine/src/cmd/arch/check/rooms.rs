//! ROOM_TOO_SMALL over the tagged rooms.

use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, Handle, entity_bounds};
use cadcraft_geom::Bounds2;
use serde_json::Value;

use super::super::room;
use super::{Report, Rule, num, quote};

struct Labels {
    handles: Vec<Handle>,
    bounds: Bounds2,
    name: String,
    area: Option<f64>,
}

/// A room whose area, as its tag records it in m², is under `room_min`.
pub(super) fn too_small(doc: &Drawing, room_min: f64, report: &mut Report) {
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
        });
        r.handles.push(h);
        r.bounds = r.bounds.union(&b);
    }
    for (id, r) in rooms {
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
