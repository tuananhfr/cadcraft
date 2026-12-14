//! The ops that change what `arch.apply` drew before, naming it by kind and id. `delete` takes
//! the object out; a wall or an opening also has the walls around it drawn again, so the faces it
//! cut close. `move` and `edit` change a wall and bring the wall ends that met it back onto it;
//! its openings and the picked rooms beside it follow. An opening slides along its wall or changes
//! in place, a room is drawn again, and the dimension chains on what changed are drawn again.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::Vec2;
use serde::Deserialize;
use serde_json::{Value, json};

use super::attach::{self, Attachment, End};
use super::check::stale;
use super::dims::Named;
use super::ops::{self, Delete, Edit, Hinge, Kind, Move, OpeningKind, Pt, Side};
use super::rebuild::{self, WallChange};
use super::tag::read_tag;
use super::wall::Shape;
use super::{Build, Ctx, dims, invalid, joins, non_negative, opening, point, positive, room, symbol, wall};
use crate::remote::guard_objects;
use crate::{EngineError, Result};

/// The error for an opening asked to leave its wall.
const SLIDE_ONLY: &str = "an opening moves only along its wall; use edit with wall and at to place it in another wall";

/// How far an opening's `move` may stray across its wall, as a part of the move's length (plus
/// one drawing unit): a slide given by hand is seldom exactly along the wall.
const SLIDE_SLACK: f64 = 0.01;

/// The fields an `edit` of an opening may change, read to check their values; `type`, `hinge`
/// and `side` then go into the tag as given. A `mark` draws the opening's tag, or draws it again.
#[derive(Deserialize)]
struct OpeningFields {
    wall: Option<String>,
    #[serde(rename = "type")]
    _kind: Option<OpeningKind>,
    width: Option<f64>,
    at: Option<Pt>,
    #[serde(rename = "hinge")]
    _hinge: Option<Hinge>,
    #[serde(rename = "side")]
    _side: Option<Side>,
    mark: Option<String>,
    height: Option<f64>,
    sill: Option<f64>,
}

/// The walls and openings an op drew again and those it took out, so the dimension chains on
/// them follow.
#[derive(Default)]
struct Touched {
    redrawn: Named,
    gone: Named,
}

/// An object's entities that lie where its tag puts them, and that tag.
struct Found {
    handles: Vec<Handle>,
    data: Value,
}

/// The object of `kind` with `id`. Fails when nothing carries its tag, or when anything that
/// does was edited by hand away from where the tag puts it.
fn find(d: &Drawing, kind: Kind, id: &str) -> Result<Found> {
    fresh(d, kind, id)?;
    let members = match kind {
        Kind::Wall => {
            let lines: HashSet<Handle> = wall::wall_faces(d).into_iter().map(|f| f.handle).collect();
            d.model.iter().filter(|e| lines.contains(&e.handle)).filter_map(|e| Some((e.handle, read_tag(&e.common)?.1))).collect()
        }
        Kind::Opening => opening::members(d, &wall::shapes(d)),
        Kind::Room => room::members(d),
        Kind::Dims => dims::members(d),
    };
    let ours: Vec<(Handle, Value)> = members.into_iter().filter(|(_, data)| data.get("id").and_then(Value::as_str) == Some(id)).collect();
    match ours.first() {
        Some((_, data)) => Ok(Found { data: data.clone(), handles: ours.iter().map(|(h, _)| *h).collect() }),
        None => Err(invalid(format!("there is no {} `{id}` drawn by arch.apply in the drawing", kind.name()))),
    }
}

/// Fails, pointing `adopt` at it, when an entity tagged as `kind` `id` no longer lies where the
/// tag puts it: an op on the object would leave that part behind.
pub(crate) fn fresh(d: &Drawing, kind: Kind, id: &str) -> Result<()> {
    let name = kind.name();
    let Some(handles) = stale::stale(d, name).remove(id) else { return Ok(()) };
    let at = stale::centre(d, &handles);
    Err(invalid(format!(
        "{name} `{id}` was edited by hand and no longer lies where arch.apply drew it; add {{\"op\": \"adopt\", \"at\": [{}, {}]}} before this op",
        coord(at.x),
        coord(at.y)
    )))
}

impl Build for Delete {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let found = find(cx.doc, self.kind, &self.id)?;
        // Built ops redraw what they change in place; only a delete takes an earlier object away.
        if let Some(message) = cx.guard.and_then(|base| guard_objects(base, cx.doc, &found.handles)) {
            return Err(EngineError::Other(message));
        }
        let mut touched = Touched::default();
        let mut made = match self.kind {
            Kind::Wall => {
                let shapes = wall::shapes(cx.doc);
                touched.gone.insert((wall::KIND, self.id.clone()));
                touched.gone.extend(openings_on(cx.doc, &shapes, &self.id).into_keys().map(|o| (opening::KIND, o)));
                let old = shapes.get(&self.id).cloned();
                let walls = rebuild::component(cx.doc, &[WallChange { id: self.id.clone(), old, new: None }]);
                rebuild_walls(cx, &walls, &BTreeMap::from([(self.id.clone(), None)]), &BTreeMap::new(), &mut touched)?
            }
            Kind::Opening => {
                let host = found.data.get("wall").and_then(Value::as_str).and_then(|w| wall::shapes(cx.doc).remove(w));
                remove(cx.doc, &found.handles);
                symbol::remove_of_opening(cx.doc, &self.id);
                touched.gone.insert((opening::KIND, self.id.clone()));
                match host {
                    Some(shape) => recut(cx, shape, BTreeMap::new(), &mut touched)?,
                    None => Vec::new(),
                }
            }
            Kind::Room | Kind::Dims => {
                remove(cx.doc, &found.handles);
                Vec::new()
            }
        };
        made.extend(dims::follow(cx, &touched.redrawn, &touched.gone)?);
        done(cx, self.kind, &self.id);
        Ok(made)
    }
}

impl Build for Move {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let by = point("by", self.by)?;
        let mut touched = Touched::default();
        let mut made = match self.kind {
            Kind::Wall => {
                let old = wall_shape(cx.doc, &self.id)?;
                let path = old.path.iter().map(|p| point("path", [p.x + by.x, p.y + by.y])).collect::<Result<Vec<_>>>()?;
                let new = Shape { path, ..old.clone() };
                change_wall(cx, old, new, true, by, &mut touched)?
            }
            Kind::Opening => {
                let found = find(cx.doc, Kind::Opening, &self.id)?;
                let (host, at) = host_of(cx.doc, &found.data, &self.id)?;
                let dir = opening::nearest(std::iter::once(&host), at).map_or(Vec2::ZERO, |s| s.dir);
                if by.dot(dir.perp()).abs() > SLIDE_SLACK * by.len() + 1.0 {
                    return Err(invalid(SLIDE_ONLY));
                }
                let (to, _) = opening::on_centre(&host, at + by).ok_or_else(|| invalid(SLIDE_ONLY))?;
                let mut data = found.data;
                data["at"] = json!([to.x, to.y]);
                recut(cx, host, BTreeMap::from([(self.id.clone(), Some(data))]), &mut touched)?
            }
            Kind::Dims => {
                let found = find(cx.doc, Kind::Dims, &self.id)?;
                dims::shift(cx, &found.handles, &found.data, by)?
            }
            Kind::Room => return Err(not_for("move", self.kind)),
        };
        made.extend(dims::follow(cx, &touched.redrawn, &touched.gone)?);
        done(cx, self.kind, &self.id);
        Ok(made)
    }
}

impl Build for Edit {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let mut touched = Touched::default();
        let mut made = match self.kind {
            Kind::Wall => {
                let old = wall_shape(cx.doc, &self.id)?;
                let mut data = old.data();
                if let Value::Object(fields) = &mut data {
                    fields.remove("id");
                    fields.remove("seq");
                    fields.extend(self.fields.clone());
                }
                let op = ops::Wall::deserialize(&data).map_err(|e| invalid(e.to_string()))?;
                let new = Shape::from_op(&op, old.id.clone(), old.seq)?;
                // A path given is taken as given: only the walls that ended on the wall follow it.
                let own = !self.fields.contains_key("path");
                let made = change_wall(cx, old, new, own, Vec2::ZERO, &mut touched)?;
                if let Some(fill) = op.fill {
                    wall::set_fill(cx.doc, &self.id, fill)?;
                }
                made
            }
            Kind::Opening => {
                let found = find(cx.doc, Kind::Opening, &self.id)?;
                let (old_host, _) = host_of(cx.doc, &found.data, &self.id)?;
                let fields = OpeningFields::deserialize(Value::Object(self.fields.clone())).map_err(|e| invalid(e.to_string()))?;
                let host = match &fields.wall {
                    Some(id) if id != &old_host.id => {
                        if fields.at.is_none() {
                            return Err(invalid("changing an opening's wall also requires `at`"));
                        }
                        wall_shape(cx.doc, id)?
                    }
                    _ => old_host.clone(),
                };
                let mut data = found.data;
                data["wall"] = json!(host.id);
                if let Some(w) = fields.width {
                    data["width"] = json!(positive("width", w)?);
                }
                if let Some(at) = fields.at {
                    let (to, off) = opening::on_centre(&host, point("at", at)?).ok_or_else(|| invalid(SLIDE_ONLY))?;
                    if off > host.thickness {
                        return Err(invalid(SLIDE_ONLY));
                    }
                    data["at"] = json!([to.x, to.y]);
                }
                if let Some(mark) = &fields.mark {
                    data["mark"] = json!(opening::checked_mark(mark)?);
                }
                if let Some(h) = fields.height {
                    data["height"] = json!(positive("height", h)?);
                }
                if let Some(s) = fields.sill {
                    data["sill"] = json!(non_negative("sill", s)?);
                }
                for key in ["type", "hinge", "side"] {
                    if let Some(v) = self.fields.get(key).filter(|v| !v.is_null()) {
                        data[key] = v.clone();
                    }
                }
                let changes = [old_host, host].map(|shape| WallChange { id: shape.id.clone(), old: Some(shape.clone()), new: Some(shape) });
                let walls = rebuild::component(cx.doc, &changes);
                rebuild_walls(cx, &walls, &BTreeMap::new(), &BTreeMap::from([(self.id.clone(), Some(data))]), &mut touched)?
            }
            Kind::Room => {
                let found = find(cx.doc, Kind::Room, &self.id)?;
                room::edit(cx, &found.data, &found.handles, &self.fields)?
            }
            Kind::Dims => return Err(not_for("edit", self.kind)),
        };
        made.extend(dims::follow(cx, &touched.redrawn, &touched.gone)?);
        done(cx, self.kind, &self.id);
        Ok(made)
    }
}

fn done(cx: &mut Ctx, kind: Kind, id: &str) {
    cx.id = Some(id.to_string());
    cx.facts.insert("kind".into(), json!(kind.name()));
}

/// The op schemas already refuse these; kept so a schema change fails loudly.
fn not_for(op: &str, kind: Kind) -> crate::EngineError {
    invalid(format!("`{op}` does not take kind {}", kind.name()))
}

fn wall_shape(d: &Drawing, id: &str) -> Result<Shape> {
    find(d, Kind::Wall, id)?;
    wall::shapes(d).remove(id).ok_or_else(|| invalid(format!("there is no wall `{id}` drawn by arch.apply in the drawing")))
}

/// The wall opening `id` (tagged `data`) is in, and its place on that wall.
fn host_of(d: &Drawing, data: &Value, id: &str) -> Result<(Shape, Vec2)> {
    let shapes = wall::shapes(d);
    let (host, at, _) =
        opening::placed(data, &shapes).ok_or_else(|| invalid(format!("there is no opening `{id}` drawn by arch.apply in the drawing")))?;
    Ok((host.clone(), at))
}

/// The tagged openings on wall `wall`, by id.
fn openings_on(d: &Drawing, shapes: &BTreeMap<String, Shape>, wall: &str) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (_, data) in opening::members(d, shapes) {
        let on = data.get("wall").and_then(Value::as_str) == Some(wall);
        if let (true, Some(id)) = (on, data.get("id").and_then(Value::as_str)) {
            out.entry(id.to_string()).or_insert_with(|| data.clone());
        }
    }
    out
}

/// Draw wall `host` and the walls a join of it reaches again, cutting the openings named in
/// `openings` from the tags given there.
fn recut(cx: &mut Ctx, host: Shape, openings: BTreeMap<String, Option<Value>>, touched: &mut Touched) -> Result<Vec<Handle>> {
    let change = WallChange { id: host.id.clone(), old: Some(host.clone()), new: Some(host) };
    let walls = rebuild::component(cx.doc, &[change]);
    rebuild_walls(cx, &walls, &BTreeMap::new(), &openings, touched)
}

/// [`rebuild::rebuild`], noting the walls drawn again and the openings in them.
fn rebuild_walls(
    cx: &mut Ctx,
    walls: &[String],
    replace: &BTreeMap<String, Option<Shape>>,
    openings: &BTreeMap<String, Option<Value>>,
    touched: &mut Touched,
) -> Result<Vec<Handle>> {
    let ids: HashSet<&str> = walls.iter().map(String::as_str).collect();
    touched.redrawn.extend(walls.iter().map(|w| (wall::KIND, w.clone())));
    for (_, data) in opening::members(cx.doc, &wall::shapes(cx.doc)) {
        let on = data.get("wall").and_then(Value::as_str).is_some_and(|w| ids.contains(w));
        if let (true, Some(id)) = (on, data.get("id").and_then(Value::as_str)) {
            touched.redrawn.insert((opening::KIND, id.to_string()));
        }
    }
    rebuild::rebuild(cx, walls, replace, openings)
}

/// Put `new` in place of wall `old`, bring the open ends that met it back onto it (and, with
/// `own`, its own ends onto the walls they met), then draw again every wall a join of them reaches.
/// An end that cannot follow keeps its place and raises `WALL_DETACHED`. The openings in the
/// changed walls go to the nearest point of their new centre lines (those in `old` moved by `by`
/// first), and the picked rooms beside them are picked again.
fn change_wall(cx: &mut Ctx, old: Shape, new: Shape, own: bool, by: Vec2, touched: &mut Touched) -> Result<Vec<Handle>> {
    let id = old.id.clone();
    let area = joins::reach(&old).union(&joins::reach(&new));
    let before: BTreeMap<String, Shape> = wall::shapes(cx.doc).into_iter().filter(|(k, s)| *k == id || joins::reach(s).intersects(&area)).collect();
    let links = attach::attachments(&before.values().cloned().collect::<Vec<_>>());
    let mut now = before.clone();
    now.insert(id.clone(), new);
    // Its own ends first, then the ends on it, then its own again: at an L each end follows the
    // other, whichever moved off the corner.
    let mut missed = Vec::new();
    for a in links.iter().filter(|a| own && a.wall == id) {
        if !follow(a, &before, &mut now) {
            missed.push(a);
        }
    }
    let mut lost = Vec::new();
    for a in links.iter().filter(|a| a.host == id).chain(missed) {
        if !follow(a, &before, &mut now) {
            lost.push(a);
        }
    }
    for a in lost {
        let (Some(w), Some(h)) = (now.get(&a.wall), now.get(&a.host)) else { continue };
        if attach::meets(w, a.end, h) {
            continue;
        }
        let Some((at, _, _)) = attach::end_of(w, a.end) else { continue };
        let message = format!(
            "the end of wall `{}` at [{}, {}] no longer meets wall `{}` after the edit; extend or move it",
            a.wall,
            coord(at.x),
            coord(at.y),
            a.host
        );
        cx.warn("WALL_DETACHED", message);
    }
    let changes: Vec<WallChange> = now
        .iter()
        .filter(|(k, s)| **k == id || before.get(*k) != Some(*s))
        .map(|(k, s)| WallChange { id: k.clone(), old: before.get(k).cloned(), new: Some(s.clone()) })
        .collect();
    let replace: BTreeMap<String, Option<Shape>> = changes.iter().map(|c| (c.id.clone(), c.new.clone())).collect();
    let shapes = wall::shapes(cx.doc);
    let mut openings = BTreeMap::new();
    for (k, s) in replace.iter().filter_map(|(k, s)| Some((k, s.as_ref()?))) {
        let shift = if *k == id { by } else { Vec2::ZERO };
        for (o, data) in openings_on(cx.doc, &shapes, k) {
            let Some((_, at, _)) = opening::placed(&data, &shapes) else { continue };
            let Some((to, _)) = opening::on_centre(s, at + shift) else { continue };
            if to.dist(at) > 0.0 {
                let mut data = data;
                data["at"] = json!([to.x, to.y]);
                openings.insert(o, Some(data));
            }
        }
    }
    let walls = rebuild::component(cx.doc, &changes);
    let mut made = rebuild_walls(cx, &walls, &replace, &openings, touched)?;
    let moved: Vec<Shape> = changes.into_iter().flat_map(|c| c.old.into_iter().chain(c.new)).collect();
    made.extend(room::follow(cx, &moved)?);
    Ok(made)
}

/// Move the end of `a`'s wall onto its host as `now` has them; false when it cannot follow.
fn follow(a: &Attachment, before: &BTreeMap<String, Shape>, now: &mut BTreeMap<String, Shape>) -> bool {
    let (Some(wall), Some(host)) = (now.get(&a.wall), now.get(&a.host)) else { return false };
    let mut a = a.clone();
    // A host whose path gained or lost points is met on its segment nearest the end.
    if before.get(&a.host).map(|h| h.segments().len()) != Some(host.segments().len()) {
        let Some((at, _, _)) = attach::end_of(wall, a.end) else { return false };
        a.segment = nearest_segment(host, at);
    }
    let Some(to) = attach::reattach(&a, wall, host) else { return false };
    let mut moved = wall.clone();
    let end = match a.end {
        End::Start => moved.path.first_mut(),
        End::End => moved.path.last_mut(),
    };
    if let Some(p) = end {
        *p = to;
    }
    now.insert(a.wall.clone(), moved);
    true
}

fn nearest_segment(s: &Shape, at: Vec2) -> usize {
    let dist = |(p, q): &(Vec2, Vec2)| {
        let d = *q - *p;
        let t = if d.len2() > 0.0 { ((at - *p).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
        at.dist(*p + d * t)
    };
    s.segments().iter().enumerate().min_by(|a, b| dist(a.1).total_cmp(&dist(b.1))).map_or(0, |(k, _)| k)
}

fn remove(d: &mut Drawing, handles: &[Handle]) {
    for h in handles {
        d.remove_entity(*h);
    }
}

/// A coordinate for a message: whole drawing units, or one decimal when it is not whole.
pub(crate) fn coord(v: f64) -> String {
    if (v - v.round()).abs() <= 1e-6 { format!("{}", v.round() + 0.0) } else { format!("{v:.1}") }
}
