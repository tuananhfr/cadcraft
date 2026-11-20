//! `drawing.detect`: the walls and wall outlines of a drawing `arch.apply` did not draw.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::{PolyVertex, Vec2, Vec3};
use cadcraft_engine::doc::{Arc as ArcKind, Block, Common, Entity, EntityKind, Handle, Insert, Line, LwPolyline, Space};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn put(s: &mut Session, layer: &str, k: EntityKind) -> Handle {
    let common = Common { layer: layer.into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, k).unwrap()
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(x0, y0, 0.0), b: Vec3::new(x1, y1, 0.0) })
}

fn outline(pts: &[[f64; 2]]) -> EntityKind {
    let vertices = pts.iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false })
}

fn detect(s: &mut Session, p: Value) -> Value {
    s.execute("drawing.detect", &p).unwrap()
}

fn list<'a>(out: &'a Value, key: &str) -> &'a Vec<Value> {
    out[key].as_array().unwrap_or_else(|| panic!("no `{key}` in {out}"))
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < 1e-6)
}

fn path_is(wall: &Value, want: [[f64; 2]; 2]) {
    let path = wall["path"].as_array().unwrap();
    assert_eq!(path.len(), 2, "{wall}");
    for (p, w) in path.iter().zip(want) {
        assert!(near(&p[0], w[0]) && near(&p[1], w[1]), "path {} is not {want:?}", wall["path"]);
    }
}

#[test]
fn wall_layers_are_found_by_name() {
    let mut s = metric();
    for layer in ["LPC Tuong", "A-WALL", "4-TUONG", "MODEL TƯỜNG GẠCH", "A-WALL-PATT", "A-ANNO"] {
        put(&mut s, layer, line(0.0, 0.0, 100.0, 0.0));
    }
    let out = detect(&mut s, json!({}));
    assert_eq!(out["wallLayers"], json!(["4-TUONG", "A-WALL", "LPC Tuong", "MODEL TƯỜNG GẠCH"]));
}

#[test]
fn a_rectangle_outline_is_a_wall_piece() {
    let mut s = metric();
    let h = put(&mut s, "A-WALL", outline(&[[435882.0, 27375.0], [440742.0, 27375.0], [440742.0, 27485.0], [435882.0, 27485.0]]));
    let out = detect(&mut s, json!({}));
    let walls = list(&out, "walls");
    assert_eq!(walls.len(), 1, "{out}");
    assert_eq!(walls[0]["source"], "rect");
    assert!(near(&walls[0]["thickness"], 110.0), "{}", walls[0]);
    path_is(&walls[0], [[435882.0, 27430.0], [440742.0, 27430.0]]);
    assert_eq!(walls[0]["handles"], json!([h.hex()]));
}

#[test]
fn two_parallel_lines_are_a_wall_piece() {
    let mut s = metric();
    put(&mut s, "LPC Tuong", line(0.0, 0.0, 5000.0, 0.0));
    put(&mut s, "LPC Tuong", line(0.0, 220.0, 5000.0, 220.0));
    let out = detect(&mut s, json!({}));
    let walls = list(&out, "walls");
    assert_eq!(walls.len(), 1, "{out}");
    assert_eq!(walls[0]["source"], "pair");
    assert!(near(&walls[0]["thickness"], 220.0), "{}", walls[0]);
    path_is(&walls[0], [[0.0, 110.0], [5000.0, 110.0]]);
}

#[test]
fn a_door_frame_is_not_a_wall() {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[0.0, 0.0], [60.0, 0.0], [60.0, 100.0], [0.0, 100.0]]));
    let out = detect(&mut s, json!({}));
    assert!(list(&out, "walls").is_empty(), "{out}");
    assert!(list(&out, "masses").is_empty(), "{out}");
}

#[test]
fn an_odd_outline_is_a_mass() {
    let mut s = metric();
    let u = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [700.0, 1000.0], [700.0, 300.0], [300.0, 300.0], [300.0, 1000.0], [0.0, 1000.0]];
    let h = put(&mut s, "A-WALL", outline(&u));
    let out = detect(&mut s, json!({}));
    assert!(list(&out, "walls").is_empty(), "{out}");
    let masses = list(&out, "masses");
    assert_eq!(masses.len(), 1, "{out}");
    assert!(near(&masses[0]["area"], 0.72), "{}", masses[0]);
    assert_eq!(masses[0]["layer"], "A-WALL");
    assert_eq!(masses[0]["handles"], json!([h.hex()]));
}

#[test]
fn three_parallel_lines_pair_neighbours_only() {
    let mut s = metric();
    for y in [0.0, 110.0, 330.0] {
        put(&mut s, "A-WALL", line(0.0, y, 5000.0, y));
    }
    let out = detect(&mut s, json!({}));
    let walls = list(&out, "walls");
    assert_eq!(walls.len(), 2, "{out}");
    assert!(near(&walls[0]["thickness"], 110.0) && near(&walls[1]["thickness"], 220.0), "{out}");
}

#[test]
fn layers_override_the_names() {
    let mut s = metric();
    put(&mut s, "XYZ", line(0.0, 0.0, 5000.0, 0.0));
    put(&mut s, "XYZ", line(0.0, 200.0, 5000.0, 200.0));
    assert!(list(&detect(&mut s, json!({})), "walls").is_empty());
    let out = detect(&mut s, json!({"layers": ["XYZ"]}));
    assert_eq!(list(&out, "walls").len(), 1, "{out}");
    assert_eq!(out["wallLayers"], json!(["XYZ"]));
}

#[test]
fn detect_does_not_change_the_drawing() {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[0.0, 0.0], [5000.0, 0.0], [5000.0, 110.0], [0.0, 110.0]]));
    put(&mut s, "A-WALL", line(0.0, 1000.0, 5000.0, 1000.0));
    put(&mut s, "A-WALL", line(0.0, 1220.0, 5000.0, 1220.0));
    let (doc, undo) = (s.doc().unwrap().clone(), s.state().unwrap().undo.len());
    detect(&mut s, json!({"blocks": true}));
    assert_eq!(s.state().unwrap().undo.len(), undo);
    assert!(*s.doc().unwrap() == doc, "the drawing changed");
}

/// The two MR.TRUNG wall outlines on `A-WALL`, 110 thick, with an 800 doorway between them.
fn doorway(second_from: f64) -> Session {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[435882.0, 27375.0], [440742.0, 27375.0], [440742.0, 27485.0], [435882.0, 27485.0]]));
    let to = second_from + 3200.0;
    put(&mut s, "A-WALL", outline(&[[second_from, 27375.0], [to, 27375.0], [to, 27485.0], [second_from, 27485.0]]));
    s
}

/// A quarter door swing of `radius` hinged at `(x, y)`.
fn swing(x: f64, y: f64, radius: f64) -> EntityKind {
    EntityKind::Arc(ArcKind { center: Vec3::new(x, y, 0.0), radius, start: 0.0, end: FRAC_PI_2 })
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

fn block(s: &mut Session, name: &str, layer: &str, kind: EntityKind) {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new(name);
    d.ensure_layer(layer);
    let handle = d.new_handle();
    b.entities.push(Entity { handle, common: Common { layer: layer.into(), ..Common::default() }, kind });
    d.blocks.insert(name.into(), Arc::new(b));
}

fn only_wall(out: &Value) -> &Value {
    let walls = list(out, "walls");
    assert_eq!(walls.len(), 1, "{out}");
    &walls[0]
}

fn hint(out: &Value) -> &Value {
    let gaps = only_wall(out)["gaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{out}");
    &gaps[0]["hint"]
}

#[test]
fn collinear_pieces_merge_across_a_doorway() {
    let mut s = doorway(441542.0);
    let out = detect(&mut s, json!({}));
    let wall = only_wall(&out);
    path_is(wall, [[435882.0, 27430.0], [444742.0, 27430.0]]);
    assert_eq!(wall["gaps"], json!([{"at": [441142.0, 27430.0], "width": 800.0, "hint": "open"}]), "{wall}");
}

#[test]
fn a_door_block_in_the_gap_hints_door() {
    let mut s = doorway(441542.0);
    block(&mut s, "DOOR", "A-DOOR", swing(0.0, 0.0, 800.0));
    put(&mut s, "A-DOOR", insert_at("DOOR", 440742.0, 27485.0));
    assert_eq!(hint(&detect(&mut s, json!({}))), "door");
}

#[test]
fn an_arc_in_the_gap_hints_door() {
    let mut s = doorway(441542.0);
    put(&mut s, "A-DOOR", swing(440742.0, 27485.0, 780.0));
    assert_eq!(hint(&detect(&mut s, json!({}))), "door");
}

#[test]
fn two_lines_in_the_gap_hint_window() {
    let mut s = doorway(441542.0);
    put(&mut s, "A-WIN", line(440742.0, 27420.0, 441542.0, 27420.0));
    put(&mut s, "A-WIN", line(440742.0, 27440.0, 441542.0, 27440.0));
    assert_eq!(hint(&detect(&mut s, json!({}))), "window");
}

#[test]
fn gaps_over_3000_split_walls() {
    let mut s = doorway(443800.0);
    let out = detect(&mut s, json!({}));
    assert_eq!(list(&out, "walls").len(), 2, "{out}");
}

#[test]
fn different_thicknesses_do_not_merge() {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[0.0, -55.0], [3000.0, -55.0], [3000.0, 55.0], [0.0, 55.0]]));
    put(&mut s, "A-WALL", outline(&[[3500.0, -110.0], [6500.0, -110.0], [6500.0, 110.0], [3500.0, 110.0]]));
    let out = detect(&mut s, json!({}));
    assert_eq!(list(&out, "walls").len(), 2, "{out}");
}

#[test]
fn tagged_walls_are_listed_as_arch() {
    let mut s = metric();
    s.execute("arch.apply", &json!({"ops": [{"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200}]})).unwrap();
    let out = detect(&mut s, json!({}));
    let wall = only_wall(&out);
    assert_eq!(wall["source"], "arch");
    assert_eq!(wall["id"], "w1");
}
