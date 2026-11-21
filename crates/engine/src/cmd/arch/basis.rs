//! DRAWING.BASIS_EXTRACT: what pi-core compares against a project's design basis. It lists the
//! grid axes, the rooms and the structural members `arch.apply` tagged, each with a handle, in
//! drawing units with the factor to millimetres.

use std::collections::HashSet;

use cadcraft_doc::{Drawing, EntityKind};
use cadcraft_geom::Bounds2;
use cadcraft_render::paper::insunits_mm;
use serde_json::{Map, Value, json};

use super::covers;
use super::grid::GRID_KIND;
use super::room::KIND as ROOM_KIND;
use super::tag::read_tag;
use crate::cmd::inquiry::budget::{Budget, READ_LIMIT};
use crate::cmd::inquiry::profile::units_name;
use crate::cmd::{CommandSpec, bad, point_value};
use crate::{Result, Session};

const ID: &str = "drawing.basis_extract";

const PARAMS: &str = "{window?: [[x,y],[x,y]] (crossing)} → {units, mmPerUnit, grids: [{label, dir: X|Y, coord, handle}], rooms: [{name, areaM2, handle}], members: [{kind: column|beam|footing, mark, level?, at?, from?, to?, bx?, by?, b?, h?, lx?, ly?, handle}], dropped}: the PICORE_ARCH-tagged axes, rooms and structural members, under 20,000 bytes";

const MEMBER_KINDS: [&str; 3] = ["column", "beam", "footing"];
const MEMBER_TEXTS: [&str; 2] = ["mark", "level"];
const MEMBER_POINTS: [&str; 3] = ["at", "from", "to"];
const MEMBER_SIZES: [&str; 6] = ["bx", "by", "b", "h", "lx", "ly"];

/// Room for the keys, `units`, `mmPerUnit` and `dropped` around the three lists.
const FRAME: usize = 200;

pub(super) fn spec() -> CommandSpec {
    CommandSpec::new(ID, "Extract Design Basis", run).params(PARAMS).noundo()
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let none = json!({});
    let p = if p.is_null() { &none } else { p };
    let Some(fields) = p.as_object() else { return Err(bad(ID, "the parameters must be an object")) };
    if let Some(k) = fields.keys().find(|k| k.as_str() != "window") {
        return Err(bad(ID, format!("unknown parameter `{k}`")));
    }
    Ok(extract(s.doc()?, window(p)?, READ_LIMIT))
}

fn window(p: &Value) -> Result<Option<Bounds2>> {
    let Some(w) = p.get("window").filter(|v| !v.is_null()) else { return Ok(None) };
    let corners: Option<Vec<_>> = w.as_array().filter(|a| a.len() == 2).and_then(|a| a.iter().map(point_value).collect());
    match corners.as_deref() {
        Some([a, b]) => Ok(Some(Bounds2::new(*a, *b))),
        _ => Err(bad(ID, "`window` must be two corner points [[x0, y0], [x1, y1]]")),
    }
}

/// The tagged axes, rooms and members of model space that meet `window`, fitted in `limit`
/// bytes: members go first, then rooms, then axes, and `dropped` counts them.
pub(crate) fn extract(doc: &Drawing, window: Option<Bounds2>, limit: usize) -> Value {
    let (mut grids, mut rooms, mut members) = (Vec::new(), Vec::new(), Vec::new());
    let mut room_ids = HashSet::new();
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if window.is_some_and(|w| !covers(doc, e).intersects(&w)) {
            continue;
        }
        let handle = e.handle.hex();
        if kind == GRID_KIND {
            grids.extend(axis(&data, handle));
        } else if kind == ROOM_KIND {
            // A room's name and area are two texts with one tag: the first stands for the room.
            let first =
                matches!(e.kind, EntityKind::Text(_)) && data.get("id").and_then(Value::as_str).is_some_and(|id| room_ids.insert(id.to_owned()));
            if first {
                rooms.extend(room(&data, handle));
            }
        } else if MEMBER_KINDS.contains(&kind.as_str()) {
            members.extend(member(&kind, &data, handle));
        }
    }
    let budget = Budget::new(limit);
    let mut dropped = budget.fit(&mut members, FRAME + Budget::size_of(&grids) + Budget::size_of(&rooms));
    dropped += budget.fit(&mut rooms, FRAME + Budget::size_of(&grids) + Budget::size_of(&members));
    dropped += budget.fit(&mut grids, FRAME + Budget::size_of(&rooms) + Budget::size_of(&members));
    let mm_per_unit = insunits_mm(doc.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    json!({"units": units_name(doc), "mmPerUnit": mm_per_unit, "grids": grids, "rooms": rooms, "members": members, "dropped": dropped})
}

/// An axis line of a grid (its bubbles, labels and dimensions share the tag without `axis`). The
/// tag's `dir` "x" is the line x = `at`, which pi-core calls `X`.
fn axis(data: &Value, handle: String) -> Option<Value> {
    let label = data.get("axis")?.as_str()?;
    let dir = match data.get("dir")?.as_str()? {
        "x" => "X",
        "y" => "Y",
        _ => return None,
    };
    let coord = data.get("at")?.as_f64().filter(|v| v.is_finite())?;
    Some(json!({"label": label, "dir": dir, "coord": coord, "handle": handle}))
}

fn room(data: &Value, handle: String) -> Option<Value> {
    let name = data.get("name")?.as_str()?;
    let area = data.get("area")?.as_f64().filter(|v| v.is_finite())?;
    Some(json!({"name": name, "areaM2": area, "handle": handle}))
}

/// A member's fields as its tag holds them; one without a `mark` cannot be matched to the basis.
fn member(kind: &str, data: &Value, handle: String) -> Option<Value> {
    data.get("mark")?.as_str()?;
    let mut out = Map::new();
    out.insert("kind".into(), json!(kind));
    for key in MEMBER_TEXTS {
        if let Some(text) = data.get(key).and_then(Value::as_str) {
            out.insert(key.into(), json!(text));
        }
    }
    for key in MEMBER_POINTS {
        if let Some(point) = data.get(key).filter(|v| v.as_array().is_some_and(|a| a.len() == 2 && a.iter().all(Value::is_number))) {
            out.insert(key.into(), point.clone());
        }
    }
    for key in MEMBER_SIZES {
        if let Some(size) = data.get(key).filter(|v| v.is_number()) {
            out.insert(key.into(), size.clone());
        }
    }
    out.insert("handle".into(), json!(handle));
    Some(Value::Object(out))
}
