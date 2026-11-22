//! DRAWING.BASIS_EXTRACT: what pi-core compares against a project's design basis. It lists the
//! walls, grid axes, rooms and structural members `arch.apply` tagged, each with a handle, in
//! drawing units with the factor to millimetres. Members drawn by `column`, `beam` and `footing`
//! keep their own tag fields; they are mapped to the basis fields here. An approved layout is
//! usually a customer's untagged drawing, so walls, axes and rooms with no tagged one in scope are
//! read the way `drawing.detect` reads them, each item saying which way it was found.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, EntityKind, Line};
use cadcraft_geom::Bounds2;
use cadcraft_render::paper::insunits_mm;
use serde_json::{Map, Value, json};

use super::covers;
use super::detect::{self, Found};
use super::grid::GRID_KIND;
use super::names::{Axis as Dir, upright_or_level};
use super::plan::{self, PlanRec};
use super::room::KIND as ROOM_KIND;
use super::tag::read_tag;
use crate::cmd::inquiry::budget::{Budget, READ_LIMIT};
use crate::cmd::inquiry::profile::units_name;
use crate::cmd::{CommandSpec, bad, point_value};
use crate::{Result, Session};

const ID: &str = "drawing.basis_extract";

const PARAMS: &str = "{window?: [[x,y],[x,y]] (crossing)} → {units, mmPerUnit, walls: [{path, thickness, layer, handles, source}], grids: [{label, dir: X|Y, coord, handle, source}], rooms: [{name, areaM2?, handle, source}], members: [{kind: column|beam|footing, mark (null: unmarked), level?, at?, from?, to?, bx?, by?, b?, h?, lx?, ly?, handle, source}], dropped}: the PICORE_ARCH-tagged walls, axes, rooms and structural members (source: tagged); walls, axes or rooms with none tagged in scope are read from the untagged drawing (source: detected: walls from paired wall lines, axes from axis lines ending at their bubbles, rooms from closed wall loops, from closed outlines holding one room name and the room names inside the walls, areaM2 only with a loop or an outline), under 20,000 bytes";

const MEMBER_KINDS: [&str; 3] = ["column", "beam", "footing"];
const MEMBER_TEXTS: [&str; 2] = ["mark", "level"];
const MEMBER_POINTS: [&str; 3] = ["at", "from", "to"];
const MEMBER_SIZES: [&str; 6] = ["bx", "by", "b", "h", "lx", "ly"];

const TAGGED: &str = "tagged";
const DETECTED: &str = "detected";

/// Drawing units an axis line's two ends may differ across its direction and still be read as
/// that axis.
const AXIS_SKEW: f64 = 1.0;

/// Room for the keys, `units`, `mmPerUnit` and `dropped` around the four lists.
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

/// The tagged walls, axes, rooms and members of model space that meet `window`, the untagged
/// walls, axes or rooms where none of that kind is tagged, fitted in `limit` bytes: members go
/// first, then rooms, then axes, then walls, and `dropped` counts them.
pub(crate) fn extract(doc: &Drawing, window: Option<Bounds2>, limit: usize) -> Value {
    let (mut grids, mut rooms, mut members) = (Vec::new(), Vec::new(), Vec::new());
    let (mut room_ids, mut member_ids) = (HashSet::new(), HashSet::new());
    let plans = plan::plans(doc);
    for e in doc.model.iter() {
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if window.is_some_and(|w| !covers(doc, e).intersects(&w)) {
            continue;
        }
        let handle = e.handle.hex();
        if kind == GRID_KIND {
            grids.extend(axis(&data, &e.kind, handle));
        } else if kind == ROOM_KIND {
            // A room's name and area are two texts with one tag: the first stands for the room.
            let first =
                matches!(e.kind, EntityKind::Text(_)) && data.get("id").and_then(Value::as_str).is_some_and(|id| room_ids.insert(id.to_owned()));
            if first {
                rooms.extend(room(&data, handle));
            }
        } else if MEMBER_KINDS.contains(&kind.as_str()) {
            // A member's outline, fill and mark share one tag: the first stands for the member.
            let first = data.get("id").and_then(Value::as_str).is_none_or(|id| member_ids.insert((kind.clone(), id.to_owned())));
            if first {
                members.extend(member(&kind, &data, &plans, handle));
            }
        }
    }
    let layers = detect::wall_layers(doc, None);
    let mut walls: Vec<Value> = detect::tagged(doc, &layers, window).iter().map(tagged_wall).collect();
    if walls.is_empty() || grids.is_empty() || rooms.is_empty() {
        let found = if layers.is_empty() { Vec::new() } else { detect::walls(detect::pieces(doc, &layers, None, false).0, doc) };
        let found: Vec<Found> = found.into_iter().filter(|w| window.is_none_or(|win| band(w).intersects(&win))).collect();
        if grids.is_empty() {
            grids = detected_axes(doc, window);
        }
        if rooms.is_empty() {
            rooms = detected_rooms(doc, &found, &layers, window);
        }
        if walls.is_empty() {
            walls = found.iter().map(detected_wall).collect();
        }
    }
    let budget = Budget::new(limit);
    let mut dropped = budget.fit(&mut members, FRAME + Budget::size_of(&grids) + Budget::size_of(&rooms));
    dropped += budget.fit(&mut rooms, FRAME + Budget::size_of(&grids) + Budget::size_of(&members));
    dropped += budget.fit(&mut grids, FRAME + Budget::size_of(&rooms) + Budget::size_of(&members));
    dropped += budget.fit(&mut walls, FRAME + Budget::size_of(&grids) + Budget::size_of(&rooms) + Budget::size_of(&members));
    let mm_per_unit = insunits_mm(doc.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    json!({
        "units": units_name(doc),
        "mmPerUnit": mm_per_unit,
        "walls": walls,
        "grids": grids,
        "rooms": rooms,
        "members": members,
        "dropped": dropped,
    })
}

/// The area a detected wall covers.
fn band(w: &Found) -> Bounds2 {
    Bounds2::from_points(w.path.iter().copied()).expand(w.thickness / 2.0)
}

fn tagged_wall(w: &detect::Tagged) -> Value {
    let handles: Vec<String> = w.handles.iter().map(|h| h.hex()).collect();
    let path: Vec<[f64; 2]> = w.path.iter().map(|p| [p.x, p.y]).collect();
    json!({"path": path, "thickness": w.thickness, "layer": w.layer, "handles": handles, "source": TAGGED})
}

fn detected_wall(w: &Found) -> Value {
    let mut handles: Vec<String> = Vec::new();
    for h in w.pieces.iter().flat_map(|p| &p.handles).map(|h| h.hex()) {
        if !handles.contains(&h) {
            handles.push(h);
        }
    }
    let path: Vec<[f64; 2]> = w.path.iter().map(|p| [p.x, p.y]).collect();
    json!({"path": path, "thickness": w.thickness, "layer": w.layer, "handles": handles, "source": DETECTED})
}

/// The labelled axes `drawing.detect` finds, nested ones too (a customer's axis may be a block
/// of line and bubble), within a few degrees of upright or level; each label once per direction.
fn detected_axes(doc: &Drawing, window: Option<Bounds2>) -> Vec<Value> {
    let mut seen: HashSet<(&'static str, String)> = HashSet::new();
    detect::axes(doc, window)
        .into_iter()
        .filter_map(|a| {
            let label = a.label?;
            let (dir, coord) = match upright_or_level(a.a, a.b)? {
                (Dir::X, at) => ("X", at),
                (Dir::Y, at) => ("Y", at),
            };
            let fresh = coord.is_finite() && seen.insert((dir, label.clone()));
            fresh.then(|| json!({"label": label, "dir": dir, "coord": coord, "handle": a.handle.hex(), "source": DETECTED}))
        })
        .collect()
}

/// The named rooms in closed loops of the wall lines, with their clear area, and those drawn as a
/// closed outline round one room name, with the outline's area; then the other texts naming a room
/// inside the walls' bounds, without one.
fn detected_rooms(doc: &Drawing, walls: &[Found], layers: &[String], window: Option<Bounds2>) -> Vec<Value> {
    let found: Vec<detect::Room> = detect::rooms(doc, walls, layers, window).into_iter().filter(|r| r.id.is_none()).collect();
    let named: HashSet<cadcraft_doc::Handle> = found.iter().flat_map(|r| r.handles.iter().copied()).collect();
    let mut out: Vec<Value> = found
        .iter()
        .filter_map(|r| {
            let mut room = json!({"name": r.name, "handle": r.handles.first()?.hex(), "source": DETECTED});
            if let Some(area) = r.area.filter(|a| a.is_finite()) {
                room["areaM2"] = json!(area);
            }
            Some(room)
        })
        .collect();
    let bounds = walls.iter().map(band).reduce(|a, b| a.union(&b));
    if let Some(bounds) = bounds {
        let inside = detect::room_labels(doc, window).into_iter().filter(|l| bounds.contains(l.at) && !named.contains(&l.handle));
        out.extend(inside.map(|l| json!({"name": l.text, "handle": l.handle.hex(), "source": DETECTED})));
    }
    out
}

/// An axis line of a grid (its bubbles, labels and dimensions share the tag without `axis`). The
/// tag's `dir` "x" is the line x = `at`, which pi-core calls `X`. A line moved by hand is read
/// where it lies; one turned off its direction keeps the tag's `at`.
fn axis(data: &Value, kind: &EntityKind, handle: String) -> Option<Value> {
    let label = data.get("axis")?.as_str()?;
    let (dir, across): (&str, fn(&Line) -> (f64, f64)) = match data.get("dir")?.as_str()? {
        "x" => ("X", |l| (l.a.x, l.b.x)),
        "y" => ("Y", |l| (l.a.y, l.b.y)),
        _ => return None,
    };
    let at = data.get("at")?.as_f64().filter(|v| v.is_finite())?;
    let drawn = match kind {
        EntityKind::Line(l) => Some(across(l)).filter(|(a, b)| (a - b).abs() <= AXIS_SKEW).map(|(a, b)| (a + b) / 2.0),
        _ => None,
    };
    let coord = drawn.filter(|v| v.is_finite()).unwrap_or(at);
    Some(json!({"label": label, "dir": dir, "coord": coord, "handle": handle, "source": TAGGED}))
}

fn room(data: &Value, handle: String) -> Option<Value> {
    let name = data.get("name")?.as_str()?;
    let area = data.get("area")?.as_f64().filter(|v| v.is_finite())?;
    Some(json!({"name": name, "areaM2": area, "handle": handle, "source": TAGGED}))
}

/// A member's fields as its tag holds them, over those its op's own fields give (see
/// [`basis_fields`]). One without a `mark` is listed with `"mark": null`, so pi-core can tell a
/// member drawn unmarked at a basis member's place from one that is missing.
fn member(kind: &str, data: &Value, plans: &BTreeMap<String, PlanRec>, handle: String) -> Option<Value> {
    let mut fields = basis_fields(kind, data, plans);
    fields.extend(data.as_object()?.clone());
    let mut out = Map::new();
    out.insert("kind".into(), json!(kind));
    out.insert("mark".into(), Value::Null);
    for key in MEMBER_TEXTS {
        if let Some(text) = fields.get(key).and_then(Value::as_str) {
            out.insert(key.into(), json!(text));
        }
    }
    for key in MEMBER_POINTS {
        if let Some(point) = fields.get(key).filter(|v| v.as_array().is_some_and(|a| a.len() == 2 && a.iter().all(Value::is_number))) {
            out.insert(key.into(), point.clone());
        }
    }
    for key in MEMBER_SIZES {
        if let Some(size) = fields.get(key).filter(|v| v.is_number()) {
            out.insert(key.into(), size.clone());
        }
    }
    out.insert("handle".into(), json!(handle));
    out.insert("source".into(), json!(TAGGED));
    Some(Value::Object(out))
}

/// The basis fields of a member drawn by its op: a column's `size` [b, h] or [d] as `bx`, `by`, a
/// beam's `path`, `width` and `depth` as `from`, `to`, `b`, `h`, a footing's `size` and `depth` as
/// `lx`, `ly`, `h`. Columns and beams take their plan's level name, as the basis names a storey; a
/// basis footing has no level.
fn basis_fields(kind: &str, data: &Value, plans: &BTreeMap<String, PlanRec>) -> Map<String, Value> {
    let field = |key: &str| data.get(key).cloned();
    let size = data.get("size").and_then(Value::as_array).cloned().unwrap_or_default();
    let path = data.get("path").and_then(Value::as_array).cloned().unwrap_or_default();
    let pairs = match (kind, size.as_slice()) {
        ("column", [b, h]) => vec![("bx", Some(b.clone())), ("by", Some(h.clone()))],
        ("column", [d]) => vec![("bx", Some(d.clone())), ("by", Some(d.clone()))],
        ("beam", _) => vec![("from", path.first().cloned()), ("to", path.get(1).cloned()), ("b", field("width")), ("h", field("depth"))],
        ("footing", _) => vec![("lx", size.first().cloned()), ("ly", size.get(1).cloned()), ("h", field("depth"))],
        _ => Vec::new(),
    };
    let mut out: Map<String, Value> = pairs.into_iter().filter_map(|(key, value)| Some((key.to_string(), value?))).collect();
    if kind != "footing"
        && let Some(on) = data.get("plan").and_then(Value::as_str).and_then(|id| plans.get(id))
    {
        out.insert("level".into(), json!(on.level.name));
    }
    out
}
