//! The `room` op: a room's name and area, from a boundary the caller gives or from the smallest
//! loop of tagged wall faces around a picked point less the parts standing inside it, written
//! inside the room. Drawing a room again replaces it. A picked room is picked again when an edit
//! moves the walls around it.

use std::collections::BTreeMap;

use cadcraft_doc::{Common, Drawing, EntityKind, HAlign, Handle, Text, VAlign, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, point_in_polygon, polygon_centroid, shoelace};
use cadcraft_render::paper::insunits_mm;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::joins::clip;
use super::loops::RoomFace;
use super::modify::coord;
use super::ops::{Loc, Room};
use super::tag::read_tag;
use super::text::{label, line};
use super::wall::{Face, Shape};
use super::{Build, Ctx, LIMIT, Role, column, invalid, loops, opening, place, positive, tag, units, wall};
use crate::Result;
use crate::cmd::inquiry::readable::{legacy_style, writable};

pub(crate) const KIND: &str = "room";

/// Most corners a room takes; its tag stores them all.
const MAX_POINTS: usize = 1000;

/// The gap between the name and the area line, in text heights.
const LINE_GAP: f64 = 0.3;

/// Most lines one `close` takes.
const MAX_CLOSE: usize = 50;

/// Fields of a room's tag that drawing it again writes afresh; it keeps any other.
const OWN_FIELDS: [&str; 9] = ["id", "name", "area", "boundary", "holes", "source", "text_height", "pick", "close"];

/// A room drawn before, to draw again in place: its id, its tag and its texts.
struct Old<'a> {
    id: &'a str,
    data: &'a Value,
    texts: &'a [Handle],
}

impl Build for Room {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let face = self.outline(cx)?;
        let (id, area, made) = put(cx, self, face, None)?;
        cx.id = Some(id);
        cx.facts.insert("name".into(), json!(self.name));
        cx.facts.insert("area".into(), json!((area * 100.0).round() / 100.0));
        Ok(made)
    }
}

impl Room {
    /// The room's outline and holes: its boundary, or the loop of walls around its pick.
    fn outline(&self, cx: &mut Ctx) -> Result<RoomFace> {
        let name = line("name", &self.name)?;
        positive("text_height", self.text_height.unwrap_or_else(|| room_text_height(cx)))?;
        let face = match (&self.boundary, &self.pick, &self.close) {
            (Some(_), None, Some(_)) => return Err(invalid("`close` needs `pick`")),
            (Some(b), None, None) => RoomFace { outer: boundary(b)?, holes: Vec::new() },
            (None, Some(p), close) => {
                let shapes = wall::shapes(cx.doc);
                let faces = wall::wall_faces(cx.doc);
                let face = picked(cx.doc, &shapes, &faces, p.point("pick")?, close.as_deref().unwrap_or_default())?;
                for (wall, at) in passages(&shapes, &faces, &face.outer) {
                    cx.warn(
                        "ROOM_THROUGH_PASSAGE",
                        format!(
                            "room \"{name}\" runs past the free end of wall `{wall}` at [{}, {}]; if the spaces on either side are separate rooms, add `close` across the passage",
                            num(at.x),
                            num(at.y)
                        ),
                    );
                }
                face
            }
            (Some(_), Some(_), _) => return Err(invalid("give `boundary` or `pick`, not both")),
            (None, None, _) => return Err(invalid("give `boundary` or `pick`")),
        };
        if face.outer.len() + face.holes.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
            return Err(invalid(format!("the room has more than {MAX_POINTS} corners; give it a simpler `boundary`")));
        }
        Ok(face)
    }

    /// The `room` op that draws again the room tagged `data`, with `fields` changed: picked again
    /// at its pick, or from the boundary it had, unless `fields` give another.
    fn from_tag(data: &Value, fields: &Map<String, Value>) -> Result<Room> {
        let mut op = Map::new();
        for key in ["name", "text_height"] {
            if let Some(v) = data.get(key) {
                op.insert(key.into(), v.clone());
            }
        }
        let was_picked = data.get("source").and_then(Value::as_str) == Some("pick") && data.get("pick").is_some();
        let given_boundary = fields.contains_key("boundary");
        if was_picked && !given_boundary {
            for key in ["pick", "close"] {
                if let Some(v) = data.get(key) {
                    op.insert(key.into(), v.clone());
                }
            }
        } else if !given_boundary
            && !fields.contains_key("pick")
            && let Some(b) = data.get("boundary")
        {
            op.insert("boundary".into(), b.clone());
        }
        op.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        Room::deserialize(Value::Object(op)).map_err(|e| invalid(e.to_string()))
    }
}

/// The default height of a room's texts: the standard's room height on paper, else 3 mm.
fn room_text_height(cx: &Ctx) -> f64 {
    cx.scale.size(cx.standard.and_then(|s| s.text_mm.room).unwrap_or(units::ROOM_TEXT_MM))
}

/// Write `room` with `face` as its outline: its name over its area, and its tag. A new room
/// replaces one drawn in the same space; `old` is drawn again in place, keeping its id, layer,
/// properties and other tag fields. Returns the id, the area in m² and the texts.
fn put(cx: &mut Ctx, room: &Room, face: RoomFace, old: Option<&Old>) -> Result<(String, f64, Vec<Handle>)> {
    let RoomFace { outer: outline, holes } = face;
    let name = line("name", &room.name)?;
    let height = positive("text_height", room.text_height.unwrap_or_else(|| room_text_height(cx)))?;
    let area = (shoelace(&outline).abs() - holes.iter().map(|h| shoelace(h).abs()).sum::<f64>()) * square_metres(cx.doc);
    let label = format!("S = {area:.1} m²").replace('.', ",");
    let (id, looks, legacy) = match old {
        None => {
            let replaced = replace(cx, room.id.as_deref(), &outline);
            (tag::new_id(room.id.as_deref().or(replaced.as_deref()), "r", &tag::ids(cx.doc, KIND), KIND)?, Vec::new(), None)
        }
        Some(old) => {
            let looks: Vec<Common> = old.texts.iter().filter_map(|h| cx.doc.entity(*h)).map(|e| e.common.clone()).collect();
            let legacy = old.texts.iter().find_map(|h| legacy_font(cx.doc, *h));
            for h in old.texts {
                cx.doc.remove_entity(*h);
            }
            (old.id.to_string(), looks, legacy)
        }
    };
    let ring = |r: &[Vec2]| r.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
    let mut data = json!({
        "id": id,
        "name": name,
        "area": area,
        "boundary": ring(&outline),
        "holes": holes.iter().map(|h| ring(h)).collect::<Vec<_>>(),
        "source": if room.pick.is_some() { "pick" } else { "boundary" },
        "text_height": height,
    });
    // A picked room is picked again when its walls change; a given boundary stays as given.
    if let Some(p) = &room.pick {
        data["pick"] = json!(p);
    }
    // drawing.check measures the room again from the walls, which need the same lines.
    if let Some(close) = &room.close {
        data["close"] = json!(close);
    }
    if let (Value::Object(fields), Some(Value::Object(was))) = (&mut data, old.map(|o| o.data)) {
        for (k, v) in was.iter().filter(|(k, _)| !OWN_FIELDS.contains(&k.as_str())) {
            fields.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    let [mut name_text, mut area_text] = labels(cx, &outline, &holes, name, &label, height);
    // A user's room in a legacy Vietnamese font stays in it, so their drawing reads alike.
    if let Some((style, like)) = &legacy {
        for t in [&mut name_text, &mut area_text] {
            t.value = writable(cx.doc, &t.value, style, like);
            t.style.clone_from(style);
        }
    }
    let made = vec![
        cx.add_tagged(Role::Room, EntityKind::Text(name_text), KIND, &data)?,
        cx.add_tagged(Role::Room, EntityKind::Text(area_text), KIND, &data)?,
    ];
    for (h, look) in made.iter().zip(&looks) {
        cx.doc.modify_entity(*h, |e| {
            e.common = look.clone();
            tag::tag(&mut e.common, KIND, &data);
        })?;
    }
    Ok((id, area, made))
}

/// The style and value of the TEXT `h` when its style's font is a legacy Vietnamese one.
fn legacy_font(d: &Drawing, h: Handle) -> Option<(String, String)> {
    match &d.entity(h)?.kind {
        EntityKind::Text(t) if legacy_style(d, &t.style).is_some() => Some((t.style.clone(), t.value.clone())),
        _ => None,
    }
}

/// The tagged rooms still in place, by id: the tag and the texts.
fn rooms(doc: &Drawing) -> BTreeMap<String, (Value, Vec<Handle>)> {
    let mut out: BTreeMap<String, (Value, Vec<Handle>)> = BTreeMap::new();
    for (h, data) in members(doc) {
        let Some(id) = data.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
        out.entry(id).or_insert_with(|| (data, Vec::new())).1.push(h);
    }
    out
}

/// Draw room `data` (its texts `texts`) again with `fields` changed, keeping its id.
pub(crate) fn edit(cx: &mut Ctx, data: &Value, texts: &[Handle], fields: &Map<String, Value>) -> Result<Vec<Handle>> {
    let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
    let room = Room::from_tag(data, fields)?;
    let face = room.outline(cx)?;
    let (_, area, made) = put(cx, &room, face, Some(&Old { id, data, texts }))?;
    cx.facts.insert("name".into(), json!(room.name));
    cx.facts.insert("area".into(), json!((area * 100.0).round() / 100.0));
    Ok(made)
}

/// Bring up to date the rooms whose boundary meets a line of `walls` (each wall as it was and as
/// it is): a picked room is picked again with its id; a room with a given boundary is left as it
/// is and warns `ROOM_NOT_UPDATED`, as does a pick that finds no loop of walls any more.
pub(crate) fn follow(cx: &mut Ctx, walls: &[Shape]) -> Result<Vec<Handle>> {
    let lines: Vec<(Vec2, Vec2)> = walls.iter().flat_map(wall_lines).collect();
    let mut made = Vec::new();
    for (id, (data, texts)) in rooms(cx.doc) {
        let Some(outline) = tagged_boundary(&data) else { continue };
        let meets = outline.iter().zip(outline.iter().cycle().skip(1)).any(|(a, b)| lines.iter().any(|(p, q)| touch(*a, *b, *p, *q)));
        if !meets {
            continue;
        }
        let pick = data.get("pick").and_then(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?)));
        let Some(pick) = pick.filter(|_| data.get("source").and_then(Value::as_str) == Some("pick")) else {
            let message = format!("room `{id}` has a fixed boundary and was not updated; edit its boundary or redraw it with pick");
            cx.warn("ROOM_NOT_UPDATED", message);
            continue;
        };
        let room = Room::from_tag(&data, &Map::new())?;
        match room.outline(cx) {
            Ok(face) => made.extend(put(cx, &room, face, Some(&Old { id: &id, data: &data, texts: &texts }))?.2),
            Err(_) => {
                let message = format!(
                    "room `{id}` was not updated: its pick point [{}, {}] is no longer inside a closed loop of walls; edit its boundary or pick",
                    coord(pick.x),
                    coord(pick.y)
                );
                cx.warn("ROOM_NOT_UPDATED", message);
            }
        }
    }
    Ok(made)
}

/// The lines a wall's shape puts its faces and free ends on.
fn wall_lines(s: &Shape) -> Vec<(Vec2, Vec2)> {
    let (l, r) = s.offsets();
    let mut out = s.face(l);
    out.extend(s.face(r));
    if !s.closed {
        out.extend(wall::free_ends(s).into_iter().map(|(a, b, _)| (a, b)));
    }
    out
}

/// Whether segments `a`-`b` and `p`-`q` cross or come within [`wall::VALID_TOL`] of each other.
fn touch(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> bool {
    let near = |x: Vec2, s: Vec2, e: Vec2| {
        let d = e - s;
        let t = if d.len2() > 0.0 { ((x - s).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
        x.dist(s + d * t) <= wall::VALID_TOL
    };
    if near(a, p, q) || near(b, p, q) || near(p, a, b) || near(q, a, b) {
        return true;
    }
    ((b - a).cross(p - a) > 0.0) != ((b - a).cross(q - a) > 0.0) && ((q - p).cross(a - p) > 0.0) != ((q - p).cross(b - p) > 0.0)
}

/// The texts of the tagged rooms, with their tags, that still lie inside the boundary in their
/// tag. A COPY or MOVE of one keeps the tag but not the place, and is treated as untagged.
pub(crate) fn members(doc: &Drawing) -> Vec<(Handle, Value)> {
    doc.model
        .iter()
        .filter_map(|e| {
            let (kind, data) = read_tag(&e.common)?;
            if kind != KIND || !matches!(e.kind, EntityKind::Text(_)) {
                return None;
            }
            let outline = tagged_boundary(&data)?;
            point_in_polygon(&outline, entity_bounds(doc, e, 0).center()).then_some((e.handle, data))
        })
        .collect()
}

pub(super) fn tagged_boundary(data: &Value) -> Option<Vec<Vec2>> {
    data.get("boundary")?.as_array()?.iter().map(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect()
}

/// Remove the room the new one redraws: the one with `given` id, or else the same space, whose
/// tagged boundary holds the new label anchor while `outline` holds its own. Returns its id.
fn replace(cx: &mut Ctx, given: Option<&str>, outline: &[Vec2]) -> Option<String> {
    let mut rooms: Vec<(String, String, Option<Vec<Vec2>>)> = Vec::new();
    for (kind, data) in cx.doc.model.iter().filter_map(|e| read_tag(&e.common)) {
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        if kind == KIND && !rooms.iter().any(|(seen, ..)| seen == id) {
            let name = data.get("name").and_then(Value::as_str).unwrap_or_default();
            rooms.push((id.to_string(), name.to_string(), tagged_boundary(&data)));
        }
    }
    let new_anchor = anchor(outline);
    let same_space = |b: &Vec<Vec2>| b.len() >= 3 && point_in_polygon(b, new_anchor) && point_in_polygon(outline, anchor(b));
    let (id, name, _) = match given.and_then(|g| rooms.iter().find(|(id, ..)| id == g)) {
        Some(room) => room,
        None => rooms.iter().find(|(.., b)| b.as_ref().is_some_and(same_space))?,
    };
    let gone: Vec<Handle> = cx
        .doc
        .model
        .iter()
        .filter(|e| read_tag(&e.common).is_some_and(|(kind, data)| kind == KIND && data.get("id").and_then(Value::as_str) == Some(id.as_str())))
        .map(|e| e.handle)
        .collect();
    for h in gone {
        cx.doc.remove_entity(h);
    }
    cx.warn("ROOM_REPLACED", format!("room `{id}` {name:?} was replaced"));
    Some(id.clone())
}

pub(crate) fn boundary(points: &[Loc]) -> Result<Vec<Vec2>> {
    if points.len() > MAX_POINTS {
        return Err(invalid(format!("`boundary` holds more than {MAX_POINTS} points")));
    }
    let mut pts = points.iter().map(|p| p.point("boundary")).collect::<Result<Vec<_>>>()?;
    if pts.len() > 3 && pts.first() == pts.last() {
        pts.pop();
    }
    if let [a, b] = pts[..] {
        if a.x == b.x || a.y == b.y {
            return Err(invalid("the two corners of `boundary` must differ in x and y"));
        }
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
        return Ok(vec![lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)]);
    }
    if pts.len() < 3 {
        return Err(invalid("`boundary` needs at least 3 points"));
    }
    let span = Bounds2::from_points(pts.iter().copied());
    if shoelace(&pts).abs() <= (span.width() * span.height()) * 1e-12 || span.width() <= 0.0 || span.height() <= 0.0 {
        return Err(invalid("`boundary` encloses no area"));
    }
    Ok(pts)
}

fn picked(doc: &Drawing, shapes: &BTreeMap<String, Shape>, faces: &[Face], p: Vec2, close: &[[Loc; 2]]) -> Result<RoomFace> {
    if close.len() > MAX_CLOSE {
        return Err(invalid(format!("`close` holds more than {MAX_CLOSE} lines")));
    }
    let fits = |q: Vec2| q.x.abs() <= LIMIT && q.y.abs() <= LIMIT;
    let mut segments: Vec<(Vec2, Vec2)> = faces.iter().map(|f| (f.a, f.b)).filter(|(a, b)| fits(*a) && fits(*b)).collect();
    segments.extend(opening::gaps(doc, shapes));
    segments.extend(island_segments(doc));
    for [a, b] in close {
        segments.push((a.point("close")?, b.point("close")?));
    }
    if segments.len() > loops::MAX_SEGMENTS {
        return Err(invalid(format!("the drawing has more than {} wall lines to search; give the room a `boundary`", loops::MAX_SEGMENTS)));
    }
    loops::face_around(&segments, p)
        .ok_or_else(|| invalid(format!("`pick` [{}, {}] is not inside a closed loop of walls drawn by arch.apply", p.x, p.y)))
}

/// Outlines of things standing inside rooms, other than walls, that a pick takes out of the room.
pub(crate) fn island_segments(doc: &Drawing) -> Vec<(Vec2, Vec2)> {
    column::edges(doc)
}

/// The free wall ends the room's loop runs around, by wall id and the middle of the line across
/// the end: the room may run on through an open passage into the next one.
fn passages(shapes: &BTreeMap<String, Shape>, faces: &[Face], outline: &[Vec2]) -> Vec<(String, Vec2)> {
    let mut out = Vec::new();
    for shape in shapes.values() {
        let tol = (shape.thickness * 0.05).min(wall::VALID_TOL);
        for (p, q) in wall::free_end_caps(shape, faces) {
            let along = outline
                .iter()
                .zip(outline.iter().cycle().skip(1))
                .any(|(a, b)| (a.near(p, tol) && b.near(q, tol)) || (a.near(q, tol) && b.near(p, tol)));
            if along {
                out.push((shape.id.clone(), p.mid(q)));
            }
        }
    }
    out
}

/// A coordinate for a message, to a thousandth.
fn num(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Square metres per square drawing unit; a unitless drawing is taken as millimetres.
fn square_metres(d: &Drawing) -> f64 {
    let metres = insunits_mm(d.header.i64("INSUNITS", 0)).unwrap_or(1.0) / 1000.0;
    metres * metres
}

/// The name over the area, centred in the room and moved off other texts while inside it and
/// clear of its holes.
fn labels(cx: &mut Ctx, outline: &[Vec2], holes: &[Vec<Vec2>], name: &str, area: &str, height: f64) -> [Text; 2] {
    let c = anchor(outline);
    let mut texts = [
        label(cx, Vec2::new(c.x, c.y + LINE_GAP * height), name, height, HAlign::Center, VAlign::Baseline),
        label(cx, Vec2::new(c.x, c.y - height), area, height, HAlign::Center, VAlign::Baseline),
    ];
    let want = texts.iter().fold(Bounds2::EMPTY, |b, t| b.union(&place::text_box(cx.doc, t)));
    let taken = cx.texts.near(cx.doc, want.expand(place::search_margin(height, place::LABEL_RINGS)));
    let fits = |b: &Bounds2| within(outline, b) && holes.iter().all(|h| clear_of(h, b));
    if let Some(off) = place::free_offset(want, &taken, height, &fits, place::LABEL_RINGS).filter(|o| *o != Vec2::ZERO) {
        for t in &mut texts {
            t.insert = (t.insert.xy() + off).to3(0.0);
            t.align_pt = t.align_pt.map(|p| (p.xy() + off).to3(0.0));
        }
        cx.warn(
            "LABEL_MOVED",
            format!("the labels of room {name:?} were moved by [{}, {}] to stay clear of other texts inside the room", off.x, off.y),
        );
    }
    texts
}

/// Where the labels go: the centroid, or in a bent room whose centroid is outside it, the middle
/// of the widest span across it at mid height.
fn anchor(outline: &[Vec2]) -> Vec2 {
    if let Some(c) = polygon_centroid(outline)
        && c.is_finite()
        && point_in_polygon(outline, c)
    {
        return c;
    }
    let mid = Bounds2::from_points(outline.iter().copied()).center();
    let mut xs: Vec<f64> = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .filter(|(a, b)| (a.y > mid.y) != (b.y > mid.y))
        .map(|(a, b)| a.x + (b.x - a.x) * (mid.y - a.y) / (b.y - a.y))
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>()
        .0
        .iter()
        .map(|[a, b]| (*a, *b))
        .max_by(|p, q| (p.1 - p.0).total_cmp(&(q.1 - q.0)))
        .map_or(mid, |(a, b)| Vec2::new((a + b) / 2.0, mid.y))
}

/// Whether the box lies inside the outline, no edge of it running through the box.
fn within(outline: &[Vec2], b: &Bounds2) -> bool {
    let corners = b.corners();
    if !corners.iter().all(|c| point_in_polygon(outline, *c)) {
        return false;
    }
    !outline.iter().zip(outline.iter().cycle().skip(1)).any(|(p, q)| {
        clip(*p, *q, &corners, 0.0).is_some_and(|(t0, t1)| {
            let m = p.lerp(*q, (t0 + t1) / 2.0);
            t1 > t0 && m.x > b.min.x && m.x < b.max.x && m.y > b.min.y && m.y < b.max.y
        })
    })
}

/// Whether the box and the ring share no point: no corner of the box inside the ring, and no
/// edge of the ring through the box.
fn clear_of(ring: &[Vec2], b: &Bounds2) -> bool {
    let corners = b.corners();
    !corners.iter().any(|c| point_in_polygon(ring, *c))
        && !ring.iter().zip(ring.iter().cycle().skip(1)).any(|(p, q)| clip(*p, *q, &corners, 0.0).is_some())
}
