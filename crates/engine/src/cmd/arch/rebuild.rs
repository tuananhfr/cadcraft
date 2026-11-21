//! Drawing walls again after one of them changed or went. A join only adds a wall against the
//! walls already there and cannot take one out, so a change takes out every wall it can reach,
//! with the openings in them, draws those walls again in creation order and cuts the openings again.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use cadcraft_doc::{Common, Drawing, Handle};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::Value;

use super::wall::{self, Shape};
use super::{Ctx, Layers, Role, joins, opening, symbol, tag};
use crate::Result;

/// The tag fields the user's door block or window lines show: changing one draws the opening's own.
const SHOWN_BY_KEPT: [&str; 4] = ["type", "width", "hinge", "side"];

/// A wall as it was and as it is to be; `None` where it is not there.
pub(crate) struct WallChange {
    pub id: String,
    pub old: Option<Shape>,
    pub new: Option<Shape>,
}

/// The ids, in creation order, of the changed walls and of every tagged wall a join of one of them
/// looks at, and so on. Fewer would leave a notch at an L corner mitred again on one side only.
pub(crate) fn component(d: &Drawing, changed: &[WallChange]) -> Vec<String> {
    let shapes = wall::shapes(d);
    let reach: Vec<(&Shape, Bounds2)> = shapes.values().map(|s| (s, joins::reach(s))).collect();
    let mut found: BTreeMap<String, u64> = BTreeMap::new();
    let mut frontier = Vec::new();
    for c in changed {
        let seq = c.old.iter().chain(&c.new).map(|s| s.seq).next().unwrap_or(0);
        found.insert(c.id.clone(), seq);
        frontier.extend(c.old.iter().chain(&c.new).map(joins::reach));
    }
    while let Some(area) = frontier.pop() {
        for (s, r) in &reach {
            if !found.contains_key(&s.id) && r.intersects(&area) {
                found.insert(s.id.clone(), s.seq);
                frontier.push(*r);
            }
        }
    }
    let mut order: Vec<(u64, String)> = found.into_iter().map(|(id, seq)| (seq, id)).collect();
    order.sort();
    order.into_iter().map(|(_, id)| id).collect()
}

/// Take out the lines of `walls` and the openings in them, draw the walls again in creation order
/// (as `replace` has them, else as their tags do; `None` leaves a wall and its openings out), then
/// cut the openings again in creation order from their tags. What is redrawn keeps its layer, its
/// other properties and its tag's other fields, such as its region. An opening named in
/// `openings` is cut from the tag given there instead of its own (`None` leaves it out). The
/// user's objects an opening keeps move rigidly with it, or go when it goes or is drawn
/// differently. Returns what was drawn.
pub(crate) fn rebuild(
    cx: &mut Ctx,
    walls: &[String],
    replace: &BTreeMap<String, Option<Shape>>,
    openings: &BTreeMap<String, Option<Value>>,
) -> Result<Vec<Handle>> {
    let given = openings;
    let ids: BTreeSet<&str> = walls.iter().map(String::as_str).collect();
    let shapes = wall::shapes(cx.doc);
    let mut looks: HashMap<String, Common> = HashMap::new();
    let mut gone = Vec::new();
    for f in wall::wall_faces(cx.doc).into_iter().filter(|f| ids.contains(f.wall.as_str())) {
        if let Some(e) = cx.doc.entity(f.handle) {
            looks.entry(f.wall.clone()).or_insert_with(|| e.common.clone());
        }
        gone.push(f.handle);
    }
    let openings = openings_on(cx.doc, &shapes, |w| ids.contains(w));
    gone.extend(openings.values().flat_map(|o| o.drawn.iter().copied()));
    for id in walls {
        for s in shapes.get(id).into_iter().chain(replace.get(id).and_then(Option::as_ref)) {
            cx.swept = cx.swept.union(&joins::reach(s));
        }
    }
    for h in gone {
        cx.doc.remove_entity(h);
    }

    let mut kept: Vec<Shape> = walls
        .iter()
        .filter_map(|id| match replace.get(id) {
            Some(new) => new.clone(),
            None => shapes.get(id).cloned(),
        })
        .collect();
    kept.sort_by(|a, b| a.seq.cmp(&b.seq).then_with(|| a.id.cmp(&b.id)));
    let kept_ids: BTreeSet<String> = kept.iter().map(|s| s.id.clone()).collect();
    let base = cx.layers;
    let mut made = Vec::new();
    for shape in kept {
        let look = looks.get(&shape.id);
        let layers = look.map(|c| base.with(Role::Wall, &c.layer));
        let mut on = cx.on_layers(layers.as_ref().unwrap_or(base));
        // An adopted wall stays where the user drew it.
        made.extend(if look.is_some_and(tag::is_adopted) { joins::join_in_place(&mut on, shape)? } else { joins::join(&mut on, shape)? });
    }
    let mut cuts: Vec<(u64, String, Value, Old, Option<(Vec2, Vec2)>, bool)> = Vec::new();
    for (id, mut old) in openings {
        let data = match given.get(&id) {
            Some(None) => None,
            Some(Some(new)) => Some(new.clone()),
            None => Some(old.data.clone()),
        };
        let Some(mut data) = data.filter(|d| d.get("wall").and_then(Value::as_str).is_some_and(|w| kept_ids.contains(w))) else {
            remove(cx.doc, &old.kept);
            symbol::remove_of_opening(cx.doc, &id);
            continue;
        };
        // The user's block or lines show the opening they were drawn for, not one of another type,
        // size or swing: such an edit draws the opening's own.
        let keeps = !old.kept.is_empty() && SHOWN_BY_KEPT.iter().all(|k| data.get(*k) == old.data.get(*k));
        let kept_at = if keeps { opening::placed(&old.data, &shapes).and_then(|(w, at, _)| opening::place(w, at)) } else { None };
        let redrawn = !keeps && opening::keeps(&old.data);
        if !keeps {
            remove(cx.doc, &std::mem::take(&mut old.kept));
            if let Value::Object(fields) = &mut data {
                fields.remove("keep");
            }
        }
        cuts.push((tag::seq_of(&data), id, data, old, kept_at, redrawn));
    }
    cuts.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, id, data, old, kept_at, redrawn) in cuts {
        let retyped = redrawn || data.get("type") != old.data.get("type");
        made.extend(recut(cx, &id, &data, &old, kept_at, retyped)?);
    }
    let mut seen = HashSet::new();
    made.retain(|h| seen.insert(*h) && cx.doc.entity(*h).is_some());
    for h in &made {
        let Some((kind, data)) = cx.doc.entity(*h).and_then(|e| tag::read_tag(&e.common)) else { continue };
        let id = data.get("id").and_then(Value::as_str).filter(|id| kind == wall::KIND && kept_ids.contains(*id));
        if let Some(look) = id.and_then(|id| looks.get(id)) {
            restyle(cx.doc, *h, look)?;
        }
    }
    Ok(made)
}

/// An opening as it is before it is cut again: its tag; the entities a cut draws for it, in
/// drawing order (the order a cut draws them in), with their looks; the user's objects it keeps.
pub(crate) struct Old {
    pub data: Value,
    pub drawn: Vec<Handle>,
    pub looks: Vec<Common>,
    pub kept: Vec<Handle>,
}

/// The tagged openings, by id, in the walls `on` takes.
pub(crate) fn openings_on(doc: &Drawing, shapes: &BTreeMap<String, Shape>, on: impl Fn(&str) -> bool) -> BTreeMap<String, Old> {
    let mut out: BTreeMap<String, Old> = BTreeMap::new();
    for (h, data) in opening::members(doc, shapes) {
        let wall = data.get("wall").and_then(Value::as_str).is_some_and(&on);
        let (true, Some(id), Some(e)) = (wall, data.get("id").and_then(Value::as_str), doc.entity(h)) else { continue };
        let kept = opening::keeps(&data) && opening::jamb(doc, h, &data, shapes).is_none();
        let old = out.entry(id.to_string()).or_insert_with(|| Old { data: data.clone(), drawn: Vec::new(), looks: Vec::new(), kept: Vec::new() });
        if kept {
            old.kept.push(h);
        } else {
            old.drawn.push(h);
            old.looks.push(e.common.clone());
        }
    }
    out
}

/// Cut opening `id` again from its tag `data`, its jambs, leaf and window lines on the layers and
/// with the looks they had in `old` (only the jambs when `retyped`: a door made a window, or back,
/// is drawn with other lines); the objects it keeps move from `kept_at` with it.
pub(crate) fn recut(cx: &mut Ctx, id: &str, data: &Value, old: &Old, kept_at: Option<(Vec2, Vec2)>, retyped: bool) -> Result<Vec<Handle>> {
    let looks = if retyped { &old.looks[..old.looks.len().min(2)] } else { &old.looks[..] };
    let layers = opening_layers(cx.layers, looks);
    let new = opening::redraw(&mut cx.on_layers(&layers), data, &old.kept, kept_at)?;
    let own: Vec<Handle> = new.iter().copied().filter(|h| !old.kept.contains(h) && tagged_as(cx.doc, *h, opening::KIND, id)).collect();
    for (i, h) in own.into_iter().enumerate() {
        let fallback = if retyped { None } else { looks.last() };
        if let Some(look) = looks.get(i).or(fallback) {
            restyle(cx.doc, h, look)?;
        }
    }
    Ok(new)
}

fn remove(doc: &mut Drawing, handles: &[Handle]) {
    for h in handles {
        doc.remove_entity(*h);
    }
}

/// The batch's layers with an opening's roles on the layers its entities were on: the jambs first,
/// then the door leaf or the window lines.
fn opening_layers(base: &Layers, old: &[Common]) -> Layers {
    let jambs = base.with(Role::Wall, old.first().map_or(base.name(Role::Wall), |c| c.layer.as_str()));
    match old.get(2) {
        Some(c) => jambs.with(Role::Door, &c.layer).with(Role::Window, &c.layer),
        None => jambs,
    }
}

fn tagged_as(d: &Drawing, h: Handle, kind: &str, id: &str) -> bool {
    d.entity(h).and_then(|e| tag::read_tag(&e.common)).is_some_and(|(k, data)| k == kind && data.get("id").and_then(Value::as_str) == Some(id))
}

/// Give `h` the properties of `look`, and the fields of `look`'s tag that its own tag lacks.
fn restyle(doc: &mut Drawing, h: Handle, look: &Common) -> Result<()> {
    let old = tag::read_tag(look).map(|(_, data)| data);
    doc.modify_entity(h, |e| {
        let Some((kind, mut data)) = tag::read_tag(&e.common) else { return };
        if let (Value::Object(fields), Some(Value::Object(before))) = (&mut data, &old) {
            for (k, v) in before {
                fields.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        let mut common = look.clone();
        tag::tag(&mut common, &kind, &data);
        e.common = common;
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cadcraft_doc::{Drawing, EntityKind, RawTag};
    use cadcraft_geom::Bounds2;
    use serde_json::{Map, json};

    use super::super::layers::LayerNames;
    use super::super::standard::Scale;
    use super::super::styles::{self, StyleNames};
    use super::super::{Ctx, Layers, place, tag, wall};
    use super::*;
    use crate::Session;

    /// The plan of `tests/drawing_check.rs::house`.
    fn house() -> Session {
        let mut s = Session::new();
        s.new_drawing(true);
        let ops = json!([
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "wall", "path": [[4000, 0], [4000, 12000]], "thickness": 100},
            {"op": "opening", "type": "door", "at": [2000, 0], "width": 900},
            {"op": "opening", "type": "door", "at": [4000, 9000], "width": 900},
            {"op": "room", "name": "BEDROOM", "pick": [2000, 6000]},
            {"op": "room", "name": "LIVING ROOM", "pick": [6000, 6000]},
        ]);
        s.execute("arch.apply", &json!({"ops": ops})).unwrap();
        s
    }

    fn tag_text(xdata: &[RawTag]) -> String {
        let at = xdata.iter().position(|t| t.code == 1001 && t.value == tag::APP).unwrap_or(xdata.len());
        xdata.iter().skip(at + 1).take_while(|t| t.code != 1001).map(|t| t.value.as_str()).collect()
    }

    /// The wall and opening lines as endpoint pairs to 1e-6, and the tags of every wall and
    /// opening entity, each sorted.
    fn drawn(d: &Drawing) -> (Vec<[i64; 4]>, Vec<String>) {
        let round = |v: f64| (v * 1e6).round() as i64;
        let mut lines = Vec::new();
        let mut tags = Vec::new();
        for e in d.model.iter() {
            let Some((kind, _)) = tag::read_tag(&e.common) else { continue };
            if kind != wall::KIND && kind != opening::KIND {
                continue;
            }
            tags.push(tag_text(&e.common.xdata));
            if let EntityKind::Line(l) = &e.kind {
                let (a, b) = (l.a.xy(), l.b.xy());
                let (a, b) = if (a.x, a.y) <= (b.x, b.y) { (a, b) } else { (b, a) };
                lines.push([round(a.x), round(a.y), round(b.x), round(b.y)]);
            }
        }
        lines.sort();
        tags.sort();
        (lines, tags)
    }

    #[test]
    fn rebuild_of_an_untouched_plan_changes_nothing() {
        let s = house();
        let mut doc = s.doc().unwrap().clone();
        let before = drawn(&doc);
        assert!(before.0.len() > 20, "{before:?}");
        let layers = Layers::new(&LayerNames::default(), None).unwrap();
        let styles = styles::resolve(&mut doc, &StyleNames::default(), None, 100.0).unwrap();
        let scale = Scale::pick(&doc, Some(100));
        let (mut warnings, mut texts) = (Vec::new(), place::TextBoxes::default());
        let mut cx = Ctx {
            doc: &mut doc,
            layers: &layers,
            styles: &styles,
            scale,
            standard: None,
            warnings: &mut warnings,
            texts: &mut texts,
            op: 0,
            id: None,
            facts: Map::new(),
            swept: Bounds2::EMPTY,
            guard: None,
        };
        let walls: Vec<String> = wall::shapes(cx.doc).into_keys().collect();
        assert_eq!(walls.len(), 2);
        rebuild(&mut cx, &walls, &BTreeMap::new(), &BTreeMap::new()).unwrap();
        assert_eq!(drawn(&doc), before);
    }
}
