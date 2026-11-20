//! The `room` op: a room's name and area, from a boundary the caller gives or from the smallest
//! loop of tagged wall faces around a picked point less the parts standing inside it, written
//! inside the room. Drawing a room again replaces it.

use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, Text, VAlign, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, point_in_polygon, polygon_centroid, shoelace};
use cadcraft_render::paper::insunits_mm;
use serde_json::{Value, json};

use super::joins::clip;
use super::loops::RoomFace;
use super::ops::{Pt, Room};
use super::tag::read_tag;
use super::text::{label, line};
use super::wall::{Face, Shape};
use super::{Build, Ctx, LIMIT, Role, invalid, loops, opening, place, point, positive, tag, units, wall};
use crate::Result;

pub(crate) const KIND: &str = "room";

/// Most corners a room takes; its tag stores them all.
const MAX_POINTS: usize = 1000;

/// The gap between the name and the area line, in text heights.
const LINE_GAP: f64 = 0.3;

/// Most lines one `close` takes.
const MAX_CLOSE: usize = 50;

impl Build for Room {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let name = line("name", &self.name)?;
        let height = positive("text_height", self.text_height.unwrap_or(units::ROOM_TEXT_MM * cx.paper))?;
        let RoomFace { outer: outline, holes } = match (&self.boundary, self.pick, &self.close) {
            (Some(_), None, Some(_)) => return Err(invalid("`close` needs `pick`")),
            (Some(b), None, None) => RoomFace { outer: boundary(b)?, holes: Vec::new() },
            (None, Some(p), close) => {
                let shapes = wall::shapes(cx.doc);
                let faces = wall::wall_faces(cx.doc);
                let face = picked(cx.doc, &shapes, &faces, point("pick", p)?, close.as_deref().unwrap_or_default())?;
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
            _ => return Err(invalid("give either `boundary` or `pick`")),
        };
        if outline.len() + holes.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
            return Err(invalid(format!("the room has more than {MAX_POINTS} corners; give it a simpler `boundary`")));
        }
        let area = (shoelace(&outline).abs() - holes.iter().map(|h| shoelace(h).abs()).sum::<f64>()) * square_metres(cx.doc);
        let label = format!("S = {area:.1} m²").replace('.', ",");
        let replaced = replace(cx, self.id.as_deref(), &outline);
        let id = tag::new_id(self.id.as_deref().or(replaced.as_deref()), "r", &tag::ids(cx.doc, KIND), KIND)?;
        let ring = |r: &[Vec2]| r.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        let mut data = json!({
            "id": id,
            "name": name,
            "area": area,
            "boundary": ring(&outline),
            "holes": holes.iter().map(|h| ring(h)).collect::<Vec<_>>(),
            "source": if self.pick.is_some() { "pick" } else { "boundary" },
            "text_height": height,
        });
        // A picked room is picked again when its walls change; a given boundary stays as given.
        if let Some(p) = self.pick {
            data["pick"] = json!(p);
        }
        // drawing.check measures the room again from the walls, which need the same lines.
        if let Some(close) = &self.close {
            data["close"] = json!(close);
        }
        let [name_text, area_text] = labels(cx, &outline, &holes, name, &label, height);
        let made = vec![
            cx.add_tagged(Role::Room, EntityKind::Text(name_text), KIND, &data)?,
            cx.add_tagged(Role::Room, EntityKind::Text(area_text), KIND, &data)?,
        ];
        cx.id = Some(id);
        cx.facts.insert("name".into(), json!(name));
        cx.facts.insert("area".into(), json!((area * 100.0).round() / 100.0));
        Ok(made)
    }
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

fn boundary(points: &[Pt]) -> Result<Vec<Vec2>> {
    if points.len() > MAX_POINTS {
        return Err(invalid(format!("`boundary` holds more than {MAX_POINTS} points")));
    }
    let mut pts = points.iter().map(|p| point("boundary", *p)).collect::<Result<Vec<_>>>()?;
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

fn picked(doc: &Drawing, shapes: &BTreeMap<String, Shape>, faces: &[Face], p: Vec2, close: &[[Pt; 2]]) -> Result<RoomFace> {
    if close.len() > MAX_CLOSE {
        return Err(invalid(format!("`close` holds more than {MAX_CLOSE} lines")));
    }
    let fits = |q: Vec2| q.x.abs() <= LIMIT && q.y.abs() <= LIMIT;
    let mut segments: Vec<(Vec2, Vec2)> = faces.iter().map(|f| (f.a, f.b)).filter(|(a, b)| fits(*a) && fits(*b)).collect();
    segments.extend(opening::gaps(doc, shapes));
    segments.extend(island_segments(doc));
    for [a, b] in close {
        segments.push((point("close", *a)?, point("close", *b)?));
    }
    if segments.len() > loops::MAX_SEGMENTS {
        return Err(invalid(format!("the drawing has more than {} wall lines to search; give the room a `boundary`", loops::MAX_SEGMENTS)));
    }
    loops::face_around(&segments, p)
        .ok_or_else(|| invalid(format!("`pick` [{}, {}] is not inside a closed loop of walls drawn by arch.apply", p.x, p.y)))
}

/// Outlines of things standing inside rooms, other than walls, that a pick takes out of the room.
pub(crate) fn island_segments(_doc: &Drawing) -> Vec<(Vec2, Vec2)> {
    Vec::new()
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
