//! `arch.apply` building ops: plans with their levels, and the elements drawn on them.

mod common;

use cadcraft_engine::doc::{Entity, EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use common::arch::{apply, apply_err, metric, plan, plan_op, tag_of, tagged};
use serde_json::{Value, json};

fn a_t1() -> Value {
    json!({
        "op": "plan", "id": "A-T1",
        "level": {"id": "L1", "name": "Tầng 1", "elevation": 0, "height": 3600},
        "origin": [0, 0], "extent": [[-3000, -3000], [11000, 15000]],
    })
}

/// The value and alignment point of the TEXT `h`.
fn text_at(s: &cadcraft_engine::Session, h: Handle) -> (String, Vec2, f64) {
    let d = s.doc().unwrap();
    let EntityKind::Text(t) = &d.entity(h).unwrap().kind else { panic!("not a TEXT") };
    (t.value.clone(), t.align_pt.unwrap_or(t.insert).xy(), t.height)
}

fn warned(r: &Value, code: &str) -> bool {
    r["warnings"].as_array().unwrap().iter().any(|w| w["code"] == code)
}

#[test]
fn plan_draws_its_title_and_tags_it() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let titles = tagged(&s, "plan");
    assert_eq!(titles.len(), 1);
    let tag = tag_of(&s, titles[0]).unwrap();
    assert_eq!(tag["id"], "A-T1");
    assert_eq!(tag["discipline"], "arch");
    assert_eq!(tag["origin"], json!([0.0, 0.0]));
    assert_eq!(tag["level"]["height"], 3600.0);
    assert_eq!(tag["base"], Value::Null);
    let (value, at, _) = text_at(&s, titles[0]);
    assert_eq!(value, "MẶT BẰNG TẦNG 1");
    assert!(at.near(Vec2::new(4000.0, -4000.0), 1e-9), "{at:?}");
}

#[test]
fn plans_of_one_level_must_agree() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let other = json!({
        "op": "plan", "id": "S-T1", "discipline": "structure",
        "level": {"id": "L1", "name": "Tầng 1", "elevation": 100, "height": 3600},
        "origin": [20000, 0], "extent": [[17000, -3000], [31000, 15000]],
    });
    let err = apply_err(&mut s, json!([other]));
    assert!(err.contains("level `L1` is at elevation 0 in plan `A-T1`"), "{err}");
}

#[test]
fn two_levels_at_one_elevation_are_refused() {
    let mut s = metric();
    apply(&mut s, json!([plan_op("A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch")]));
    let err = apply_err(&mut s, json!([plan_op("A-T2", ("L2", 0.0, Some(3300.0)), [20000.0, 0.0], "arch")]));
    let want = "levels `L1` and `L2` are both at elevation 0; a plan at that floor reuses level `L1` (same id, name and elevation)";
    assert!(err.contains(want), "{err}");
}

#[test]
fn a_plan_id_is_unique_unless_replaced() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let err = apply_err(&mut s, json!([a_t1()]));
    assert!(err.contains("already in the drawing"), "{err}");
    let mut again = a_t1();
    again["replace"] = json!(true);
    again["title"] = json!("MB TẦNG TRỆT");
    apply(&mut s, json!([again]));
    let titles = tagged(&s, "plan");
    assert_eq!(titles.len(), 1);
    assert_eq!(text_at(&s, titles[0]).0, "MB TẦNG TRỆT");
}

#[test]
fn overlapping_extents_warn() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let r = apply(&mut s, json!([plan_op("A-T2", ("L2", 3600.0, Some(3300.0)), [10000.0, 0.0], "arch")]));
    assert!(warned(&r, "PLAN_OVERLAP"), "{r}");
}

#[test]
fn profile_lists_the_plans() {
    let mut s = metric();
    let empty = s.execute("drawing.profile", &json!({})).unwrap();
    assert!(empty.get("building").is_none(), "{empty}");
    apply(&mut s, json!([a_t1()]));
    let p = s.execute("drawing.profile", &json!({})).unwrap();
    let first = &p["building"]["plans"][0];
    assert_eq!(first["id"], "A-T1");
    assert_eq!(first["elevation"], 0.0);
    assert_eq!(first["height"], 3600.0);
}

#[test]
fn plan_title_scales_with_units() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    let metres = json!({
        "op": "plan", "id": "A-T1",
        "level": {"id": "L1", "name": "Tầng 1", "elevation": 0, "height": 3.6},
        "origin": [0, 0], "extent": [[-3, -3], [11, 15]],
    });
    apply(&mut s, json!([metres]));
    let (_, _, height) = text_at(&s, tagged(&s, "plan")[0]);
    assert!((height - 0.5).abs() < 1e-12, "{height}");
}

/// The tag of the first object tagged as `kind` with `id`.
fn tag_with_id(s: &cadcraft_engine::Session, kind: &str, id: &str) -> Value {
    tagged(s, kind).into_iter().map(|h| tag_of(s, h).unwrap()).find(|t| t["id"] == id).unwrap_or_else(|| panic!("no {kind} `{id}`"))
}

fn plan_t1(s: &mut cadcraft_engine::Session) {
    plan(s, "A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch");
}

#[test]
fn wall_tag_carries_plan_and_heights() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [8000, 0]], "thickness": 220, "height": 3000, "id": "w1"}]));
    let tag = tag_with_id(&s, "wall", "w1");
    assert_eq!(tag["plan"], "A-T1");
    assert_eq!(tag["base"], 0.0);
    assert_eq!(tag["height"], 3000.0);
}

#[test]
fn wall_without_height_stores_null() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [8000, 0]], "thickness": 220, "id": "w1"}]));
    let tag = tag_with_id(&s, "wall", "w1");
    assert_eq!(tag["height"], Value::Null);
    assert!(tag.as_object().unwrap().contains_key("height"), "{tag}");
}

#[test]
fn wall_outside_every_plan_has_no_plan() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[50000, 0], [52000, 0]], "thickness": 220, "id": "w1"}]));
    let tag = tag_with_id(&s, "wall", "w1");
    assert_eq!(tag["plan"], Value::Null);
    assert!(tag.as_object().unwrap().contains_key("plan"), "{tag}");
}

#[test]
fn wall_with_an_unknown_plan_fails() {
    let mut s = metric();
    plan_t1(&mut s);
    let err = apply_err(&mut s, json!([{"op": "wall", "path": [[0, 0], [8000, 0]], "thickness": 220, "plan": "X"}]));
    assert!(err.contains("there is no plan `X` in the drawing"), "{err}");
}

#[test]
fn opening_heights_default_by_type() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [9000, 0]], "thickness": 220},
            {"op": "opening", "type": "door", "at": [1500, 0], "width": 900, "id": "D"},
            {"op": "opening", "type": "window", "at": [4000, 0], "width": 1200, "id": "W"},
            {"op": "opening", "type": "window", "at": [7000, 0], "width": 1200, "sill": 1200, "head": 2400, "id": "W2"},
        ]),
    );
    let heights = |id: &str| {
        let t = tag_with_id(&s, "opening", id);
        (t["sill"].as_f64().unwrap(), t["head"].as_f64().unwrap())
    };
    assert_eq!(heights("D"), (0.0, 2200.0));
    assert_eq!(heights("W"), (900.0, 2200.0));
    assert_eq!(heights("W2"), (1200.0, 2400.0));
}

#[test]
fn head_must_be_above_sill() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [9000, 0]], "thickness": 220}]));
    let err = apply_err(&mut s, json!([{"op": "opening", "type": "window", "at": [4000, 0], "width": 1200, "sill": 2200, "head": 900}]));
    assert!(err.contains("opening `head` must be above `sill`"), "{err}");
}

#[test]
fn grid_axes_are_tagged() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4000]}]));
    let axes: Vec<Value> = tagged(&s, "grid").into_iter().map(|h| tag_of(&s, h).unwrap()).filter(|t| t.get("axis").is_some()).collect();
    assert_eq!(axes.len(), 4);
    let x2 = axes.iter().find(|t| t["dir"] == "x" && t["at"] == 6000.0).expect("the axis at x 6000");
    assert_eq!(x2["id"], "g1");
    assert_eq!(x2["axis"], "2");
}

/// How far grid `g1`'s axes reach below its lowest level axis and left of its leftmost upright one.
fn grid_reach(s: &cadcraft_engine::Session) -> (f64, f64) {
    let d = s.doc().unwrap();
    let mut low = (f64::INFINITY, f64::INFINITY);
    for h in tagged(s, "grid") {
        let tag = tag_of(s, h).unwrap();
        let Some(EntityKind::Line(l)) = d.entity(h).map(|e| &e.kind) else { continue };
        match tag["dir"].as_str() {
            Some("x") => low.0 = low.0.min(l.a.y.min(l.b.y)),
            Some("y") => low.1 = low.1.min(l.a.x.min(l.b.x)),
            _ => {}
        }
    }
    (-low.0, -low.1)
}

fn grid_extend_warning(r: &Value) -> Option<String> {
    let warnings = r["warnings"].as_array().unwrap();
    warnings.iter().find(|w| w["code"] == "GRID_EXTEND_RAISED").and_then(|w| w["message"].as_str()).map(str::to_owned)
}

#[test]
fn grid_bubbles_at_a_corner_do_not_touch() {
    let mut s = metric();
    let r = apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4000], "extend": 0, "bubble": 300, "dims": false}]));
    assert_eq!(grid_reach(&s), (150.0, 150.0), "{r}");
    assert_eq!(grid_extend_warning(&r).as_deref(), Some("grid g1: extend raised to 150 so the bubbles at its corners do not touch"), "{r}");
}

#[test]
fn grid_default_extend_is_unchanged_and_not_warned() {
    let mut s = metric();
    let r = apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4000]}]));
    assert_eq!(grid_reach(&s), (1500.0, 1500.0));
    assert_eq!(grid_extend_warning(&r), None, "{r}");
}

/// The grid of the live run that put the overall dimension texts over the middle bubbles.
fn grid_500(dims: bool) -> Value {
    json!({"scale": "1:100", "ops": [{
        "op": "grid", "xs": [0, 6000, 12000], "ys": [0, 6000, 12000],
        "extend": 500, "bubble": 300, "bubbles": "both", "dims": dims,
    }]})
}

#[test]
fn grid_dimensions_clear_the_bubbles() {
    let mut s = metric();
    let r = apply(&mut s, grid_500(true));
    assert_eq!(grid_reach(&s), (1500.0, 1500.0), "{r}");
    assert_eq!(grid_extend_warning(&r).as_deref(), Some("grid g1: extend raised to 1500 so its dimensions clear the bubbles"), "{r}");
    let check = s.execute("drawing.check", &json!({"rules": ["TEXT_OVERLAP"]})).unwrap();
    let overlaps: Vec<&Value> = check["findings"].as_array().unwrap().iter().filter(|f| f["code"] == "TEXT_OVERLAP").collect();
    assert!(overlaps.is_empty(), "{check}");
}

#[test]
fn grid_without_dimensions_keeps_the_corner_raise_only() {
    let mut s = metric();
    let r = apply(&mut s, grid_500(false));
    assert_eq!(grid_reach(&s), (500.0, 500.0), "{r}");
    assert_eq!(grid_extend_warning(&r), None, "{r}");
}

#[test]
fn grid_default_extend_with_dimensions_at_1_100_is_not_warned() {
    let mut s = metric();
    let r = apply(&mut s, json!({"scale": "1:100", "ops": [{"op": "grid", "xs": [0, 6000, 12000], "ys": [0, 6000, 12000], "dims": true}]}));
    assert_eq!(grid_reach(&s), (1500.0, 1500.0), "{r}");
    assert_eq!(grid_extend_warning(&r), None, "{r}");
}

#[test]
fn unknown_op_and_field_errors_name_them() {
    let mut s = metric();
    let err = s.execute("arch.apply", &json!({"ops": [{"op": "column2"}]})).unwrap_err().to_string();
    assert!(err.contains("op 0: unknown variant `column2`"), "{err}");
    let wall = json!({"ops": [{"op": "wall", "path": [[0, 0], [1000, 0]], "thickness": 200, "heigth": 1}]});
    let err = s.execute("arch.apply", &wall).unwrap_err().to_string();
    assert!(err.contains("op 0: unknown field `heigth`"), "{err}");
}

/// The objects tagged as `kind`.
fn entities(s: &cadcraft_engine::Session, kind: &str) -> Vec<Entity> {
    let d = s.doc().unwrap();
    tagged(s, kind).into_iter().map(|h| d.entity(h).unwrap().as_ref().clone()).collect()
}

fn outline(es: &[Entity]) -> Vec<Vec2> {
    let lw: Vec<Vec<Vec2>> = es
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.closed => Some(p.vertices.iter().map(|v| v.p).collect()),
            _ => None,
        })
        .collect();
    assert_eq!(lw.len(), 1, "one closed outline");
    lw[0].clone()
}

fn solid_hatches(es: &[Entity]) -> usize {
    es.iter().filter(|e| matches!(&e.kind, EntityKind::Hatch(h) if h.solid)).count()
}

#[test]
fn column_draws_outline_and_poche() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [220, 220]}]));
    let es = entities(&s, "column");
    let corners = outline(&es);
    assert_eq!(corners.len(), 4);
    for want in [[-110.0, -110.0], [110.0, -110.0], [110.0, 110.0], [-110.0, 110.0]] {
        assert!(corners.iter().any(|c| c.near(Vec2::new(want[0], want[1]), 1e-9)), "{want:?} in {corners:?}");
    }
    assert_eq!(solid_hatches(&es), 1);
    assert!(es.iter().all(|e| e.common.layer == "A-COLS"), "every part on A-COLS");
    let tag = tag_of(&s, tagged(&s, "column")[0]).unwrap();
    assert_eq!(tag["size"], json!([220.0, 220.0]));
    assert_eq!(tag["shape"], "rect");
    assert_eq!(tag["id"], "c1");
}

#[test]
fn round_column() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [300]}]));
    let es = entities(&s, "column");
    let circles: Vec<f64> = es
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.radius),
            _ => None,
        })
        .collect();
    assert_eq!(circles, [150.0]);
    assert_eq!(solid_hatches(&es), 1);
    assert_eq!(tag_of(&s, tagged(&s, "column")[0]).unwrap()["shape"], "round");
}

#[test]
fn rotated_column() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [220, 220], "angle": 45}]));
    let corners = outline(&entities(&s, "column"));
    assert!(corners.iter().any(|c| c.near(Vec2::new(0.0, 155.563), 0.001)), "{corners:?}");
}

/// The tagged wall lines lying on y = `y`, as their x spans.
fn wall_lines_on(s: &cadcraft_engine::Session, y: f64) -> Vec<(f64, f64)> {
    entities(s, "wall")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) if (l.a.y - y).abs() < 1e-6 && (l.b.y - y).abs() < 1e-6 => Some((l.a.x.min(l.b.x), l.a.x.max(l.b.x))),
            _ => None,
        })
        .collect()
}

#[test]
fn column_cuts_the_wall_under_it() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[-2000, 0], [2000, 0]], "thickness": 220}]));
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [300, 300]}]));
    for y in [110.0, -110.0] {
        for (a, b) in wall_lines_on(&s, y) {
            assert!(b <= -150.0 + 1e-6 || a >= 150.0 - 1e-6, "[{a}, {b}] on y = {y} runs into the column");
        }
    }
    assert_eq!(wall_lines_on(&s, 110.0).len(), 2);
}

#[test]
fn column_keeps_the_wall_fill() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[-2000, 0], [2000, 0]], "thickness": 220}]));
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [300, 300]}]));
    let fills = entities(&s, "wall_fill");
    assert_eq!(fills.len(), 2, "one fill each side of the column");
    let d = s.doc().unwrap();
    for f in &fills {
        let b = cadcraft_engine::doc::entity_bounds(d, f, 0);
        assert!(b.max.x <= -150.0 + 1e-6 || b.min.x >= 150.0 - 1e-6, "a wall fill runs into the column: {b:?}");
    }
}

#[test]
fn column_on_a_structure_plan_uses_s_cols() {
    let mut s = metric();
    common::arch::plan(&mut s, "S-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "structure");
    // A structure plan takes a column's size only from the member schedule.
    let schedule = json!({
        "op": "schedule", "kind": "members", "at": [20000, 0],
        "source": {"system": "ubotbuild", "project_id": 1, "jobs": ["1"], "calculation_ids": [], "reviewed": false},
        "rows": [{"key": "C1", "cells": {"member": "column", "b": 220, "h": 220, "concrete": "B20", "rebar": "4Ø16", "element": "C1", "module": "M"}}],
    });
    apply(&mut s, json!([schedule, {"op": "column", "at": [0, 0], "mark": "C1"}]));
    let (marks, body): (Vec<Entity>, Vec<Entity>) = entities(&s, "column").into_iter().partition(|e| matches!(e.kind, EntityKind::Text(_)));
    assert!(body.len() == 2 && body.iter().all(|e| e.common.layer == "S-COLS"), "{body:?}");
    assert!(marks.len() == 1 && marks[0].common.layer == "S-ANNO", "{marks:?}");
}

#[test]
fn a_member_table_counts_columns_drawn_after_it() {
    let mut s = metric();
    common::arch::plan(&mut s, "S-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "structure");
    let schedule = json!({
        "op": "schedule", "kind": "members", "at": [20000, 0],
        "source": {"system": "ubotbuild", "project_id": 1, "jobs": ["1"], "calculation_ids": [], "reviewed": false},
        "rows": [{"key": "C1", "cells": {"member": "column", "b": 220, "h": 220, "concrete": "B20", "rebar": "4Ø16", "element": "C1", "module": "M"}}],
    });
    apply(&mut s, json!([schedule]));
    let counts = |s: &cadcraft_engine::Session| -> Vec<String> {
        entities(s, "schedule")
            .into_iter()
            .filter_map(|e| match e.kind {
                EntityKind::Text(t) if t.value.chars().all(|c| c.is_ascii_digit()) => Some(t.value),
                _ => None,
            })
            .collect()
    };
    assert_eq!(counts(&s), ["0"]);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "mark": "C1"}, {"op": "column", "at": [6000, 0], "mark": "C1"}]));
    assert_eq!(counts(&s), ["2"], "the columns drawn after the table are counted");
}

#[test]
fn column_size_shapes() {
    let mut s = metric();
    plan_t1(&mut s);
    let err = apply_err(&mut s, json!([{"op": "column", "at": [0, 0], "size": [1, 2, 3]}]));
    assert!(err.contains("[width, depth] or [diameter]"), "{err}");
    let err = apply_err(&mut s, json!([{"op": "column", "at": [0, 0], "size": [1, 2], "shape": "round"}]));
    assert!(err.contains("`shape` round needs one `size` value"), "{err}");
}

#[test]
fn column_in_metres() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [0.22, 0.22]}]));
    let corners = outline(&entities(&s, "column"));
    assert!(corners.iter().all(|c| (c.x.abs() - 0.11).abs() < 1e-9 && (c.y.abs() - 0.11).abs() < 1e-9), "{corners:?}");
}

#[test]
fn a_wall_drawn_after_a_column_is_cut_by_it() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [300, 300]}]));
    apply(&mut s, json!([{"op": "wall", "path": [[-2000, 0], [2000, 0]], "thickness": 220}]));
    for y in [110.0, -110.0] {
        for (a, b) in wall_lines_on(&s, y) {
            assert!(b <= -150.0 + 1e-6 || a >= 150.0 - 1e-6, "[{a}, {b}] on y = {y} runs into the column");
        }
    }
    assert_eq!(wall_lines_on(&s, 110.0).len(), 2);
}

#[test]
fn a_wall_ending_in_a_column_is_clean() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [3000, 0], "size": [300, 300]}]));
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [3000, 0]], "thickness": 220}]));
    let r = s.execute("drawing.check", &json!({})).unwrap();
    // The end at [0, 0] does stand free; only the end in the column must be clean.
    let at_column = |f: &&Value| f["at"][0].as_f64().is_some_and(|x| x > 2000.0);
    let found: Vec<&Value> =
        r["findings"].as_array().unwrap().iter().filter(|f| f["code"] == "WALL_GAP" || (f["code"] == "WALL_END_FREE" && at_column(f))).collect();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn room_pick_goes_round_a_column() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "thickness": 200, "closed": true},
            {"op": "column", "at": [0, 0], "size": [300, 300]},
            {"op": "room", "name": "P", "pick": [2000, 2000]},
        ]),
    );
    let area = tagged(&s, "room").into_iter().find_map(|h| tag_of(&s, h).unwrap()["area"].as_f64()).unwrap();
    assert!((area - 14.4375).abs() < 1e-3, "{area}");
}

/// Every tagged wall line on y = ±`face` stays out of the column spanning x in ±`half`, and the
/// face on y = `face` is in two pieces.
fn assert_cut_by_column(s: &cadcraft_engine::Session, face: f64, half: f64) {
    for y in [face, -face] {
        for (a, b) in wall_lines_on(s, y) {
            assert!(b <= -half + 1e-6 || a >= half - 1e-6, "[{a}, {b}] on y = {y} runs into the column");
        }
    }
    assert_eq!(wall_lines_on(s, face).len(), 2, "{:?}", wall_lines_on(s, face));
}

#[test]
fn an_edited_wall_stays_cut_by_its_column() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "id": "w1", "path": [[-2000, 0], [2000, 0]], "thickness": 220}]));
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [400, 400]}]));
    apply(&mut s, json!([{"op": "edit", "kind": "wall", "id": "w1", "thickness": 300}]));
    assert_cut_by_column(&s, 150.0, 200.0);
}

#[test]
fn a_moved_wall_is_cut_by_the_column_it_reaches() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "id": "w1", "path": [[-2000, 1000], [2000, 1000]], "thickness": 220}]));
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [400, 400]}]));
    apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w1", "by": [0, -1000]}]));
    assert_cut_by_column(&s, 110.0, 200.0);
}

#[test]
fn an_adopted_wall_is_cut_by_the_column_in_it() {
    use cadcraft_engine::doc::geom::PolyVertex;
    use cadcraft_engine::doc::{Common, LwPolyline, Space};
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [0, 0], "size": [300, 300]}]));
    let corners = [[-2000.0, -110.0], [2000.0, -110.0], [2000.0, 110.0], [-2000.0, 110.0]];
    let vertices = corners.iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    let outline = EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
    s.doc_mut().unwrap().add(&Space::Model, Common { layer: "A-WALL".into(), ..Common::default() }, outline).unwrap();
    let r = apply(&mut s, json!([{"op": "adopt", "at": [-1000, 0]}]));
    assert_eq!(r["ops"][0]["adopted"].as_array().map(Vec::len), Some(1), "{r}");
    assert_cut_by_column(&s, 110.0, 150.0);
}

#[test]
fn beam_draws_two_hidden_lines() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "beam", "path": [[0, 0], [6000, 0]], "width": 220, "depth": 400}]));
    let es = entities(&s, "beam");
    let mut sides: Vec<(f64, f64, f64)> = es
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) if (l.a.y - l.b.y).abs() < 1e-9 => Some((l.a.y, l.a.x.min(l.b.x), l.a.x.max(l.b.x))),
            _ => None,
        })
        .collect();
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(sides, [(-110.0, 0.0, 6000.0), (110.0, 0.0, 6000.0)], "{es:?}");
    assert!(es.iter().all(|e| e.common.layer == "S-BEAM"), "every side on S-BEAM");
    assert_eq!(s.doc().unwrap().layer("S-BEAM").unwrap().linetype, "HIDDEN");
    let tag = tag_of(&s, tagged(&s, "beam")[0]).unwrap();
    assert_eq!(tag["top"], json!(0.0));
    assert_eq!(tag["mark"], Value::Null);
    assert_eq!(tag["id"], "d1");
}

#[test]
fn beam_needs_two_points() {
    let mut s = metric();
    plan_t1(&mut s);
    let err = apply_err(&mut s, json!([{"op": "beam", "path": [[0, 0], [0, 0]], "width": 220, "depth": 400}]));
    assert!(err.contains("two different points"), "{err}");
}

#[test]
fn beam_needs_its_section() {
    let mut s = metric();
    plan_t1(&mut s);
    let err = apply_err(&mut s, json!([{"op": "beam", "path": [[0, 0], [6000, 0]], "width": 220}]));
    assert!(err.contains("needs `width` and `depth`"), "{err}");
}

/// The closed LWPOLYLINEs tagged `slab`, as their corners and entity linetype.
fn slab_rings(s: &cadcraft_engine::Session) -> Vec<(Vec<Vec2>, String)> {
    entities(s, "slab")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.closed => Some((p.vertices.iter().map(|v| v.p).collect(), e.common.linetype.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn slab_from_two_corners() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "slab", "boundary": [[0, 0], [8000, 12000]]}]));
    let rings = slab_rings(&s);
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].0.len(), 4);
    assert!(entities(&s, "slab").iter().all(|e| e.common.layer == "A-SLAB"));
    assert!(!s.doc().unwrap().layer("A-SLAB").unwrap().plot, "the arch slab layer does not plot");
    let tag = tag_of(&s, tagged(&s, "slab")[0]).unwrap();
    assert_eq!(tag["thickness"], json!(120.0));
    assert_eq!(tag["top"], json!(0.0));
}

#[test]
fn slab_on_a_structure_plan_is_plotted() {
    let mut s = metric();
    plan(&mut s, "S-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "structure");
    apply(&mut s, json!([{"op": "slab", "boundary": [[0, 0], [8000, 12000]]}]));
    assert!(entities(&s, "slab").iter().all(|e| e.common.layer == "S-SLAB"));
    assert!(s.doc().unwrap().layer("S-SLAB").unwrap().plot);
}

#[test]
fn slab_from_walls_takes_the_outer_faces() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(
        &mut s,
        json!([{"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "thickness": 220, "justify": "inside", "closed": true}]),
    );
    apply(&mut s, json!([{"op": "slab", "from_walls": true, "plan": "A-T1"}]));
    let tag = tag_of(&s, tagged(&s, "slab")[0]).unwrap();
    let pts: Vec<Vec2> = tag["boundary"].as_array().unwrap().iter().map(|p| Vec2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect();
    let (lo, hi) = pts.iter().fold((Vec2::new(f64::MAX, f64::MAX), Vec2::new(f64::MIN, f64::MIN)), |(lo, hi), p| {
        (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)))
    });
    assert!(lo.near(Vec2::new(0.0, 0.0), 1e-6) && hi.near(Vec2::new(8000.0, 12000.0), 1e-6), "{pts:?}");
}

#[test]
fn slab_hole_draws_outline_and_cross() {
    let mut s = metric();
    plan_t1(&mut s);
    let hole = json!([[1000, 1000], [3000, 1000], [3000, 4000], [1000, 4000]]);
    apply(&mut s, json!([{"op": "slab", "boundary": [[0, 0], [8000, 12000]], "holes": [hole]}]));
    let dashed: Vec<Vec<Vec2>> = slab_rings(&s).into_iter().filter(|(_, lt)| lt == "DASHED").map(|(r, _)| r).collect();
    assert_eq!(dashed.len(), 1);
    assert_eq!(dashed[0].len(), 4);
    let lines: Vec<(Vec2, Vec2)> = entities(&s, "slab")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect();
    let has = |a: [f64; 2], b: [f64; 2]| {
        let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
        lines.iter().any(|(p, q)| (p.near(a, 1e-9) && q.near(b, 1e-9)) || (p.near(b, 1e-9) && q.near(a, 1e-9)))
    };
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(has([1000.0, 1000.0], [3000.0, 4000.0]) && has([3000.0, 1000.0], [1000.0, 4000.0]), "{lines:?}");
}

#[test]
fn slab_hole_outside_is_refused() {
    let mut s = metric();
    plan_t1(&mut s);
    let hole = json!([[7000, 1000], [9000, 1000], [9000, 3000], [7000, 3000]]);
    let err = apply_err(&mut s, json!([{"op": "slab", "boundary": [[0, 0], [8000, 12000]], "holes": [hole]}]));
    assert!(err.contains("hole 0 is not inside the slab"), "{err}");
}

#[test]
fn slab_points_are_capped() {
    let mut s = metric();
    plan_t1(&mut s);
    let ring: Vec<[f64; 2]> = (0..401)
        .map(|i| {
            let a = std::f64::consts::TAU * f64::from(i) / 401.0;
            [4000.0 + 3000.0 * a.cos(), 6000.0 + 3000.0 * a.sin()]
        })
        .collect();
    let err = apply_err(&mut s, json!([{"op": "slab", "boundary": ring}]));
    assert!(err.contains("at most 400 points"), "{err}");
}

#[test]
fn slab_from_walls_without_walls() {
    let mut s = metric();
    plan_t1(&mut s);
    let err = apply_err(&mut s, json!([{"op": "slab", "from_walls": true, "plan": "A-T1"}]));
    assert!(err.contains("no closed loop of walls around plan `A-T1`"), "{err}");
}

#[test]
fn slab_from_open_walls_is_refused() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000]], "thickness": 220}]));
    let err = apply_err(&mut s, json!([{"op": "slab", "from_walls": true, "plan": "A-T1"}]));
    assert!(err.contains("no closed loop of walls around plan `A-T1` to take as the slab"), "{err}");
}

fn plan_3500(s: &mut cadcraft_engine::Session) {
    plan(s, "A-T1", ("L1", 0.0, Some(3500.0)), [0.0, 0.0], "arch");
}

/// The stair's riser lines: those across the run, `width` long and square to it, as (y, linetype).
fn riser_lines(s: &cadcraft_engine::Session, width: f64) -> Vec<(f64, String)> {
    entities(s, "stair")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) if (l.a.y - l.b.y).abs() < 1e-9 && ((l.a.x - l.b.x).abs() - width).abs() < 1e-9 => {
                Some((l.a.y, e.common.linetype.clone()))
            }
            _ => None,
        })
        .collect()
}

fn stair_texts(s: &cadcraft_engine::Session) -> Vec<String> {
    entities(s, "stair")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn straight_stair_counts_its_risers() {
    let mut s = metric();
    plan_3500(&mut s);
    apply(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000}]));
    let tag = tag_of(&s, tagged(&s, "stair")[0]).unwrap();
    assert_eq!(tag["risers"], 20);
    assert_eq!(tag["riser"], json!(175.0));
    let first = entities(&s, "stair")
        .into_iter()
        .find_map(|e| match e.kind {
            EntityKind::LwPolyline(p) if p.closed => Some(p.vertices.iter().map(|v| v.p).collect::<Vec<_>>()),
            _ => None,
        })
        .unwrap();
    let bb = cadcraft_engine::geom::Bounds2::from_points(first.iter().copied());
    assert!(bb.min.near(Vec2::new(500.0, 0.0), 1e-6) && bb.max.near(Vec2::new(1500.0, 4940.0), 1e-6), "{bb:?}");
    let risers = riser_lines(&s, 1000.0);
    assert_eq!(risers.len(), 20, "{risers:?}");
    let above: Vec<&(f64, String)> = risers.iter().filter(|(y, _)| *y > 1560.0).collect();
    assert_eq!(above.len(), 13, "{risers:?}");
    assert!(above.iter().all(|(_, lt)| lt == "HIDDEN"), "{risers:?}");
    assert!(risers.iter().filter(|(y, _)| *y <= 1560.0).all(|(_, lt)| lt != "HIDDEN"), "{risers:?}");
    assert!(stair_texts(&s).contains(&"LÊN".to_string()));
}

#[test]
fn u_stair_with_a_half_landing() {
    let mut s = metric();
    plan_3500(&mut s);
    apply(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000, "landings": [{"at": 10, "turn": 180}]}]));
    let d = s.doc().unwrap();
    let bb = entities(&s, "stair")
        .iter()
        .filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)))
        .fold(cadcraft_engine::geom::Bounds2::EMPTY, |b, e| b.union(&cadcraft_engine::doc::entity_bounds(d, e, 0)));
    assert!(bb.min.near(Vec2::new(-500.0, 0.0), 1e-6) && bb.max.near(Vec2::new(1500.0, 3340.0), 1e-6), "{bb:?}");
}

#[test]
fn show_top_is_all_solid() {
    let mut s = metric();
    plan_3500(&mut s);
    apply(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000, "show": "top"}]));
    assert!(entities(&s, "stair").iter().all(|e| e.common.linetype != "HIDDEN"));
    assert!(stair_texts(&s).contains(&"XUỐNG".to_string()));
}

#[test]
fn stair_needs_a_rise() {
    let mut s = metric();
    plan(&mut s, "A-T1", ("L1", 0.0, None), [0.0, 0.0], "arch");
    let err = apply_err(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000}]));
    assert!(err.contains("needs the height of level"), "{err}");
}

#[test]
fn landing_at_out_of_range() {
    let mut s = metric();
    plan_3500(&mut s);
    let err = apply_err(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000, "landings": [{"at": 25, "turn": 0}]}]));
    assert!(err.contains("landings"), "{err}");
}

/// The INSERTs tagged as fixtures, as (block, scale, layer).
fn fixture_inserts(s: &cadcraft_engine::Session) -> Vec<(String, [f64; 3], String)> {
    entities(s, "fixture")
        .into_iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) => Some((i.block.clone(), [i.scale.x, i.scale.y, i.scale.z], e.common.layer.clone())),
            _ => None,
        })
        .collect()
}

/// Makes block `name` of one line in the drawing.
fn make_block(s: &mut cadcraft_engine::Session, name: &str) {
    let h = s.execute("line", &json!({"points": [[0, 0], [500, 0]]})).unwrap()["handles"][0].clone();
    s.execute("-block", &json!({"name": name, "base": [0, 0], "handles": [h]})).unwrap();
}

#[test]
fn fixture_inserts_a_builtin_block_once() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "fixture", "symbol": "wc", "at": [1000, 1000]}, {"op": "fixture", "symbol": "wc", "at": [3000, 1000]}]));
    let d = s.doc().unwrap();
    assert_eq!(d.blocks.keys().filter(|k| k.eq_ignore_ascii_case("PICORE_WC")).count(), 1);
    let inserts = fixture_inserts(&s);
    assert_eq!(inserts.len(), 2, "{inserts:?}");
    assert!(inserts.iter().all(|(b, _, layer)| b == "PICORE_WC" && layer == "P-SANR-FIXT"), "{inserts:?}");
    let tag = tag_of(&s, tagged(&s, "fixture")[0]).unwrap();
    assert_eq!(tag["symbol"], "wc");
}

#[test]
fn fixture_prefers_a_block_in_the_drawing() {
    let mut s = metric();
    make_block(&mut s, "MY_SINK");
    apply(&mut s, json!([{"op": "fixture", "symbol": "MY_SINK", "at": [0, 0]}]));
    let inserts = fixture_inserts(&s);
    assert_eq!(inserts.len(), 1, "{inserts:?}");
    assert_eq!(inserts[0].0, "MY_SINK");
    assert_eq!(inserts[0].1, [1.0, 1.0, 1.0]);
}

#[test]
fn fixture_block_named_like_a_builtin_wins() {
    let mut s = metric();
    make_block(&mut s, "wc");
    apply(&mut s, json!([{"op": "fixture", "symbol": "wc", "at": [0, 0]}]));
    let inserts = fixture_inserts(&s);
    assert_eq!(inserts.len(), 1, "{inserts:?}");
    assert_eq!((inserts[0].0.as_str(), inserts[0].1), ("wc", [1.0, 1.0, 1.0]));
    assert!(s.doc().unwrap().block("PICORE_WC").is_none());
}

#[test]
fn fixture_unknown_symbol_lists_builtins() {
    let mut s = metric();
    let err = apply_err(&mut s, json!([{"op": "fixture", "symbol": "wcx", "at": [0, 0]}]));
    assert!(err.contains("no block or built-in symbol `wcx`; the built-in symbols are wc, lavabo"), "{err}");
}

#[test]
fn fixture_in_metres_scales_down() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    apply(&mut s, json!([{"op": "fixture", "symbol": "lavabo", "at": [1, 1]}]));
    let inserts = fixture_inserts(&s);
    assert_eq!(inserts.len(), 1, "{inserts:?}");
    assert_eq!(inserts[0].1, [0.001, 0.001, 0.001]);
}

/// The LINEs tagged as `kind`, as (start, end, lineweight).
fn lines_of(s: &cadcraft_engine::Session, kind: &str) -> Vec<(Vec2, Vec2, cadcraft_engine::doc::Lineweight)> {
    entities(s, kind)
        .into_iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy(), e.common.lineweight)),
            _ => None,
        })
        .collect()
}

fn has_line(lines: &[(Vec2, Vec2, cadcraft_engine::doc::Lineweight)], p: [f64; 2], q: [f64; 2]) -> bool {
    let (p, q) = (Vec2::new(p[0], p[1]), Vec2::new(q[0], q[1]));
    lines.iter().any(|(a, b, _)| (a.near(p, 1e-6) && b.near(q, 1e-6)) || (a.near(q, 1e-6) && b.near(p, 1e-6)))
}

fn texts_of(s: &cadcraft_engine::Session, kind: &str) -> Vec<(String, Vec2)> {
    entities(s, kind)
        .into_iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.value.clone(), t.align_pt.unwrap_or(t.insert).xy())),
            _ => None,
        })
        .collect()
}

#[test]
fn lift_draws_shaft_cross_door_and_label() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "lift", "at": [0, 0], "size": [2000, 2000]}]));
    let es = entities(&s, "lift");
    assert!(es.iter().all(|e| e.common.layer == "A-FLOR-EVTR"), "{:?}", es.iter().map(|e| &e.common.layer).collect::<Vec<_>>());
    let bb = cadcraft_engine::geom::Bounds2::from_points(outline(&es));
    assert!(bb.min.near(Vec2::ZERO, 1e-6) && bb.max.near(Vec2::new(2000.0, 2000.0), 1e-6), "{bb:?}");
    let lines = lines_of(&s, "lift");
    assert!(has_line(&lines, [0.0, 0.0], [2000.0, 2000.0]) && has_line(&lines, [2000.0, 0.0], [0.0, 2000.0]), "{lines:?}");
    let door: Vec<_> = lines.iter().filter(|(_, _, lw)| *lw == cadcraft_engine::doc::Lineweight::Mm100(50)).cloned().collect();
    assert_eq!(door.len(), 1, "{lines:?}");
    assert!(has_line(&door, [600.0, 0.0], [1400.0, 0.0]), "{door:?}");
    let texts = texts_of(&s, "lift");
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].0, "THANG MÁY");
    assert!(texts[0].1.near(Vec2::new(1000.0, 1000.0), 1e-6), "{texts:?}");
    let tag = tag_of(&s, tagged(&s, "lift")[0]).unwrap();
    assert_eq!((tag["id"].as_str(), tag["door_side"].as_str(), tag["door_width"].as_f64()), (Some("tm1"), Some("bottom"), Some(800.0)));
}

#[test]
fn lift_door_on_the_left() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "lift", "at": [0, 0], "size": [2000, 2000], "door_side": "left"}]));
    let door: Vec<_> = lines_of(&s, "lift").into_iter().filter(|(_, _, lw)| *lw == cadcraft_engine::doc::Lineweight::Mm100(50)).collect();
    assert_eq!(door.len(), 1, "{door:?}");
    assert!(has_line(&door, [0.0, 600.0], [0.0, 1400.0]), "{door:?}");
}

#[test]
fn ramp_labels_its_slope() {
    let mut s = metric();
    plan_t1(&mut s);
    apply(&mut s, json!([{"op": "ramp", "path": [[0, 0], [0, 6000]], "width": 1200, "rise": 500}]));
    let bb = cadcraft_engine::geom::Bounds2::from_points(outline(&entities(&s, "ramp")));
    assert!(bb.min.near(Vec2::new(-600.0, 0.0), 1e-6) && bb.max.near(Vec2::new(600.0, 6000.0), 1e-6), "{bb:?}");
    let texts: Vec<String> = texts_of(&s, "ramp").into_iter().map(|(t, _)| t).collect();
    assert_eq!(texts, ["i = 8,3%"]);
    assert!(has_line(&lines_of(&s, "ramp"), [0.0, 1200.0], [0.0, 4800.0]));
    let tag = tag_of(&s, tagged(&s, "ramp")[0]).unwrap();
    assert_eq!((tag["id"].as_str(), tag["plan"].as_str(), tag["rise"].as_f64()), (Some("dc1"), Some("A-T1"), Some(500.0)));
}

#[test]
fn ramp_rise_must_be_positive() {
    let mut s = metric();
    let err = apply_err(&mut s, json!([{"op": "ramp", "path": [[0, 0], [0, 6000]], "width": 1200, "rise": 0}]));
    assert!(err.contains("rise"), "{err}");
}

#[test]
fn a_stair_picks_the_fewest_risers_that_keep_the_rule() {
    let mut s = metric();
    plan(&mut s, "A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch");
    apply(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000}]));
    let tag = tag_of(&s, tagged(&s, "stair")[0]).unwrap();
    assert_eq!(tag["risers"], 21);
    assert!((tag["riser"].as_f64().unwrap() - 3600.0 / 21.0).abs() < 1e-9, "{tag}");
    assert_eq!(format!("{:.1}", tag["riser"].as_f64().unwrap()), "171.4");
}

#[test]
fn a_riser_count_that_breaks_the_rule_is_refused() {
    let mut s = metric();
    plan(&mut s, "A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch");
    let err = apply_err(&mut s, json!([{"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000, "risers": 18}]));
    assert!(err.contains("STAIR_RISER"), "{err}");
    assert!(err.contains("18 risers make each riser 200.0 mm") && err.contains("at least 21"), "{err}");
}

/// The texts of plan `id`'s title.
fn title_box(s: &cadcraft_engine::Session, id: &str) -> cadcraft_engine::geom::Bounds2 {
    let d = s.doc().unwrap();
    tagged(s, "plan")
        .into_iter()
        .filter(|h| tag_of(s, *h).unwrap()["id"] == id)
        .filter_map(|h| d.entity(h))
        .fold(cadcraft_engine::geom::Bounds2::EMPTY, |b, e| b.union(&cadcraft_engine::doc::entity_bounds(d, e, 0)))
}

#[test]
fn view_titles_of_regions_side_by_side_do_not_collide() {
    let mut s = metric();
    let long = "MẶT BẰNG TẦNG 1 - PHƯƠNG ÁN KIẾN TRÚC CHI TIẾT";
    let plan_at = |id: &str, level: &str, elevation: f64, x: f64| {
        json!({
            "op": "plan", "id": id, "title": long,
            "level": {"id": level, "name": level, "elevation": elevation, "height": 3600},
            "origin": [x, 0.0], "extent": [[x, 0.0], [x + 7000.0, 21000.0]],
        })
    };
    apply(&mut s, json!([plan_at("A-T1", "T1", 0.0, 0.0), plan_at("A-T2", "T2", 3600.0, 8000.0)]));
    let (one, two) = (title_box(&s, "A-T1"), title_box(&s, "A-T2"));
    assert!(one.max.x <= 7000.0 + 1.0 && one.min.x >= -1.0 && one.max.y <= 0.0, "{one:?}");
    assert!(two.min.x >= 8000.0 - 1.0 && two.max.x <= 15000.0 + 1.0 && two.max.y <= 0.0, "{two:?}");
    let r = s.execute("drawing.check", &json!({"rules": ["TEXT_OVERLAP"]})).unwrap();
    assert!(r["findings"].as_array().unwrap().is_empty(), "{r}");
    let building = s.execute("drawing.profile", &json!({})).unwrap();
    assert_eq!(building["building"]["plans"].as_array().map(Vec::len), Some(2), "both titles still mark their plans: {building}");
}
