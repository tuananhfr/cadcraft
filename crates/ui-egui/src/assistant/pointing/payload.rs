//! Contract P-C1: what the user pointed at, sent as `agent.run`'s `cadPointing`. pi-core renders it
//! into the turn's context and drops the whole of it when a known field breaks its limits, so every
//! string and number here is kept within them.

use std::collections::HashSet;

use cadcraft_engine::cmd::{LocateQuery, Located, Markup, locate, markup_of, tag_ref};
use cadcraft_engine::doc::{Drawing, Entity, Handle, Space, entity_bounds};
use cadcraft_engine::geom::{Bounds2, Vec2};
use serde_json::{Map, Value, json};

use crate::CadApp;

const MAX_ITEMS: usize = 12;
const MAX_OBJECTS: usize = 20;
/// pi-core refuses any number beyond this.
const MAX_ABS: f64 = 1e12;

/// A point or region the user picked for the AI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointedItem {
    Point(Vec2),
    Region(Vec2, Vec2),
}

/// The P-C1 payload for tab `uid`: its picks, then the clouds among `selection` as markups, then the
/// rest of `selection`. `Value::Null` when no tab has that id.
pub fn payload(app: &CadApp, uid: u64, items: &[PointedItem], selection: Option<&[Handle]>) -> Value {
    let Some(st) = app.session.docs.iter().find(|doc| doc.uid == uid) else { return Value::Null };
    let doc = &st.doc;
    let view = (st.space == Space::Model).then(|| {
        let (width, height) = app.session.viewport_px;
        let frame = st.zoom_frame();
        let half = Vec2::new(frame.height * st.zoom_aspect(width / height.max(1.0)) / 2.0, frame.height / 2.0);
        rect(&Bounds2::new(frame.center - half, frame.center + half))
    });
    let (markups, selected) = selection.map(|handles| selected_parts(doc, handles)).unwrap_or_default();
    let reserved = usize::from(selected.is_some());
    let markups: Vec<Value> = markups.into_iter().take(MAX_ITEMS - reserved).collect();
    let picks = items.iter().filter_map(|item| pick(doc, item)).take(MAX_ITEMS - reserved - markups.len());
    let all: Vec<Value> = picks.chain(markups).chain(selected).collect();
    json!({
        "drawing": {"id": uid.to_string(), "title": capped(&st.title, 255)},
        "units": units(doc),
        "view": view.flatten(),
        "items": all,
    })
}

/// The dim line shown with a message: "Đã chỉ: 1 điểm, 1 vùng, 3 đối tượng", leaving out kinds of 0.
pub fn summary_line(points: usize, regions: usize, markups: usize, objects: usize) -> String {
    let mut parts = Vec::new();
    if points > 0 {
        parts.push(crate::tf!("{n} điểm", n = points));
    }
    if regions > 0 {
        parts.push(crate::tf!("{n} vùng", n = regions));
    }
    if markups > 0 {
        parts.push(crate::tf!("{n} đám mây", n = markups));
    }
    if objects > 0 {
        parts.push(crate::tf!("{n} đối tượng", n = objects));
    }
    crate::tf!("Đã chỉ: {parts}", parts = parts.join(", "))
}

fn pick(doc: &Drawing, item: &PointedItem) -> Option<Value> {
    match *item {
        PointedItem::Point(p) => {
            let at = point(p)?;
            Some(json!({"kind": "point", "at": at, "near": near(&locate(doc, &LocateQuery::Point(p)))}))
        }
        PointedItem::Region(a, b) => {
            let window = Bounds2::new(a, b);
            let found = locate(doc, &LocateQuery::Window(window.min, window.max));
            Some(json!({"kind": "region", "window": rect(&window)?, "objects": found.objects.unwrap_or(0), "near": near(&found)}))
        }
    }
}

/// The selected clouds as markup items, and the other selected objects as one selection item.
fn selected_parts(doc: &Drawing, handles: &[Handle]) -> (Vec<Value>, Option<Value>) {
    let wanted: HashSet<Handle> = handles.iter().copied().collect();
    let mut markups = Vec::new();
    let mut count = 0;
    let mut bbox = Bounds2::EMPTY;
    let mut objects = Vec::new();
    // Drawing order, so which 20 are listed does not depend on how the user picked them.
    let stores = std::iter::once(&doc.model).chain(doc.layouts.iter().map(|layout| &layout.entities));
    for e in stores.flat_map(|store| store.iter()).filter(|e| wanted.contains(&e.handle)) {
        if let Some(cloud) = markup_of(doc, e.handle) {
            markups.extend(markup(doc, &cloud));
            continue;
        }
        count += 1;
        let bounds = entity_bounds(doc, e, 0);
        if rect(&bounds).is_some() {
            bbox = bbox.union(&bounds);
        }
        if objects.len() < MAX_OBJECTS {
            objects.extend(object(e, &bounds));
        }
    }
    let selection = rect(&bbox).filter(|_| count > 0).map(|bbox| json!({"kind": "selection", "count": count, "bbox": bbox, "objects": objects}));
    (markups, selection)
}

fn markup(doc: &Drawing, cloud: &Markup) -> Option<Value> {
    let window = Bounds2::new(cloud.bbox.0, cloud.bbox.1);
    let found = locate(doc, &LocateQuery::Window(window.min, window.max));
    Some(json!({
        "kind": "markup",
        "handle": cloud.handle.hex(),
        "window": rect(&window)?,
        "note": capped(&cloud.note, 300),
        "near": near(&found),
    }))
}

fn object(e: &Entity, bounds: &Bounds2) -> Option<Value> {
    let mut o = Map::new();
    o.insert("handle".into(), json!(e.handle.hex()));
    o.insert("type".into(), json!(token(e.kind.type_name(), 32)?));
    o.insert("layer".into(), json!(capped(&e.common.layer, 64)));
    o.insert("bbox".into(), rect(bounds)?);
    if let Some(tag) = tag_ref(e)
        && let (Some(kind), Some(id)) = (token(&tag.kind, 32), token(&tag.id, 100))
    {
        let mut t = json!({"kind": kind, "id": id});
        if let Some(name) = tag.name.filter(|name| !name.is_empty()) {
            t["name"] = json!(capped(&name, 80));
        }
        o.insert("tag".into(), t);
    }
    Some(Value::Object(o))
}

fn near(found: &Located) -> Value {
    let rooms: Vec<Value> = found
        .rooms
        .iter()
        .filter_map(|room| {
            let mut r = json!({"area": num(room.area, 2)?});
            // A detected room has no id; pi-core then names it by its name, so it needs one.
            if !room.id.is_empty() {
                r["id"] = json!(token(&room.id, 32)?);
            } else if room.name.is_empty() {
                return None;
            }
            if !room.name.is_empty() {
                r["name"] = json!(capped(&room.name, 80));
            }
            Some(r)
        })
        .collect();
    let walls: Vec<Value> =
        found.walls.iter().filter_map(|wall| Some(json!({"id": token(&wall.id, 32)?, "distance": num(wall.distance, 3)?}))).collect();
    let grids: Vec<Value> = found
        .grids
        .iter()
        .filter_map(|grid| Some(json!({"label": token(&grid.label, 16)?, "axis": grid.axis, "at": num(grid.at, 3)?, "offset": num(grid.offset, 3)?})))
        .collect();
    json!({"rooms": rooms, "walls": walls, "grids": grids})
}

/// INSUNITS by name; a unitless drawing counts as millimetres, as `arch.apply` draws it.
fn units(doc: &Drawing) -> &'static str {
    match doc.header.i64("INSUNITS", 0) {
        0 | 4 => "mm",
        1 => "in",
        2 => "ft",
        5 => "cm",
        6 => "m",
        7 => "km",
        10 => "yd",
        14 => "dm",
        _ => "unknown",
    }
}

/// `v` to `decimals` places; whole numbers as integers, as the design writes them.
fn num(v: f64, decimals: i32) -> Option<Value> {
    if !v.is_finite() || v.abs() > MAX_ABS {
        return None;
    }
    let scale = 10f64.powi(decimals);
    let r = (v * scale).round() / scale;
    Some(if r.fract() == 0.0 { json!(r as i64) } else { json!(r) })
}

fn point(p: Vec2) -> Option<Value> {
    Some(json!([num(p.x, 3)?, num(p.y, 3)?]))
}

fn rect(b: &Bounds2) -> Option<Value> {
    if b.is_empty() {
        return None;
    }
    Some(json!([point(b.min)?, point(b.max)?]))
}

/// `text` cut to `max` UTF-16 units, the length pi-core measures.
fn capped(text: &str, max: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= max
        })
        .collect()
}

/// An id pi-core shows bare. It is never cut, since a cut id names something else: one that does
/// not fit is left out.
fn token(text: &str, max: usize) -> Option<String> {
    let one_line = !text.chars().any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}');
    (!text.is_empty() && one_line && text.encode_utf16().count() <= max).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use cadcraft_engine::doc::{EntityKind, Handle, entity_bounds};
    use cadcraft_engine::geom::Vec2;
    use cadcraft_engine::{Session, View};
    use serde_json::{Value, json};

    use super::*;
    use crate::{CadApp, Services};

    fn metric() -> CadApp {
        let mut app = CadApp::new(Session::empty(), Services::default());
        app.session.new_drawing(true);
        app
    }

    fn uid(app: &CadApp) -> u64 {
        app.session.state().unwrap().uid
    }

    fn handle(r: &Value) -> Handle {
        r["handle"].as_str().and_then(Handle::parse_hex).unwrap_or_else(|| panic!("no handle in {r}"))
    }

    fn line(app: &mut CadApp, x: f64) -> Handle {
        let drawn = app.session.execute("line", &json!({"points": [[x, 0.0], [x, 100.0]]})).unwrap();
        drawn["handles"][0].as_str().and_then(Handle::parse_hex).unwrap_or_else(|| panic!("no handle in {drawn}"))
    }

    fn cloud(app: &mut CadApp, p1: [f64; 2], p2: [f64; 2]) -> Handle {
        handle(&app.session.execute("revcloud", &json!({"p1": p1, "p2": p2, "arcLength": 200})).unwrap())
    }

    /// Every number as an `f64`, so `8450` and `8450.0` compare equal.
    fn canon(v: &Value) -> Value {
        match v {
            Value::Number(n) => json!(n.as_f64()),
            Value::Array(a) => Value::Array(a.iter().map(canon).collect()),
            Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), canon(v))).collect()),
            other => other.clone(),
        }
    }

    fn located(app: &mut CadApp, window: Value) -> Value {
        let mut near = app.session.execute("drawing.locate", &json!({"window": window})).unwrap();
        near.as_object_mut().unwrap().remove("objects");
        canon(&near)
    }

    /// Design §3.3's drawing: grid `1,2` × `A,B` at x 0/8000 and y 0/3240, wall `w12` whose right
    /// face is axis 2, room `r3` "Phòng ngủ 2" of 12.4 m² (its labels out of the cloud's reach), and
    /// a cloud with the note written in it.
    fn contract_drawing() -> (CadApp, Handle) {
        let mut app = metric();
        app.session
            .execute(
                "arch.apply",
                &json!({"ops": [
                    {"op": "grid", "xs": [0, 8000], "ys": [0, 3240]},
                    {"op": "wall", "id": "w12", "path": [[7890, 0], [7890, 4200]], "thickness": 220},
                    {"op": "room", "id": "r3", "name": "Phòng ngủ 2", "boundary": [[8000, 1200], [11100, 1200], [11100, 5200], [8000, 5200]]}
                ]}),
            )
            .unwrap();
        let markup = cloud(&mut app, [9000.0, 1000.0], [10200.0, 2100.0]);
        app.session.execute("text", &json!({"at": [9100, 1500], "text": "dời cửa sang phải 500", "height": 100})).unwrap();
        app.session.viewport_px = (1200.0, 850.0);
        let st = app.session.state_mut().unwrap();
        st.uid = 7;
        st.title = "Mặt bằng T1.dwg".into();
        assert!(st.set_view(View { center: Vec2::new(12000.0, 6500.0), height: 17000.0 }));
        (app, markup)
    }

    fn wall_lines(app: &CadApp) -> Vec<Handle> {
        let doc = &app.session.state().unwrap().doc;
        doc.model
            .iter()
            .filter(|e| matches!(e.kind, EntityKind::Line(_)))
            .filter(|e| cadcraft_engine::cmd::tag_ref(e).is_some_and(|tag| tag.id == "w12"))
            .map(|e| e.handle)
            .collect()
    }

    #[test]
    fn payload_matches_the_contract_example() {
        let (mut app, markup) = contract_drawing();
        let walls = wall_lines(&app);
        assert!(!walls.is_empty());
        let selection: Vec<Handle> = std::iter::once(markup).chain(walls.iter().copied()).collect();
        let items = [PointedItem::Point(Vec2::new(8450.0, 3120.0)), PointedItem::Region(Vec2::new(12000.0, 4200.0), Vec2::new(6000.0, 0.0))];
        let p = payload(&app, 7, &items, Some(&selection));

        assert_eq!(p["drawing"], json!({"id": "7", "title": "Mặt bằng T1.dwg"}));
        assert_eq!(p["units"], json!("mm"));
        assert_eq!(p["view"], json!([[0, -2000], [24000, 15000]]));
        let got = p["items"].as_array().unwrap();
        assert_eq!(got.len(), 4, "{p}");

        assert_eq!(
            got[0],
            json!({"kind": "point", "at": [8450, 3120],
                   "near": {"rooms": [{"id": "r3", "name": "Phòng ngủ 2", "area": 12.4}],
                            "walls": [{"id": "w12", "distance": 450}],
                            "grids": [{"label": "2", "axis": "x", "at": 8000, "offset": 450},
                                      {"label": "B", "axis": "y", "at": 3240, "offset": -120}]}})
        );

        let window = json!([[6000, 0], [12000, 4200]]);
        let doc = app.session.state().unwrap().doc.clone();
        let inside = cadcraft_engine::geom::Bounds2::new(Vec2::new(6000.0, 0.0), Vec2::new(12000.0, 4200.0));
        let objects = doc.model.iter().filter(|e| entity_bounds(&doc, e, 0).intersects(&inside)).count();
        assert_eq!(got[1]["kind"], "region");
        assert_eq!(got[1]["window"], window);
        assert_eq!(got[1]["objects"], json!(objects));
        assert_eq!(got[1]["near"]["walls"], json!([{"id": "w12", "distance": 0}]));
        assert_eq!(canon(&got[1]["near"]), located(&mut app, window));

        let cloud = cadcraft_engine::cmd::markup_of(&doc, markup).unwrap();
        let r = |v: f64| (v * 1000.0).round() / 1000.0;
        let cloud_window = json!([[r(cloud.bbox.0.x), r(cloud.bbox.0.y)], [r(cloud.bbox.1.x), r(cloud.bbox.1.y)]]);
        assert_eq!(got[2]["kind"], "markup");
        assert_eq!(got[2]["handle"], json!(markup.hex()));
        assert_eq!(canon(&got[2]["window"]), canon(&cloud_window));
        assert_eq!(got[2]["note"], "dời cửa sang phải 500");
        assert_eq!(canon(&got[2]["near"]), located(&mut app, cloud_window));

        let selected = &got[3];
        assert_eq!(selected["kind"], "selection");
        assert_eq!(selected["count"], json!(walls.len()));
        assert_eq!(selected["bbox"], json!([[7780, 0], [8000, 4200]]));
        let listed = selected["objects"].as_array().unwrap();
        assert_eq!(listed.len(), walls.len());
        for (object, h) in listed.iter().zip(&walls) {
            assert_eq!(object["handle"], json!(h.hex()));
            assert_eq!(object["type"], "Line");
            assert_eq!(object["layer"], "A-WALL");
            assert_eq!(object["tag"], json!({"kind": "wall", "id": "w12"}));
            let b = entity_bounds(&doc, doc.entity(*h).unwrap(), 0);
            assert_eq!(canon(&object["bbox"]), canon(&json!([[r(b.min.x), r(b.min.y)], [r(b.max.x), r(b.max.y)]])));
        }
        assert!(listed.iter().any(|o| o["bbox"] == json!([[8000, 0], [8000, 4200]])), "the face on axis 2: {selected}");
    }

    #[test]
    fn nothing_pointed_has_empty_items() {
        let app = metric();
        let p = payload(&app, uid(&app), &[], None);
        assert_eq!(p["items"], json!([]));
        assert_eq!(p["drawing"]["id"], json!(uid(&app).to_string()));
        assert_eq!(p["units"], json!("mm"));
        assert!(p["view"].is_array(), "{p}");
        assert_eq!(payload(&app, uid(&app), &[], Some(&[]))["items"], json!([]), "an empty selection is no item");
    }

    #[test]
    fn a_selected_cloud_is_a_markup_not_an_object() {
        let mut app = metric();
        let markup = cloud(&mut app, [0.0, 0.0], [1000.0, 1000.0]);
        let plain = line(&mut app, 5000.0);
        let p = payload(&app, uid(&app), &[], Some(&[markup, plain]));
        let items = p["items"].as_array().unwrap();
        assert_eq!(items.len(), 2, "{p}");
        assert_eq!(items[0]["kind"], "markup");
        assert_eq!(items[0]["handle"], json!(markup.hex()));
        assert_eq!(items[0]["note"], "");
        assert_eq!(items[1]["kind"], "selection");
        assert_eq!(items[1]["count"], 1);
        assert_eq!(items[1]["objects"].as_array().unwrap().iter().map(|o| o["handle"].clone()).collect::<Vec<_>>(), [json!(plain.hex())]);
        let only_cloud = payload(&app, uid(&app), &[], Some(&[markup]));
        assert_eq!(only_cloud["items"].as_array().unwrap().len(), 1, "no selection item without other objects: {only_cloud}");
    }

    #[test]
    fn objects_are_capped_at_20_with_the_true_count() {
        let mut app = metric();
        let lines: Vec<Handle> = (0..25).map(|i| line(&mut app, f64::from(i) * 10.0)).collect();
        let reversed: Vec<Handle> = lines.iter().rev().copied().collect();
        let p = payload(&app, uid(&app), &[], Some(&reversed));
        let selection = &p["items"][0];
        assert_eq!(selection["count"], 25);
        let listed: Vec<Value> = selection["objects"].as_array().unwrap().iter().map(|o| o["handle"].clone()).collect();
        let first: Vec<Value> = lines[..20].iter().map(|h| json!(h.hex())).collect();
        assert_eq!(listed, first, "the first 20 in drawing order");
        assert_eq!(selection["bbox"], json!([[0, 0], [240, 100]]), "the box of all 25");
    }

    #[test]
    fn a_layout_view_is_null() {
        let mut app = metric();
        assert!(payload(&app, uid(&app), &[], None)["view"].is_array());
        app.session.execute("layout.set", &json!({"name": "Layout1"})).unwrap();
        let p = payload(&app, uid(&app), &[], None);
        assert!(p["view"].is_null(), "{p}");
    }

    #[test]
    fn a_detected_room_is_sent_by_name() {
        let found = Located {
            rooms: vec![cadcraft_engine::cmd::NearRoom { id: String::new(), name: "P. NGỦ 1".into(), area: 12.0 }],
            walls: Vec::new(),
            grids: Vec::new(),
            objects: None,
        };
        assert_eq!(canon(&near(&found)["rooms"]), json!([{"name": "P. NGỦ 1", "area": 12.0}]));
    }

    #[test]
    fn summary_line_leaves_out_zeros() {
        assert_eq!(summary_line(1, 1, 0, 3), "Đã chỉ: 1 điểm, 1 vùng, 3 đối tượng");
        assert_eq!(summary_line(0, 0, 2, 0), "Đã chỉ: 2 đám mây");
    }
}
