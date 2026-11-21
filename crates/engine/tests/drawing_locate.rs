//! `drawing.locate`: the rooms, walls and grid axes near a point, a window or a selection.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::{Bounds2, PolyVertex, Vec2, Vec3};
use cadcraft_engine::doc::{Common, EntityKind, Line, LwPolyline, Space, Text, entity_bounds};
use common::arch::{apply, tag_of, tagged};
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

fn put(s: &mut Session, common: Common, kind: EntityKind) {
    s.doc_mut().unwrap().add(&Space::Model, common, kind).unwrap();
}

fn on(layer: &str) -> Common {
    Common { layer: layer.into(), ..Common::default() }
}

fn text_at(value: &str, x: f64, y: f64) -> EntityKind {
    EntityKind::Text(Text {
        insert: Vec3::new(x, y, 0.0),
        align_pt: None,
        height: 350.0,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: Default::default(),
        valign: Default::default(),
    })
}

fn grid_labels(r: &Value, axis: &str) -> Vec<(String, f64)> {
    let grids = r["grids"].as_array().unwrap();
    grids.iter().filter(|g| g["axis"] == axis).map(|g| (g["label"].as_str().unwrap().to_string(), g["at"].as_f64().unwrap())).collect()
}

#[test]
fn locate_names_an_axis_the_ai_did_not_draw() {
    let mut s = drawn();
    // A user's axis: a CENTER line at x = 9000 and its label just past the top end.
    put(
        &mut s,
        Common { linetype: "CENTER".into(), ..on("A-GRID") },
        EntityKind::Line(Line { a: Vec3::new(9000.0, -1000.0, 0.0), b: Vec3::new(9000.0, 5000.0, 0.0) }),
    );
    put(&mut s, on("A-ANNO"), text_at("C", 9000.0, 5800.0));
    let r = locate(&mut s, json!({"point": [9100, 0]}));
    let grids = r["grids"].as_array().unwrap();
    let c = grids.iter().find(|g| g["label"] == "C").unwrap_or_else(|| panic!("no axis C: {r}"));
    assert_eq!(c["axis"], json!("x"), "{r}");
    assert!(close(&c["at"], 9000.0) && close(&c["offset"], 100.0), "{r}");
}

#[test]
fn a_tagged_axis_wins_over_its_detected_line() {
    let mut s = drawn();
    let axis_1 = tagged(&s, "grid").into_iter().find(|h| tag_of(&s, *h).is_some_and(|t| t["axis"] == "1")).unwrap();
    // Moved by hand off its tag, the grid's lines are detected too, with their labels.
    s.doc_mut()
        .unwrap()
        .modify_entity(axis_1, |e| {
            if let EntityKind::Line(l) = &mut e.kind {
                l.a.x += 60.0;
                l.b.x += 60.0;
            }
        })
        .unwrap();
    let r = locate(&mut s, json!({"point": [50, 2000]}));
    assert_eq!(grid_labels(&r, "x"), [("1".to_string(), 0.0)], "{r}");
}

#[test]
fn locate_names_a_room_the_ai_did_not_draw() {
    let mut s = Session::new();
    s.new_drawing(true);
    // Four 110 wall outlines around a clear 3,000 × 4,000 room.
    for [x0, y0, x1, y1] in
        [[-110.0, -110.0, 3110.0, 0.0], [-110.0, 4000.0, 3110.0, 4110.0], [-110.0, 0.0, 0.0, 4000.0], [3000.0, 0.0, 3110.0, 4000.0]]
    {
        let vertices = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
        put(&mut s, on("A-WALL"), EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
    }
    put(&mut s, on("A-ANNO"), text_at("P. NGỦ 1", 1500.0, 2200.0));
    let r = locate(&mut s, json!({"point": [1000, 1000]}));
    let rooms = r["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 1, "{r}");
    assert_eq!((&rooms[0]["id"], &rooms[0]["name"]), (&json!(""), &json!("P. NGỦ 1")), "{r}");
    assert!(close(&rooms[0]["area"], 12.0), "{r}");
}
