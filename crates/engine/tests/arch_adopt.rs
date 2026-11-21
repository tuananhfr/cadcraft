//! `arch.apply` `adopt`: a wall the user drew is redrawn in place as an AI wall, so it joins, cuts
//! and checks like one.

mod common;

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::color::Color;
use cadcraft_engine::doc::geom::{PolyVertex, Vec2, Vec3};
use cadcraft_engine::doc::{Arc as ArcKind, Block, Common, Entity, EntityKind, Handle, Insert, Line, Lineweight, LwPolyline, Space};
use cadcraft_engine::remote::{with_confirmed, with_remote_input};
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn put_with(s: &mut Session, common: Common, k: EntityKind) -> Handle {
    s.doc_mut().unwrap().add(&Space::Model, common, k).unwrap()
}

fn put(s: &mut Session, layer: &str, k: EntityKind) -> Handle {
    put_with(s, Common { layer: layer.into(), ..Common::default() }, k)
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(x0, y0, 0.0), b: Vec3::new(x1, y1, 0.0) })
}

fn outline(pts: &[[f64; 2]]) -> EntityKind {
    let vertices = pts.iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false })
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> EntityKind {
    outline(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// The two MR.TRUNG wall outlines, 110 thick with an 800 doorway between them, on `LPC Tuong` in
/// colour 3 and lineweight 0.30 mm; nothing tagged.
fn user_wall() -> (Session, [Handle; 2]) {
    let mut s = metric();
    s.doc_mut().unwrap().ensure_layer("LPC Tuong");
    let look = || Common { layer: "LPC Tuong".into(), color: Color::Index(3), lineweight: Lineweight::Mm100(30), ..Common::default() };
    let h1 = put_with(&mut s, look(), rect(435882.0, 27375.0, 440742.0, 27485.0));
    let h2 = put_with(&mut s, look(), rect(441542.0, 27375.0, 444742.0, 27485.0));
    (s, [h1, h2])
}

fn adopt_at(x: f64, y: f64) -> Value {
    json!({"op": "adopt", "at": [x, y]})
}

/// A block `name` holding one quarter door swing of radius 800 hinged at its base point.
fn door_block(s: &mut Session, name: &str) {
    let d = s.doc_mut().unwrap();
    d.ensure_layer("A-DOOR");
    let mut b = Block::new(name);
    let handle = d.new_handle();
    let swing = EntityKind::Arc(ArcKind { center: Vec3::new(0.0, 0.0, 0.0), radius: 800.0, start: 0.0, end: FRAC_PI_2 });
    b.entities.push(Entity { handle, common: Common { layer: "A-DOOR".into(), ..Common::default() }, kind: swing });
    d.blocks.insert(name.into(), Arc::new(b));
}

fn insert_at(block: &str, x: f64, y: f64) -> EntityKind {
    EntityKind::Insert(Insert {
        block: block.into(),
        insert: Vec3::new(x, y, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    })
}

fn members(s: &Session, kind: &str, id: &str) -> Vec<Handle> {
    tagged(s, kind).into_iter().filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id)).collect()
}

/// The lines of wall `id` lying along y = `y`, as [x_min, x_max], sorted.
fn face_at_y(s: &Session, id: &str, y: f64) -> Vec<[f64; 2]> {
    let d = s.doc().unwrap();
    let mut out: Vec<[f64; 2]> = members(s, "wall", id)
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Line(l) if (l.a.y - y).abs() <= TOL && (l.b.y - y).abs() <= TOL => Some([l.a.x.min(l.b.x), l.a.x.max(l.b.x)]),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    out
}

fn assert_runs(got: &[[f64; 2]], want: &[[f64; 2]]) {
    let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g[0] - w[0]).abs() <= TOL && (g[1] - w[1]).abs() <= TOL);
    assert!(same, "lines {got:?}, want {want:?}");
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < TOL)
}

/// The tags of the openings, one per id.
fn openings(s: &Session) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for t in tagged(s, "opening").into_iter().filter_map(|h| tag_of(s, h)) {
        if !out.iter().any(|o| o["id"] == t["id"]) {
            out.push(t);
        }
    }
    out
}

fn findings(s: &mut Session) -> Vec<Value> {
    s.execute("drawing.check", &json!({})).unwrap()["findings"].as_array().unwrap().clone()
}

#[test]
fn adopt_a_user_wall_and_cut_a_door() {
    let (mut s, [h1, h2]) = user_wall();
    let r = apply(&mut s, json!([adopt_at(438000.0, 27430.0), {"op": "opening", "type": "door", "wall": "w1", "at": [437000, 27430], "width": 900}]));
    assert_eq!(r["ops"][0]["adopted"], json!([{"kind": "wall", "id": "w1", "from": [h1.hex(), h2.hex()]}]), "{r}");
    let d = s.doc().unwrap();
    assert!(d.entity(h1).is_none() && d.entity(h2).is_none(), "the outlines are gone");
    let lines = members(&s, "wall", "w1");
    assert!(!lines.is_empty());
    for h in lines {
        let c = &d.entity(h).unwrap().common;
        assert_eq!((c.layer.as_str(), c.color, c.lineweight), ("LPC Tuong", Color::Index(3), Lineweight::Mm100(30)), "{h:?}");
    }
    assert_runs(&face_at_y(&s, "w1", 27375.0), &[[435882.0, 436550.0], [437450.0, 440742.0], [441542.0, 444742.0]]);
    let gap = openings(&s).into_iter().find(|o| o["type"] == "gap").unwrap_or_else(|| panic!("no gap opening in {r}"));
    assert!(near(&gap["at"][0], 441142.0) && near(&gap["at"][1], 27430.0), "{gap}");
    assert!(near(&gap["width"], 800.0), "{gap}");
    assert_eq!(gap["wall"], "w1");
}

#[test]
fn adopt_keeps_a_door_block_as_its_opening() {
    let (mut s, _) = user_wall();
    door_block(&mut s, "DOOR");
    let door = put(&mut s, "A-DOOR", insert_at("DOOR", 440742.0, 27485.0));
    apply(&mut s, json!([adopt_at(438000.0, 27430.0)]));
    let tag = tag_of(&s, door).expect("the door block is tagged");
    assert_eq!((tag["kind"].as_str(), tag["type"].as_str(), tag["wall"].as_str()), (Some("opening"), Some("door"), Some("w1")), "{tag}");
    let EntityKind::Insert(ins) = &s.doc().unwrap().entity(door).unwrap().kind else { panic!("not an insert") };
    assert_eq!(ins.insert, Vec3::new(440742.0, 27485.0, 0.0));
    let doors: Vec<Value> = openings(&s).into_iter().filter(|o| o["type"] == "door").collect();
    assert_eq!(doors.len(), 1, "{doors:?}");
}

#[test]
fn adopt_nothing_fails() {
    let (mut s, _) = user_wall();
    let n = s.doc().unwrap().model.len();
    let e = s.execute("arch.apply", &json!({"ops": [adopt_at(0.0, 0.0)]})).unwrap_err().to_string();
    assert!(e.contains("nothing to adopt at [0, 0]: no wall, axis or room name was recognised within 1000"), "{e}");
    assert_eq!(s.doc().unwrap().model.len(), n);
}

#[test]
fn adopt_skips_masses_with_reason() {
    let mut s = metric();
    let u = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [700.0, 1000.0], [700.0, 300.0], [300.0, 300.0], [300.0, 1000.0], [0.0, 1000.0]];
    let h = put(&mut s, "LPC Tuong", outline(&u));
    let r = apply(&mut s, json!([{"op": "adopt", "window": [[-100, -100], [1100, 1100]]}]));
    assert_eq!(r["ops"][0]["skipped"], json!([{"handles": [h.hex()], "why": "not a straight wall outline"}]), "{r}");
    assert_eq!(r["ops"][0]["adopted"], json!([]), "{r}");
    assert!(s.doc().unwrap().entity(h).is_some());
}

#[test]
fn adopted_walls_join_each_other() {
    // The vertical outline overlaps the corner, or stops at the horizontal one.
    for from in [0.0, 220.0] {
        let mut s = metric();
        put(&mut s, "A-WALL", rect(0.0, 0.0, 4000.0, 220.0));
        put(&mut s, "A-WALL", rect(0.0, from, 220.0, 3000.0));
        let r = apply(&mut s, json!([{"op": "adopt", "window": [[-500, -500], [4500, 3500]]}]));
        assert_eq!(r["ops"][0]["adopted"].as_array().map(Vec::len), Some(2), "{r}");
        let at_corner: Vec<Value> = findings(&mut s)
            .into_iter()
            .filter(|f| ["WALL_OVERLAP", "WALL_GAP", "WALL_END_FREE"].contains(&f["code"].as_str().unwrap_or_default()))
            .filter(|f| f["at"][0].as_f64().unwrap() < 1000.0 && f["at"][1].as_f64().unwrap() < 1000.0)
            .collect();
        assert!(at_corner.is_empty(), "from {from}: {at_corner:?}");
    }
}

#[test]
fn a_new_wall_joins_an_adopted_wall_in_a_t() {
    let (mut s, _) = user_wall();
    apply(&mut s, json!([adopt_at(438000.0, 27430.0)]));
    apply(&mut s, json!([{"op": "wall", "path": [[438000, 30000], [438000, 27430]], "thickness": 110}]));
    assert_runs(&face_at_y(&s, "w1", 27485.0), &[[435882.0, 437945.0], [438055.0, 440742.0], [441542.0, 444742.0]]);
}

#[test]
fn adopt_is_one_undo_step() {
    let (mut s, [h1, h2]) = user_wall();
    apply(&mut s, json!([adopt_at(438000.0, 27430.0)]));
    s.execute("undo", &json!({})).unwrap();
    let d = s.doc().unwrap();
    for h in [h1, h2] {
        assert!(matches!(d.entity(h).map(|e| &e.kind), Some(EntityKind::LwPolyline(_))), "{h:?} is back");
    }
    assert!(tagged(&s, "wall").is_empty());
}

#[test]
fn adopt_is_not_an_erase() {
    let (mut s, [h1, _]) = user_wall();
    s.ai_group_touch("s").unwrap();
    with_remote_input(|| s.execute("arch.apply", &json!({"ops": [adopt_at(438000.0, 27430.0)]}))).unwrap();
    assert!(s.doc().unwrap().entity(h1).is_none());
}

#[test]
fn a_wall_junction_is_not_an_opening() {
    // 24093's pattern: walls as lines, the outer wall's inner face broken where a partition meets it.
    let mut s = metric();
    for [x0, y0, x1, y1] in [
        [0.0, 0.0, 6000.0, 0.0],
        [0.0, 220.0, 2890.0, 220.0],
        [3110.0, 220.0, 6000.0, 220.0],
        [0.0, 0.0, 0.0, 220.0],
        [6000.0, 0.0, 6000.0, 220.0],
        [2890.0, 220.0, 2890.0, 3000.0],
        [3110.0, 220.0, 3110.0, 3000.0],
        [2890.0, 3000.0, 3110.0, 3000.0],
    ] {
        put(&mut s, "LPC Tuong", line(x0, y0, x1, y1));
    }
    let r = apply(&mut s, json!([{"op": "adopt", "window": [[-500, -500], [6500, 3500]]}]));
    assert_eq!(r["ops"][0]["adopted"].as_array().map(Vec::len), Some(2), "{r}");
    assert!(openings(&s).is_empty(), "{:?}", openings(&s));
    assert_runs(&face_at_y(&s, "w1", 0.0), &[[0.0, 6000.0]]);
    assert_runs(&face_at_y(&s, "w1", 220.0), &[[0.0, 2890.0], [3110.0, 6000.0]]);
    let d = s.doc().unwrap();
    let left: Vec<Handle> = d.model.iter().filter(|e| tag_of(&s, e.handle).is_none()).map(|e| e.handle).collect();
    assert!(left.is_empty(), "every line was redrawn: {left:?}");
}

#[test]
fn adopt_takes_back_a_hand_edited_ai_wall_whole() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [6000, 0]], "thickness": 200}]));
    let top = members(&s, "wall", "w1")
        .into_iter()
        .find(|h| matches!(&s.doc().unwrap().entity(*h).unwrap().kind, EntityKind::Line(l) if (l.a.y - 100.0).abs() <= TOL && (l.b.y - 100.0).abs() <= TOL))
        .expect("w1 has a face at y = 100");
    // A stretch by hand: the wall is the user's again, half of it still where its tag puts it.
    s.execute("move", &json!({"handles": [top.hex()], "delta": [0, 20]})).unwrap();
    let r = apply(&mut s, json!([adopt_at(3000.0, 10.0)]));
    let adopted = r["ops"][0]["adopted"].as_array().unwrap();
    assert_eq!(adopted.len(), 1, "{r}");
    let id = adopted[0]["id"].as_str().unwrap();
    let walls: Vec<Value> = tagged(&s, "wall").into_iter().filter_map(|h| tag_of(&s, h)).collect();
    assert!(walls.iter().all(|t| t["id"] == id), "one wall is left: {walls:?}");
    let wall = &walls[0];
    assert!(near(&wall["thickness"], 220.0), "{wall}");
    assert!(near(&wall["path"][0][1], 10.0) && near(&wall["path"][1][1], 10.0), "{wall}");
    assert_runs(&face_at_y(&s, id, 120.0), &[[0.0, 6000.0]]);
    assert_runs(&face_at_y(&s, id, -100.0), &[[0.0, 6000.0]]);
    assert!(findings(&mut s).iter().all(|f| f["code"] != "ARCH_STALE"), "nothing is stale");
}

#[test]
fn moving_an_adopted_wall_keeps_the_users_door_block() {
    let (mut s, _) = user_wall();
    door_block(&mut s, "DOOR");
    let door = put(&mut s, "A-DOOR", insert_at("DOOR", 440742.0, 27485.0));
    apply(&mut s, json!([adopt_at(438000.0, 27430.0)]));
    let id = tag_of(&s, door).expect("the door block is tagged")["id"].as_str().unwrap().to_string();
    apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w1", "by": [0, 500]}]));
    let d = s.doc().unwrap();
    let EntityKind::Insert(ins) = &d.entity(door).expect("the same block is there").kind else { panic!("not an insert") };
    assert!((ins.insert.x - 440742.0).abs() <= TOL && (ins.insert.y - 27985.0).abs() <= TOL, "{:?}", ins.insert);
    let tag = tag_of(&s, door).expect("the block is still the opening");
    assert_eq!((tag["id"].as_str(), tag["wall"].as_str()), (Some(id.as_str()), Some("w1")), "{tag}");
    assert!(near(&tag["at"][1], 27930.0), "{tag}");
    // Only the two jambs, 110 across the wall, were drawn again: no swing, no leaf.
    for h in members(&s, "opening", &id).into_iter().filter(|h| *h != door) {
        match &d.entity(h).unwrap().kind {
            EntityKind::Line(l) => assert!(l.a.xy().dist(l.b.xy()) <= 110.0 + TOL, "a leaf line {l:?}"),
            other => panic!("the opening drew {other:?}"),
        }
    }
}

#[test]
fn adopt_draws_no_wall_fill() {
    let (mut s, _) = user_wall();
    apply(&mut s, json!([adopt_at(438000.0, 27430.0), {"op": "opening", "type": "door", "wall": "w1", "at": [437000, 27430], "width": 900}]));
    assert!(tagged(&s, "wall_fill").is_empty(), "{:?}", tagged(&s, "wall_fill"));
}

#[test]
fn moving_an_adopted_wall_draws_no_fill() {
    let (mut s, _) = user_wall();
    apply(&mut s, json!([adopt_at(438000.0, 27430.0)]));
    apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w1", "by": [0, 500]}]));
    assert!(tagged(&s, "wall_fill").is_empty(), "{:?}", tagged(&s, "wall_fill"));
}

#[test]
fn deleting_a_wall_adopted_this_turn_needs_confirmation() {
    let (mut s, _) = user_wall();
    s.ai_group_touch("s").unwrap();
    with_remote_input(|| s.execute("arch.apply", &json!({"ops": [adopt_at(438000.0, 27430.0)]}))).unwrap();
    let drawn: Vec<Handle> = s.doc().unwrap().model.iter().map(|e| e.handle).collect();
    let delete = json!({"ops": [{"op": "delete", "kind": "wall", "id": "w1"}]});
    let refused = with_remote_input(|| s.execute("arch.apply", &delete)).unwrap_err().to_string();
    assert!(refused.starts_with("ERASE_GUARD:"), "{refused}");
    let now: Vec<Handle> = s.doc().unwrap().model.iter().map(|e| e.handle).collect();
    assert_eq!(now, drawn, "nothing was changed");
    with_confirmed(&["erase"], || with_remote_input(|| s.execute("arch.apply", &delete))).unwrap();
    assert!(members(&s, "wall", "w1").is_empty(), "the wall is gone");
}

#[test]
fn adopting_a_hand_edited_ai_wall_keeps_its_openings() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [6000, 0]], "thickness": 200},
            {"op": "opening", "type": "door", "id": "d1", "wall": "w1", "at": [3000, 0], "width": 900},
        ]),
    );
    let end = members(&s, "wall", "w1")
        .into_iter()
        .find(|h| matches!(&s.doc().unwrap().entity(*h).unwrap().kind, EntityKind::Line(l) if (l.a.x - 6000.0).abs() <= TOL && (l.b.x - 6000.0).abs() <= TOL))
        .expect("w1 has an end line at x = 6000");
    // A face line dragged by hand: the wall is the user's again, its faces still where its tag puts them.
    s.execute("move", &json!({"handles": [end.hex()], "delta": [500, 0]})).unwrap();
    let r = apply(&mut s, json!([adopt_at(1000.0, 0.0)]));
    assert_eq!(r["ops"][0]["adopted"].as_array().map(|a| a.iter().map(|w| w["id"].clone()).collect::<Vec<_>>()), Some(vec![json!("w2")]), "{r}");
    let d1 = openings(&s).into_iter().find(|o| o["id"] == "d1").unwrap_or_else(|| panic!("no opening d1 in {r}"));
    assert_eq!((d1["wall"].as_str(), d1["type"].as_str()), (Some("w2"), Some("door")), "{d1}");
    assert!(openings(&s).iter().all(|o| o["id"] == "d1"), "no second opening in the doorway: {:?}", openings(&s));
    let stale: Vec<Value> = findings(&mut s)
        .into_iter()
        .filter(|f| f["code"] == "ARCH_STALE" && f["message"].as_str().is_some_and(|m| m.starts_with("opening `d1`")))
        .collect();
    assert!(stale.is_empty(), "{stale:?}");
}
