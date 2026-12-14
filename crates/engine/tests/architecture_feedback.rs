//! Regressions for the architectural team's command feedback.

use cadcraft_engine::{
    Session,
    doc::{EntityKind, Space},
    geom::Vec2,
};
use serde_json::json;

#[test]
fn mvsetup_model_creates_scaled_a3_without_resizing_existing_geometry() {
    let mut s = Session::new();
    s.execute("line", &json!({"points":[[0,0],[10,0]]})).unwrap();
    let line = s.doc().unwrap().model.iter().next().unwrap().handle;
    let original = s.doc().unwrap().entity(line).unwrap().clone();
    let result = s.execute("mvsetup", &json!({"scale":100,"width":420,"height":297})).unwrap();
    assert_eq!(result["width"], 42000.0);
    assert_eq!(result["height"], 29700.0);
    assert_eq!(s.doc().unwrap().entity(line).unwrap(), &original);
    assert_eq!(s.zoom_limits().unwrap().max, Vec2::new(42000.0, 29700.0));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), 1);
}

#[test]
fn mvsetup_paper_creates_one_viewport_at_the_requested_scale() {
    let mut s = Session::new();
    s.execute("mvsetup", &json!({"space":"paper","name":"Architecture","scale":100})).unwrap();
    assert_eq!(s.space(), Space::Paper("Architecture".into()));
    let layout = s.doc().unwrap().layout("Architecture").unwrap();
    assert_eq!(layout.page.width_mm, 297.0);
    assert_eq!(layout.page.height_mm, 420.0);
    assert!(layout.page.landscape);
    let vp = layout
        .entities
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Viewport(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert!((vp.height / vp.view_height - 0.01).abs() < 1e-9);
    s.execute("undo", &json!({})).unwrap();
    assert!(s.doc().unwrap().layout("Architecture").is_none());
}

#[test]
fn mvsetup_interactive_model_sequence_finishes_in_one_command() {
    let mut s = Session::new();
    s.cmdline("mvsetup n m 50 420 297").unwrap();
    assert!(s.current_prompt().is_none());
    assert_eq!(s.zoom_limits().unwrap().max, Vec2::new(21000.0, 14850.0));
}

#[test]
fn mvsetup_invalid_values_roll_back() {
    for p in [json!({"scale":0}), json!({"width":-1}), json!({"height":"bad"}), json!({"scale":1e308}), json!({"space":"bad"})] {
        let mut s = Session::new();
        assert!(s.execute("mvsetup", &p).is_err(), "{p}");
        assert_eq!(s.doc().unwrap().model.len(), 0);
    }
}

#[test]
fn verified_millimetre_detection_does_not_rewrite_an_imperial_source_header() {
    let mut s = Session::new();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 1);
    s.doc_mut().unwrap().layers.push(cadcraft_engine::doc::Layer::new("A-WALL"));
    s.execute("setvar", &json!({"name":"CLAYER","value":"A-WALL"})).unwrap();
    s.execute("rectang", &json!({"p1":[0,0],"p2":[6000,200]})).unwrap();
    let declared = s.execute("drawing.detect", &json!({"kinds":["walls"]})).unwrap();
    assert!(declared["walls"].as_array().unwrap().is_empty());
    let verified = s.execute("drawing.detect", &json!({"kinds":["walls"],"units":"mm"})).unwrap();
    assert_eq!(verified["unitsOverride"], "mm");
    assert_eq!(verified["walls"][0]["thickness"], 200.0);
    assert_eq!(s.doc().unwrap().header.i64("INSUNITS", 0), 1);
    assert!(s.execute("drawing.detect", &json!({"units":"invalid"})).is_err());
}

#[test]
fn extrim_trims_both_outside_parts_and_preserves_boundary_and_unrelated_objects() {
    let mut s = Session::new();
    s.execute("rectang", &json!({"p1":[0,0],"p2":[10,10]})).unwrap();
    let boundary = s.doc().unwrap().model.iter().next().unwrap().handle;
    s.execute("line", &json!({"points":[[-5,5],[15,5]]})).unwrap();
    s.execute("circle", &json!({"center":[25,25],"radius":2})).unwrap();
    let before = s.doc().unwrap().model.len();
    let result = s.execute("extrim", &json!({"handle":boundary.hex(),"side":[-2,5]})).unwrap();
    assert_eq!(result["trimmed"], 2);
    let lines: Vec<_> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some(l),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].a.xy(), Vec2::new(0.0, 5.0));
    assert_eq!(lines[0].b.xy(), Vec2::new(10.0, 5.0));
    assert!(s.doc().unwrap().entity(boundary).is_some());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), before);
}

#[test]
fn extrim_line_boundary_and_locked_layers() {
    let mut s = Session::new();
    s.execute("line", &json!({"points":[[0,-10],[0,10]]})).unwrap();
    let boundary = s.doc().unwrap().model.iter().next().unwrap().handle;
    s.execute("line", &json!({"points":[[-5,0],[5,0]]})).unwrap();
    s.execute("extrim", &json!({"handle":boundary.hex(),"side":[-2,0]})).unwrap();
    let line = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) if l.a.y == l.b.y => Some(l),
            _ => None,
        })
        .next()
        .unwrap();
    assert_eq!(line.a.xy(), Vec2::ZERO);
    assert_eq!(line.b.xy(), Vec2::new(5.0, 0.0));
    s.doc_mut().unwrap().layer_mut("0").unwrap().locked = true;
    let result = s.execute("extrim", &json!({"handle":boundary.hex(),"side":[2,0]})).unwrap();
    assert_eq!(result["trimmed"], 0);
    assert!(result["skippedLocked"].as_u64().unwrap() > 0);
}

#[test]
fn extrim_circle_skips_tangencies_and_keeps_the_two_outside_pieces() {
    let mut s = Session::new();
    s.execute("circle", &json!({"center":[0,0],"radius":5})).unwrap();
    let boundary = s.doc().unwrap().model.iter().next().unwrap().handle;
    s.execute("line", &json!({"points":[[-10,0],[10,0]]})).unwrap();
    s.execute("line", &json!({"points":[[-10,5],[10,5]]})).unwrap();
    let result = s.execute("extrim", &json!({"handle":boundary.hex(),"side":[0,0]})).unwrap();
    assert_eq!(result["trimmed"], 1);
    assert_eq!(s.doc().unwrap().model.len(), 4);
    assert!(
        s.doc()
            .unwrap()
            .model
            .iter()
            .any(|e| matches!(&e.kind,EntityKind::Line(l) if l.a.xy()==Vec2::new(-10.0,5.0) && l.b.xy()==Vec2::new(10.0,5.0)))
    );
}
