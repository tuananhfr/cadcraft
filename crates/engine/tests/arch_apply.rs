//! `arch.apply`: grids, dimension chains, text and raw commands drawn as one atomic batch.

mod common;

use std::sync::Arc;

use cadcraft_engine::doc::color::Color;
use cadcraft_engine::doc::{AgentRegion, DimKind, Entity, EntityKind, Handle, Layer, Lineweight, RawTag, TextStyle, entity_bounds};
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_engine::remote::{REFUSAL, with_remote_input};
use cadcraft_engine::render;
use cadcraft_engine::{EngineError, Session, agent_summary};
use cadcraft_fonts::LegacyVi;
use common::arch::{apply, tag_json, tag_of, tagged};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn grid() -> Value {
    json!({"op": "grid", "xs": [0, 6000, 12000], "ys": [0, 4000]})
}

fn clayer(s: &Session) -> String {
    s.doc().unwrap().header.str("CLAYER", "0")
}

fn count(s: &Session) -> usize {
    s.doc().unwrap().model.len()
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

fn on_layer(s: &Session, layer: &str) -> Vec<Arc<Entity>> {
    s.doc().unwrap().model.iter().filter(|e| e.common.layer == layer).cloned().collect()
}

fn lines(es: &[Arc<Entity>]) -> Vec<(Vec2, Vec2)> {
    es.iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect()
}

/// Lengths measured by the linear dimensions among `es`, smallest first.
fn measured(es: &[Arc<Entity>]) -> Vec<f64> {
    let mut v: Vec<f64> = es
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Dimension(d) => match d.kind {
                DimKind::Linear { rotation } => Some((d.p14.xy() - d.p13.xy()).dot(Vec2::from_angle(rotation)).abs()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    v.sort_by(f64::total_cmp);
    v
}

fn handles(r: &Value, op: usize) -> Vec<Handle> {
    r["ops"][op]["handles"].as_array().unwrap().iter().map(|h| Handle::parse_hex(h.as_str().unwrap()).unwrap()).collect()
}

fn has_warning(r: &Value, code: &str) -> bool {
    r["warnings"].as_array().unwrap().iter().any(|w| w["code"] == code)
}

/// What an entity covers, dimensions by their definition points.
fn covers(s: &Session, h: Handle) -> Bounds2 {
    let d = s.doc().unwrap();
    let e = d.entity(h).unwrap();
    match &e.kind {
        EntityKind::Dimension(dm) => Bounds2::from_points([dm.p13.xy(), dm.p14.xy(), dm.defpt.xy()]),
        _ => entity_bounds(d, e, 0),
    }
}

#[test]
fn grid_draws_axes_bubbles_and_dims() {
    let mut s = metric();
    let before = clayer(&s);
    let r = apply(&mut s, json!([grid()]));
    assert!(r["warnings"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(s.doc().unwrap().layer("A-GRID").unwrap().color, Color::Index(1));
    let g = on_layer(&s, "A-GRID");
    let axes = lines(&g);
    assert_eq!(axes.len(), 5);
    let has = |a: Vec2, b: Vec2| axes.iter().any(|(p, q)| (p.near(a, 1e-9) && q.near(b, 1e-9)) || (p.near(b, 1e-9) && q.near(a, 1e-9)));
    for x in [0.0, 6000.0, 12000.0] {
        assert!(has(Vec2::new(x, -1500.0), Vec2::new(x, 5500.0)), "axis x={x}: {axes:?}");
    }
    for y in [0.0, 4000.0] {
        assert!(has(Vec2::new(-1500.0, y), Vec2::new(13500.0, y)), "axis y={y}: {axes:?}");
    }
    let bubbles: Vec<Vec2> = g
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some((c.center.xy(), c.radius)),
            _ => None,
        })
        .map(|(c, r)| {
            assert!((r * 2.0 - 800.0).abs() < 1e-9);
            c
        })
        .collect();
    assert_eq!(bubbles.len(), 10);
    let mut labels: Vec<String> = Vec::new();
    for e in &g {
        if let EntityKind::Text(t) = &e.kind {
            assert!(bubbles.iter().any(|c| c.near(t.justify_point(), 1e-9)), "label {} is not in a bubble", t.value);
            labels.push(t.value.clone());
        }
    }
    labels.sort();
    assert_eq!(labels, ["1", "1", "2", "2", "3", "3", "A", "A", "B", "B"]);
    assert_eq!(measured(&on_layer(&s, "A-DIMS")), [4000.0, 4000.0, 6000.0, 6000.0, 6000.0, 6000.0, 12000.0, 12000.0]);
    assert_eq!(clayer(&s), before);
}

fn bubble_centres(s: &Session) -> Vec<Vec2> {
    on_layer(s, "A-GRID")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.center.xy()),
            _ => None,
        })
        .collect()
}

#[test]
fn grid_has_bubbles_at_both_ends() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    let centres = bubble_centres(&s);
    assert_eq!(centres.len(), 10);
    let mut at_x0: Vec<f64> = centres.iter().filter(|c| c.x == 0.0).map(|c| c.y).collect();
    at_x0.sort_by(f64::total_cmp);
    assert_eq!(at_x0, [-1900.0, 5900.0]);
}

#[test]
fn grid_dims_on_both_sides_with_overall() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    assert_eq!(measured(&on_layer(&s, "A-DIMS")), [4000.0, 4000.0, 6000.0, 6000.0, 6000.0, 6000.0, 12000.0, 12000.0]);
}

#[test]
fn grid_overall_is_outside_the_chain() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    // Bottom side: dimensions measured along x whose line is below the grid; `defpt` is on the line.
    let bottom: Vec<(f64, f64)> = on_layer(&s, "A-DIMS")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Dimension(d) if d.p13.y == d.p14.y && d.defpt.y < 0.0 => Some(((d.p14.x - d.p13.x).abs(), d.defpt.y)),
            _ => None,
        })
        .collect();
    let overall: Vec<f64> = bottom.iter().filter(|(len, _)| (len - 12000.0).abs() < 1e-9).map(|(_, y)| *y).collect();
    let chain: Vec<f64> = bottom.iter().filter(|(len, _)| (len - 6000.0).abs() < 1e-9).map(|(_, y)| *y).collect();
    assert_eq!((overall.len(), chain.len()), (1, 2), "{bottom:?}");
    let overall_y = overall.first().copied().unwrap();
    assert!(chain.iter().all(|y| overall_y < *y), "overall at {overall_y}, chain at {chain:?}");
    assert!(overall_y > -1500.0, "overall at {overall_y} reaches the bubbles");
}

#[test]
fn bubbles_start_keeps_one_end() {
    let mut s = metric();
    let mut op = grid();
    op["bubbles"] = json!("start");
    apply(&mut s, json!([op]));
    assert_eq!(bubble_centres(&s).len(), 5);
    assert_eq!(measured(&on_layer(&s, "A-DIMS")), [4000.0, 6000.0, 6000.0, 12000.0]);
}

#[test]
fn grid_axes_carry_their_label() {
    let mut s = metric();
    let r = apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4000]}]));
    let axes = grid_axes(&s);
    assert_eq!(axes.len(), 4);
    let ends = |h: Handle| match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::Line(l) => (l.a.xy(), l.b.xy()),
        other => panic!("a grid tag on {other:?}"),
    };
    let at_x0 = axes.iter().copied().find(|h| ends(*h).0.x == 0.0 && ends(*h).1.x == 0.0).unwrap();
    assert_eq!(tag_of(&s, at_x0), Some(json!({"kind": "grid", "id": "g1", "axis": "1", "dir": "x", "at": 0.0})));
    let at_y4000 = axes.iter().copied().find(|h| ends(*h).0.y == 4000.0 && ends(*h).1.y == 4000.0).unwrap();
    let tag = tag_of(&s, at_y4000).unwrap();
    assert_eq!((&tag["axis"], &tag["dir"], &tag["at"]), (&json!("B"), &json!("y"), &json!(4000.0)), "{tag}");
    assert_eq!(r["ops"][0]["id"], "g1", "{r}");
}

#[test]
fn layers_param_renames_a_role() {
    let mut s = metric();
    apply(&mut s, json!({"ops": [grid()], "layers": {"grid": "TRUC"}}));
    assert_eq!(lines(&on_layer(&s, "TRUC")).len(), 5);
    assert!(s.doc().unwrap().layer("A-GRID").is_none());
}

#[test]
fn dims_chain_and_overall() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [3000, 0], [7000, 0]], "offset": -800, "overall": true}]));
    let dims = on_layer(&s, "A-DIMS");
    assert_eq!(measured(&dims), [3000.0, 4000.0, 7000.0]);
    let line_y = |len: f64| {
        dims.iter()
            .find_map(|e| match &e.kind {
                EntityKind::Dimension(d) if ((d.p14.xy() - d.p13.xy()).len() - len).abs() < 1e-9 => Some(d.defpt.y),
                _ => None,
            })
            .unwrap()
    };
    for len in [3000.0, 4000.0, 7000.0] {
        assert!(line_y(len) < 0.0, "dimension {len} is at y {}", line_y(len));
    }
    assert!(line_y(7000.0) < line_y(3000.0) && line_y(7000.0) < line_y(4000.0));
}

/// The `scale` override of every Dimension among `es`.
fn dim_scales(es: &[Arc<Entity>]) -> Vec<f64> {
    es.iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Dimension(d) => Some(d.overrides.get("scale").and_then(Value::as_f64).expect("dimension has a scale override")),
            _ => None,
        })
        .collect()
}

fn assert_scales(es: &[Arc<Entity>], want: f64, tol: f64) {
    let got = dim_scales(es);
    assert!(!got.is_empty());
    assert!(got.iter().all(|g| (g - want).abs() < tol), "scales {got:?}, want {want}");
}

#[test]
fn dims_text_is_250_by_default() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800}]));
    assert_scales(&on_layer(&s, "A-DIMS"), 100.0, 1e-9);
}

#[test]
fn dims_text_height_sets_the_scale() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800, "text_height": 350}]));
    assert_scales(&on_layer(&s, "A-DIMS"), 140.0, 1e-9);
}

#[test]
fn grid_dims_use_the_same_text_height() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 6000]}]));
    assert_scales(&on_layer(&s, "A-DIMS"), 100.0, 1e-9);
}

#[test]
fn dims_on_an_imperial_drawing_scale_from_the_vn_style() {
    let mut s = Session::new();
    s.new_drawing(false);
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800, "text_height": 250}]));
    assert_scales(&on_layer(&s, "A-DIMS"), 100.0, 1e-9);
}

/// The style and displayed value of every Dimension among `es`.
fn dim_styles_and_values(s: &Session, es: &[Arc<Entity>]) -> Vec<(String, String)> {
    let d = s.doc().unwrap();
    es.iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Dimension(dm) => Some((dm.style.clone(), render::dimension_in(d, dm).value)),
            _ => None,
        })
        .collect()
}

#[test]
fn dims_use_the_vn_style() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [3000, 0]], "offset": -800}]));
    assert_eq!(dim_styles_and_values(&s, &on_layer(&s, "A-DIMS")), [("PICORE-VN".to_string(), "3000".to_string())]);
    let style = s.doc().unwrap().dim_style("PICORE-VN").expect("the style was added");
    assert_eq!(style.tick_size, 1.0);
    assert_eq!(style.decimals, 0);
    assert_eq!(style.zero_suppression, 8);
    assert_eq!(style.text_style, "PICORE-VN");
}

#[test]
fn imperial_dims_have_no_trailing_zeros() {
    let mut s = Session::new();
    s.new_drawing(false);
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [120, 0]], "offset": -80}]));
    let got = dim_styles_and_values(&s, &on_layer(&s, "A-DIMS"));
    assert_eq!(got.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>(), ["120"], "{got:?}");
}

#[test]
fn a_given_dim_style_is_used() {
    let mut s = metric();
    apply(&mut s, json!({"styles": {"dims": "ISO-25"}, "ops": [{"op": "dims", "points": [[0, 0], [3000, 0]], "offset": -800}]}));
    let got = dim_styles_and_values(&s, &on_layer(&s, "A-DIMS"));
    assert_eq!(got.iter().map(|(st, _)| st.as_str()).collect::<Vec<_>>(), ["ISO-25"], "{got:?}");
}

#[test]
fn a_missing_given_dim_style_is_refused() {
    let mut s = metric();
    let before = count(&s);
    let e = s
        .execute("arch.apply", &json!({"styles": {"dims": "NOPE"}, "ops": [{"op": "dims", "points": [[0, 0], [3000, 0]], "offset": -800}]}))
        .unwrap_err();
    assert!(e.to_string().contains("dimension style `NOPE`"), "{e}");
    assert_eq!(count(&s), before);
}

#[test]
fn grid_dims_use_the_vn_style() {
    let mut s = metric();
    apply(&mut s, json!([grid()]));
    let got = dim_styles_and_values(&s, &on_layer(&s, "A-DIMS"));
    assert!(!got.is_empty());
    assert!(got.iter().all(|(st, _)| st == "PICORE-VN"), "{got:?}");
}

#[test]
fn dims_with_a_zero_text_height_style_use_2_5() {
    let mut s = metric();
    let d = s.doc_mut().unwrap();
    let name = d.header.str("DIMSTYLE", "Standard");
    d.dim_styles.iter_mut().find(|st| st.name.eq_ignore_ascii_case(&name)).unwrap().text_height = 0.0;
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800}]));
    assert_scales(&on_layer(&s, "A-DIMS"), 100.0, 1e-9);
}

#[test]
fn dims_text_height_must_be_positive() {
    let mut s = metric();
    let before = count(&s);
    let e = s.execute("arch.apply", &json!({"ops": [{"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800, "text_height": 0}]})).unwrap_err();
    assert!(e.to_string().contains("text_height"), "{e}");
    assert_eq!(count(&s), before);
}

#[test]
fn text_moves_off_an_existing_text() {
    let mut s = metric();
    let existing = s.execute("text", &json!({"at": [0, 0], "text": "EXISTING", "height": 250})).unwrap();
    let existing = Handle::parse_hex(existing["handle"].as_str().unwrap()).unwrap();
    let r = apply(&mut s, json!([{"op": "text", "at": [100, 50], "text": "NEW", "height": 250}]));
    let new = handles(&r, 0);
    assert_eq!(new.len(), 1);
    assert!(!covers(&s, new[0]).intersects(&covers(&s, existing)), "{:?} overlaps {:?}", covers(&s, new[0]), covers(&s, existing));
    assert!(has_warning(&r, "LABEL_MOVED"), "{r}");
}

#[test]
fn raw_runs_one_engine_command() {
    let mut s = metric();
    let before = count(&s);
    let r = apply(&mut s, json!([{"op": "raw", "command": "circle", "params": {"center": [0, 0], "radius": 50}}]));
    let created = handles(&r, 0);
    assert_eq!(created.len(), 1);
    assert_eq!(count(&s), before + 1);
    assert!(matches!(&s.doc().unwrap().entity(created[0]).unwrap().kind, EntityKind::Circle(c) if c.radius == 50.0));
}

#[test]
fn raw_refuses_a_file_command_under_remote_input() {
    let mut s = metric();
    let before = s.state().unwrap().doc.clone();
    let ops = json!({"ops": [grid(), {"op": "raw", "command": "save", "params": {}}]});
    let e = with_remote_input(|| s.execute("arch.apply", &ops)).unwrap_err();
    assert!(e.to_string().contains(REFUSAL), "{e}");
    assert!(Arc::ptr_eq(&before, &s.state().unwrap().doc));
}

#[test]
fn one_undo_step_per_batch() {
    let mut s = metric();
    s.execute("circle", &json!({"center": [0, 0], "radius": 1})).unwrap();
    let (entities, steps) = (count(&s), undo_len(&s));
    apply(&mut s, json!([grid(), {"op": "text", "at": [0, -3000], "text": "PLAN"}]));
    assert_eq!(undo_len(&s), steps + 1);
    s.undo().unwrap();
    assert_eq!(count(&s), entities);
}

#[test]
fn a_failed_batch_leaves_drawing_and_undo_untouched() {
    let mut s = metric();
    s.execute("circle", &json!({"center": [0, 0], "radius": 1})).unwrap();
    let snapshot = |s: &Session| (count(s), s.doc().unwrap().model.handles(), undo_len(s), s.doc().unwrap().layers.clone(), clayer(s));
    let before = snapshot(&s);
    let ops = json!({"ops": [
        grid(),
        {"op": "raw", "command": "circle", "params": {"center": [100, 100], "radius": 50}},
        {"op": "text", "at": [0, -3000], "text": "PLAN"},
        {"op": "dims", "points": [[0, 0]], "offset": 100},
    ]});
    let e = s.execute("arch.apply", &ops).unwrap_err();
    assert!(e.to_string().contains("op 3"), "{e}");
    assert_eq!(snapshot(&s), before);
}

#[test]
fn unknown_op_field_is_refused() {
    let mut s = metric();
    let e = s.execute("arch.apply", &json!({"ops": [{"op": "text", "at": [0, 0], "text": "x", "colour": 1}]})).unwrap_err();
    assert!(matches!(e, EngineError::BadParams { .. }), "{e:?}");
    assert!(e.to_string().contains("colour"), "{e}");
}

#[test]
fn results_list_handles_bbox_and_check() {
    let mut s = metric();
    let r = apply(
        &mut s,
        json!([
            grid(),
            {"op": "text", "at": [20000, 9000], "text": "NOTE"},
            {"op": "dims", "points": [[0, 0], [0, 4000]], "offset": 3000},
        ]),
    );
    assert!(!handles(&r, 0).is_empty());
    let bbox = Bounds2::new(
        Vec2::new(r["bbox"][0][0].as_f64().unwrap(), r["bbox"][0][1].as_f64().unwrap()),
        Vec2::new(r["bbox"][1][0].as_f64().unwrap(), r["bbox"][1][1].as_f64().unwrap()),
    );
    for op in 0..3 {
        for h in handles(&r, op) {
            assert!(bbox.expand(1e-6).contains_box(&covers(&s, h)), "op {op} {h:?}: {:?} is outside {bbox:?}", covers(&s, h));
        }
    }
    assert!(r["check"].is_object());
    assert_eq!(r["check"]["findings"], json!([]), "{r}");
    assert!(r["check"]["checked"].as_u64().unwrap() > 0, "the grid's texts and dimensions are checked: {r}");
    assert!(tagged(&s, "wall").is_empty(), "grids, dimensions and text carry no wall tag");
}

#[test]
fn a_huge_batch_result_fits_the_read_limit() {
    let mut s = metric();
    let axes: Vec<f64> = (0..200).map(|i| f64::from(i) * 6000.0).collect();
    let ops: Vec<Value> =
        (0..4).map(|k| json!({"op": "grid", "xs": axes, "ys": axes.iter().map(|y| y + f64::from(k) * 2_000_000.0).collect::<Vec<_>>()})).collect();
    let r = apply(&mut s, json!(ops));
    let size = serde_json::to_string(&r).unwrap().len();
    assert!(size <= 20_000, "{size} bytes");
    let ops = r["ops"].as_array().unwrap();
    assert_eq!(ops.len(), 4, "every op is listed");
    let listed: usize = ops.iter().map(|o| o["handles"].as_array().unwrap().len()).sum();
    let cut: u64 = ops.iter().map(|o| o["dropped"].as_u64().unwrap_or(0)).sum();
    assert!(ops.iter().all(|o| !o["handles"].as_array().unwrap().is_empty()), "each op keeps some of its handles: {}", r["dropped"]);
    assert_eq!(r["dropped"]["handles"].as_u64(), Some(cut), "{}", r["dropped"]);
    assert_eq!(listed as u64 + cut, count(&s) as u64, "the listed and the dropped handles are all the batch drew");
}

#[test]
fn the_batch_check_leaves_the_users_own_dimensions_alone() {
    let mut s = metric();
    s.execute("dimlinear", &json!({"p1": [1000, 1000], "p2": [3000, 1000], "at": [2000, 1500], "text": "2500"})).unwrap();
    let r = apply(&mut s, json!([grid()]));
    assert!(r["check"]["findings"].as_array().unwrap().iter().all(|f| f["code"] != "DIM_MISMATCH"), "{r}");
    let whole = s.execute("drawing.check", &json!({})).unwrap();
    assert!(whole["findings"].as_array().unwrap().iter().any(|f| f["code"] == "DIM_MISMATCH"), "drawing.check still reports it: {whole}");
}

#[test]
fn blank_unitless_drawing_warns_units_assumed() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 0);
    let r = apply(&mut s, json!([{"op": "text", "at": [0, 0], "text": "A"}]));
    assert!(has_warning(&r, "UNITS_ASSUMED"), "{r}");
}

/// The y span of the grid axis drawn at x = 0.
fn axis_at_x0(s: &Session) -> (f64, f64) {
    let (a, b) = lines(&on_layer(s, "A-GRID")).into_iter().find(|(a, b)| a.x == 0.0 && b.x == 0.0).expect("an axis at x = 0");
    (a.y.min(b.y), a.y.max(b.y))
}

fn bubble_radii(s: &Session) -> Vec<f64> {
    on_layer(s, "A-GRID")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.radius),
            _ => None,
        })
        .collect()
}

/// The height of the text op's text `value`.
fn note_height(s: &Session, value: &str) -> f64 {
    on_layer(s, "A-ANNO")
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Text(t) if t.value == value => Some(t.height),
            _ => None,
        })
        .expect("the text was drawn")
}

fn metre() -> Session {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    s
}

fn near(got: f64, want: f64, tol: f64) -> bool {
    (got - want).abs() < tol
}

#[test]
fn defaults_follow_the_units_of_a_metre_drawing() {
    let mut s = metre();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6], "ys": [0, 4]}, {"op": "text", "at": [0, 0], "text": "A"}]));
    let (lo, hi) = axis_at_x0(&s);
    assert!(near(lo, -1.5, 1e-9) && near(hi, 5.5, 1e-9), "axis runs {lo} → {hi}");
    let radii = bubble_radii(&s);
    assert!(!radii.is_empty() && radii.iter().all(|r| near(*r, 0.4, 1e-9)), "{radii:?}");
    assert!(near(note_height(&s, "A"), 0.25, 1e-9));
    assert_scales(&on_layer(&s, "A-DIMS"), 0.25 / 2.5, 1e-12);
}

#[test]
fn defaults_follow_the_scale() {
    let mut s = metric();
    apply(&mut s, json!({"scale": "1:50", "ops": [{"op": "grid", "xs": [0, 6000], "ys": [0, 6000]}, {"op": "text", "at": [0, 0], "text": "A"}]}));
    let (lo, hi) = axis_at_x0(&s);
    assert!(near(lo, -750.0, 1e-9) && near(hi, 6750.0, 1e-9), "axis runs {lo} → {hi}");
    let radii = bubble_radii(&s);
    assert!(!radii.is_empty() && radii.iter().all(|r| near(*r, 200.0, 1e-9)), "{radii:?}");
    assert!(near(note_height(&s, "A"), 125.0, 1e-9));
    assert_scales(&on_layer(&s, "A-DIMS"), 50.0, 1e-9);
}

#[test]
fn explicit_sizes_are_drawing_units() {
    let mut s = metre();
    apply(&mut s, json!([{"op": "text", "at": [0, 0], "text": "A", "height": 0.5}]));
    assert_eq!(note_height(&s, "A"), 0.5);
}

#[test]
fn scale_must_be_in_range() {
    let mut s = metric();
    let before = count(&s);
    let e = s.execute("arch.apply", &json!({"scale": "1:0", "ops": [{"op": "text", "at": [0, 0], "text": "A"}]})).unwrap_err();
    assert!(e.to_string().contains("`scale`"), "{e}");
    assert_eq!(count(&s), before);
}

#[test]
fn units_assumed_states_the_assumption() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 0);
    s.execute("line", &json!({"points": [[0, 0], [500, 0]]})).unwrap();
    let r = apply(&mut s, json!([{"op": "text", "at": [0, 100], "text": "A"}]));
    let message = warning(&r, "UNITS_ASSUMED").unwrap_or_else(|| panic!("no UNITS_ASSUMED in {r}"));
    assert!(message.contains("taken as millimetres"), "{message}");
    assert!(!message.contains("Ask the user"), "{message}");
}

#[test]
fn room_from_two_corners_is_a_rectangle() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "room", "name": "P", "boundary": [[200, 200], [6200, 4200]]}]));
    let area = on_layer(&s, "A-ROOM").iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value == "S = 24,0 m²"));
    assert!(area);
    let rooms = tagged(&s, "room");
    assert_eq!(tag_of(&s, rooms[0]).unwrap()["boundary"], json!([[200.0, 200.0], [6200.0, 200.0], [6200.0, 4200.0], [200.0, 4200.0]]));
}

#[test]
fn room_two_corners_on_a_line_is_refused() {
    let mut s = metric();
    let before = count(&s);
    let e = s.execute("arch.apply", &json!({"ops": [{"op": "room", "name": "P", "boundary": [[0, 0], [5000, 0]]}]})).unwrap_err().to_string();
    assert!(e.contains("the two corners of `boundary` must differ in x and y"), "{e}");
    assert_eq!(count(&s), before);
}

fn room_walls() -> Value {
    json!({"op": "wall", "path": [[0, 0], [4000, 0], [4000, 6000], [0, 6000]], "closed": true, "thickness": 200, "justify": "outside"})
}

#[test]
fn a_closed_wall_reports_its_faces() {
    let mut s = metric();
    let r = apply(&mut s, json!([room_walls()]));
    assert_eq!(r["ops"][0]["faces"], json!({"outer": [[-200.0, -200.0], [4200.0, 6200.0]], "inner": [[0.0, 0.0], [4000.0, 6000.0]]}), "{r}");
}

#[test]
fn a_clockwise_wall_reports_the_same_faces() {
    let mut s = metric();
    let wall = json!({"op": "wall", "path": [[0, 6000], [4000, 6000], [4000, 0], [0, 0]], "closed": true, "thickness": 200, "justify": "outside"});
    let r = apply(&mut s, json!([wall]));
    assert_eq!(r["ops"][0]["faces"], json!({"outer": [[-200.0, -200.0], [4200.0, 6200.0]], "inner": [[0.0, 0.0], [4000.0, 6000.0]]}), "{r}");
}

#[test]
fn an_open_wall_reports_no_faces() {
    let mut s = metric();
    let r = apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [4000, 0]], "thickness": 200}]));
    assert_eq!(r["ops"][0].get("faces"), None, "{r}");
}

#[test]
fn a_room_reports_its_area() {
    let mut s = metric();
    let r = apply(&mut s, json!([room_walls(), {"op": "room", "name": "P", "pick": [2000, 3000]}]));
    assert_eq!(r["ops"][1]["area"], json!(24.0), "{r}");
    assert_eq!(r["ops"][1]["name"], json!("P"), "{r}");
}

/// The values of the texts tagged as rooms, sorted.
fn room_texts(s: &Session) -> Vec<String> {
    let d = s.doc().unwrap();
    let mut v: Vec<String> = tagged(s, "room")
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

fn warning<'a>(r: &'a Value, code: &str) -> Option<&'a str> {
    r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == code).and_then(|w| w["message"].as_str())
}

#[test]
fn redrawing_a_room_replaces_its_labels() {
    let mut s = metric();
    apply(&mut s, json!([room_walls(), {"op": "room", "name": "P", "pick": [2000, 3000]}]));
    let r = apply(&mut s, json!([{"op": "room", "name": "Q", "pick": [2500, 3000]}]));
    assert_eq!(room_texts(&s), ["Q", "S = 24,0 m²"]);
    assert_eq!(r["ops"][0]["id"], json!("r1"), "{r}");
    let message = warning(&r, "ROOM_REPLACED").unwrap_or_else(|| panic!("no ROOM_REPLACED in {r}"));
    assert!(message.contains("`r1`"), "{message}");
}

#[test]
fn a_room_with_a_given_id_replaces_that_room() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "room", "id": "bed1", "name": "A", "boundary": [[0, 0], [3000, 3000]]}]));
    apply(&mut s, json!([{"op": "room", "id": "bed1", "name": "B", "boundary": [[5000, 0], [8000, 3000]]}]));
    assert_eq!(room_texts(&s), ["B", "S = 9,0 m²"]);
}

#[test]
fn a_crowded_text_stays_near_its_spot() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "text", "at": [-3000, -1500], "text": "MMMMMMMMMM", "height": 3000}]));
    let r = apply(&mut s, json!([{"op": "text", "at": [0, 0], "text": "X"}]));
    let x = handles(&r, 0);
    let d = s.doc().unwrap();
    let EntityKind::Text(t) = &d.entity(x[0]).unwrap().kind else { panic!("not a text") };
    assert_eq!(t.insert.xy(), Vec2::new(0.0, 0.0));
    assert!(has_warning(&r, "LABEL_CROWDED"), "{r}");
}

/// Every model-space text as (value, style).
fn text_styles(s: &Session) -> Vec<(String, String)> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.value.clone(), t.style.clone())),
            _ => None,
        })
        .collect()
}

fn add_text_style(s: &mut Session, name: &str, font: &str, family: &str) {
    let style = TextStyle { name: name.into(), font: font.into(), family: family.into(), ..TextStyle::default() };
    s.doc_mut().unwrap().text_styles.push(style);
}

#[test]
fn arch_text_uses_the_vn_style() {
    let mut s = metric();
    apply(
        &mut s,
        json!([grid(), {"op": "text", "at": [20000, 0], "text": "PHÒNG NGỦ"}, {"op": "room", "name": "P", "boundary": [[0, 0], [6000, 4000]]}]),
    );
    let texts = text_styles(&s);
    assert!(texts.iter().any(|(v, _)| v == "PHÒNG NGỦ"), "{texts:?}");
    for label in ["1", "2", "3", "A", "B", "P", "S = 24,0 m²"] {
        assert!(texts.iter().any(|(v, _)| v == label), "no {label:?} in {texts:?}");
    }
    assert!(texts.iter().all(|(_, style)| style == "PICORE-VN"), "{texts:?}");
    let d = s.doc().unwrap();
    let style = d.text_style("PICORE-VN").expect("the style was added");
    assert_eq!(style.font, "arial.ttf");
    assert_eq!(style.family, "Arial");
}

#[test]
fn an_existing_vn_style_is_kept() {
    let mut s = metric();
    add_text_style(&mut s, "PICORE-VN", "times.ttf", "");
    apply(&mut s, json!([{"op": "text", "at": [0, 0], "text": "A"}]));
    let d = s.doc().unwrap();
    assert_eq!(d.text_styles.iter().filter(|t| t.name.eq_ignore_ascii_case("PICORE-VN")).count(), 1);
    assert_eq!(d.text_style("PICORE-VN").unwrap().font, "times.ttf");
}

#[test]
fn a_given_text_style_is_used() {
    let mut s = metric();
    add_text_style(&mut s, "LPC", "romans.shx", "");
    apply(&mut s, json!({"styles": {"text": "LPC"}, "ops": [{"op": "text", "at": [0, 0], "text": "A"}]}));
    assert_eq!(text_styles(&s), [("A".to_string(), "LPC".to_string())]);
}

#[test]
fn a_tcvn3_style_gets_tcvn3_text() {
    let mut s = metric();
    add_text_style(&mut s, "VN3", "VNARIAL.TTF", ".VnArial");
    apply(&mut s, json!({"styles": {"text": "VN3"}, "ops": [{"op": "text", "at": [0, 0], "text": "Phòng ngủ"}]}));
    let texts = text_styles(&s);
    let [(stored, style)] = texts.as_slice() else { panic!("one text expected: {texts:?}") };
    assert_eq!(style, "VN3");
    assert_ne!(stored, "Phòng ngủ");
    assert_eq!(LegacyVi::Tcvn3 { upper: false }.decode(stored), "Phòng ngủ");
}

#[test]
fn a_vni_style_falls_back() {
    let mut s = metric();
    add_text_style(&mut s, "VNI", "VNI-TIME.TTF", "VNI-Times");
    let r = apply(&mut s, json!({"styles": {"text": "VNI"}, "ops": [{"op": "text", "at": [0, 0], "text": "Phòng ngủ"}]}));
    assert_eq!(text_styles(&s), [("Phòng ngủ".to_string(), "PICORE-VN".to_string())]);
    assert!(has_warning(&r, "TEXT_STYLE_FALLBACK"), "{r}");
}

#[test]
fn a_missing_given_style_is_refused() {
    let mut s = metric();
    let before = count(&s);
    let e = s.execute("arch.apply", &json!({"styles": {"text": "NOPE"}, "ops": [{"op": "text", "at": [0, 0], "text": "A"}]})).unwrap_err();
    assert!(e.to_string().contains("text style `NOPE`"), "{e}");
    assert_eq!(count(&s), before);
}

fn layer_props(s: &Session, name: &str) -> (Color, String, Lineweight) {
    let l = s.doc().unwrap().layer(name).unwrap_or_else(|| panic!("no layer {name}")).clone();
    (l.color, l.linetype, l.lineweight)
}

#[test]
fn new_layers_get_linetype_and_lineweight() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "grid", "xs": [0, 8000], "ys": [0, 12000]},
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "opening", "type": "door", "at": [2000, 100], "width": 900},
            {"op": "opening", "type": "window", "at": [100, 6000], "width": 1200},
            {"op": "room", "name": "P", "boundary": [[200, 200], [7800, 11800]]},
            {"op": "dims", "points": [[0, 0], [8000, 0]], "offset": -800},
            {"op": "text", "at": [4000, 6000], "text": "A"},
        ]),
    );
    let (_, grid_lt, grid_lw) = layer_props(&s, "A-GRID");
    assert_eq!((grid_lt.as_str(), grid_lw), ("CENTER", Lineweight::Mm100(18)));
    let (_, wall_lt, wall_lw) = layer_props(&s, "A-WALL");
    assert_eq!((wall_lt.as_str(), wall_lw), ("Continuous", Lineweight::Mm100(50)));
    assert_eq!(layer_props(&s, "A-DOOR").2, Lineweight::Mm100(25));
    assert_eq!(layer_props(&s, "A-WIND").2, Lineweight::Mm100(25));
    assert_eq!(layer_props(&s, "A-DIMS").2, Lineweight::Mm100(18));
    assert!(s.doc().unwrap().linetype("CENTER").is_some());
}

#[test]
fn an_existing_layer_keeps_its_properties() {
    let mut s = metric();
    s.doc_mut().unwrap().layers.push(Layer { name: "A-WALL".into(), color: Color::Index(1), lineweight: Lineweight::Mm100(25), ..Layer::default() });
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200}]));
    let (color, _, lineweight) = layer_props(&s, "A-WALL");
    assert_eq!((color, lineweight), (Color::Index(1), Lineweight::Mm100(25)));
}

/// The linetype scale of every grid axis.
fn axis_ltscales(s: &Session) -> Vec<f64> {
    let d = s.doc().unwrap();
    grid_axes(s).iter().map(|h| d.entity(*h).unwrap().common.ltscale).collect()
}

/// The grid axis lines: grid tags with an `axis`; the grid's bubbles, labels and dimensions have none.
fn grid_axes(s: &Session) -> Vec<Handle> {
    tagged(s, "grid").into_iter().filter(|h| tag_of(s, *h).is_some_and(|t| t.get("axis").is_some())).collect()
}

#[test]
fn grid_lines_scale_their_linetype() {
    let axes = json!({"scale": "1:100", "ops": [{"op": "grid", "xs": [0, 6000], "ys": [0, 4000]}]});
    let mut s = metric();
    apply(&mut s, axes.clone());
    let got = axis_ltscales(&s);
    assert!(!got.is_empty() && got.iter().all(|v| *v == 100.0), "metric: {got:?}");

    let mut s = Session::new();
    s.new_drawing(false);
    apply(&mut s, axes.clone());
    let got = axis_ltscales(&s);
    assert!(!got.is_empty() && got.iter().all(|v| near(*v, 100.0, 1e-9)), "imperial: {got:?}");

    let mut s = metre();
    apply(&mut s, axes);
    let got = axis_ltscales(&s);
    assert!(!got.is_empty() && got.iter().all(|v| near(*v, 0.1, 1e-9)), "metre: {got:?}");
}

fn t1() -> Value {
    json!({"name": "T1", "label": "Tầng 1", "origin": [0, 0], "size": [8000, 12000]})
}

fn house_wall() -> Value {
    json!({"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 200})
}

fn region(name: &str, label: &str, origin: [f64; 2], size: [f64; 2]) -> AgentRegion {
    AgentRegion { name: name.into(), label: label.into(), origin, size }
}

fn regions(s: &Session) -> Vec<AgentRegion> {
    s.doc().unwrap().agent.regions.clone()
}

fn fills(r: &Value) -> Vec<Handle> {
    r["fills"].as_array().unwrap().iter().map(|h| Handle::parse_hex(h.as_str().unwrap()).unwrap()).collect()
}

/// The arch tag of every model-space entity, `None` for an untagged one.
fn all_tags(s: &Session) -> Vec<Option<Value>> {
    s.doc().unwrap().model.iter().map(|e| tag_json(&e.common.xdata)).collect()
}

#[test]
fn region_is_recorded_in_the_drawing() {
    let mut s = metric();
    let r = apply(&mut s, json!({"region": t1(), "ops": [house_wall()]}));
    assert_eq!(regions(&s), vec![region("T1", "Tầng 1", [0.0, 0.0], [8000.0, 12000.0])]);
    assert!(!handles(&r, 0).is_empty(), "{r}");
    let fills = fills(&r);
    assert!(!fills.is_empty(), "{r}");
    for (e, tag) in s.doc().unwrap().model.iter().zip(all_tags(&s)) {
        let tag = tag.unwrap_or_else(|| panic!("untagged {:?}", e.kind));
        if fills.contains(&e.handle) {
            // Fills are redrawn around every batch whatever region their walls are in.
            assert_eq!(tag, json!({"kind": "wall_fill"}));
        } else {
            assert_eq!(tag["region"], "T1", "{tag}");
        }
    }
}

#[test]
fn region_with_the_same_name_is_replaced() {
    let mut s = metric();
    apply(&mut s, json!({"region": t1(), "ops": [house_wall()]}));
    let text = json!({"op": "text", "at": [20000, 0], "text": "A"});
    apply(&mut s, json!({"region": {"name": "T1", "origin": [100, 0], "size": [8000, 12000]}, "ops": [text]}));
    assert_eq!(regions(&s), vec![region("T1", "", [100.0, 0.0], [8000.0, 12000.0])]);
    apply(&mut s, json!({"region": {"name": "T2", "origin": [0, 20000], "size": [1, 1]}, "ops": [text]}));
    apply(&mut s, json!({"region": {"name": "T1", "label": "Tầng 1", "origin": [0, 0], "size": [8000, 12000]}, "ops": [text]}));
    let names: Vec<String> = regions(&s).into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["T1", "T2"], "a new name goes at the end, a known one keeps its place");
}

#[test]
fn grid_dims_and_text_are_tagged_with_ids() {
    let batch = json!([
        {"op": "grid", "xs": [0, 6000], "ys": [0, 6000]},
        {"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800},
        {"op": "text", "at": [0, 0], "text": "A"},
    ]);
    let mut s = metric();
    for n in [1, 2] {
        let r = apply(&mut s, batch.clone());
        for (op, kind, prefix) in [(0, "grid", "g"), (1, "dims", "d"), (2, "text", "t")] {
            let id = format!("{prefix}{n}");
            assert_eq!(r["ops"][op]["id"], id, "{r}");
            let made = handles(&r, op);
            assert!(!made.is_empty(), "{r}");
            for h in made {
                let tag = tag_of(&s, h).unwrap_or_else(|| panic!("{kind} {h:?} is untagged"));
                assert_eq!((&tag["kind"], &tag["id"]), (&json!(kind), &json!(id)), "{tag}");
            }
        }
        assert!(all_tags(&s).iter().all(Option::is_some), "every object the batch drew is tagged");
    }
}

#[test]
fn raw_ops_stay_untagged() {
    let mut s = metric();
    let r = apply(&mut s, json!({"region": t1(), "ops": [{"op": "raw", "command": "line", "params": {"points": [[0, 0], [1, 0]]}}]}));
    let made = handles(&r, 0);
    assert!(!made.is_empty(), "{r}");
    assert!(made.iter().all(|h| tag_of(&s, *h).is_none()), "{r}");
    assert_eq!(regions(&s), vec![region("T1", "Tầng 1", [0.0, 0.0], [8000.0, 12000.0])], "the region is recorded all the same");
}

#[test]
fn a_bad_region_fails_the_batch() {
    let name = "`region.name` must be 1 to 40 characters on one line";
    let label = "`region.label` must be at most 80 characters";
    let size = "`region.size` must be two positive numbers";
    let cases = [
        (json!({"name": "", "origin": [0, 0], "size": [1, 1]}), name),
        (json!({"name": "  ", "origin": [0, 0], "size": [1, 1]}), name),
        (json!({"name": "x".repeat(41), "origin": [0, 0], "size": [1, 1]}), name),
        (json!({"name": "T\n1", "origin": [0, 0], "size": [1, 1]}), name),
        (json!({"name": "T1", "label": "x".repeat(81), "origin": [0, 0], "size": [1, 1]}), label),
        (json!({"name": "T1", "origin": [0, 0], "size": [0, 1]}), size),
        (json!({"name": "T1", "origin": [0, 0], "size": [1, -1]}), size),
        (json!({"name": "T1", "origin": [0, 0], "size": [1, 1e10]}), size),
        (json!({"name": "T1", "origin": [1e10, 0], "size": [1, 1]}), size),
    ];
    for (bad, message) in cases {
        let mut s = metric();
        let before = s.state().unwrap().doc.clone();
        let e = s.execute("arch.apply", &json!({"region": bad, "ops": [house_wall()]})).unwrap_err();
        assert!(e.to_string().contains(message), "{bad}: {e}");
        assert!(Arc::ptr_eq(&before, &s.state().unwrap().doc), "{bad}");
        assert!(regions(&s).is_empty(), "{bad}");
    }
    let mut s = metric();
    apply(&mut s, json!({"region": {"name": "x".repeat(40), "label": "x".repeat(80), "origin": [0, 0], "size": [1, 1]}, "ops": [house_wall()]}));
    assert_eq!(regions(&s).len(), 1);
}

#[test]
fn undo_removes_the_region_of_the_batch() {
    let mut s = metric();
    apply(&mut s, json!({"region": t1(), "ops": [house_wall()]}));
    assert_eq!(regions(&s).len(), 1);
    s.undo().unwrap();
    assert!(regions(&s).is_empty());
}

#[test]
fn agent_summary_counts_tagged_entities_and_names_regions() {
    let mut s = metric();
    s.execute("circle", &json!({"center": [-5000, 0], "radius": 100})).unwrap();
    let r = apply(&mut s, json!({"region": t1(), "ops": [house_wall()]}));
    let summary = agent_summary(s.doc().unwrap());
    assert_eq!(summary.objects, handles(&r, 0).len() + fills(&r).len(), "{r}");
    assert_eq!(summary.objects, count(&s) - 1, "the user's circle is not counted");
    assert_eq!(summary.regions, ["T1"]);

    let raw = json!({"op": "raw", "command": "line", "params": {"points": [[0, 0], [1, 0]]}});
    for i in 0..22 {
        apply(&mut s, json!({"region": {"name": format!("R{i}"), "origin": [0, 0], "size": [1, 1]}, "ops": [raw]}));
    }
    let summary = agent_summary(s.doc().unwrap());
    assert_eq!(summary.regions.len(), 20);
    assert_eq!((summary.regions[0].as_str(), summary.regions[19].as_str()), ("T1", "R18"));
}

/// The tagged entities of `kind` whose tag has this `id`.
fn tagged_id(s: &Session, kind: &str, id: &str) -> Vec<Handle> {
    tagged(s, kind).into_iter().filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id)).collect()
}

/// The tag of the first entity of `kind` and `id`.
fn first_tag(s: &Session, kind: &str, id: &str) -> Value {
    let h = *tagged_id(s, kind, id).first().unwrap_or_else(|| panic!("no {kind} `{id}`"));
    tag_of(s, h).unwrap()
}

#[test]
fn walls_carry_a_drawing_wide_seq() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200}]));
    let r = apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 3000], [5000, 3000]], "thickness": 200},
            {"op": "opening", "type": "door", "wall": "w1", "at": [2000, 0], "width": 900},
        ]),
    );
    assert_eq!(r["ops"][0]["id"], "w2", "{r}");
    assert_eq!(first_tag(&s, "wall", "w1")["seq"], 1);
    assert_eq!(first_tag(&s, "wall", "w2")["seq"], 2);
    let opening = r["ops"][1]["id"].as_str().unwrap().to_string();
    assert_eq!(first_tag(&s, "opening", &opening)["seq"], 3);
}

#[test]
fn opening_tag_keeps_hinge_and_side() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [8000, 0]], "thickness": 200},
            {"op": "opening", "type": "door", "at": [2000, 0], "width": 900, "hinge": "end", "side": "right", "id": "o1"},
            {"op": "opening", "type": "window", "at": [5000, 0], "width": 1200, "id": "o2"},
        ]),
    );
    let door = first_tag(&s, "opening", "o1");
    assert_eq!((&door["hinge"], &door["side"]), (&json!("end"), &json!("right")), "{door}");
    let window = first_tag(&s, "opening", "o2");
    assert_eq!((&window["hinge"], &window["side"]), (&json!("start"), &json!("left")), "{window}");
}

#[test]
fn room_tag_says_how_it_was_made() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "closed": true, "thickness": 200},
            {"op": "room", "name": "P1", "pick": [2000, 2000]},
            {"op": "room", "name": "P2", "boundary": [[10000, 0], [14000, 4000]]},
        ]),
    );
    let picked = first_tag(&s, "room", "r1");
    assert_eq!(picked["source"], "pick", "{picked}");
    assert_eq!(picked["pick"], json!([2000.0, 2000.0]), "{picked}");
    assert_eq!(picked["text_height"], json!(300.0), "{picked}");
    let given = first_tag(&s, "room", "r2");
    assert_eq!(given["source"], "boundary", "{given}");
    assert_eq!(given.get("pick"), None, "{given}");
}

#[test]
fn dims_chain_is_tagged_with_refs() {
    let mut s = metric();
    let r = apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [6000, 0], [6000, 4000], [0, 4000]], "closed": true, "thickness": 200, "justify": "center"},
            {"op": "dims", "points": [[0, 0], [6000, 0]], "offset": -800},
            {"op": "dims", "points": [[0, 0], [3000, -3000]], "offset": 500},
        ]),
    );
    let chain = handles(&r, 1);
    assert!(!chain.is_empty(), "{r}");
    for h in &chain {
        assert!(matches!(s.doc().unwrap().entity(*h).unwrap().kind, EntityKind::Dimension(_)));
        let tag = tag_of(&s, *h).unwrap();
        assert_eq!((&tag["kind"], &tag["id"]), (&json!("dims"), &json!("d1")), "{tag}");
        assert_eq!(tag["points"], json!([[0.0, 0.0], [6000.0, 0.0]]), "{tag}");
        assert_eq!((&tag["offset"], &tag["overall"]), (&json!(-800.0), &json!(false)), "{tag}");
        assert!(tag["text_height"].as_f64().is_some_and(|h| h > 0.0), "{tag}");
        assert_eq!(tag["refs"][0], json!({"wall": "w1", "vertex": 0, "side": "path"}), "{tag}");
        assert_eq!(tag["refs"][1], json!({"wall": "w1", "vertex": 1, "side": "path"}), "{tag}");
    }
    let off = tag_of(&s, handles(&r, 2)[0]).unwrap();
    assert_eq!(off["id"], "d2", "{off}");
    assert_eq!(off["refs"], json!([{"wall": "w1", "vertex": 0, "side": "path"}, null]), "{off}");
}

#[test]
fn grid_axes_are_tagged() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0], "id": "g1"}]));
    let mut tags: Vec<Value> = grid_axes(&s).into_iter().map(|h| tag_of(&s, h).unwrap()).collect();
    tags.sort_by_key(|t| t["axis"].as_str().unwrap().to_string());
    assert_eq!(
        tags,
        [
            json!({"kind": "grid", "id": "g1", "axis": "1", "dir": "x", "at": 0.0}),
            json!({"kind": "grid", "id": "g1", "axis": "2", "dir": "x", "at": 6000.0}),
            json!({"kind": "grid", "id": "g1", "axis": "A", "dir": "y", "at": 0.0}),
        ]
    );
}

#[test]
fn v1_tags_still_read() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200, "id": "w5"}]));
    // Back to a v1 tag: the same fields without `seq`.
    for h in tagged_id(&s, "wall", "w5") {
        let mut tag = tag_of(&s, h).unwrap();
        tag.as_object_mut().unwrap().remove("seq");
        let xdata = vec![RawTag { code: 1001, value: "PICORE_ARCH".into() }, RawTag { code: 1000, value: tag.to_string() }];
        s.doc_mut().unwrap().modify_entity(h, |e| e.common.xdata = xdata).unwrap();
    }
    assert!(tagged_id(&s, "wall", "w5").iter().all(|h| tag_of(&s, *h).unwrap().get("seq").is_none()));
    let r = apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 3000], [5000, 3000]], "thickness": 200},
            {"op": "opening", "type": "door", "wall": "w5", "at": [2000, 0], "width": 900},
        ]),
    );
    let new = r["ops"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(first_tag(&s, "wall", &new)["seq"], 6, "{r}");
    let d = s.doc().unwrap();
    let w5: Vec<(Vec2, Vec2)> = tagged_id(&s, "wall", "w5")
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect();
    for y in [-100.0, 100.0] {
        let across = |(a, b): &&(Vec2, Vec2)| a.y == y && b.y == y && a.x.min(b.x) < 2000.0 && a.x.max(b.x) > 2000.0;
        assert!(!w5.iter().any(|l| across(&l)), "the door cuts face y = {y}: {w5:?}");
        assert!(w5.iter().any(|(a, b)| a.y == y && b.y == y), "face y = {y} is still there: {w5:?}");
    }
}
