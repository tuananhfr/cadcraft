//! The room names `adopt` takes: a name the user wrote inside a closed loop of walls is tagged in
//! place as a room with the loop as its boundary, and the area text in that loop as its second text.

use std::collections::HashSet;

use cadcraft_doc::{Drawing, EntityKind, Handle, entity_bounds};
use cadcraft_geom::Bounds2;
use serde_json::{Value, json};

use super::super::detect::{self, Found, Room};
use super::super::tag::{self, ADOPTED, read_tag};
use super::super::{Ctx, room};
use super::{Candidate, Spot, by_place, hexes};
use crate::Result;

/// A room's tag counts only on TEXT entities (`room::members`).
const NOT_TEXT: &str = "a room name that is not a TEXT";

/// The named rooms the AI did not draw, and those of a room edited by hand.
pub(super) fn candidates(d: &Drawing, walls: &[Found], layers: &[String]) -> Vec<Candidate> {
    detect::rooms(d, walls, layers, None)
        .into_iter()
        .filter_map(|r| {
            let e = d.model.get(*r.handles.first()?)?;
            if r.id.is_some() || !users(d, e.handle) {
                return None;
            }
            let name = entity_bounds(d, e, 0).union(&Bounds2::new(r.at, r.at));
            let area = r.boundary.as_ref().map_or(name, |b| Bounds2::from_points(b.iter().copied()));
            if text_height(d, e.handle).is_none() {
                return Some(Candidate::Skip { handles: vec![e.handle], why: NOT_TEXT, area, near: Spot::Box(name) });
            }
            Some(Candidate::Room { room: r, name, area })
        })
        .collect()
}

/// A text the AI did not draw, or one of a room edited by hand.
fn users(d: &Drawing, h: Handle) -> bool {
    d.model.get(h).is_some_and(|e| read_tag(&e.common).is_none_or(|(kind, _)| kind == room::KIND))
}

/// Tag each of `rooms` on its name text, and on its area text when that is the user's TEXT and no
/// other room took it. Returns the adopted items and the texts tagged.
pub(super) fn adopt(cx: &mut Ctx, mut rooms: Vec<Room>) -> Result<(Vec<Value>, Vec<Handle>)> {
    rooms.sort_by(|p, q| by_place(p.at, q.at));
    let mut taken = tag::ids(cx.doc, room::KIND);
    let mut claimed: HashSet<Handle> = HashSet::new();
    let (mut adopted, mut made) = (Vec::new(), Vec::new());
    for r in rooms {
        let (Some(boundary), Some(&name)) = (&r.boundary, r.handles.first()) else { continue };
        let Some(height) = text_height(cx.doc, name) else { continue };
        if !claimed.insert(name) {
            continue;
        }
        let mut texts = vec![name];
        if let Some(&area) = r.handles.get(1)
            && text_height(cx.doc, area).is_some()
            && users(cx.doc, area)
            && claimed.insert(area)
        {
            texts.push(area);
        }
        let id = tag::new_id(None, "r", &taken, room::KIND)?;
        taken.insert(id.clone());
        let data = json!({
            "id": id,
            "name": r.name,
            "area": r.area,
            "boundary": boundary.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "source": "boundary",
            "text_height": height,
            ADOPTED: true,
        });
        for h in &texts {
            cx.doc.modify_entity(*h, |e| tag::tag(&mut e.common, room::KIND, &data))?;
        }
        adopted.push(json!({"kind": room::KIND, "id": id, "from": hexes(&texts)}));
        made.extend(texts);
    }
    Ok((adopted, made))
}

/// The height of the TEXT `h`; `None` for anything else.
fn text_height(d: &Drawing, h: Handle) -> Option<f64> {
    match &d.model.get(h)?.kind {
        EntityKind::Text(t) => Some(t.height),
        _ => None,
    }
}
