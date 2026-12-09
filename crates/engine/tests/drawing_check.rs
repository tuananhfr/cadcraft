//! `drawing.check`: wall gaps and overlaps, openings off their wall, door swing clashes, text
//! collisions, small rooms and dimension overrides that do not match, found like failing tests.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::PolyVertex;
use cadcraft_engine::doc::{Arc, Common, EntityKind, Layer, Line, Lineweight, LwPolyline, RawTag, Space};
use cadcraft_engine::geom::{Vec2, Vec3};
use common::arch::{apply, member_schedule, tag_of, tagged};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn closed_wall() -> Value {
    json!({"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 200, "justify": "inside"})
}

/// A partition from the top wall down to `bottom`; the inner face of the bottom wall is at 200.
fn partition_to(bottom: f64) -> Value {
    json!({"op": "wall", "path": [[4000.0, 12000.0], [4000.0, bottom]], "thickness": 100})
}

fn check(s: &mut Session, params: Value) -> Value {
    s.execute("drawing.check", &params).unwrap_or_else(|e| panic!("drawing.check failed: {e}"))
}

fn findings(r: &Value) -> &Vec<Value> {
    r["findings"].as_array().unwrap_or_else(|| panic!("no findings in {r}"))
}

fn with_code<'a>(r: &'a Value, code: &str) -> Vec<&'a Value> {
    findings(r).iter().filter(|f| f["code"] == code).collect()
}

/// The single kind of finding `code` is there, with its severity and the handles at fault.
#[track_caller]
fn assert_found(r: &Value, code: &str, severity: &str) {
    let found = with_code(r, code);
    assert!(!found.is_empty(), "no {code} in {r}");
    for f in found {
        assert_eq!(f["severity"], severity, "{f}");
        assert!(!f["handles"].as_array().unwrap().is_empty(), "{f}");
        assert!(f["at"].as_array().is_some_and(|a| a.len() == 2), "{f}");
        assert!(!f["message"].as_str().unwrap().is_empty(), "{f}");
    }
}

fn raw(command: &str, params: Value) -> Value {
    json!({"op": "raw", "command": command, "params": params})
}

#[test]
fn wall_gap_found() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(500.0)]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_GAP", "error");
    assert_eq!(with_code(&r, "WALL_GAP").len(), 1, "{r}");

    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(800.0)]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "WALL_GAP").is_empty(), "{r}");
}

#[test]
fn wall_overlap_found() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200},
            {"op": "wall", "path": [[4000, 0], [9000, 0]], "thickness": 200},
        ]),
    );
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_OVERLAP", "error");
    let at = &with_code(&r, "WALL_OVERLAP")[0]["at"];
    assert!((at[0].as_f64().unwrap() - 4500.0).abs() < 1e-6, "{at}");
}

#[test]
fn opening_off_wall_found() {
    let mut s = metric();
    apply(
        &mut s,
        json!([{"op": "wall", "id": "w1", "path": [[0, 0], [5000, 0]], "thickness": 200}, {"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]),
    );
    assert!(with_code(&check(&mut s, json!({})), "OPENING_OFF_WALL").is_empty());
    let walls: Vec<String> = tagged(&s, "wall").iter().map(|h| h.hex()).collect();
    apply(&mut s, json!([raw("erase", json!({"handles": walls}))]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "OPENING_OFF_WALL", "error");
    assert_eq!(with_code(&r, "OPENING_OFF_WALL").len(), 1, "one finding for the door: {r}");
}

#[test]
fn door_swing_clash_found() {
    let mut s = metric();
    // The faces facing each other are 500 apart (y = 100 and y = 600).
    apply(
        &mut s,
        json!([
            {"op": "wall", "id": "a", "path": [[0, 0], [3000, 0]], "thickness": 200},
            {"op": "wall", "id": "b", "path": [[0, 700], [3000, 700]], "thickness": 200},
            {"op": "opening", "type": "door", "wall": "a", "at": [1500, 0], "width": 900, "side": "left"},
            {"op": "opening", "type": "door", "wall": "b", "at": [1500, 700], "width": 900, "side": "right"},
        ]),
    );
    let r = check(&mut s, json!({}));
    assert_found(&r, "DOOR_SWING_CLASH", "error");
}

#[test]
fn text_overlap_is_a_warning() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            raw("text", json!({"at": [0, 0], "text": "BEDROOM", "height": 250})),
            raw("text", json!({"at": [100, 50], "text": "KITCHEN", "height": 250}))
        ]),
    );
    let r = check(&mut s, json!({}));
    assert_found(&r, "TEXT_OVERLAP", "warning");
    assert_eq!(with_code(&r, "TEXT_OVERLAP")[0]["handles"].as_array().unwrap().len(), 2, "{r}");
}

#[test]
fn room_too_small_is_a_warning() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "room", "name": "WC", "boundary": [[0, 0], [1000, 0], [1000, 1500], [0, 1500]]}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "ROOM_TOO_SMALL", "warning");
    let r = check(&mut s, json!({"room_min": 1.0}));
    assert!(with_code(&r, "ROOM_TOO_SMALL").is_empty(), "{r}");
}

#[test]
fn dim_mismatch_found() {
    let mut s = metric();
    apply(&mut s, json!([raw("dimlinear", json!({"p1": [0, 0], "p2": [4000, 0], "at": [2000, -1000], "text": "5000"}))]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "DIM_MISMATCH", "error");

    let mut s = metric();
    apply(
        &mut s,
        json!([
            raw("dimlinear", json!({"p1": [0, 0], "p2": [4000, 0], "at": [2000, -1000], "text": "4.000"})),
            raw("dimlinear", json!({"p1": [0, 0], "p2": [0, 3000], "at": [-1000, 1500], "text": "<> (typ.)"})),
        ]),
    );
    assert!(with_code(&check(&mut s, json!({})), "DIM_MISMATCH").is_empty());
}

/// Two rooms either side of a partition, a door into each.
fn house(s: &mut Session) -> Value {
    apply(
        s,
        json!([
            closed_wall(),
            {"op": "wall", "path": [[4000, 0], [4000, 12000]], "thickness": 100},
            {"op": "opening", "type": "door", "at": [2000, 0], "width": 900},
            {"op": "opening", "type": "door", "at": [4000, 9000], "width": 900},
            {"op": "room", "name": "BEDROOM", "pick": [2000, 6000]},
            {"op": "room", "name": "LIVING ROOM", "pick": [6000, 6000]},
        ]),
    )
}

#[test]
fn clean_plan_has_no_findings() {
    let mut s = metric();
    let r = house(&mut s);
    assert_eq!(r["check"]["findings"], json!([]), "{r}");
    let r = check(&mut s, json!({}));
    assert_eq!(r["findings"], json!([]), "{r}");
    assert!(r["checked"].as_u64().unwrap() > 0, "{r}");
}

#[test]
fn rules_filter() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            closed_wall(),
            partition_to(500.0),
            raw("text", json!({"at": [1000, 1000], "text": "A", "height": 250})),
            raw("text", json!({"at": [1000, 1000], "text": "B", "height": 250})),
        ]),
    );
    assert!(!with_code(&check(&mut s, json!({})), "TEXT_OVERLAP").is_empty());
    let r = check(&mut s, json!({"rules": ["WALL_GAP"]}));
    assert!(!findings(&r).is_empty(), "{r}");
    assert!(findings(&r).iter().all(|f| f["code"] == "WALL_GAP"), "{r}");
    let e = s.execute("drawing.check", &json!({"rules": ["WALL_GAPS"]})).unwrap_err().to_string();
    assert!(e.contains("WALL_GAPS"), "{e}");
}

#[test]
fn window_scope() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(500.0)]));
    let r = check(&mut s, json!({"window": [[5000, 5000], [7000, 7000]]}));
    assert!(with_code(&r, "WALL_GAP").is_empty(), "{r}");
    let r = check(&mut s, json!({"window": [[3000, 0], [5000, 1000]]}));
    assert_found(&r, "WALL_GAP", "error");
}

#[test]
fn apply_returns_check_for_its_bbox() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall()]));
    let r = apply(&mut s, json!([partition_to(500.0)]));
    assert_eq!(r["check"]["findings"][0]["code"], "WALL_GAP", "{r}");
    assert!(r["check"]["checked"].as_u64().unwrap() > 0, "{r}");
}

#[test]
fn findings_fit_the_limit() {
    let mut s = metric();
    for batch in 0..6 {
        let ops: Vec<Value> =
            (0..500).map(|i| raw("text", json!({"at": [f64::from(batch * 500 + i) * 10.0, 0.0], "text": "OVERLAP", "height": 250}))).collect();
        apply(&mut s, Value::Array(ops));
    }
    let r = check(&mut s, json!({}));
    let size = serde_json::to_string(&r).unwrap().len();
    assert!(size <= 20_000, "{size} bytes");
    assert!(!findings(&r).is_empty());
    assert!(r["dropped"].as_u64().unwrap() > 0, "{}", r["dropped"]);
}

#[test]
fn wall_end_free_is_a_warning() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(2200.0)]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_END_FREE", "warning");
    assert!(with_code(&r, "WALL_GAP").is_empty(), "{r}");
    assert!(with_code(&r, "WALL_END_FREE")[0]["message"].as_str().unwrap().contains("touches no other wall"), "{r}");
}

#[test]
fn a_wall_gap_is_not_also_a_free_end() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(400.0)]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_GAP", "error");
    assert!(with_code(&r, "WALL_END_FREE").is_empty(), "{r}");
}

#[test]
fn a_wall_ending_on_a_plain_line_is_not_free() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(2200.0), raw("line", json!({"points": [[3000, 2200], [5000, 2200]]}))]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "WALL_END_FREE").is_empty(), "{r}");
}

#[test]
fn a_wall_ending_on_a_grid_axis_is_still_free() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 6000]}, {"op": "wall", "path": [[0, 3000], [2000, 3000]], "thickness": 200}]));
    let r = check(&mut s, json!({"rules": ["WALL_END_FREE"]}));
    let mut at: Vec<Value> = with_code(&r, "WALL_END_FREE").iter().map(|f| f["at"].clone()).collect();
    at.sort_by(|p, q| p[0].as_f64().unwrap().total_cmp(&q[0].as_f64().unwrap()));
    assert_eq!(at, [json!([0.0, 3000.0]), json!([2000.0, 3000.0])], "{r}");
}

#[test]
fn a_wall_ending_on_a_dashed_line_is_still_free() {
    let mut s = metric();
    let d = s.doc_mut().unwrap();
    let dashdot = cadcraft_engine::doc::library::standard_linetypes_for(d).into_iter().find(|l| l.name == "DASHDOT").unwrap();
    d.linetypes.push(dashdot);
    d.layers.push(Layer { linetype: "DASHDOT".into(), ..Layer::new("TRUC") });
    let axis = Line { a: Vec3::new(0.0, -1000.0, 0.0), b: Vec3::new(0.0, 7000.0, 0.0) };
    d.add(&Space::Model, Common { layer: "TRUC".into(), ..Common::default() }, EntityKind::Line(axis)).unwrap();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 3000], [2000, 3000]], "thickness": 200}]));
    let r = check(&mut s, json!({"rules": ["WALL_END_FREE"]}));
    assert!(with_code(&r, "WALL_END_FREE").iter().any(|f| f["at"] == json!([0.0, 3000.0])), "{r}");
}

#[test]
fn wall_angle_is_a_warning() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), {"op": "wall", "path": [[1000, 1000], [3598, 2500]], "thickness": 100}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_ANGLE", "warning");
    assert!(with_code(&r, "WALL_ANGLE")[0]["message"].as_str().unwrap().contains("runs at 30\u{b0}"), "{r}");
}

#[test]
fn a_short_odd_wall_is_not_reported() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), {"op": "wall", "path": [[1000, 1000], [1693, 1400]], "thickness": 100}]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "WALL_ANGLE").is_empty(), "{r}");
}

#[test]
fn a_rotated_plan_has_no_wall_angle() {
    let (c, sn) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
    let path: Vec<[f64; 2]> =
        [[0.0, 0.0], [8000.0, 0.0], [8000.0, 12000.0], [0.0, 12000.0]].iter().map(|p| [p[0] * c - p[1] * sn, p[0] * sn + p[1] * c]).collect();
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": path, "closed": true, "thickness": 200, "justify": "inside"}]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "WALL_ANGLE").is_empty(), "{r}");
}

#[test]
fn rules_accept_the_new_codes() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(2200.0), {"op": "wall", "path": [[1000, 1000], [3598, 2500]], "thickness": 100}]));
    let r = check(&mut s, json!({"rules": ["WALL_END_FREE", "WALL_ANGLE"]}));
    assert!(!findings(&r).is_empty(), "{r}");
    assert!(findings(&r).iter().all(|f| f["code"] == "WALL_END_FREE" || f["code"] == "WALL_ANGLE"), "{r}");
}

/// A 110 wall continuing a 220 wall, then the step line between their faces at y 55…110 erased.
fn erased_step(s: &mut Session) {
    let r = apply(
        s,
        json!([
            {"op": "wall", "path": [[0, 0], [3000, 0]], "thickness": 220},
            {"op": "wall", "path": [[3000, 0], [6000, 0]], "thickness": 110},
        ]),
    );
    assert!(with_code(&r["check"], "WALL_OPEN_END").is_empty(), "{r}");
    let d = s.doc().unwrap();
    let near = |v: f64, w: f64| (v - w).abs() < 1e-6;
    let step: Vec<String> = tagged(s, "wall")
        .into_iter()
        .filter(|h| match &d.entity(*h).unwrap().kind {
            EntityKind::Line(l) => near(l.a.x, 3000.0) && near(l.b.x, 3000.0) && near(l.a.y.min(l.b.y), 55.0) && near(l.a.y.max(l.b.y), 110.0),
            _ => false,
        })
        .map(|h| h.hex())
        .collect();
    assert_eq!(step.len(), 1, "one step line at y 55…110: {step:?}");
    s.execute("erase", &json!({"handles": step})).unwrap();
}

#[test]
fn an_erased_step_is_an_open_end() {
    let mut s = metric();
    erased_step(&mut s);
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_OPEN_END", "error");
    let found = with_code(&r, "WALL_OPEN_END");
    let mut at: Vec<Value> = found.iter().map(|f| f["at"].clone()).collect();
    at.sort_by(|p, q| p[1].as_f64().unwrap().total_cmp(&q[1].as_f64().unwrap()));
    assert_eq!(at, [json!([3000.0, 55.0]), json!([3000.0, 110.0])], "{r}");
    assert!(found.iter().all(|f| f["message"].as_str().unwrap().contains("is open at")), "{r}");
}

#[test]
fn rules_accept_wall_open_end() {
    let mut s = metric();
    erased_step(&mut s);
    let r = check(&mut s, json!({"rules": ["WALL_OPEN_END"]}));
    assert!(!findings(&r).is_empty(), "{r}");
    assert!(findings(&r).iter().all(|f| f["code"] == "WALL_OPEN_END"), "{r}");
}

/// A 6000 × 4000 room whose inner face is 200 inside the path, and a 900 door in its bottom wall.
fn door_near_corner(s: &mut Session, x: f64) {
    apply(
        s,
        json!([
            {"op": "wall", "path": [[0, 0], [6000, 0], [6000, 4000], [0, 4000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "opening", "type": "door", "at": [x, 100.0], "width": 900},
        ]),
    );
}

#[test]
fn a_door_flush_with_a_corner_is_reported() {
    let mut s = metric();
    door_near_corner(&mut s, 650.0);
    let r = check(&mut s, json!({}));
    assert_found(&r, "OPENING_AT_CORNER", "warning");
    assert!(with_code(&r, "OPENING_AT_CORNER")[0]["message"].as_str().unwrap().contains("leaves 0 of wall"), "{r}");
}

#[test]
fn a_door_with_a_pier_is_not_reported() {
    let mut s = metric();
    door_near_corner(&mut s, 800.0);
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "OPENING_AT_CORNER").is_empty(), "{r}");
}

/// A 4000 × 6000 clear room inside 200 walls on the centre lines of a 4200 × 6200 loop.
fn centred_walls() -> Value {
    json!({"op": "wall", "path": [[0, 0], [4200, 0], [4200, 6200], [0, 6200]], "closed": true, "thickness": 200})
}

#[test]
fn a_room_on_centre_lines_is_reported() {
    let mut s = metric();
    apply(&mut s, json!([centred_walls(), {"op": "room", "name": "P", "boundary": [[0, 0], [4200, 6200]]}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "ROOM_BOUNDARY_MISMATCH", "warning");
    let message = with_code(&r, "ROOM_BOUNDARY_MISMATCH")[0]["message"].as_str().unwrap().to_string();
    assert!(message.contains("26,0 m\u{b2}") && message.contains("24,0 m\u{b2}"), "{message}");
}

#[test]
fn a_picked_room_is_not_reported() {
    let mut s = metric();
    apply(&mut s, json!([centred_walls(), {"op": "room", "name": "P", "pick": [2100, 3100]}]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "ROOM_BOUNDARY_MISMATCH").is_empty(), "{r}");
}

#[test]
fn a_room_with_no_walls_around_is_not_reported() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "room", "name": "P", "boundary": [[20000, 0], [24000, 6000]]}]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "ROOM_BOUNDARY_MISMATCH").is_empty(), "{r}");
}

#[test]
fn a_room_split_with_close_is_not_reported() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "wall", "id": "w2", "path": [[4000, 200], [4000, 4000]], "thickness": 100},
            {"op": "room", "name": "P", "pick": [2000, 2000], "close": [[[4000, 4000], [4000, 5800]]]},
        ]),
    );
    assert!(!tagged(&s, "room").is_empty());
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "ROOM_BOUNDARY_MISMATCH").is_empty(), "{r}");
}

fn dims(points: Value, offset: f64) -> Value {
    json!({"op": "dims", "points": points, "offset": offset})
}

#[test]
fn a_dimension_to_nothing_is_reported() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), dims(json!([[100, -300], [8100, -300]]), -800.0)]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "DIM_OFF_GEOMETRY", "warning");
    let message = with_code(&r, "DIM_OFF_GEOMETRY")[0]["message"].as_str().unwrap().to_string();
    assert!(message.contains("\"8000\"") && message.contains("[100, -300]"), "{message}");
}

#[test]
fn dims_on_wall_faces_are_not_reported() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), dims(json!([[0, 0], [8000, 0]]), -800.0)]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "DIM_OFF_GEOMETRY").is_empty(), "{r}");
}

#[test]
fn a_user_dimension_is_not_judged() {
    let mut s = metric();
    apply(&mut s, json!([raw("dimlinear", json!({"p1": [20000, 0], "p2": [24000, 0], "at": [22000, -1000]}))]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "DIM_OFF_GEOMETRY").is_empty(), "{r}");
}

#[test]
fn a_dimension_tagged_dim_by_an_older_batch_is_judged() {
    let mut s = metric();
    s.execute("dimlinear", &json!({"p1": [20000, 0], "p2": [24000, 0], "at": [22000, -1000]})).unwrap();
    let d = s.doc_mut().unwrap();
    let dim = d.model.iter().find(|e| matches!(e.kind, EntityKind::Dimension(_))).unwrap().handle;
    let old_tag = vec![RawTag { code: 1001, value: "PICORE_ARCH".into() }, RawTag { code: 1000, value: r#"{"kind":"dim"}"#.into() }];
    d.modify_entity(dim, |e| e.common.xdata = old_tag).unwrap();
    let r = check(&mut s, json!({}));
    assert_found(&r, "DIM_OFF_GEOMETRY", "warning");
}

#[test]
fn a_dimension_to_an_arc_centre_is_not_reported() {
    let mut s = metric();
    let d = s.doc_mut().unwrap();
    let curve = Arc { center: Vec3::new(0.0, 0.0, 0.0), radius: 3000.0, start: 0.0, end: std::f64::consts::FRAC_PI_2 };
    d.add(&Space::Model, Common::default(), EntityKind::Arc(curve)).unwrap();
    let wall = Line { a: Vec3::new(5000.0, 0.0, 0.0), b: Vec3::new(8000.0, 0.0, 0.0) };
    d.add(&Space::Model, Common::default(), EntityKind::Line(wall)).unwrap();
    apply(&mut s, json!([dims(json!([[0, 0], [5000, 0]]), -800.0)]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "DIM_OFF_GEOMETRY").is_empty(), "{r}");
}

#[test]
fn overlapping_dimension_texts_are_reported() {
    let mut s = metric();
    apply(&mut s, json!([dims(json!([[0, 0], [3000, 0]]), -800.0), dims(json!([[0, 0], [3000, 0]]), -800.0)]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "TEXT_OVERLAP", "warning");
    let message = with_code(&r, "TEXT_OVERLAP")[0]["message"].as_str().unwrap().to_string();
    assert!(message.contains("\"3000\""), "{message}");
}

#[test]
fn arch_stale_is_the_tenth_rule() {
    let mut s = metric();
    check(&mut s, json!({"rules": ["ARCH_STALE"]}));
    let e = s.execute("drawing.check", &json!({"rules": ["X"]})).unwrap_err().to_string();
    assert!(e.trim_end().ends_with("ARCH_STALE, STAIR_RISER, SECTION_STALE, SECTION_UNPLACED, MARK_UNKNOWN, BEAM_UNSUPPORTED, COLUMN_STACK"), "{e}");
}

/// The user's 6000 × 110 wall outline on `LPC Tuong`, untagged.
fn user_wall(s: &mut Session) {
    let d = s.doc_mut().unwrap();
    d.ensure_layer("LPC Tuong");
    let vertices =
        [[0.0, 0.0], [6000.0, 0.0], [6000.0, 110.0], [0.0, 110.0]].iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    let outline = EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
    d.add(&Space::Model, Common { layer: "LPC Tuong".into(), ..Common::default() }, outline).unwrap();
}

#[test]
fn a_wall_stopping_short_of_a_user_wall_is_a_gap() {
    let mut s = metric();
    // Drawn before the user's wall is there, so it is not butted against it.
    apply(&mut s, json!([{"op": "wall", "path": [[3000.0, 2000.0], [3000.0, 310.0]], "thickness": 100}]));
    user_wall(&mut s);
    let r = check(&mut s, json!({}));
    let gaps = with_code(&r, "WALL_GAP");
    assert_eq!(gaps.len(), 1, "{r}");
    assert_eq!(
        gaps[0]["message"], "the end of wall `w1` at [3000, 310] stops 200 short of the existing wall on layer LPC Tuong; extend the wall to it",
        "{r}"
    );
    assert!(with_code(&r, "WALL_END_FREE").iter().all(|f| f["at"] != json!([3000.0, 310.0])), "{r}");
}

#[test]
fn user_walls_are_not_checked() {
    let mut s = metric();
    user_wall(&mut s);
    let r = check(&mut s, json!({}));
    assert!(findings(&r).is_empty(), "{r}");
}

/// A standard `s` with one layer, `A-WALL`.
fn wall_standard() -> Value {
    json!({"id": "s", "layers": [{"name": "A-WALL", "color": 1, "linetype": "Continuous", "lineweight": 0.35, "plot": true}]})
}

/// `n` lines on `layer`, which is made when missing.
fn lines_on(s: &mut Session, layer: &str, n: u32) {
    let d = s.doc_mut().unwrap();
    d.ensure_layer(layer);
    for i in 0..n {
        let y = f64::from(i) * 500.0;
        let line = Line { a: Vec3::new(0.0, y, 0.0), b: Vec3::new(3000.0, y, 0.0) };
        d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, EntityKind::Line(line)).unwrap();
    }
}

#[test]
fn layer_nonstandard_is_one_finding_per_layer() {
    let mut s = metric();
    lines_on(&mut s, "X", 3);
    let r = check(&mut s, json!({"standard": wall_standard()}));
    let found = with_code(&r, "LAYER_NONSTANDARD");
    assert_eq!(found.len(), 1, "{r}");
    assert_found(&r, "LAYER_NONSTANDARD", "warning");
    assert!(found[0]["message"].as_str().unwrap().starts_with("3 objects are on layer `X`"), "{r}");
}

#[test]
fn layer_zero_and_defpoints_are_not_reported() {
    let mut s = metric();
    lines_on(&mut s, "0", 1);
    lines_on(&mut s, "Defpoints", 1);
    let r = check(&mut s, json!({"standard": wall_standard()}));
    assert!(with_code(&r, "LAYER_NONSTANDARD").is_empty(), "{r}");
}

#[test]
fn layer_props_lists_the_differences() {
    let mut s = metric();
    s.doc_mut().unwrap().layers.push(Layer { lineweight: Lineweight::Mm100(25), ..Layer::new("A-WALL") });
    lines_on(&mut s, "A-WALL", 1);
    let r = check(&mut s, json!({"standard": wall_standard()}));
    assert_found(&r, "LAYER_PROPS", "warning");
    let message = with_code(&r, "LAYER_PROPS")[0]["message"].as_str().unwrap().to_string();
    assert!(message.contains("lineweight 0.25 (standard 0.35)") && message.contains("colour 7 (standard 1)"), "{message}");
}

/// A 2800 × 2800 room (7.84 m²) named `name`.
fn small_room(s: &mut Session, name: &str) {
    apply(s, json!([{"op": "room", "name": name, "boundary": [[0, 0], [2800, 0], [2800, 2800], [0, 2800]]}]));
}

fn bedroom_standard(names: Value) -> Value {
    json!({"id": "s", "layers": [], "room_min": [{"names": names, "min_m2": 9, "source": "TCVN 13967:2024 §5.10"}]})
}

#[test]
fn room_area_min_uses_the_rule() {
    let mut s = metric();
    small_room(&mut s, "Phòng ngủ 2");
    let r = check(&mut s, json!({"standard": bedroom_standard(json!(["phòng ngủ"]))}));
    assert_found(&r, "ROOM_AREA_MIN", "warning");
    let found = with_code(&r, "ROOM_AREA_MIN");
    assert_eq!(found.len(), 1, "{r}");
    assert!(found[0]["message"].as_str().unwrap().contains("under the 9 m\u{b2} of TCVN 13967:2024 §5.10"), "{r}");
}

#[test]
fn room_area_min_matches_without_case() {
    let mut s = metric();
    small_room(&mut s, "PHÒNG NGỦ");
    let r = check(&mut s, json!({"standard": bedroom_standard(json!(["phòng ngủ"]))}));
    assert_found(&r, "ROOM_AREA_MIN", "warning");
}

#[test]
fn room_area_min_matches_decomposed_names() {
    let mut s = metric();
    small_room(&mut s, "Pho\u{300}ng ngu\u{309}");
    let r = check(&mut s, json!({"standard": bedroom_standard(json!(["phòng ngủ"]))}));
    assert_found(&r, "ROOM_AREA_MIN", "warning");
}

#[test]
fn standard_rules_need_a_standard() {
    let mut s = metric();
    lines_on(&mut s, "X", 3);
    s.doc_mut().unwrap().layers.push(Layer { lineweight: Lineweight::Mm100(25), ..Layer::new("A-WALL") });
    lines_on(&mut s, "A-WALL", 1);
    small_room(&mut s, "Phòng ngủ");
    let r = check(&mut s, json!({}));
    for code in ["LAYER_NONSTANDARD", "LAYER_PROPS", "ROOM_AREA_MIN"] {
        assert!(with_code(&r, code).is_empty(), "{code}: {r}");
    }
}

/// PIH STD-20: a compliance report tells a rule that passed from one that found something, one
/// with nothing to judge against and one never run.
#[test]
fn each_rule_says_pass_fail_warn_na_or_not_tested() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            closed_wall(),
            partition_to(500.0),
            raw("text", json!({"at": [1000, 1000], "text": "A", "height": 250})),
            raw("text", json!({"at": [1000, 1000], "text": "B", "height": 250})),
        ]),
    );
    let r = check(&mut s, json!({"rules": ["WALL_GAP", "TEXT_OVERLAP", "DIM_MISMATCH", "LAYER_PROPS"]}));
    let rules = r["rules"].as_object().unwrap_or_else(|| panic!("no rules in {r}"));
    assert_eq!(rules.len(), 25, "{r}");
    assert_eq!(rules["WALL_GAP"], "fail", "{r}");
    assert_eq!(rules["TEXT_OVERLAP"], "warn", "{r}");
    assert_eq!(rules["DIM_MISMATCH"], "pass", "{r}");
    assert_eq!(rules["LAYER_PROPS"], "na", "{r}");
    assert_eq!(rules["ROOM_TOO_SMALL"], "not_tested", "{r}");
}

#[test]
fn rules_accept_the_standard_codes() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(500.0)]));
    lines_on(&mut s, "X", 3);
    let codes = ["LAYER_NONSTANDARD", "LAYER_PROPS", "ROOM_AREA_MIN", "DIM_CHAIN_SUM", "GRID_LABEL"];
    let r = check(&mut s, json!({"rules": codes, "standard": wall_standard()}));
    assert!(!findings(&r).is_empty(), "{r}");
    assert!(findings(&r).iter().all(|f| codes.iter().any(|c| f["code"] == *c)), "{r}");
}

#[test]
fn arch_apply_check_uses_the_standard() {
    let mut s = metric();
    let r = apply(&mut s, json!({"ops": [{"op": "text", "at": [0, 0], "text": "A"}], "standard": {"id": "s", "check": wall_standard()}}));
    let found = with_code(&r["check"], "LAYER_NONSTANDARD");
    assert_eq!(found.len(), 1, "{r}");
    assert!(found[0]["message"].as_str().unwrap().contains("layer `A-ANNO`, which is not in the standard s"), "{r}");
}

#[test]
fn symbols_are_judged_by_their_layer() {
    let mut s = metric();
    let r = apply(&mut s, json!({"ops": [{"op": "north_arrow", "at": [0, 0]}], "standard": {"id": "s", "check": wall_standard()}}));
    let found = with_code(&r["check"], "LAYER_NONSTANDARD");
    assert!(found.iter().any(|f| f["message"].as_str().unwrap().contains("layer `A-SYMB`")), "{r}");
}

/// A 0–9000 overall below the chains `dims` draws at -800, reading `text` when given.
fn overall(text: Option<&str>) -> Value {
    let mut params = json!({"p1": [0, 0], "p2": [9000, 0], "at": [4500, -1600]});
    if let Some(t) = text {
        params["text"] = json!(t);
    }
    raw("dimlinear", params)
}

#[test]
fn dim_chain_sum_reports_a_wrong_overall() {
    let mut s = metric();
    apply(&mut s, json!([dims(json!([[0, 0], [3000, 0], [6000, 0], [9000, 0]]), -800.0), overall(Some("9100"))]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "DIM_CHAIN_SUM", "warning");
    let found = with_code(&r, "DIM_CHAIN_SUM");
    assert_eq!(found.len(), 1, "{r}");
    let message = found[0]["message"].as_str().unwrap();
    assert!(message.contains("sums to 9000") && message.contains("reads 9100"), "{message}");
}

#[test]
fn a_correct_chain_is_clean() {
    let mut s = metric();
    apply(&mut s, json!([dims(json!([[0, 0], [3000, 0], [6000, 0], [9000, 0]]), -800.0), overall(None)]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "DIM_CHAIN_SUM").is_empty(), "{r}");
}

#[test]
fn a_broken_chain_is_not_a_chain() {
    let mut s = metric();
    apply(&mut s, json!([dims(json!([[0, 0], [3000, 0]]), -800.0), dims(json!([[4000, 0], [9000, 0]]), -800.0), overall(None)]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "DIM_CHAIN_SUM").is_empty(), "{r}");
}

#[test]
fn grid_label_duplicate() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 3000], "labels_x": ["1", "1"], "ys": [0]}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "GRID_LABEL", "warning");
    assert!(with_code(&r, "GRID_LABEL").iter().any(|f| f["message"].as_str().unwrap().contains("is used twice")), "{r}");
}

#[test]
fn grid_label_skipped_letter() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0], "ys": [0, 3000, 6000], "labels_y": ["H", "I", "K"]}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "GRID_LABEL", "warning");
    let found = with_code(&r, "GRID_LABEL");
    assert_eq!(found.len(), 1, "{r}");
    assert!(found[0]["message"].as_str().unwrap().contains("the letter I"), "{r}");
}

#[test]
fn grid_label_reads_the_standard_skip() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0], "ys": [0, 3000], "labels_y": ["I", "Z"]}]));
    let r = check(&mut s, json!({"standard": {"id": "s", "layers": [], "grid_skip": ["Z"]}}));
    let found = with_code(&r, "GRID_LABEL");
    assert_eq!(found.len(), 1, "{r}");
    assert!(found[0]["message"].as_str().unwrap().contains("the letter Z"), "{r}");
    let r = check(&mut s, json!({"standard": {"id": "s", "layers": [], "grid_skip": []}}));
    assert!(with_code(&r, "GRID_LABEL").is_empty(), "{r}");
}

#[test]
fn grid_axes_are_tagged() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 3000], "ys": [0]}]));
    let mut axes: Vec<(String, String)> = tagged(&s, "grid")
        .into_iter()
        .filter_map(|h| tag_of(&s, h))
        .filter(|t| t.get("axis").is_some())
        .map(|t| {
            assert!(t["dir"].is_string() && t["at"].is_number(), "{t}");
            (t["id"].as_str().unwrap().to_string(), t["axis"].as_str().unwrap().to_string())
        })
        .collect();
    axes.sort();
    let want: Vec<(String, String)> = ["1", "2", "A"].iter().map(|l| ("g1".to_string(), l.to_string())).collect();
    assert_eq!(axes, want);
}

#[test]
fn wall_end_free_ignores_axes() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition_to(2200.0), {"op": "grid", "xs": [4000], "ys": [2200]}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "WALL_END_FREE", "warning");
    assert!(with_code(&r, "WALL_GAP").is_empty(), "{r}");
    let found = with_code(&r, "WALL_END_FREE");
    assert!(found.iter().any(|f| f["at"] == json!([4000.0, 2200.0])), "{r}");
    assert!(found[0]["message"].as_str().unwrap().contains("touches no other wall"), "{r}");
}

/// A plan 3600 high and a stair on it with `extra` fields.
fn stair_on_3600(s: &mut Session, extra: Value) {
    common::arch::plan(s, "A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch");
    let mut op = json!({"op": "stair", "start": [1000, 0], "angle": 90, "width": 1000});
    op.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    apply(s, json!([op]));
}

/// Rewrites the riser in the tags of every stair, as a stair drawn before the op kept the riser
/// rule still has it.
fn set_stair_riser(s: &mut Session, riser: f64) {
    for h in common::arch::tagged(s, "stair") {
        let mut tag = common::arch::tag_of(s, h).unwrap();
        tag["riser"] = json!(riser);
        let text = tag.to_string();
        let chars: Vec<char> = text.chars().collect();
        let mut xdata = vec![cadcraft_engine::doc::RawTag { code: 1001, value: "PICORE_ARCH".into() }];
        xdata.extend(chars.chunks(200).map(|c| cadcraft_engine::doc::RawTag { code: 1000, value: c.iter().collect() }));
        s.doc_mut().unwrap().modify_entity(h, |e| e.common.xdata = xdata.clone()).unwrap();
    }
}

#[test]
fn a_steep_stair_warns() {
    let mut s = metric();
    stair_on_3600(&mut s, json!({}));
    set_stair_riser(&mut s, 200.0);
    let r = check(&mut s, json!({}));
    assert_found(&r, "STAIR_RISER", "warning");
    let message = with_code(&r, "STAIR_RISER")[0]["message"].as_str().unwrap().to_string();
    assert!(message.contains("riser 200 mm"), "{message}");
}

#[test]
fn a_comfortable_stair_is_quiet() {
    let mut s = metric();
    stair_on_3600(&mut s, json!({"risers": 21, "going": 270}));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "STAIR_RISER").is_empty(), "{r}");
}

#[test]
fn a_short_going_warns() {
    let mut s = metric();
    stair_on_3600(&mut s, json!({"going": 220}));
    let r = check(&mut s, json!({}));
    let message =
        with_code(&r, "STAIR_RISER").first().and_then(|f| f["message"].as_str()).unwrap_or_else(|| panic!("no STAIR_RISER in {r}")).to_string();
    assert!(message.contains("going 220 mm"), "{message}");
}

/// Two storeys of one closed box on plans `A-T1` and `A-T2`, and section `1-1` across them.
fn sectioned_floors(s: &mut Session) -> Value {
    for (id, level, ox) in [("A-T1", ("L1", 0.0, Some(3600.0)), 0.0), ("A-T2", ("L2", 3600.0, Some(3300.0)), 20000.0)] {
        common::arch::plan(s, id, level, [ox, 0.0], "arch");
        apply(
            s,
            json!([{"op": "wall", "path": [[ox, 0.0], [ox + 8000.0, 0.0], [ox + 8000.0, 12000.0], [ox, 12000.0]], "closed": true, "thickness": 220}]),
        );
    }
    let section = json!({"op": "section", "id": "1-1", "plan": "A-T1", "cut": [[4000, -2000], [4000, 14000]], "at": [0, -30000]});
    apply(s, json!([section.clone()]));
    section
}

#[test]
fn a_changed_plan_makes_the_section_stale() {
    let mut s = metric();
    let mut section = sectioned_floors(&mut s);
    assert!(with_code(&check(&mut s, json!({})), "SECTION_STALE").is_empty());
    apply(&mut s, json!([{"op": "opening", "type": "window", "at": [24000, 0], "width": 1200}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "SECTION_STALE", "warning");
    let message = with_code(&r, "SECTION_STALE")[0]["message"].as_str().unwrap().to_string();
    assert!(message.contains("section `1-1` "), "{message}");
    section["replace"] = json!(true);
    apply(&mut s, json!([section]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "SECTION_STALE").is_empty(), "{r}");
}

#[test]
fn a_windowed_check_still_reports_stale_sections() {
    let mut s = metric();
    sectioned_floors(&mut s);
    let r = apply(&mut s, json!([{"op": "opening", "type": "window", "at": [24000, 0], "width": 1200}]));
    let opening = r["ops"][0]["handles"][0].clone();
    assert!(opening.is_string(), "{r}");
    let around_the_plan = json!({"window": [[17000, -3000], [35000, 15000]]});
    let r = check(&mut s, around_the_plan);
    let found = with_code(&r, "SECTION_STALE");
    assert_eq!(found.len(), 1, "{r}");
    assert!(found[0]["message"].as_str().unwrap().starts_with("section `1-1` "), "{r}");
    let r = check(&mut s, json!({"handles": [opening]}));
    assert_eq!(with_code(&r, "SECTION_STALE").len(), 1, "{r}");
}

#[test]
fn a_wall_outside_plans_is_unplaced() {
    let mut s = metric();
    sectioned_floors(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[100000, 0], [102000, 0]], "thickness": 200, "id": "far"}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "SECTION_UNPLACED", "warning");
    let found = with_code(&r, "SECTION_UNPLACED");
    assert_eq!(found.len(), 1, "{r}");
    assert!(found[0]["message"].as_str().unwrap().starts_with("wall `far` belongs to no plan"), "{r}");
}

#[test]
fn a_column_outside_plans_is_unplaced() {
    let mut s = metric();
    sectioned_floors(&mut s);
    apply(&mut s, json!([{"op": "column", "at": [100000, 0], "size": [300, 300], "id": "c9"}]));
    let r = check(&mut s, json!({}));
    let found = with_code(&r, "SECTION_UNPLACED");
    assert_eq!(found.len(), 1, "{r}");
    assert_eq!(found[0]["severity"], "warning");
    assert!(found[0]["message"].as_str().unwrap().starts_with("column `c9` belongs to no plan and is left out of sections"), "{r}");
}

#[test]
fn no_plans_no_unplaced() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall()]));
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "SECTION_UNPLACED").is_empty(), "{r}");
}

/// Plan `S-T2` (structure, level L2 at 3600) and the member schedule beside it.
fn structure_with_members(s: &mut Session) {
    common::arch::plan(s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    let mut schedule = member_schedule();
    schedule["at"] = json!([60000, 0]);
    apply(s, json!([schedule]));
}

#[test]
fn mark_unknown_after_the_schedule_changes() {
    let mut s = metric();
    structure_with_members(&mut s);
    apply(&mut s, json!([{"op": "column", "mark": "C1", "at": [0, 0], "plan": "S-T2"}]));
    assert!(with_code(&check(&mut s, json!({})), "MARK_UNKNOWN").is_empty());
    let mut schedule = member_schedule();
    schedule["at"] = json!([60000, 0]);
    schedule["replace"] = json!(true);
    schedule["rows"].as_array_mut().unwrap().remove(0);
    apply(&mut s, json!([schedule]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "MARK_UNKNOWN", "error");
    let found = with_code(&r, "MARK_UNKNOWN");
    assert_eq!(found.len(), 1, "{r}");
    assert_eq!(found[0]["message"], "column `c1` has mark `C1`, which is not in the member schedule; redraw the schedule or the member", "{r}");
}

#[test]
fn a_beam_between_columns_is_supported() {
    let mut s = metric();
    structure_with_members(&mut s);
    apply(
        &mut s,
        json!([
            {"op": "column", "mark": "C1", "at": [0, 0], "plan": "S-T2"},
            {"op": "column", "mark": "C1", "at": [6000, 0], "plan": "S-T2"},
            {"op": "beam", "mark": "D1", "path": [[0, 0], [6000, 0]], "plan": "S-T2"},
        ]),
    );
    assert!(with_code(&check(&mut s, json!({})), "BEAM_UNSUPPORTED").is_empty());
    apply(&mut s, json!([{"op": "beam", "id": "d9", "mark": "D1", "path": [[6000, 0], [9000, 0]], "plan": "S-T2"}]));
    let r = check(&mut s, json!({}));
    assert_found(&r, "BEAM_UNSUPPORTED", "warning");
    let found = with_code(&r, "BEAM_UNSUPPORTED");
    assert_eq!(found.len(), 1, "{r}");
    assert_eq!(found[0]["at"], json!([9000.0, 0.0]), "{r}");
    assert_eq!(found[0]["message"], "an end of beam `d9` at [9000, 0] rests on no column, wall or beam", "{r}");
}

#[test]
fn a_column_with_nothing_under_it() {
    let mut s = metric();
    structure_with_members(&mut s);
    common::arch::plan(&mut s, "S-T3", ("L3", 6900.0, Some(3300.0)), [20000.0, 0.0], "structure");
    apply(
        &mut s,
        json!([
            {"op": "column", "id": "c1", "mark": "C1", "at": [0, 0], "plan": "S-T2"},
            {"op": "column", "id": "c2", "mark": "C1", "at": [20000, 0], "plan": "S-T3"},
            {"op": "column", "id": "c3", "mark": "C1", "at": [24000, 0], "plan": "S-T3"},
        ]),
    );
    let r = check(&mut s, json!({}));
    assert_found(&r, "COLUMN_STACK", "warning");
    let found = with_code(&r, "COLUMN_STACK");
    assert_eq!(found.len(), 1, "{r}");
    assert_eq!(found[0]["message"], "column `c3` has no column under it on plan `S-T2`", "{r}");
}

#[test]
fn a_column_on_a_footing_is_stacked() {
    let mut s = metric();
    structure_with_members(&mut s);
    common::arch::plan(&mut s, "S-MONG", ("M", -1500.0, Some(1500.0)), [40000.0, 0.0], "structure");
    apply(
        &mut s,
        json!([
            {"op": "footing", "mark": "M1", "at": [40000, 0], "plan": "S-MONG"},
            {"op": "column", "mark": "C1", "at": [0, 0], "plan": "S-T2"},
        ]),
    );
    let r = check(&mut s, json!({}));
    assert!(with_code(&r, "COLUMN_STACK").is_empty(), "{r}");
}

/// Floor T2 as the M9 run 2 drew it (`r2-t2-ops.json`, the call that succeeded): a closed 220 shell on its
/// centre line, 110 partitions ending on it and on each other, a stair core and a balcony loop sharing the
/// shell's front edge.
fn floor_t2() -> Value {
    json!({
        "scale": "1:100",
        "region": {"name": "T2", "label": "Mặt bằng tầng 2 nháp", "origin": [25000, -1200], "size": [5000, 20000]},
        "ops": [
            {"op": "plan", "id": "T2-plan", "title": "MẶT BẰNG TẦNG 2 — NHÁP", "discipline": "arch", "level": {"id": "T2", "name": "TẦNG 2", "elevation": 3600, "height": 3300}, "origin": [25000, 0], "extent": [[25000, 0], [30000, 18800]]},
            {"op": "grid", "xs": [25000, 30000], "ys": [0, 4500, 9000, 13500, 18800], "labels_x": ["A", "B"], "labels_y": ["1", "2", "3", "4", "5"], "extend": 300, "bubbles": "both", "dims": true, "id": "T2-grid"},
            {"op": "wall", "path": [[25000, 0], [30000, 0], [30000, 18800], [25000, 18800]], "thickness": 220, "closed": true, "id": "T2-shell"},
            {"op": "wall", "path": [[25000, 4700], [30000, 4700]], "thickness": 110, "id": "T2-part-1"},
            {"op": "wall", "path": [[25000, 9000], [26800, 9000]], "thickness": 110, "id": "T2-part-2a"},
            {"op": "wall", "path": [[28200, 9000], [30000, 9000]], "thickness": 110, "id": "T2-part-2b"},
            {"op": "wall", "path": [[25000, 13700], [26800, 13700]], "thickness": 110, "id": "T2-part-3a"},
            {"op": "wall", "path": [[28200, 13700], [30000, 13700]], "thickness": 110, "id": "T2-part-3b"},
            {"op": "wall", "path": [[26800, 4700], [26800, 9000]], "thickness": 110, "id": "T2-wc1"},
            {"op": "wall", "path": [[28200, 4700], [28200, 9000]], "thickness": 110, "id": "T2-wc2"},
            {"op": "wall", "path": [[26800, 13700], [26800, 15800]], "thickness": 110, "id": "T2-wc3"},
            {"op": "wall", "path": [[28200, 13700], [28200, 15800]], "thickness": 110, "id": "T2-wc4"},
            {"op": "wall", "path": [[26800, 15800], [28200, 15800]], "thickness": 110, "id": "T2-wc5"},
            {"op": "wall", "path": [[26800, 15800], [26800, 18800]], "thickness": 110, "id": "T2-wc6"},
            {"op": "wall", "path": [[28200, 15800], [28200, 18800]], "thickness": 110, "id": "T2-wc7"},
            {"op": "wall", "path": [[27450, 9000], [27450, 11000], [27550, 11000], [27550, 13700]], "thickness": 220, "id": "T2-stair-core"},
            {"op": "wall", "path": [[25000, -1200], [30000, -1200], [30000, 0], [25000, 0]], "thickness": 110, "closed": true, "id": "T2-balcony"},
            {"op": "stair", "start": [27000, 9300], "angle": 90, "width": 900, "risers": 19, "going": 260, "landings": [{"at": 9, "turn": 180}], "show": "base", "id": "T2-stair"},
            {"op": "level", "at": [28600, 16500], "value": 3600, "name": "TẦNG 2", "id": "T2-level"},
            {"op": "text", "at": [25150, -850], "text": "BAN CÔNG — SÂU 1200 (ƯỚC LƯỢNG)", "height": 250},
            {"op": "view_title", "at": [25000, 20100], "title": "MẶT BẰNG TẦNG 2 (NHÁP)", "scale": "1:100", "id": "T2-title"},
        ],
    })
}

#[test]
fn floor_t2_of_the_m9_run_has_no_wall_errors() {
    let mut s = metric();
    let r = apply(&mut s, floor_t2());
    let all = check(&mut s, json!({"rules": ["WALL_OPEN_END", "WALL_OVERLAP", "WALL_GAP"]}));
    for code in ["WALL_OPEN_END", "WALL_OVERLAP", "WALL_GAP"] {
        assert!(with_code(&r["check"], code).is_empty(), "{code} in the batch: {}", r["check"]);
        assert!(with_code(&all, code).is_empty(), "{code} in the drawing: {all}");
    }
}

/// The 220 x 300 columns and 220 x 400 beams of the basis member schedule the run drew from.
fn t2_member_schedule() -> Value {
    let columns = (1..=10).map(|k| json!({"key": format!("C{k}"), "cells": {"member": "column", "b": 220, "h": 300}}));
    let beams = (1..=15).map(|k| json!({"key": format!("B{k}"), "cells": {"member": "beam", "b": 220, "h": 400}}));
    json!({"ops": [{
        "op": "schedule", "kind": "members", "at": [36900, 18800], "plan": "T2-plan",
        "source": {"system": "basis", "project_id": 0, "jobs": ["structure v1"], "calculation_ids": [], "reviewed": false},
        "rows": columns.chain(beams).collect::<Vec<_>>(),
    }]})
}

/// The run's call after [`floor_t2`]: T2's columns and beams by schedule mark.
fn floor_t2_columns() -> Value {
    json!({
        "scale": "1:100",
        "region": {"name": "T2", "label": "Mặt bằng tầng 2 nháp", "origin": [25000, -1200], "size": [5000, 20000]},
        "ops": [
            {"op": "column", "at": [25000, 0], "mark": "C1", "id": "T2-C1"},
            {"op": "column", "at": [25000, 4500], "mark": "C2", "id": "T2-C2"},
            {"op": "column", "at": [25000, 9000], "mark": "C3", "id": "T2-C3"},
            {"op": "column", "at": [25000, 13500], "mark": "C4", "id": "T2-C4"},
            {"op": "column", "at": [25000, 18800], "mark": "C5", "id": "T2-C5"},
            {"op": "column", "at": [30000, 0], "mark": "C6", "id": "T2-C6"},
            {"op": "column", "at": [30000, 4500], "mark": "C7", "id": "T2-C7"},
            {"op": "column", "at": [30000, 9000], "mark": "C8", "id": "T2-C8"},
            {"op": "column", "at": [30000, 13500], "mark": "C9", "id": "T2-C9"},
            {"op": "column", "at": [30000, 18800], "mark": "C10", "id": "T2-C10"},
            {"op": "beam", "path": [[25000, 0], [25000, 4500]], "mark": "B1", "id": "T2-B1"},
            {"op": "beam", "path": [[25000, 4500], [25000, 9000]], "mark": "B2", "id": "T2-B2"},
            {"op": "beam", "path": [[25000, 9000], [25000, 13500]], "mark": "B3", "id": "T2-B3"},
            {"op": "beam", "path": [[25000, 13500], [25000, 18800]], "mark": "B4", "id": "T2-B4"},
            {"op": "beam", "path": [[30000, 0], [30000, 4500]], "mark": "B5", "id": "T2-B5"},
            {"op": "beam", "path": [[30000, 4500], [30000, 9000]], "mark": "B6", "id": "T2-B6"},
            {"op": "beam", "path": [[30000, 9000], [30000, 13500]], "mark": "B7", "id": "T2-B7"},
            {"op": "beam", "path": [[30000, 13500], [30000, 18800]], "mark": "B8", "id": "T2-B8"},
            {"op": "beam", "path": [[25000, 0], [30000, 0]], "mark": "B9", "id": "T2-B9"},
            {"op": "beam", "path": [[25000, 4500], [30000, 4500]], "mark": "B10", "id": "T2-B10"},
            {"op": "beam", "path": [[25000, 9000], [30000, 9000]], "mark": "B11", "id": "T2-B11"},
            {"op": "beam", "path": [[25000, 13500], [30000, 13500]], "mark": "B12", "id": "T2-B12"},
            {"op": "beam", "path": [[25000, 18800], [30000, 18800]], "mark": "B13", "id": "T2-B13"},
            {"op": "beam", "path": [[25000, 6750], [30000, 6750]], "mark": "B14", "id": "T2-B14"},
            {"op": "beam", "path": [[25000, 16150], [30000, 16150]], "mark": "B15", "id": "T2-B15"},
        ],
    })
}

#[test]
fn floor_t2_with_its_columns_has_no_wall_errors() {
    let mut s = metric();
    apply(&mut s, floor_t2());
    apply(&mut s, t2_member_schedule());
    let r = apply(&mut s, floor_t2_columns());
    let all = check(&mut s, json!({"rules": ["WALL_OPEN_END", "WALL_OVERLAP", "WALL_GAP"]}));
    for code in ["WALL_OPEN_END", "WALL_OVERLAP", "WALL_GAP"] {
        assert!(with_code(&r["check"], code).is_empty(), "{code} in the batch: {}", r["check"]);
        assert!(with_code(&all, code).is_empty(), "{code} in the drawing: {all}");
    }
}

#[test]
fn a_wall_end_300_from_a_column_is_still_open() {
    let mut s = metric();
    erased_step(&mut s);
    // The column's bottom edge runs at y 410, 300 above the open end at [3000, 110].
    apply(&mut s, json!([{"op": "column", "at": [3000, 560], "size": [220, 300]}]));
    let r = check(&mut s, json!({"rules": ["WALL_OPEN_END"]}));
    let mut at: Vec<Value> = with_code(&r, "WALL_OPEN_END").iter().map(|f| f["at"].clone()).collect();
    at.sort_by(|p, q| p[1].as_f64().unwrap().total_cmp(&q[1].as_f64().unwrap()));
    assert_eq!(at, [json!([3000.0, 55.0]), json!([3000.0, 110.0])], "{r}");
}
