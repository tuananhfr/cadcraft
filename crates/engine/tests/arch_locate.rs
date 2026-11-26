//! `arch.apply` points named by axis crossings (`{grid: ["B", "3"], off?}`) and read in the UCS
//! (`frame: "ucs"`).

mod common;

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::{Vec2, Vec3};
use cadcraft_engine::doc::{Attrib, Block, Common, Entity, EntityKind, Handle, Insert, Line, Space, Text};
use cadcraft_engine::ucs::{Frame, set_current};
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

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

fn text_at(value: &str, x: f64, y: f64) -> Text {
    Text {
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
    }
}

fn attrib(tag: &str, text: Text) -> Attrib {
    Attrib {
        tag: tag.into(),
        text,
        invisible: false,
        constant: false,
        prompt: String::new(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
        field: None,
    }
}

/// The MR.TRUNG axis bubble: an anonymous block `*U4` on `A-SYMBOLS` whose attribute `X12` holds
/// the axis label, inserted at `(x, y)`.
fn bubble(s: &mut Session, label: &str, x: f64, y: f64) {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new("*U4");
    let handle = d.new_handle();
    b.entities.push(Entity { handle, common: Common::default(), kind: EntityKind::AttDef(attrib("X12", text_at("?", 0.0, 0.0))) });
    d.blocks.insert("*U4".into(), Arc::new(b));
    let ins = Insert { clip: None,
        block: "*U4".into(),
        insert: Vec3::new(x, y, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: vec![attrib("X12", text_at(label, x, y))],
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    };
    put(s, "A-SYMBOLS", EntityKind::Insert(ins));
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < TOL)
}

/// The path in the tag of wall `id`.
fn wall_path(s: &Session, id: &str) -> Vec<Value> {
    let tag = tagged(s, "wall").into_iter().filter_map(|h| tag_of(s, h)).find(|t| t["id"] == id).unwrap_or_else(|| panic!("no wall `{id}`"));
    tag["path"].as_array().unwrap().clone()
}

fn path_is(s: &Session, id: &str, want: &[[f64; 2]]) {
    let path = wall_path(s, id);
    let same = path.len() == want.len() && path.iter().zip(want).all(|(p, w)| near(&p[0], w[0]) && near(&p[1], w[1]));
    assert!(same, "wall `{id}` path {path:?}, want {want:?}");
}

fn grid() -> Value {
    json!({"op": "grid", "xs": [0, 6000], "ys": [0, 4000]})
}

fn fails(s: &mut Session, params: Value) -> String {
    s.execute("arch.apply", &params).unwrap_err().to_string()
}

#[test]
fn a_point_at_an_axis_crossing() {
    let mut s = metric();
    apply(&mut s, json!([grid(), {"op": "wall", "path": [{"grid": ["1", "A"]}, {"grid": ["2", "A"]}], "thickness": 200}]));
    path_is(&s, "w1", &[[0.0, 0.0], [6000.0, 0.0]]);
}

#[test]
fn off_moves_the_crossing() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    apply(&mut s, json!([{"op": "wall", "path": [{"grid": ["1", "A"], "off": [110, -55]}, [6000, -55]], "thickness": 100}]));
    path_is(&s, "w1", &[[110.0, -55.0], [6000.0, -55.0]]);
}

#[test]
fn detected_axes_work_too() {
    let mut s = metric();
    {
        let d = s.doc_mut().unwrap();
        d.ensure_layer("A-GRID");
        d.layer_mut("A-GRID").unwrap().linetype = "CENTER".into();
    }
    put(&mut s, "A-GRID", line(0.0, 0.0, 0.0, 20000.0));
    bubble(&mut s, "B", 0.0, 20800.0);
    put(&mut s, "A-GRID", line(-3000.0, 5000.0, 9000.0, 5000.0));
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("3", -3900.0, 5000.0)));
    apply(&mut s, json!([{"op": "text", "at": {"grid": ["B", "3"]}, "text": "X"}]));
    let d = s.doc().unwrap();
    let placed = d.model.iter().find_map(|e| match &e.kind {
        EntityKind::Text(t) if t.value == "X" => Some(t.insert.xy()),
        _ => None,
    });
    let at = placed.expect("no text X");
    assert!(at.near(Vec2::new(0.0, 5000.0), TOL), "text X at {at:?}");
}

#[test]
fn an_unknown_axis_fails() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    let e = fails(&mut s, json!({"ops": [{"op": "wall", "path": [{"grid": ["Z", "1"]}, [0, 0]], "thickness": 100}]}));
    assert!(e.contains("there is no axis `Z` in the drawing"), "{e}");
}

#[test]
fn parallel_axes_do_not_cross() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    let e = fails(&mut s, json!({"ops": [{"op": "wall", "path": [{"grid": ["1", "2"]}, [0, 0]], "thickness": 100}]}));
    assert!(e.contains("axes `1` and `2` do not cross"), "{e}");
}

#[test]
fn ambiguous_crossings_need_grid_window() {
    let mut s = metric();
    apply(&mut s, json!([grid(), {"op": "grid", "xs": [50000, 56000], "ys": [0, 4000]}]));
    let wall = json!({"op": "wall", "path": [{"grid": ["1", "A"]}, [53000, 3000]], "thickness": 100});
    let e = fails(&mut s, json!({"ops": [wall.clone()]}));
    assert!(e.contains("axes `1` and `A` cross at 2 places ([0, 0], [50000, 0]); give `grid_window` around the plan you mean"), "{e}");
    apply(&mut s, json!({"grid_window": [[40000, -1000], [60000, 5000]], "ops": [wall]}));
    path_is(&s, "w1", &[[50000.0, 0.0], [53000.0, 3000.0]]);
}

/// A model-space UCS at [1000, 2000] whose X axis points along world +Y.
fn turned_ucs() -> Session {
    let mut s = metric();
    set_current(s.doc_mut().unwrap(), &Space::Model, Frame { origin: Vec2::new(1000.0, 2000.0), angle: FRAC_PI_2 }, "");
    s
}

#[test]
fn frame_ucs_reads_points_in_the_ucs() {
    let mut s = turned_ucs();
    apply(&mut s, json!({"frame": "ucs", "ops": [{"op": "wall", "path": [[0, 0], [1000, 0]], "thickness": 100}]}));
    path_is(&s, "w1", &[[1000.0, 2000.0], [1000.0, 3000.0]]);
}

#[test]
fn frame_ucs_rotates_move_vectors() {
    let mut s = turned_ucs();
    apply(&mut s, json!({"frame": "ucs", "ops": [{"op": "wall", "path": [[0, 0], [1000, 0]], "thickness": 100}]}));
    apply(&mut s, json!({"frame": "ucs", "ops": [{"op": "move", "kind": "wall", "id": "w1", "by": [500, 0]}]}));
    path_is(&s, "w1", &[[1000.0, 2500.0], [1000.0, 3500.0]]);
}

#[test]
fn world_frame_is_the_default() {
    let mut s = turned_ucs();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [1000, 0]], "thickness": 100}]));
    path_is(&s, "w1", &[[0.0, 0.0], [1000.0, 0.0]]);
}
