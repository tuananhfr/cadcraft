//! `arch.apply` ops that change what an earlier batch drew, by kind and id.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Hatch};
use cadcraft_engine::geom::shoelace;
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn outer() -> Value {
    json!({"op": "wall", "path": [[0, 0], [9000, 0], [9000, 6000], [0, 6000]], "closed": true, "thickness": 200})
}

fn partition() -> Value {
    json!({"op": "wall", "path": [[4500, 0], [4500, 6000]], "thickness": 100})
}

/// Closed wall w1, 9000 × 6000 on its centre line, 200 thick, and partition w2 across it, 100 thick.
fn plan() -> Session {
    let mut s = metric();
    apply(&mut s, json!([outer(), partition()]));
    s
}

fn delete(kind: &str, id: &str) -> Value {
    json!({"op": "delete", "kind": kind, "id": id})
}

fn count(s: &Session) -> usize {
    s.doc().unwrap().model.len()
}

/// The ids of every tagged entity.
fn tag_ids(s: &Session) -> Vec<String> {
    s.doc().unwrap().model.iter().filter_map(|e| tag_of(s, e.handle)?.get("id")?.as_str().map(str::to_string)).collect()
}

/// The lines of wall `id` lying along y = `y`, as [x_min, x_max], sorted.
fn face_at_y(s: &Session, id: &str, y: f64) -> Vec<[f64; 2]> {
    let d = s.doc().unwrap();
    let mut out: Vec<[f64; 2]> = tagged(s, "wall")
        .into_iter()
        .filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id))
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Line(l) if (l.a.y - y).abs() <= TOL && (l.b.y - y).abs() <= TOL => Some([l.a.x.min(l.b.x), l.a.x.max(l.b.x)]),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    out
}

fn assert_one_line(s: &Session, id: &str, y: f64, from: f64, to: f64) {
    let lines = face_at_y(s, id, y);
    assert!(
        lines.len() == 1 && (lines[0][0] - from).abs() <= TOL && (lines[0][1] - to).abs() <= TOL,
        "face y = {y} of {id}: {lines:?}, want one line from {from} to {to}"
    );
}

/// The tagged wall fills.
fn fills(s: &Session) -> Vec<Hatch> {
    tagged(s, "wall_fill")
        .into_iter()
        .filter_map(|h| match &s.doc().unwrap().entity(h)?.kind {
            EntityKind::Hatch(h) => Some(h.clone()),
            _ => None,
        })
        .collect()
}

/// The area the hatches cover: each outer loop less its holes.
fn fill_area(hs: &[Hatch]) -> f64 {
    hs.iter()
        .flat_map(|h| &h.loops)
        .map(|l| {
            let a = shoelace(&l.vertices.iter().map(|v| v.p).collect::<Vec<_>>()).abs();
            if l.outer { a } else { -a }
        })
        .sum()
}

#[test]
fn delete_a_partition_heals_the_outer_wall() {
    let mut s = plan();
    let ring = 9200.0 * 6200.0 - 8800.0 * 5800.0;
    let before = fill_area(&fills(&s));
    assert!((before - (ring + 100.0 * 5800.0)).abs() <= 1.0, "fill area before {before}");
    let r = apply(&mut s, json!([delete("wall", "w2")]));
    let op = &r["ops"][0];
    assert_eq!((&op["op"], &op["kind"], &op["id"]), (&json!("delete"), &json!("wall"), &json!("w2")), "{r}");
    assert!(!tag_ids(&s).iter().any(|id| id == "w2"), "{:?}", tag_ids(&s));
    assert_one_line(&s, "w1", 100.0, 100.0, 8900.0);
    assert_one_line(&s, "w1", 5900.0, 100.0, 8900.0);
    // The partition's fill goes with it; the outer wall's ring is filled whole.
    let after = fill_area(&fills(&s));
    assert!((after - ring).abs() <= 1.0, "fill area after {after}, want {ring}");
}

#[test]
fn delete_a_lone_wall_takes_its_fill() {
    let mut s = metric();
    apply(&mut s, json!([outer(), {"op": "wall", "path": [[20000, 0], [26000, 0]], "thickness": 200}]));
    let ring = 9200.0 * 6200.0 - 8800.0 * 5800.0;
    let before = fill_area(&fills(&s));
    assert!((before - (ring + 200.0 * 6000.0)).abs() <= 1.0, "fill area before {before}");
    apply(&mut s, json!([delete("wall", "w2")]));
    let after = fill_area(&fills(&s));
    assert!((after - ring).abs() <= 1.0, "fill area after {after}, want {ring}");
}

#[test]
fn delete_a_wall_takes_its_openings() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "opening", "type": "door", "wall": "w2", "at": [4500, 3000], "width": 900}]));
    assert!(tag_ids(&s).iter().any(|id| id == "o1"));
    apply(&mut s, json!([delete("wall", "w2")]));
    assert!(!tag_ids(&s).iter().any(|id| id == "o1"), "{:?}", tag_ids(&s));
}

#[test]
fn delete_an_opening_closes_the_gap() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]));
    assert_eq!(face_at_y(&s, "w1", -100.0).len(), 2);
    apply(&mut s, json!([delete("opening", "o1")]));
    assert_one_line(&s, "w1", -100.0, -100.0, 9100.0);
    assert!(!tag_ids(&s).iter().any(|id| id == "o1"), "{:?}", tag_ids(&s));
}

#[test]
fn delete_a_room_removes_its_texts() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "room", "name": "P. NGỦ 1", "pick": [2000, 3000]}]));
    apply(&mut s, json!([delete("room", "r1")]));
    let d = s.doc().unwrap();
    let left: Vec<_> = tagged(&s, "room")
        .into_iter()
        .filter(|h| matches!(d.entity(*h).map(|e| &e.kind), Some(EntityKind::Text(_) | EntityKind::MText(_))))
        .filter(|h| tag_of(&s, *h).is_some_and(|t| t["id"] == "r1"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn delete_a_dims_chain() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [9000, 0]], "offset": -800}]));
    let dims = |s: &Session| s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Dimension(_))).count();
    assert!(dims(&s) > 0);
    apply(&mut s, json!([delete("dims", "d1")]));
    assert_eq!(dims(&s), 0);
}

#[test]
fn delete_an_unknown_id_fails() {
    let mut s = plan();
    let n = count(&s);
    let e = s.execute("arch.apply", &json!({"ops": [delete("wall", "w9")]})).unwrap_err().to_string();
    assert!(e.contains("there is no wall `w9` drawn by arch.apply in the drawing"), "{e}");
    assert_eq!(count(&s), n);
}

#[test]
fn delete_is_one_undo_step() {
    let mut s = plan();
    let n = count(&s);
    let w2 = |s: &Session| tagged(s, "wall").into_iter().filter_map(|h| tag_of(s, h)).find(|t| t["id"] == "w2");
    let tag = w2(&s).unwrap();
    apply(&mut s, json!([delete("wall", "w2")]));
    assert!(w2(&s).is_none());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(count(&s), n);
    assert_eq!(w2(&s), Some(tag));
}

#[test]
fn rebuilt_walls_keep_their_layer_and_region() {
    let mut s = metric();
    let region = json!({"name": "T1", "origin": [-1000, -1000], "size": [11000, 8000]});
    apply(&mut s, json!({"layers": {"wall": "LPC Tuong"}, "region": region, "ops": [outer(), partition()]}));
    apply(&mut s, json!({"layers": {"wall": "LPC Tuong"}, "ops": [{"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]}));
    apply(&mut s, json!([delete("opening", "o1")]));
    let d = s.doc().unwrap();
    for h in tagged(&s, "wall") {
        let e = d.entity(h).unwrap();
        assert_eq!(e.common.layer, "LPC Tuong");
        assert_eq!(tag_of(&s, h).unwrap()["region"], "T1", "{:?}", tag_of(&s, h));
    }
    assert!(d.layer("A-WALL").is_none(), "the delete batch made layer A-WALL");
}
