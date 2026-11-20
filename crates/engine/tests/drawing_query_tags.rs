//! `drawing.query`: rows carry the tag of each object `arch.apply` drew, and a filter picks by it.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{Common, EntityKind, Line, Space};
use common::arch::apply;
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn plain_line(s: &mut Session) {
    let line = EntityKind::Line(Line { a: Vec3::new(-5000.0, -5000.0, 0.0), b: Vec3::new(-4000.0, -5000.0, 0.0) });
    s.doc_mut().unwrap().add(&Space::Model, Common { layer: "0".into(), ..Common::default() }, line).unwrap();
}

/// A wall `w1`, a room `r1` "Bếp" beside it and a line drawn by hand.
fn drawn() -> Session {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "id": "w1", "path": [[0, 0], [5000, 0]], "thickness": 200},
            {"op": "room", "id": "r1", "name": "Bếp", "boundary": [[0, 1000], [3000, 4000]]}
        ]),
    );
    plain_line(&mut s);
    s
}

fn rows(s: &mut Session, query: Value) -> Vec<Value> {
    let mut q = query;
    q["mode"] = json!("list");
    q["limit"] = json!(500);
    let r = s.execute("drawing.query", &q).unwrap();
    r["items"].as_array().unwrap().clone()
}

#[test]
fn rows_on_a_wall_carry_its_tag() {
    let mut s = drawn();
    let wall: Vec<Value> = rows(&mut s, json!({"type": "Line"})).into_iter().filter(|r| r["layer"] == "A-WALL").collect();
    assert!(!wall.is_empty());
    for r in &wall {
        assert_eq!(r["tag"], json!({"kind": "wall", "id": "w1"}), "{r}");
    }
}

#[test]
fn rows_of_a_room_carry_its_name() {
    let mut s = drawn();
    let texts = rows(&mut s, json!({"type": "Text"}));
    assert_eq!(texts.len(), 2, "{texts:?}");
    for r in &texts {
        assert_eq!((&r["tag"]["kind"], &r["tag"]["id"], &r["tag"]["name"]), (&json!("room"), &json!("r1"), &json!("Bếp")), "{r}");
    }
}

#[test]
fn untagged_rows_have_no_tag() {
    let mut s = drawn();
    let plain: Vec<Value> = rows(&mut s, json!({"type": "Line", "layer": "0"}));
    assert_eq!(plain.len(), 1, "{plain:?}");
    assert!(plain[0].get("tag").is_none(), "{}", plain[0]);
}

#[test]
fn filter_by_tag_kind() {
    let mut s = drawn();
    let found = rows(&mut s, json!({"tag": {"kind": "room"}}));
    assert!(!found.is_empty());
    assert!(found.iter().all(|r| r["tag"]["kind"] == "room"), "{found:?}");
}

#[test]
fn filter_by_tag_id() {
    let mut s = drawn();
    let found = rows(&mut s, json!({"tag": {"id": "w1"}}));
    assert!(!found.is_empty());
    assert!(found.iter().all(|r| r["tag"]["id"] == "w1"), "{found:?}");
}

#[test]
fn unknown_tag_filter_field_is_refused() {
    let mut s = drawn();
    let e = s.execute("drawing.query", &json!({"tag": {"colour": "red"}})).unwrap_err().to_string();
    assert!(e.contains("`tag`"), "{e}");
}
