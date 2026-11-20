//! The ops that change what `arch.apply` drew before, naming it by kind and id. `delete` takes
//! the object out; a wall or an opening also has the walls around it drawn again, so the faces it
//! cut close. `move` and `edit` change a wall and bring the wall ends that met it back onto it.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::{Bounds2, Vec2};
use serde::Deserialize;
use serde_json::{Value, json};

use super::attach::{self, Attachment, End};
use super::ops::{self, Delete, Edit, Kind, Move};
use super::rebuild::{self, WallChange};
use super::tag::read_tag;
use super::wall::Shape;
use super::{Build, Ctx, covers, dims, invalid, joins, opening, point, room, wall};
use crate::Result;

/// An object's entities that lie where its tag puts them, and that tag.
struct Found {
    handles: Vec<Handle>,
    data: Value,
}

/// The object of `kind` with `id`. Fails when nothing carries its tag, or when everything that
/// does was edited by hand away from where the tag puts it.
fn find(d: &Drawing, kind: Kind, id: &str) -> Result<Found> {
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
    if let Some((_, data)) = ours.first() {
        return Ok(Found { data: data.clone(), handles: ours.iter().map(|(h, _)| *h).collect() });
    }
    let kind = kind.name();
    let stale: Vec<_> = d
        .model
        .iter()
        .filter(|e| read_tag(&e.common).is_some_and(|(k, data)| k == kind && data.get("id").and_then(Value::as_str) == Some(id)))
        .collect();
    if stale.is_empty() {
        return Err(invalid(format!("there is no {kind} `{id}` drawn by arch.apply in the drawing")));
    }
    let at = stale.iter().fold(Bounds2::EMPTY, |b, e| b.union(&covers(d, e))).center();
    Err(invalid(format!(
        "{kind} `{id}` was edited by hand and no longer lies where arch.apply drew it; add {{\"op\": \"adopt\", \"at\": [{}, {}]}} before this op",
        coord(at.x),
        coord(at.y)
    )))
}

impl Build for Delete {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let found = find(cx.doc, self.kind, &self.id)?;
        let made = match self.kind {
            Kind::Wall => {
                let old = wall::shapes(cx.doc).remove(&self.id);
                let walls = rebuild::component(cx.doc, &[WallChange { id: self.id.clone(), old, new: None }]);
                rebuild::rebuild(cx, &walls, &BTreeMap::from([(self.id.clone(), None)]))?
            }
            Kind::Opening => {
                let host = found.data.get("wall").and_then(Value::as_str).and_then(|w| wall::shapes(cx.doc).remove(w));
                remove(cx.doc, &found.handles);
                match host {
                    Some(shape) => {
                        let change = WallChange { id: shape.id.clone(), old: Some(shape.clone()), new: Some(shape) };
                        let walls = rebuild::component(cx.doc, &[change]);
                        rebuild::rebuild(cx, &walls, &BTreeMap::new())?
                    }
                    None => Vec::new(),
                }
            }
            Kind::Room | Kind::Dims => {
                remove(cx.doc, &found.handles);
                Vec::new()
            }
        };
        done(cx, self.kind, &self.id);
        Ok(made)
    }
}

impl Build for Move {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let by = point("by", self.by)?;
        let made = match self.kind {
            Kind::Wall => {
                let old = wall_shape(cx.doc, &self.id)?;
                let path = old.path.iter().map(|p| point("path", [p.x + by.x, p.y + by.y])).collect::<Result<Vec<_>>>()?;
                let new = Shape { path, ..old.clone() };
                change_wall(cx, old, new, true)?
            }
            kind => return Err(not_yet("move", kind)),
        };
        done(cx, self.kind, &self.id);
        Ok(made)
    }
}

impl Build for Edit {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let made = match self.kind {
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
                change_wall(cx, old, new, own)?
            }
            kind => return Err(not_yet("edit", kind)),
        };
        done(cx, self.kind, &self.id);
        Ok(made)
    }
}

fn done(cx: &mut Ctx, kind: Kind, id: &str) {
    cx.id = Some(id.to_string());
    cx.facts.insert("kind".into(), json!(kind.name()));
}

fn not_yet(op: &str, kind: Kind) -> crate::EngineError {
    invalid(format!("`{op}` of kind {} is not supported yet", kind.name()))
}

fn wall_shape(d: &Drawing, id: &str) -> Result<Shape> {
    find(d, Kind::Wall, id)?;
    wall::shapes(d).remove(id).ok_or_else(|| invalid(format!("there is no wall `{id}` drawn by arch.apply in the drawing")))
}

/// Put `new` in place of wall `old`, bring the open ends that met it back onto it (and, with
/// `own`, its own ends onto the walls they met), then draw again every wall a join of them reaches.
/// An end that cannot follow keeps its place and raises `WALL_DETACHED`.
fn change_wall(cx: &mut Ctx, old: Shape, new: Shape, own: bool) -> Result<Vec<Handle>> {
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
    let walls = rebuild::component(cx.doc, &changes);
    rebuild::rebuild(cx, &walls, &replace)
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
fn coord(v: f64) -> String {
    if (v - v.round()).abs() <= 1e-6 { format!("{}", v.round() + 0.0) } else { format!("{v:.1}") }
}
