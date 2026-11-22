//! `arch.apply` with a drafting standard and an annotation scale: layers and styles from the
//! standard, and default sizes given on paper and drawn at the batch's scale (contract S-C2).

mod common;

use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{AnnoScale, Entity, EntityKind, Lineweight};
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.execute("new", &json!({})).unwrap();
    s
}

fn on_layer(s: &Session, layer: &str) -> Vec<Arc<Entity>> {
    s.doc().unwrap().model.iter().filter(|e| e.common.layer == layer).cloned().collect()
}

fn getvar(s: &mut Session, name: &str) -> Value {
    s.execute("getvar", &json!({"name": name})).unwrap()["value"].clone()
}

fn setvar(s: &mut Session, name: &str, value: Value) {
    s.execute("setvar", &json!({"name": name, "value": value})).unwrap();
}

/// The text `value` anywhere in model space.
fn text(s: &Session, value: &str) -> cadcraft_engine::doc::Text {
    s.doc()
        .unwrap()
        .model
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Text(t) if t.value == value => Some(t.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no text {value:?}"))
}

fn layer_of_text(s: &Session, value: &str) -> String {
    s.doc()
        .unwrap()
        .model
        .iter()
        .find(|e| matches!(&e.kind, EntityKind::Text(t) if t.value == value))
        .map(|e| e.common.layer.clone())
        .unwrap_or_else(|| panic!("no text {value:?}"))
}

fn warning<'a>(r: &'a Value, code: &str) -> Option<&'a Value> {
    r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == code)
}

fn near(got: f64, want: f64, tol: f64) -> bool {
    (got - want).abs() < tol
}

fn text_op(value: &str) -> Value {
    json!({"op": "text", "at": [0, 0], "text": value})
}

fn wall_op() -> Value {
    json!({"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200})
}

fn dims_op() -> Value {
    json!({"op": "dims", "points": [[0, 0], [3000, 0], [6000, 0]], "offset": -800})
}

fn dimensions(s: &Session) -> Vec<cadcraft_engine::doc::Dimension> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Dimension(d) => Some(d.clone()),
            _ => None,
        })
        .collect()
}

/// A drawing a standard was applied to: layers `A-WALL` and `A-TEXT`, text style `VTK_Arial`.
fn standard_drawing() -> Session {
    let mut s = metric();
    s.execute(
        "standard.apply",
        &json!({
            "id": "lpc",
            "layers": [{"name": "A-WALL", "color": 1, "lineweight": 0.35}, {"name": "A-TEXT", "color": 2}],
            "text_styles": [{"name": "VTK_Arial", "font": "arial.ttf"}],
        }),
    )
    .unwrap();
    s
}

fn with_dim_style(name: &str, dimscale: f64) -> Session {
    let mut s = metric();
    s.execute("standard.apply", &json!({"id": "lpc", "dim_styles": [{"name": name, "variables": {"DIMSCALE": dimscale, "DIMTXT": 2.5}}]})).unwrap();
    s
}

#[test]
fn scale_sets_text_and_cannoscale() {
    let mut s = metric();
    let r = apply(&mut s, json!({"scale": "1:50", "ops": [text_op("A")]}));
    assert!(near(text(&s, "A").height, 125.0, 1e-9), "{}", text(&s, "A").height);
    assert_eq!(getvar(&mut s, "CANNOSCALE"), json!("1:50"));
    assert_eq!(r["scale"], "1:50");
}

#[test]
fn default_scale_is_1_100_and_keeps_todays_sizes() {
    let mut s = metric();
    assert_eq!(getvar(&mut s, "CANNOSCALE"), json!("1:1"));
    apply(
        &mut s,
        json!([
            {"op": "grid", "xs": [0, 6000], "ys": [0, 4000]},
            {"op": "room", "name": "P", "boundary": [[10000, 0], [14000, 3000]]},
            {"op": "text", "at": [20000, 0], "text": "NOTE"},
        ]),
    );
    assert!(near(text(&s, "NOTE").height, 250.0, 1e-9));
    assert!(near(text(&s, "P").height, 300.0, 1e-9));
    let grid = on_layer(&s, "A-GRID");
    let radii: Vec<f64> = grid
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.radius),
            _ => None,
        })
        .collect();
    assert!(!radii.is_empty() && radii.iter().all(|r| near(*r, 400.0, 1e-9)), "{radii:?}");
    let axis = grid
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Line(l) if l.a.x == 0.0 && l.b.x == 0.0 => Some((l.a.y.min(l.b.y), l.a.y.max(l.b.y))),
            _ => None,
        })
        .expect("an axis at x = 0");
    assert!(near(axis.0, -1500.0, 1e-9) && near(axis.1, 5500.0, 1e-9), "{axis:?}");
}

#[test]
fn cannoscale_is_the_default_scale() {
    let mut s = metric();
    s.doc_mut().unwrap().scales.push(AnnoScale::new("1:200", 1.0, 200.0));
    setvar(&mut s, "CANNOSCALE", json!("1:200"));
    apply(&mut s, json!([text_op("A")]));
    assert!(near(text(&s, "A").height, 500.0, 1e-9), "{}", text(&s, "A").height);
}

#[test]
fn explicit_sizes_win() {
    let mut s = metric();
    apply(&mut s, json!({"scale": "1:50", "ops": [{"op": "text", "at": [0, 0], "text": "A", "height": 300}]}));
    assert_eq!(text(&s, "A").height, 300.0);
}

#[test]
fn meters_drawing_scales_by_units() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    apply(&mut s, json!({"scale": "1:100", "ops": [text_op("A")]}));
    assert!(near(text(&s, "A").height, 0.25, 1e-12), "{}", text(&s, "A").height);
}

#[test]
fn standard_layers_and_style_are_used() {
    let mut s = standard_drawing();
    let standard = json!({"id": "lpc", "layers": {"wall": "A-WALL", "text": "A-TEXT"}, "text_style": "VTK_Arial"});
    let r = apply(&mut s, json!({"standard": standard, "ops": [wall_op(), text_op("A")]}));
    let walls: Vec<_> = on_layer(&s, "A-WALL").into_iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).collect();
    assert!(!walls.is_empty(), "no wall lines on A-WALL");
    assert_eq!(layer_of_text(&s, "A"), "A-TEXT");
    assert_eq!(text(&s, "A").style, "VTK_Arial");
    assert_eq!(r["standard"], "lpc");
}

#[test]
fn caller_layers_beat_the_standard() {
    let mut s = standard_drawing();
    let standard = json!({"id": "lpc", "layers": {"wall": "A-WALL", "text": "A-TEXT"}, "text_style": "VTK_Arial"});
    apply(&mut s, json!({"standard": standard, "layers": {"wall": "X"}, "ops": [wall_op(), text_op("A")]}));
    assert!(on_layer(&s, "X").iter().any(|e| matches!(e.kind, EntityKind::Line(_))), "no wall lines on X");
    assert!(!on_layer(&s, "A-WALL").iter().any(|e| matches!(e.kind, EntityKind::Line(_))));
}

#[test]
fn dims_use_the_standard_style_of_the_scale() {
    let mut s = with_dim_style("A-2.5-DIM50", 50.0);
    let standard = json!({"id": "lpc", "dim_styles": [{"scale": "1:50", "name": "A-2.5-DIM50"}]});
    apply(&mut s, json!({"scale": "1:50", "standard": standard, "ops": [dims_op()]}));
    let dims = dimensions(&s);
    assert!(!dims.is_empty());
    for d in dims {
        assert_eq!(d.style, "A-2.5-DIM50");
        assert!(!d.overrides.contains_key("scale"), "{:?}", d.overrides);
    }
}

#[test]
fn dims_without_an_exact_style_scale_the_nearest() {
    let mut s = with_dim_style("A-2.5-DIM100", 100.0);
    let standard = json!({"id": "lpc", "dim_styles": [{"scale": "1:100", "name": "A-2.5-DIM100"}]});
    let r = apply(&mut s, json!({"scale": "1:75", "standard": standard, "ops": [dims_op()]}));
    let dims = dimensions(&s);
    assert!(!dims.is_empty());
    for d in dims {
        assert_eq!(d.style, "A-2.5-DIM100");
        assert_eq!(d.overrides.get("scale").and_then(Value::as_f64), Some(75.0), "{:?}", d.overrides);
    }
    assert!(warning(&r, "DIMSTYLE_SCALED").is_some(), "{r}");
}

#[test]
fn default_layers_have_linetype_and_lineweight() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4000]}]));
    let l = s.doc().unwrap().layer("A-GRID").unwrap().clone();
    assert_eq!((l.linetype.as_str(), l.lineweight), ("CENTER", Lineweight::Mm100(18)));
}

#[test]
fn unknown_standard_keys_are_ignored() {
    let mut s = metric();
    apply(&mut s, json!({"standard": {"id": "x", "layers": {"column": "A-COLS"}, "future": 1}, "ops": [text_op("A")]}));
    text(&s, "A");
}

#[test]
fn missing_standard_style_warns() {
    let mut s = metric();
    let r = apply(&mut s, json!({"standard": {"id": "x", "text_style": "NOPE"}, "ops": [text_op("A")]}));
    assert!(warning(&r, "STANDARD_STYLE_MISSING").is_some(), "{r}");
    assert_eq!(text(&s, "A").style, "PICORE-VN");
}

#[test]
fn missing_standard_layer_is_created_with_a_warning() {
    let mut s = metric();
    let r = apply(&mut s, json!({"standard": {"id": "x", "layers": {"wall": "S-WALL"}}, "ops": [wall_op()]}));
    assert!(warning(&r, "STANDARD_LAYER_MISSING").is_some(), "{r}");
    let l = s.doc().unwrap().layer("S-WALL").unwrap().clone();
    assert_eq!(l.lineweight, Lineweight::Mm100(50));
}

#[test]
fn a_standard_dim_style_the_drawing_lacks_is_skipped() {
    let mut s = metric();
    let standard = json!({"id": "x", "dim_styles": [{"scale": "1:100", "name": "NOPE"}]});
    let r = apply(&mut s, json!({"standard": standard, "ops": [dims_op()]}));
    assert!(warning(&r, "STANDARD_STYLE_MISSING").is_some(), "{r}");
    assert!(dimensions(&s).iter().all(|d| d.style == "PICORE-VN"));
}

#[test]
fn standard_hatch_layer_takes_the_wall_fill() {
    let mut s = metric();
    s.execute("standard.apply", &json!({"id": "lpc", "layers": [{"name": "A-HATCH", "color": 8}]})).unwrap();
    let wall = json!({"op": "wall", "path": [[0, 0], [4000, 0], [4000, 3000], [0, 3000]], "closed": true, "thickness": 200});
    apply(&mut s, json!({"standard": {"id": "lpc", "layers": {"hatch": "A-HATCH"}}, "ops": [wall]}));
    assert!(on_layer(&s, "A-HATCH").iter().any(|e| matches!(e.kind, EntityKind::Hatch(_))), "no wall fill on A-HATCH");
    assert!(s.doc().unwrap().layer("A-WALL-PATT").is_none());
}

/// A grid of 20 level axes and no `labels_y`.
fn twenty_rows() -> Value {
    let ys: Vec<i64> = (0..20).map(|i| i * 3000).collect();
    json!({"op": "grid", "xs": [0, 6000], "ys": ys})
}

/// The labels of the level axes, bottom up.
fn row_labels(s: &Session) -> Vec<String> {
    tagged(s, "grid")
        .into_iter()
        .filter_map(|h| tag_of(s, h))
        .filter(|t| t["dir"] == "y")
        .filter_map(|t| t["axis"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn grid_default_letters_follow_the_standard_skip() {
    let mut s = metric();
    let standard = json!({"id": "s", "check": {"id": "s", "grid_skip": ["I", "O", "Q"]}});
    let r = apply(&mut s, json!({"standard": standard, "ops": [twenty_rows()]}));
    let labels = row_labels(&s);
    assert_eq!(labels.len(), 20);
    assert!(labels.iter().all(|l| !l.contains(['Q', 'I', 'O'])), "{labels:?}");
    assert!(r["check"]["findings"].as_array().unwrap().iter().all(|f| f["code"] != "GRID_LABEL"), "{r}");
}

#[test]
fn grid_default_letters_unchanged_without_a_standard() {
    let mut s = metric();
    apply(&mut s, json!([twenty_rows()]));
    let today = ["A", "B", "C", "D", "E", "F", "G", "H", "J", "K", "L", "M", "N", "P", "Q", "R", "S", "T", "U", "V"];
    assert_eq!(row_labels(&s), today);
}

#[test]
fn grid_points_name_the_standard_letters() {
    let mut s = metric();
    let standard = json!({"id": "s", "check": {"id": "s", "grid_skip": ["I", "O", "Q"]}});
    // With Q skipped, R is the 15th row; the built-in letters put it 16th.
    let at = json!({"op": "text", "at": {"grid": ["1", "R"]}, "text": "X"});
    apply(&mut s, json!({"standard": standard, "ops": [twenty_rows(), at]}));
    let insert = text(&s, "X").insert;
    assert!(near(insert.x, 0.0, 1e-6) && near(insert.y, 14.0 * 3000.0, 1e-6), "{insert:?}");
}
