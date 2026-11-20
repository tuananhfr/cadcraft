//! `drawing.locate`: the rooms, walls and grid axes near a point, a window or a selection.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::entity_bounds;
use cadcraft_engine::doc::geom::{Bounds2, Vec2};
use common::arch::apply;
use serde_json::{Value, json};

/// Grid `1,2` × `A,B` over 6000 × 4000, wall `w1` along y = 0 and room `r1` "Bếp" filling the bay.
fn drawn() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    apply(
        &mut s,
        json!([
            {"op": "grid", "xs": [0, 6000], "ys": [0, 4000]},
            {"op": "wall", "id": "w1", "path": [[0, 0], [6000, 0]], "thickness": 200},
            {"op": "room", "id": "r1", "name": "Bếp", "boundary": [[0, 0], [6000, 4000]]}
        ]),
    );
    s
}

fn locate(s: &mut Session, params: Value) -> Value {
    s.execute("drawing.locate", &params).unwrap_or_else(|e| panic!("drawing.locate failed: {e}"))
}

fn close(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|got| (got - want).abs() < 1e-6)
}

#[test]
fn a_point_in_a_room_names_the_room() {
    let mut s = drawn();
    let r = locate(&mut s, json!({"point": [3000, 2000]}));
    let rooms = r["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 1, "{r}");
    assert_eq!((&rooms[0]["id"], &rooms[0]["name"]), (&json!("r1"), &json!("Bếp")), "{r}");
    assert!(close(&rooms[0]["area"], 24.0), "{r}");
}

#[test]
fn a_point_names_the_nearest_wall_with_its_distance() {
    let mut s = drawn();
    let r = locate(&mut s, json!({"point": [3000, 500]}));
    assert_eq!(r["walls"][0]["id"], json!("w1"), "{r}");
    assert!(close(&r["walls"][0]["distance"], 400.0), "the face at y = 100: {r}");
}

#[test]
fn a_point_names_the_nearest_axis_each_way() {
    let mut s = drawn();
    let r = locate(&mut s, json!({"point": [5550, 3880]}));
    let grids = r["grids"].as_array().unwrap();
    assert_eq!(grids.len(), 2, "{r}");
    let x = grids.iter().find(|g| g["axis"] == "x").unwrap();
    let y = grids.iter().find(|g| g["axis"] == "y").unwrap();
    assert_eq!(x["label"], json!("2"), "{r}");
    assert!(close(&x["at"], 6000.0) && close(&x["offset"], -450.0), "{r}");
    assert_eq!(y["label"], json!("B"), "{r}");
    assert!(close(&y["at"], 4000.0) && close(&y["offset"], -120.0), "{r}");
}

#[test]
fn a_far_point_names_nothing() {
    let mut s = drawn();
    let r = locate(&mut s, json!({"point": [50000, 50000]}));
    for list in ["rooms", "walls", "grids"] {
        assert_eq!(r[list], json!([]), "{list}: {r}");
    }
    assert!(r.get("objects").is_none(), "a point counts no objects: {r}");
}

#[test]
fn a_window_counts_objects_and_lists_crossing_axes() {
    let mut s = drawn();
    let window = Bounds2::new(Vec2::new(-100.0, -100.0), Vec2::new(100.0, 4100.0));
    let d = s.doc().unwrap();
    let n = d.model.iter().filter(|e| entity_bounds(d, e, 0).intersects(&window)).count();
    let r = locate(&mut s, json!({"window": [[-100, -100], [100, 4100]]}));
    assert_eq!(r["objects"], json!(n), "{r}");
    let labels: Vec<&str> = r["grids"].as_array().unwrap().iter().filter_map(|g| g["label"].as_str()).collect();
    assert!(labels.contains(&"1") && !labels.contains(&"2"), "{r}");
}

#[test]
fn locate_command_refuses_two_shapes() {
    let mut s = drawn();
    let e = s.execute("drawing.locate", &json!({"point": [0, 0], "window": [[0, 0], [1, 1]]})).unwrap_err().to_string();
    assert!(e.contains("point"), "{e}");
}
