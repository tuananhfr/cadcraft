//! The `room` op: a room's name and area, from a boundary the caller gives or from the smallest
//! loop of tagged wall faces around a picked point, written inside the room.

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, Text, VAlign, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, point_in_polygon, polygon_centroid, shoelace};
use cadcraft_render::paper::insunits_mm;
use serde_json::{Value, json};

use super::joins::clip;
use super::ops::{Pt, Room};
use super::tag::read_tag;
use super::text::{line, single_line};
use super::{Build, Ctx, LIMIT, Role, invalid, loops, opening, place, point, positive, tag, wall};
use crate::Result;

pub(crate) const KIND: &str = "room";

/// Most corners a room takes; its tag stores them all.
const MAX_POINTS: usize = 1000;

/// The gap between the name and the area line, in text heights.
const LINE_GAP: f64 = 0.3;

impl Build for Room {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let name = line("name", &self.name)?;
        let height = positive("text_height", self.text_height)?;
        let outline = match (&self.boundary, self.pick) {
            (Some(b), None) => boundary(b)?,
            (None, Some(p)) => picked(cx.doc, point("pick", p)?)?,
            _ => return Err(invalid("give either `boundary` or `pick`")),
        };
        if outline.len() > MAX_POINTS {
            return Err(invalid(format!("the room has more than {MAX_POINTS} corners; give it a simpler `boundary`")));
        }
        let area = shoelace(&outline).abs() * square_metres(cx.doc);
        let label = format!("S = {area:.1} m²").replace('.', ",");
        let id = tag::new_id(None, "r", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({"id": id, "name": name, "area": area, "boundary": outline.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()});
        let [name_text, area_text] = labels(cx, &outline, name, &label, height);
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
            let outline = data
                .get("boundary")?
                .as_array()?
                .iter()
                .map(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?)))
                .collect::<Option<Vec<_>>>()?;
            point_in_polygon(&outline, entity_bounds(doc, e, 0).center()).then_some((e.handle, data))
        })
        .collect()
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

fn picked(doc: &Drawing, p: Vec2) -> Result<Vec<Vec2>> {
    let fits = |q: Vec2| q.x.abs() <= LIMIT && q.y.abs() <= LIMIT;
    let mut segments: Vec<(Vec2, Vec2)> = wall::wall_faces(doc).into_iter().map(|f| (f.a, f.b)).filter(|(a, b)| fits(*a) && fits(*b)).collect();
    segments.extend(opening::gaps(doc, &wall::shapes(doc)));
    if segments.len() > loops::MAX_SEGMENTS {
        return Err(invalid(format!("the drawing has more than {} wall lines to search; give the room a `boundary`", loops::MAX_SEGMENTS)));
    }
    loops::smallest_loop(&segments, p)
        .ok_or_else(|| invalid(format!("`pick` [{}, {}] is not inside a closed loop of walls drawn by arch.apply", p.x, p.y)))
}

/// Square metres per square drawing unit; a unitless drawing is taken as millimetres.
fn square_metres(d: &Drawing) -> f64 {
    let metres = insunits_mm(d.header.i64("INSUNITS", 0)).unwrap_or(1.0) / 1000.0;
    metres * metres
}

/// The name over the area, centred in the room and moved off other texts while inside it.
fn labels(cx: &mut Ctx, outline: &[Vec2], name: &str, area: &str, height: f64) -> [Text; 2] {
    let c = anchor(outline);
    let mut texts = [
        single_line(cx.doc, Vec2::new(c.x, c.y + LINE_GAP * height), name, height, HAlign::Center, VAlign::Baseline),
        single_line(cx.doc, Vec2::new(c.x, c.y - height), area, height, HAlign::Center, VAlign::Baseline),
    ];
    let want = texts.iter().fold(Bounds2::EMPTY, |b, t| b.union(&place::text_box(cx.doc, t)));
    let taken = cx.texts.near(cx.doc, want.expand(place::search_margin(height)));
    let fits = |b: &Bounds2| within(outline, b);
    if let Some(off) = place::free_offset(want, &taken, height, &fits).filter(|o| *o != Vec2::ZERO) {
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
