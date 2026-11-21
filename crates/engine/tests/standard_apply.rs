//! `standard.apply`: a drafting standard's layers, linetypes, text and dimension styles and
//! annotation scale added to a drawing, keeping what the drawing already has (contract S-C1).

use cadcraft_engine::Session;
use cadcraft_engine::doc::Lineweight;
use cadcraft_engine::doc::color::Color;
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.execute("new", &json!({})).unwrap();
    s
}

fn apply(s: &mut Session, p: Value) -> Value {
    s.execute("standard.apply", &p).unwrap()
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

fn getvar(s: &mut Session, name: &str) -> Value {
    s.execute("getvar", &json!({"name": name})).unwrap()["value"].clone()
}

#[test]
fn adds_missing_layers_with_linetype_and_lineweight() {
    let mut s = metric();
    let out = apply(
        &mut s,
        json!({"id": "t", "layers": [{"name": "A-GRID", "color": 8, "linetype": "CENTER", "lineweight": 0.15, "description": "Lưới trục"}]}),
    );
    let d = s.doc().unwrap();
    let layer = d.layer("A-GRID").expect("layer A-GRID");
    assert_eq!(layer.color, Color::Index(8));
    assert_eq!(layer.linetype, "CENTER");
    assert_eq!(layer.lineweight, Lineweight::Mm100(15));
    assert!(layer.plot);
    assert_eq!(layer.description, "Lưới trục");
    assert_eq!(out["added"]["layers"], json!(["A-GRID"]));
    assert_eq!(out["changed"], json!(true));
    assert_eq!(out["standard"], json!("t"));
    assert!(d.linetype("CENTER").is_some());
}

#[test]
fn keeps_an_existing_layer_and_reports_differences() {
    let mut s = metric();
    s.execute("layer.new", &json!({"name": "a-wall", "color": "white"})).unwrap();
    let default = s.doc().unwrap().layer("a-wall").unwrap().lineweight.name();
    let out = apply(&mut s, json!({"id": "t", "layers": [{"name": "A-WALL", "color": 1, "lineweight": 0.35}]}));
    let layer = s.doc().unwrap().layer("A-WALL").unwrap();
    assert_eq!(layer.color, Color::Index(7));
    assert_eq!(layer.name, "a-wall");
    assert_eq!(out["differs"][0], json!({"layer": "a-wall", "color": [7, 1], "lineweight": [default, 0.35]}));
    assert_eq!(out["added"]["layers"], json!([]));
}

#[test]
fn adds_text_and_dim_styles() {
    let mut s = metric();
    let out = apply(
        &mut s,
        json!({
            "id": "t",
            "text_styles": [{"name": "VTK_Arial", "font": "arial.ttf", "width_factor": 0.8}],
            "dim_styles": [{"name": "A-2.5-DIM100", "variables": {"DIMSCALE": 100, "DIMTXT": 2.5, "DIMDEC": 0}}],
        }),
    );
    assert_eq!(out["added"]["text_styles"], json!(["VTK_Arial"]));
    assert_eq!(out["added"]["dim_styles"], json!(["A-2.5-DIM100"]));
    let dims = s.execute("dimstyle.list", &json!({"name": "A-2.5-DIM100"})).unwrap();
    assert_eq!(dims["variables"]["DIMSCALE"].as_f64(), Some(100.0));
    assert_eq!(dims["variables"]["DIMTXT"].as_f64(), Some(2.5));
    let styles = s.execute("style.list", &json!({})).unwrap();
    let style = styles["styles"].as_array().unwrap().iter().find(|t| t["name"] == "VTK_Arial").expect("style VTK_Arial");
    assert_eq!(style["widthFactor"].as_f64(), Some(0.8));
}

#[test]
fn a_second_call_changes_nothing() {
    let mut s = metric();
    let p = json!({
        "id": "t",
        "layers": [{"name": "A-GRID", "color": 8, "linetype": "CENTER", "lineweight": 0.15}],
        "text_styles": [{"name": "VTK_Arial", "font": "arial.ttf"}],
        "dim_styles": [{"name": "A-2.5-DIM100", "variables": {"DIMSCALE": 100}}],
        "scale": "1:100",
    });
    let first = apply(&mut s, p.clone());
    assert_eq!(first["changed"], json!(true));
    let steps = undo_len(&s);
    let second = apply(&mut s, p);
    assert_eq!(second["changed"], json!(false));
    for key in ["layers", "linetypes", "text_styles", "dim_styles", "blocks"] {
        assert_eq!(second["added"][key], json!([]), "{key}");
    }
    assert_eq!(undo_len(&s), steps);
}

#[test]
fn unknown_linetype_is_continuous_with_a_warning() {
    let mut s = metric();
    let out = apply(&mut s, json!({"id": "t", "layers": [{"name": "X", "color": 3, "linetype": "NOPE"}]}));
    assert_eq!(s.doc().unwrap().layer("X").unwrap().linetype, "Continuous");
    assert_eq!(out["warnings"][0]["code"], json!("LINETYPE_UNKNOWN"));
}

#[test]
fn scale_sets_cannoscale_only_from_1_1() {
    let mut s = metric();
    apply(&mut s, json!({"id": "t", "scale": "1:100"}));
    assert_eq!(getvar(&mut s, "CANNOSCALE"), json!("1:100"));
    s.execute("setvar", &json!({"name": "CANNOSCALE", "value": "1:50"})).unwrap();
    let out = apply(&mut s, json!({"id": "t", "scale": "1:100"}));
    assert_eq!(getvar(&mut s, "CANNOSCALE"), json!("1:50"));
    assert_eq!(out["scale"], json!("1:50"));
}

#[test]
fn missing_blocks_are_listed() {
    let mut s = metric();
    let out = apply(&mut s, json!({"id": "t", "blocks": ["NOPE"]}));
    assert_eq!(out["missing_blocks"], json!(["NOPE"]));
}

#[test]
fn standard_apply_is_allowed_from_pi_core() {
    assert_eq!(cadcraft_engine::remote::refusal("standard.apply", &json!({})), None);
}

#[test]
fn bad_scale_is_refused() {
    let mut s = metric();
    let err = s.execute("standard.apply", &json!({"id": "t", "scale": "100"})).unwrap_err().to_string();
    assert!(err.contains("`scale` must be \"1:N\""), "{err}");
}
