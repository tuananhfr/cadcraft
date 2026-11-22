//! Rooms of a drawing: the names written inside closed loops of wall lines, each with the area
//! text of its loop and the loop's clear area; the rest of the room names alone in a closed outline
//! (a layout drawn without walls); the rooms `arch.apply` drew, by their id; and every text that
//! names a room, loop or not.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle};
use cadcraft_geom::{Arc, Bounds2, Vec2, bulge_to_arc, point_in_polygon, shoelace};
use cadcraft_render::paper::insunits_mm;
use serde_json::Value;

use super::super::check::stale::stale;
use super::super::loops::{self, RoomFace};
use super::super::{opening, room, wall};
use super::Found;
use super::axes::{anchor, is_axis_layer};
use super::layers::fold;
use crate::cmd::inquiry::leaves::leaves;
use crate::cmd::inquiry::readable::{readable, readable_mtext};

/// Farthest, in mm, the walls around a name are looked for when the drawing has too many wall
/// lines to search at once.
const LOOP_REACH_MM: f64 = 50_000.0;

/// Chord error, in mm, of curved wall lines followed as straight ones.
const ARC_TOL_MM: f64 = 10.0;

/// Fewest letters in a room name (`WC`); a single letter names an axis or a mark.
const MIN_LETTERS: usize = 2;

/// Folded words of the dimension layers (`A-DIMS`, `KÍCH THƯỚC`), whose outlines are no rooms.
const DIM_WORDS: [&str; 2] = ["DIM", "KICH THUOC"];

/// Objects the wall-line walk visits at most, as `drawing.query` with `blocks: true`.
const VISIT_BUDGET: usize = 200_000;

/// The folded words that name a room (`P.NGỦ`, `PHÒNG`, `BẾP`, `WC`, `VỆ SINH`, `KHÁCH`, `ĂN`,
/// `SẢNH`, `KHO`, `GARA`, `BAN CÔNG`, `LOGIA`), matched as whole words so `THANG` is no `ĂN`.
const ROOM_WORDS: [&[&str]; 12] = [
    &["P", "NGU"],
    &["PHONG"],
    &["BEP"],
    &["WC"],
    &["VE", "SINH"],
    &["KHACH"],
    &["AN"],
    &["SANH"],
    &["KHO"],
    &["GARA"],
    &["BAN", "CONG"],
    &["LOGIA"],
];

/// A named room.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Room {
    /// The id of a room `arch.apply` drew.
    pub id: Option<String>,
    pub name: String,
    /// Where its name is written.
    pub at: Vec2,
    /// Square metres, holes taken out.
    pub area: Option<f64>,
    /// The area as written in the room (`S=12.5m2`).
    pub area_text: Option<String>,
    pub boundary: Option<Vec<Vec2>>,
    /// The name text, then the area text; a reference holding them as attributes.
    pub handles: Vec<Handle>,
}

/// A text that names a room, where it is written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RoomLabel {
    pub text: String,
    pub at: Vec2,
    pub handle: Handle,
}

/// One line of a text, where it is written.
struct Note {
    at: Vec2,
    text: String,
    handle: Handle,
}

/// The rooms whose boundary (or name, without one) meets `window`: those `arch.apply` drew and
/// still lie where their tags put them, then the names inside closed loops of the wall lines on
/// `layers`, the faces of tagged walls across their openings and `walls` across their gaps, then
/// the other room names alone in a closed outline.
pub(crate) fn rooms(d: &Drawing, walls: &[Found], layers: &[String], window: Option<Bounds2>) -> Vec<Room> {
    let mm = 1.0 / insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let sq_m = {
        let metres = 1.0 / mm / 1000.0;
        metres * metres
    };
    let mut out = tagged(d);
    let taken: HashSet<Handle> = out.iter().flat_map(|r| r.handles.iter().copied()).collect();
    let reach = LOOP_REACH_MM * mm;
    let (mut names, areas) = notes(d, &taken);
    names.retain(|n| window.is_none_or(|w| w.expand(reach).contains(n.at)));
    if !names.is_empty() {
        let mut segments = segments(d, walls, layers, mm);
        if let Some(w) = window {
            let near = w.expand(2.0 * reach);
            segments.retain(|(a, b)| Bounds2::new(*a, *b).intersects(&near));
        }
        if segments.len() <= loops::MAX_SEGMENTS {
            out.extend(Loops::new(&segments).rooms(&names, &areas, sq_m));
        } else {
            for n in &names {
                let near = Bounds2::new(n.at, n.at).expand(reach);
                let local: Vec<(Vec2, Vec2)> = segments.iter().copied().filter(|(a, b)| Bounds2::new(*a, *b).intersects(&near)).collect();
                if local.len() <= loops::MAX_SEGMENTS {
                    let nearby = areas.iter().filter(|a| near.contains(a.at));
                    out.extend(Loops::new(&local).rooms(std::slice::from_ref(n), nearby, sq_m));
                }
            }
        }
        let looped: HashSet<Handle> = out.iter().flat_map(|r| r.handles.iter().copied()).collect();
        names.retain(|n| !looped.contains(&n.handle));
        out.extend(outlined(d, layers, &names, mm, sq_m));
    }
    if let Some(w) = window {
        out.retain(|r| r.boundary.as_ref().map_or(Bounds2::new(r.at, r.at), |b| Bounds2::from_points(b.iter().copied())).intersects(&w));
    }
    out
}

/// The lines of the model-space texts that name a room (see [`ROOM_WORDS`]) and are written in
/// `window`, the rooms `arch.apply` drew left out.
pub(crate) fn room_labels(d: &Drawing, window: Option<Bounds2>) -> Vec<RoomLabel> {
    let taken: HashSet<Handle> = tagged(d).iter().flat_map(|r| r.handles.iter().copied()).collect();
    let (names, _) = notes(d, &taken);
    names
        .into_iter()
        .filter(|n| names_room(&n.text) && window.is_none_or(|w| w.contains(n.at)))
        .map(|n| RoomLabel { text: n.text, at: n.at, handle: n.handle })
        .collect()
}

/// Whether `text` holds a room word, a number allowed after it (`WC2`, `P.NGỦ1`).
fn names_room(text: &str) -> bool {
    let folded = fold(text);
    let tokens: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let is = |token: &str, word: &str| token.strip_prefix(word).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()));
    ROOM_WORDS.iter().any(|words| tokens.windows(words.len()).any(|run| run.iter().zip(words.iter()).all(|(t, w)| is(t, w))))
}

/// The rooms drawn as named outlines, as a layout is: a closed polyline, on any layer but the wall
/// (`layers`), axis and dimension layers, that holds exactly one of the room names `names`. A name
/// belongs to the smallest outline around it, so an outline inside another is a room of its own.
fn outlined(d: &Drawing, layers: &[String], names: &[Note], mm: f64, sq_m: f64) -> Vec<Room> {
    let walls: HashSet<String> = layers.iter().map(|l| l.to_ascii_lowercase()).collect();
    let tol = ARC_TOL_MM * mm;
    let rings: Vec<(Vec<Vec2>, Bounds2, f64)> = d
        .model
        .iter()
        .filter(|e| !walls.contains(&e.common.layer.to_ascii_lowercase()) && !is_axis_layer(&e.common.layer) && !is_dim_layer(&e.common.layer))
        .filter_map(|e| ring(e, tol))
        .map(|r| {
            let (bounds, area) = (Bounds2::from_points(r.iter().copied()), shoelace(&r).abs());
            (r, bounds, area)
        })
        .filter(|(_, _, area)| *area > 0.0)
        .collect();
    let mut held: BTreeMap<usize, Vec<&Note>> = BTreeMap::new();
    for n in names.iter().filter(|n| names_room(&n.text)) {
        let around = (0..rings.len())
            .filter(|&i| rings[i].1.contains(n.at) && point_in_polygon(&rings[i].0, n.at))
            .min_by(|&i, &j| rings[i].2.total_cmp(&rings[j].2));
        if let Some(i) = around {
            held.entry(i).or_default().push(n);
        }
    }
    held.into_iter()
        .filter_map(|(i, held)| {
            let [n] = held.as_slice() else { return None };
            let (outline, _, area) = &rings[i];
            Some(Room {
                id: None,
                name: n.text.clone(),
                at: n.at,
                area: Some(area * sq_m),
                area_text: None,
                boundary: Some(corners(outline)),
                handles: vec![n.handle],
            })
        })
        .collect()
}

/// The ring a closed polyline draws, its arcs followed within `tol`.
fn ring(e: &Entity, tol: f64) -> Option<Vec<Vec2>> {
    let closed = match &e.kind {
        EntityKind::LwPolyline(p) => p.closed,
        EntityKind::Polyline3d(p) => p.closed,
        _ => false,
    };
    if !closed {
        return None;
    }
    let mut segments = Vec::new();
    lines_of(e, tol, &mut segments);
    (segments.len() >= 3).then(|| segments.into_iter().map(|(a, _)| a).collect())
}

fn is_dim_layer(layer: &str) -> bool {
    let name = fold(layer);
    DIM_WORDS.iter().any(|w| name.contains(w))
}

/// The bounded faces of the wall lines, with their bounds and areas.
struct Loops {
    faces: Vec<RoomFace>,
    bounds: Vec<Bounds2>,
    areas: Vec<f64>,
}

impl Loops {
    fn new(segments: &[(Vec2, Vec2)]) -> Loops {
        let faces = loops::bounded_faces(segments);
        let bounds = faces.iter().map(|f| Bounds2::from_points(f.outer.iter().copied())).collect();
        let areas = faces.iter().map(|f| shoelace(&f.outer).abs()).collect();
        Loops { faces, bounds, areas }
    }

    /// The index of the smallest face holding `p`.
    fn around(&self, p: Vec2) -> Option<usize> {
        (0..self.faces.len())
            .filter(|&i| self.bounds[i].contains(p) && point_in_polygon(&self.faces[i].outer, p))
            .min_by(|&i, &j| self.areas[i].total_cmp(&self.areas[j]))
    }

    /// The room each name in a face names, with the nearest area text in that face.
    fn rooms<'a>(&self, names: &[Note], areas: impl IntoIterator<Item = &'a Note>, sq_m: f64) -> Vec<Room> {
        let placed: Vec<(usize, &Note)> = areas.into_iter().filter_map(|a| Some((self.around(a.at)?, a))).collect();
        names
            .iter()
            .filter_map(|name| {
                let face = self.around(name.at)?;
                let RoomFace { outer, holes } = &self.faces[face];
                let area_text =
                    placed.iter().filter(|(f, _)| *f == face).map(|(_, a)| *a).min_by(|p, q| p.at.dist(name.at).total_cmp(&q.at.dist(name.at)));
                let clear = self.areas[face] - holes.iter().map(|h| shoelace(h).abs()).sum::<f64>();
                Some(Room {
                    id: None,
                    name: name.text.clone(),
                    at: name.at,
                    area: Some(clear * sq_m),
                    area_text: area_text.map(|a| a.text.clone()),
                    boundary: Some(corners(outer)),
                    handles: std::iter::once(name.handle).chain(area_text.map(|a| a.handle).filter(|h| *h != name.handle)).collect(),
                })
            })
            .collect()
    }
}

/// The ring without the points where it runs straight on: the graph splits a face wherever
/// another line touches it.
fn corners(ring: &[Vec2]) -> Vec<Vec2> {
    let n = ring.len();
    let kept: Vec<Vec2> = (0..n)
        .filter(|&i| {
            let (p, q, r) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            let (u, v) = (q - p, r - q);
            u.cross(v).abs() > 1e-9 * u.len() * v.len() || u.dot(v) < 0.0
        })
        .map(|i| ring[i])
        .collect();
    if kept.len() >= 3 { kept } else { ring.to_vec() }
}

/// The lines a room loop runs along: every line of the wall layers, nested ones included (a plan
/// inserted as a block still encloses its rooms); the faces of tagged walls and across their
/// openings; and both faces of each detected wall across its gaps.
fn segments(d: &Drawing, walls: &[Found], layers: &[String], mm: f64) -> Vec<(Vec2, Vec2)> {
    let wanted: HashSet<String> = layers.iter().map(|l| l.to_ascii_lowercase()).collect();
    let tol = ARC_TOL_MM * mm;
    let mut out: Vec<(Vec2, Vec2)> = Vec::new();
    let mut budget = VISIT_BUDGET;
    leaves(d, &d.model, &mut budget, &mut |leaf| {
        if wanted.contains(&leaf.layer.to_ascii_lowercase()) {
            lines_of(&leaf.entity, tol, &mut out);
        }
    });
    let shapes = wall::shapes(d);
    out.extend(wall::wall_faces(d).into_iter().map(|f| (f.a, f.b)));
    out.extend(opening::gaps(d, &shapes));
    for w in walls {
        let u = (w.path[1] - w.path[0]).normalized();
        let n = u.perp() * (w.thickness / 2.0);
        for g in &w.gaps {
            let half = u * (g.width / 2.0);
            out.extend([n, -n].map(|side| (g.at - half + side, g.at + half + side)));
        }
    }
    out.retain(|(a, b)| a.is_finite() && b.is_finite());
    out
}

/// The straight lines an entity draws, curves followed within `tol`.
fn lines_of(e: &Entity, tol: f64, out: &mut Vec<(Vec2, Vec2)>) {
    let mut chain = |pts: &[Vec2]| out.extend(pts.windows(2).map(|w| (w[0], w[1])));
    match &e.kind {
        EntityKind::Line(l) => chain(&[l.a.xy(), l.b.xy()]),
        EntityKind::LwPolyline(pl) => {
            let n = pl.vertices.len();
            let spans = if pl.closed { n } else { n.saturating_sub(1) };
            for i in 0..spans {
                let (a, b) = (pl.vertices[i].p, pl.vertices[(i + 1) % n].p);
                match bulge_to_arc(a, b, pl.vertices[i].bulge) {
                    Some((arc, _)) => chain(&tessellated(&arc, tol)),
                    None => chain(&[a, b]),
                }
            }
        }
        EntityKind::Polyline3d(pl) => {
            let mut pts: Vec<Vec2> = pl.points.iter().map(|p| p.xy()).collect();
            if pl.closed
                && let Some(first) = pts.first().copied()
            {
                pts.push(first);
            }
            chain(&pts);
        }
        EntityKind::Arc(a) => chain(&tessellated(&Arc::new(a.center.xy(), a.radius, a.start, a.end), tol)),
        EntityKind::Circle(c) => chain(&tessellated(&Arc::new(c.center.xy(), c.radius, 0.0, std::f64::consts::TAU), tol)),
        _ => {}
    }
}

fn tessellated(arc: &Arc, tol: f64) -> Vec<Vec2> {
    let mut pts = Vec::new();
    arc.tessellate(tol, &mut pts);
    pts
}

/// The lines of the model-space texts (TEXT, MTEXT, visible attributes) not in `taken`, decoded:
/// the room names, then the area texts.
fn notes(d: &Drawing, taken: &HashSet<Handle>) -> (Vec<Note>, Vec<Note>) {
    let (mut names, mut areas) = (Vec::new(), Vec::new());
    let mut add = |at: Vec2, text: &str, handle: Handle| {
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let note = Note { at, text: line.to_string(), handle };
            if is_area_text(line) {
                areas.push(note);
            } else if is_name(line) {
                names.push(note);
            }
        }
    };
    for e in d.model.iter().filter(|e| !taken.contains(&e.handle)) {
        match &e.kind {
            EntityKind::Text(t) => add(anchor(t), &readable(d, &t.value, Some(&t.style)).text, e.handle),
            EntityKind::MText(t) => add(t.insert.xy(), &readable_mtext(d, &t.contents, Some(&t.style)).text, e.handle),
            EntityKind::Insert(ins) => {
                for at in ins.attribs.iter().filter(|at| !at.invisible) {
                    add(anchor(&at.text), &readable(d, &at.text.value, Some(&at.text.style)).text, e.handle);
                }
            }
            _ => {}
        }
    }
    (names.into_iter().filter(|n| n.at.is_finite()).collect(), areas.into_iter().filter(|a| a.at.is_finite()).collect())
}

/// A text of two letters or more that is no number, level mark or area.
fn is_name(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphabetic()).count() >= MIN_LETTERS && !is_level(text) && !text.chars().all(|c| c.is_ascii_digit())
}

/// `+3.600`, `-0,450`, `±0.000` (`%%p` for ±).
fn is_level(text: &str) -> bool {
    let t = text.trim();
    let t = ["%%p", "%%P", "+", "-", "±"].iter().find_map(|s| t.strip_prefix(s)).unwrap_or(t);
    let Some((whole, part)) = t.split_once(['.', ',']) else { return false };
    !whole.is_empty() && whole.chars().all(|c| c.is_ascii_digit()) && part.len() == 3 && part.chars().all(|c| c.is_ascii_digit())
}

/// `S=12.5m2`, `S = 12,5 m²`, `12.5 M2`; an upper-case `M2` only after a number, since `PHÒNG M2`
/// or `ROOM2` is a name.
fn is_area_text(text: &str) -> bool {
    let t = text.trim();
    let says_s = t.strip_prefix(['S', 's']).is_some_and(|rest| rest.trim_start().starts_with('='));
    let unit_after_number =
        ["M2", "M²"].iter().any(|unit| t.match_indices(unit).any(|(i, _)| t[..i].trim_end().ends_with(|c: char| c.is_ascii_digit())));
    says_s || t.contains("m2") || t.contains("m²") || unit_after_number
}

/// The rooms `arch.apply` drew whose texts all lie where their tags put them, by id.
fn tagged(d: &Drawing) -> Vec<Room> {
    let edited = stale(d, room::KIND);
    let mut texts: BTreeMap<String, (Value, Vec<&Entity>)> = BTreeMap::new();
    for (h, data) in room::members(d) {
        let Some(id) = data.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
        if edited.contains_key(&id) {
            continue;
        }
        if let Some(e) = d.model.get(h) {
            texts.entry(id).or_insert_with(|| (data, Vec::new())).1.push(e);
        }
    }
    texts
        .into_iter()
        .filter_map(|(id, (data, entities))| {
            let text = |e: &Entity| match &e.kind {
                EntityKind::Text(t) => Some((anchor(t), t.value.clone())),
                _ => None,
            };
            let (name_at, area_text) = entities.iter().fold((None, None), |(name, area), e| match text(e) {
                Some((_, v)) if is_area_text(&v) => (name, area.or(Some((v, e.handle)))),
                Some((at, _)) => (name.or(Some((at, e.handle))), area),
                None => (name, area),
            });
            let (at, name_handle) = name_at?;
            Some(Room {
                id: Some(id),
                name: data.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                at,
                area: data.get("area").and_then(Value::as_f64),
                area_text: area_text.as_ref().map(|(v, _)| v.clone()),
                boundary: room::tagged_boundary(&data),
                handles: std::iter::once(name_handle).chain(area_text.map(|(_, h)| h)).collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_told_from_numbers_levels_and_areas() {
        for name in ["P. NGỦ 1", "WC", "phòng ngủ", "KHO", "ROOM2"] {
            assert!(is_name(name) && !is_area_text(name), "{name}");
        }
        for level in ["+3.600", "-0,450", "±0.000", "%%p0.000"] {
            assert!(is_level(level), "{level}");
        }
        for area in ["S=12.0m2", "S = 12,5 m²", "s= 9", "12.5m2", "12.5 M2"] {
            assert!(is_area_text(area), "{area}");
        }
        assert!(!is_name("12") && !is_name("A") && !is_name("+3.600"));
    }

    #[test]
    fn room_words_are_whole_words() {
        for name in ["P.NGỦ 2", "P. NGỦ", "PHÒNG KHÁCH", "Bếp", "WC1", "vệ sinh", "P.ĂN", "SẢNH", "KHO", "GARA", "BAN CÔNG", "LOGIA"] {
            assert!(names_room(name), "{name}");
        }
        for text in ["THANG", "BANG", "MẶT BẰNG", "PNGU", "12", "KHOẢNG", "ANH"] {
            assert!(!names_room(text), "{text}");
        }
    }

    #[test]
    fn a_crowded_drawing_is_searched_around_each_name() {
        use cadcraft_doc::{Common, Line, Space, Text};
        use cadcraft_geom::Vec3;
        let mut d = Drawing::default();
        d.header.set_i64("INSUNITS", 4);
        let wall = || Common { layer: "A-WALL".into(), ..Common::default() };
        let line = |d: &mut Drawing, a: Vec2, b: Vec2| d.add(&Space::Model, wall(), EntityKind::Line(Line { a: a.to3(0.0), b: b.to3(0.0) })).unwrap();
        let ring = [Vec2::new(0.0, 0.0), Vec2::new(3000.0, 0.0), Vec2::new(3000.0, 4000.0), Vec2::new(0.0, 4000.0)];
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            line(&mut d, *a, *b);
        }
        // Far-off hatching on the wall layer, more lines than one search takes.
        for i in 0..=loops::MAX_SEGMENTS {
            let x = 200_000.0 + i as f64 * 10.0;
            line(&mut d, Vec2::new(x, 0.0), Vec2::new(x, 5.0));
        }
        let name = Text {
            insert: Vec3::new(1500.0, 2000.0, 0.0),
            align_pt: None,
            height: 300.0,
            value: "KHO".into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        };
        d.add(&Space::Model, Common::default(), EntityKind::Text(name)).unwrap();
        let found = rooms(&d, &[], &["A-WALL".into()], None);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].area.is_some_and(|a| (a - 12.0).abs() < 1e-9), "{found:?}");
    }

    #[test]
    fn straight_runs_are_not_corners() {
        let ring = [Vec2::new(0.0, 0.0), Vec2::new(1000.0, 0.0), Vec2::new(3000.0, 0.0), Vec2::new(3000.0, 4000.0), Vec2::new(0.0, 4000.0)];
        assert_eq!(corners(&ring), vec![ring[0], ring[2], ring[3], ring[4]]);
    }
}
