//! The ops that change what `arch.apply` drew before, naming it by kind and id. `delete` takes
//! the object out; a wall or an opening also has the walls around it drawn again, so the faces it
//! cut close.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::Bounds2;
use serde_json::{Value, json};

use super::ops::{Delete, Kind};
use super::rebuild::{self, WallChange};
use super::tag::read_tag;
use super::{Build, Ctx, covers, dims, invalid, opening, room, wall};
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
        cx.id = Some(self.id.clone());
        cx.facts.insert("kind".into(), json!(self.kind.name()));
        Ok(made)
    }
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
