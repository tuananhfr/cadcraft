//! `arch.apply` walls with L, T and X joins, door and window openings that cut their wall, and
//! rooms with their area.

mod common;

use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::PolyVertex;
use cadcraft_engine::doc::{Common, DimKind, Entity, EntityKind, Handle, Hatch, Line, LwPolyline, Space, entity_bounds};
use cadcraft_engine::geom::{Bounds2, Vec2, shoelace};
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn closed_wall() -> Value {
    json!({"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 200, "justify": "inside"})
}

fn partition() -> Value {
    json!({"op": "wall", "path": [[4000, 0], [4000, 12000]], "thickness": 100})
}

fn straight(id: &str) -> Value {
    json!({"op": "wall", "id": id, "path": [[0, 0], [5000, 0]], "thickness": 200})
}

fn segment(s: &Session, h: Handle) -> Option<(Vec2, Vec2)> {
    match &s.doc().unwrap().entity(h)?.kind {
        EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
        _ => None,
    }
}

fn wall_lines(s: &Session) -> Vec<(Vec2, Vec2)> {
    tagged(s, "wall").into_iter().filter_map(|h| segment(s, h)).collect()
}

fn on_layer(s: &Session, layer: &str) -> Vec<Arc<Entity>> {
    s.doc().unwrap().model.iter().filter(|e| e.common.layer == layer).cloned().collect()
}

fn lines_of(es: &[Arc<Entity>]) -> Vec<(Vec2, Vec2)> {
    es.iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect()
}

/// The x spans, smallest first, of the `lines` lying along y = `y`.
fn along_y(lines: &[(Vec2, Vec2)], y: f64) -> Vec<(f64, f64)> {
    let mut v: Vec<(f64, f64)> = lines
        .iter()
        .filter(|(a, b)| (a.y - y).abs() < TOL && (b.y - y).abs() < TOL && (a.x - b.x).abs() > TOL)
        .map(|(a, b)| (a.x.min(b.x), a.x.max(b.x)))
        .collect();
    v.sort_by(|p, q| p.0.total_cmp(&q.0));
    v
}

/// The y spans, smallest first, of the `lines` lying along x = `x`.
fn along_x(lines: &[(Vec2, Vec2)], x: f64) -> Vec<(f64, f64)> {
    let swapped: Vec<(Vec2, Vec2)> = lines.iter().map(|(a, b)| (Vec2::new(a.y, a.x), Vec2::new(b.y, b.x))).collect();
    along_y(&swapped, x)
}

#[track_caller]
fn assert_spans(got: Vec<(f64, f64)>, want: &[(f64, f64)]) {
    assert_eq!(got.len(), want.len(), "spans {got:?}, want {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((g.0 - w.0).abs() < TOL && (g.1 - w.1).abs() < TOL, "spans {got:?}, want {want:?}");
    }
}

fn handles(r: &Value, op: usize) -> Vec<Handle> {
    let mut v: Vec<Handle> = r["ops"][op]["handles"].as_array().unwrap().iter().map(|h| Handle::parse_hex(h.as_str().unwrap()).unwrap()).collect();
    v.sort();
    v
}

fn has_warning(r: &Value, code: &str) -> bool {
    r["warnings"].as_array().unwrap().iter().any(|w| w["code"] == code)
}

fn error(s: &mut Session, ops: Value) -> String {
    s.execute("arch.apply", &json!({ "ops": ops })).unwrap_err().to_string()
}

/// Handles of the wall lines tagged with wall id `id`, sorted.
fn wall_handles(s: &Session, id: &str) -> Vec<Handle> {
    let mut v: Vec<Handle> = tagged(s, "wall").into_iter().filter(|h| tag_of(s, *h).unwrap()["id"] == id).collect();
    v.sort();
    v
}

/// Texts on `layer`: value, height and box.
fn texts(s: &Session, layer: &str) -> Vec<(String, f64, Bounds2)> {
    let d = s.doc().unwrap();
    on_layer(s, layer)
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.value.clone(), t.height, entity_bounds(d, e, 0))),
            _ => None,
        })
        .collect()
}

#[test]
fn closed_wall_has_mitred_corners() {
    let mut s = metric();
    let r = apply(&mut s, json!([closed_wall()]));
    let w = wall_lines(&s);
    assert_eq!(w.len(), 8, "{w:?}");
    for y in [0.0, 12000.0] {
        assert_spans(along_y(&w, y), &[(0.0, 8000.0)]);
    }
    for x in [0.0, 8000.0] {
        assert_spans(along_x(&w, x), &[(0.0, 12000.0)]);
    }
    for y in [200.0, 11800.0] {
        assert_spans(along_y(&w, y), &[(200.0, 7800.0)]);
    }
    for x in [200.0, 7800.0] {
        assert_spans(along_x(&w, x), &[(200.0, 11800.0)]);
    }
    // No gap: every line end meets exactly one other line end.
    let ends: Vec<Vec2> = w.iter().flat_map(|(a, b)| [*a, *b]).collect();
    for p in &ends {
        assert_eq!(ends.iter().filter(|q| q.near(*p, TOL)).count(), 2, "{p:?} in {w:?}");
    }
    assert_eq!(r["ops"][0]["id"], "w1");
    assert_eq!(handles(&r, 0), wall_handles(&s, "w1"));
    let tag = tag_of(&s, handles(&r, 0)[0]).unwrap();
    assert_eq!(
        tag,
        json!({"kind": "wall", "id": "w1", "thickness": 200.0, "path": [[0.0, 0.0], [8000.0, 0.0], [8000.0, 12000.0], [0.0, 12000.0]],
               "justify": "inside", "closed": true, "seq": 1, "plan": null, "base": 0.0, "height": null})
    );
    assert!(r["warnings"].as_array().unwrap().is_empty(), "{r}");
}

#[test]
fn center_justify_straddles_the_path() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200}]));
    let w = wall_lines(&s);
    assert_spans(along_y(&w, 100.0), &[(0.0, 5000.0)]);
    assert_spans(along_y(&w, -100.0), &[(0.0, 5000.0)]);
    assert_spans(along_x(&w, 0.0), &[(-100.0, 100.0)]);
    assert_spans(along_x(&w, 5000.0), &[(-100.0, 100.0)]);
    assert_eq!(w.len(), 4, "{w:?}");
}

#[test]
fn t_join_opens_the_outer_wall() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall()]));
    let r = apply(&mut s, json!([partition()]));
    let w = wall_lines(&s);
    for y in [200.0, 11800.0] {
        assert_spans(along_y(&w, y), &[(200.0, 3950.0), (4050.0, 7800.0)]);
    }
    for x in [3950.0, 4050.0] {
        assert_spans(along_x(&w, x), &[(200.0, 11800.0)]);
    }
    // The outer faces stay whole and the partition draws no end lines.
    for y in [0.0, 12000.0] {
        assert_spans(along_y(&w, y), &[(0.0, 8000.0)]);
    }
    assert_eq!(w.len(), 12, "{w:?}");
    assert_eq!(r["ops"][0]["id"], "w2");
    let reported = handles(&r, 0);
    for h in wall_handles(&s, "w2") {
        assert!(reported.contains(&h), "{h:?} not in {reported:?}");
    }
    assert!(r["warnings"].as_array().unwrap().is_empty(), "{r}");
}

#[test]
fn a_wall_drawn_across_an_earlier_partition_end_joins_it() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[4000, 250], [4000, 11750]], "thickness": 100}]));
    let r = apply(&mut s, json!([closed_wall()]));
    let w = wall_lines(&s);
    for y in [200.0, 11800.0] {
        assert_spans(along_y(&w, y), &[(200.0, 3950.0), (4050.0, 7800.0)]);
    }
    for x in [3950.0, 4050.0] {
        assert_spans(along_x(&w, x), &[(200.0, 11800.0)]);
    }
    assert_eq!(w.len(), 12, "the partition's end lines are gone: {w:?}");
    let partition = wall_handles(&s, "w1");
    // Each end is carried to the middle of the wall it reaches.
    let path = tag_of(&s, partition[0]).unwrap()["path"].clone();
    let ys: Vec<f64> = path.as_array().unwrap().iter().map(|p| p[1].as_f64().unwrap()).collect();
    assert!((ys[0] - 100.0).abs() < TOL && (ys[1] - 11900.0).abs() < TOL, "{path}");
    for h in partition {
        assert!(handles(&r, 0).contains(&h), "the op reports the partition lines it changed: {h:?}");
    }
}

fn hexes(hs: &[Handle]) -> Vec<String> {
    hs.iter().map(|h| h.hex()).collect()
}

#[test]
fn a_copied_wall_line_is_not_part_of_the_wall() {
    let mut s = metric();
    apply(&mut s, json!([straight("w1")]));
    let before = wall_lines(&s);
    let face = *wall_handles(&s, "w1").iter().find(|h| segment(&s, **h).is_some_and(|(a, b)| a.y == 100.0 && b.y == 100.0)).unwrap();
    let copied = s.execute("copy", &json!({"handles": hexes(&[face]), "delta": [0, 3000]})).unwrap();
    let copy = *s.doc().unwrap().model.handles().iter().max().unwrap();
    assert_eq!(tag_of(&s, copy), None, "a copied part of a wall is plain geometry: {copied}");
    let copy_line = segment(&s, copy).unwrap();

    let r = apply(&mut s, json!([{"op": "wall", "path": [[2000, 2000], [2000, 4000]], "thickness": 100}]));
    assert!(has_warning(&r, "WALL_JOIN_SKIPPED"), "{r}");
    assert_eq!(segment(&s, copy), Some(copy_line), "the copy is left as it is");
    let w1: Vec<(Vec2, Vec2)> = wall_handles(&s, "w1").into_iter().filter(|h| *h != copy).filter_map(|h| segment(&s, h)).collect();
    assert_eq!(w1.len(), before.len(), "{w1:?}");
    assert_spans(along_y(&w1, 100.0), &[(0.0, 5000.0)]);
    assert_spans(along_y(&w1, -100.0), &[(0.0, 5000.0)]);
    let new_wall: Vec<(Vec2, Vec2)> = wall_handles(&s, "w2").into_iter().filter_map(|h| segment(&s, h)).collect();
    assert_spans(along_x(&new_wall, 1950.0), &[(2000.0, 4000.0)]);
}

#[test]
fn a_moved_whole_wall_no_longer_joins() {
    let mut s = metric();
    apply(&mut s, json!([straight("w1")]));
    let lines = wall_handles(&s, "w1");
    s.execute("move", &json!({"handles": hexes(&lines), "delta": [0, 3000]})).unwrap();
    let moved: Vec<(Vec2, Vec2)> = lines.iter().filter_map(|h| segment(&s, *h)).collect();

    let r = apply(&mut s, json!([{"op": "wall", "path": [[2500, -2000], [2500, 2000]], "thickness": 200}]));
    assert_eq!(r["ops"][0]["id"], "w2");
    assert_eq!(lines.iter().filter_map(|h| segment(&s, *h)).collect::<Vec<_>>(), moved, "the moved lines are not cut");
    let new_wall: Vec<(Vec2, Vec2)> = wall_handles(&s, "w2").into_iter().filter_map(|h| segment(&s, h)).collect();
    for x in [2400.0, 2600.0] {
        assert_spans(along_x(&new_wall, x), &[(-2000.0, 2000.0)]);
    }
    assert_eq!(new_wall.len(), 4, "{new_wall:?}");
}

#[test]
fn l_and_x_joins() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "id": "a", "path": [[0, 0], [5000, 0]], "thickness": 200}]));
    apply(&mut s, json!([{"op": "wall", "id": "b", "path": [[5000, 0], [5000, 4000]], "thickness": 200}]));
    let w = wall_lines(&s);
    assert_spans(along_y(&w, -100.0), &[(0.0, 5100.0)]);
    assert_spans(along_y(&w, 100.0), &[(0.0, 4900.0)]);
    assert_spans(along_x(&w, 5100.0), &[(-100.0, 4000.0)]);
    assert_spans(along_x(&w, 4900.0), &[(100.0, 4000.0)]);
    assert_spans(along_x(&w, 0.0), &[(-100.0, 100.0)]);
    assert_spans(along_y(&w, 4000.0), &[(4900.0, 5100.0)]);
    assert_eq!(w.len(), 6, "no end line at the corner: {w:?}");

    let mut s = metric();
    let r = apply(
        &mut s,
        json!([
            {"op": "wall", "id": "a", "path": [[0, 0], [6000, 0]], "thickness": 200},
            {"op": "wall", "id": "b", "path": [[3000, -3000], [3000, 3000]], "thickness": 200},
        ]),
    );
    let w = wall_lines(&s);
    for y in [100.0, -100.0] {
        assert_spans(along_y(&w, y), &[(0.0, 2900.0), (3100.0, 6000.0)]);
    }
    for x in [2900.0, 3100.0] {
        assert_spans(along_x(&w, x), &[(-3000.0, -100.0), (100.0, 3000.0)]);
    }
    assert_eq!(w.len(), 12, "{w:?}");
    // Wall `a` was cut by the next op of the same batch; its op reports what is left of it.
    assert_eq!(handles(&r, 0), wall_handles(&s, "a"));
    assert_eq!(handles(&r, 1), wall_handles(&s, "b"));
}

#[test]
fn untagged_wall_layer_line_is_left_alone() {
    let mut s = metric();
    let common = Common { layer: "A-WALL".into(), ..Common::default() };
    let line = EntityKind::Line(Line { a: Vec2::new(2000.0, -1000.0).to3(0.0), b: Vec2::new(2000.0, 1000.0).to3(0.0) });
    let h = s.doc_mut().unwrap().add(&Space::Model, common, line).unwrap();
    let before = s.doc().unwrap().entity(h).unwrap().clone();
    let r = apply(&mut s, json!([straight("w1")]));
    assert_eq!(s.doc().unwrap().entity(h).unwrap(), &before);
    assert!(has_warning(&r, "WALL_JOIN_SKIPPED"), "{r}");
    assert_spans(along_y(&wall_lines(&s), 100.0), &[(0.0, 5000.0)]);
}

#[track_caller]
fn assert_closed_step(s: &Session) {
    let w = wall_lines(s);
    assert_spans(along_x(&w, 3000.0), &[(-110.0, -55.0), (55.0, 110.0)]);
    for y in [110.0, -110.0] {
        assert_spans(along_y(&w, y), &[(0.0, 3000.0)]);
    }
    for y in [55.0, -55.0] {
        assert_spans(along_y(&w, y), &[(3000.0, 6000.0)]);
    }
    let ends: Vec<Vec2> = w.iter().flat_map(|(a, b)| [*a, *b]).collect();
    for p in &ends {
        assert_eq!(ends.iter().filter(|q| q.near(*p, TOL)).count(), 2, "{p:?} in {w:?}");
    }
}

#[test]
fn a_thinner_wall_continuing_a_wall_closes_the_step() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [3000, 0]], "thickness": 220},
            {"op": "wall", "path": [[3000, 0], [6000, 0]], "thickness": 110},
        ]),
    );
    assert_closed_step(&s);
}

#[test]
fn a_flush_continuation_keeps_one_step() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [3000, 0]], "thickness": 220, "justify": "left"},
            {"op": "wall", "path": [[3000, 0], [6000, 0]], "thickness": 110, "justify": "left"},
        ]),
    );
    assert_spans(along_x(&wall_lines(&s), 3000.0), &[(110.0, 220.0)]);
}

#[test]
fn the_thick_wall_drawn_second_closes_the_step_too() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "wall", "path": [[3000, 0], [6000, 0]], "thickness": 110}]));
    apply(&mut s, json!([{"op": "wall", "path": [[0, 0], [3000, 0]], "thickness": 220}]));
    assert_closed_step(&s);
}

#[test]
fn an_equal_continuation_leaves_no_line_across() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [3000, 0]], "thickness": 200},
            {"op": "wall", "path": [[3000, 0], [6000, 0]], "thickness": 200},
        ]),
    );
    assert!(along_x(&wall_lines(&s), 3000.0).is_empty(), "{:?}", wall_lines(&s));
}

#[test]
fn door_cuts_the_wall_and_swings() {
    let mut s = metric();
    let r = apply(
        &mut s,
        json!([straight("w1"), {"op": "opening", "type": "door", "at": [2000, 0], "width": 900, "wall": "w1", "hinge": "start", "side": "left"}]),
    );
    let w = wall_lines(&s);
    for y in [100.0, -100.0] {
        assert_spans(along_y(&w, y), &[(0.0, 1550.0), (2450.0, 5000.0)]);
    }
    let jambs = lines_of(&on_layer(&s, "A-WALL"));
    for x in [1550.0, 2450.0] {
        assert_spans(along_x(&jambs, x), &[(-100.0, 100.0)]);
    }
    let door = on_layer(&s, "A-DOOR");
    let leaves = lines_of(&door);
    assert_eq!(leaves.len(), 1, "{leaves:?}");
    let (a, b) = leaves[0];
    assert!((a.dist(b) - 900.0).abs() < TOL);
    assert!(a.y >= 100.0 - TOL && b.y >= 100.0 - TOL, "the leaf is on the left: {leaves:?}");
    let arcs: Vec<_> = door
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Arc(a) => Some(a.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(arcs.len(), 1);
    let arc = &arcs[0];
    assert!((arc.radius - 900.0).abs() < TOL);
    let sweep = (arc.end - arc.start).rem_euclid(TAU);
    assert!((sweep - FRAC_PI_2).abs() < 1e-9, "sweep {sweep}");
    let mid = Vec2::polar(arc.center.xy(), arc.radius, arc.start + sweep / 2.0);
    assert!(mid.y > 100.0, "the swing is on the left: {mid:?}");
    let ends = [Vec2::polar(arc.center.xy(), arc.radius, arc.start), Vec2::polar(arc.center.xy(), arc.radius, arc.end)];
    for p in [Vec2::new(2450.0, 100.0), Vec2::new(1550.0, 1000.0)] {
        assert!(ends.iter().any(|e| e.near(p, TOL)), "{p:?} is not an end of the arc {ends:?}");
    }
    let opening = tagged(&s, "opening");
    assert_eq!(opening.len(), 4, "two jambs, the leaf and the arc");
    assert_eq!(
        tag_of(&s, opening[0]).unwrap(),
        json!({"kind": "opening", "id": "o1", "type": "door", "wall": "w1", "at": [2000.0, 0.0], "width": 900.0, "hinge": "start", "side": "left", "seq": 2,
               "sill": 0.0, "head": 2200.0})
    );
    assert_eq!(r["ops"][1]["id"], "o1");
    assert_eq!(handles(&r, 0), wall_handles(&s, "w1"));
    for h in handles(&r, 1) {
        assert!(opening.contains(&h), "the door op reports its own objects, the wall op the wall: {h:?}");
    }
}

#[test]
fn window_draws_three_lines_on_a_wind_layer() {
    let mut s = metric();
    apply(&mut s, json!([straight("w1"), {"op": "opening", "type": "window", "at": [2500, 0], "width": 1200}]));
    let w = wall_lines(&s);
    for y in [100.0, -100.0] {
        assert_spans(along_y(&w, y), &[(0.0, 1900.0), (3100.0, 5000.0)]);
    }
    let glass = lines_of(&on_layer(&s, "A-WIND"));
    assert_eq!(glass.len(), 3, "{glass:?}");
    for y in [100.0, 0.0, -100.0] {
        assert_spans(along_y(&glass, y), &[(1900.0, 3100.0)]);
    }
}

#[test]
fn opening_snaps_to_the_nearest_wall() {
    let mut s = metric();
    apply(&mut s, json!([straight("w1")]));
    let r = apply(&mut s, json!([{"op": "opening", "type": "window", "at": [2000, 80], "width": 900}]));
    assert!(has_warning(&r, "OPENING_SNAPPED"), "{r}");
    assert_spans(along_y(&wall_lines(&s), 100.0), &[(0.0, 1550.0), (2450.0, 5000.0)]);
    assert_eq!(tag_of(&s, tagged(&s, "opening")[0]).unwrap()["at"], json!([2000.0, 0.0]));

    let e = error(&mut s, json!([{"op": "opening", "type": "door", "at": [2000, 2000], "width": 900}]));
    assert!(e.contains("op 0 (opening)") && e.contains("no wall within"), "{e}");
}

#[test]
fn opening_wider_than_the_wall_segment_errors() {
    let mut s = metric();
    let e = error(
        &mut s,
        json!([{"op": "wall", "id": "w1", "path": [[0, 0], [1000, 0]], "thickness": 200}, {"op": "opening", "type": "door", "at": [500, 0], "width": 1200}]),
    );
    assert!(e.contains("op 1 (opening)") && e.contains("does not fit"), "{e}");
    assert!(
        e.ends_with(
            "a 1200 wide opening centred at [500, 0] does not fit on wall `w1`: no free part of that face is 1200 long; move it to another wall"
        ),
        "{e}"
    );
    assert!(tagged(&s, "wall").is_empty());
}

/// A 5000 long wall `w1` with 100 partitions starting on its centre line at each of `xs`.
fn wall_with_partitions(xs: &[f64]) -> Vec<Value> {
    let mut ops = vec![json!({"op": "wall", "id": "w1", "path": [[0, 0], [5000, 0]], "thickness": 200})];
    ops.extend(xs.iter().map(|x| json!({"op": "wall", "path": [[*x, 0.0], [*x, 3000.0]], "thickness": 100})));
    ops
}

#[test]
fn an_opening_that_does_not_fit_says_where_its_centre_fits() {
    let mut s = metric();
    let mut ops = wall_with_partitions(&[2000.0]);
    ops.push(json!({"op": "opening", "type": "door", "at": [1700, 0], "width": 900}));
    let e = error(&mut s, json!(ops));
    assert!(
        e.ends_with(
            "a 900 wide opening centred at [1700, 0] does not fit on wall `w1`: the free part of that face runs from [0, 0] to [1950, 0] (1950); \
             centre it between [450, 0] and [1500, 0]"
        ),
        "{e}"
    );
}

#[test]
fn an_opening_in_a_short_free_part_is_pointed_to_the_nearest_one_that_fits() {
    let mut s = metric();
    let mut ops = wall_with_partitions(&[1000.0, 1500.0]);
    ops.push(json!({"op": "opening", "type": "door", "at": [1350, 0], "width": 900}));
    let e = error(&mut s, json!(ops));
    assert!(
        e.ends_with(
            "a 900 wide opening centred at [1350, 0] does not fit on wall `w1`: the free part of that face runs from [1550, 0] to [5000, 0] (3450); \
             centre it between [2000, 0] and [4550, 0]"
        ),
        "{e}"
    );
}

#[test]
fn a_room_needs_boundary_or_pick_but_not_both() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall()]));
    let both = error(&mut s, json!([{"op": "room", "name": "P1", "boundary": [[200, 200], [7800, 11800]], "pick": [4000, 6000]}]));
    assert!(both.ends_with("give `boundary` or `pick`, not both"), "{both}");
    let neither = error(&mut s, json!([{"op": "room", "name": "P1"}]));
    assert!(neither.ends_with("give `boundary` or `pick`"), "{neither}");
    assert!(tagged(&s, "room").is_empty());
}

/// The one door leaf of the drawing, its ends ordered by y.
fn door_leaf(s: &Session) -> (Vec2, Vec2) {
    let leaves = lines_of(&on_layer(s, "A-DOOR"));
    assert_eq!(leaves.len(), 1, "{leaves:?}");
    let (a, b) = leaves[0];
    if a.y <= b.y { (a, b) } else { (b, a) }
}

fn open_wall() -> Value {
    json!({"op": "wall", "id": "w1", "path": [[0, 0], [6000, 0]], "thickness": 100})
}

#[test]
fn a_door_in_a_clockwise_outer_wall_opens_inward_by_default() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [0, 4000], [6000, 4000], [6000, 0]], "closed": true, "thickness": 200},
            {"op": "opening", "type": "door", "at": [3000, 0], "width": 900},
        ]),
    );
    let (lo, hi) = door_leaf(&s);
    assert!((lo.y - 100.0).abs() < TOL && (hi.y - 1000.0).abs() < TOL, "the leaf opens into the loop: {lo:?} {hi:?}");
}

#[test]
fn into_puts_the_leaf_on_that_side() {
    let mut s = metric();
    apply(&mut s, json!([open_wall(), {"op": "opening", "type": "door", "at": [3000, 0], "width": 800, "into": [3000, -2000]}]));
    let (lo, hi) = door_leaf(&s);
    assert!((hi.y + 50.0).abs() < TOL && (lo.y + 850.0).abs() < TOL, "the leaf runs from y = -50 to y = -850: {lo:?} {hi:?}");
}

#[test]
fn hinge_toward_picks_the_jamb() {
    let mut s = metric();
    apply(&mut s, json!([open_wall(), {"op": "opening", "type": "door", "at": [3000, 0], "width": 800, "hinge_toward": [6000, 0]}]));
    let arcs: Vec<_> = on_layer(&s, "A-DOOR")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Arc(a) => Some(a.center.xy()),
            _ => None,
        })
        .collect();
    assert_eq!(arcs.len(), 1, "{arcs:?}");
    assert!(arcs[0].near(Vec2::new(3400.0, 50.0), TOL), "{arcs:?}");
}

#[test]
fn into_and_side_together_are_refused() {
    let mut s = metric();
    let e =
        error(&mut s, json!([open_wall(), {"op": "opening", "type": "door", "at": [3000, 0], "width": 800, "into": [3000, -2000], "side": "left"}]));
    assert!(e.contains("give `into` or `side`, not both"), "{e}");
    assert!(tagged(&s, "wall").is_empty() && tagged(&s, "opening").is_empty());
}

#[test]
fn into_on_a_window_is_refused() {
    let mut s = metric();
    let e = error(&mut s, json!([open_wall(), {"op": "opening", "type": "window", "at": [3000, 0], "width": 800, "into": [3000, -2000]}]));
    assert!(e.contains("are for doors"), "{e}");
    assert!(tagged(&s, "wall").is_empty() && tagged(&s, "opening").is_empty());
}

#[test]
fn room_from_boundary() {
    let mut s = metric();
    let r = apply(&mut s, json!([{"op": "room", "name": "PHÒNG NGỦ", "boundary": [[0, 0], [4000, 0], [4000, 6000], [0, 6000]]}]));
    let t = texts(&s, "A-ROOM");
    let mut values: Vec<&str> = t.iter().map(|(v, _, _)| v.as_str()).collect();
    values.sort();
    assert_eq!(values, ["PHÒNG NGỦ", "S = 24,0 m²"]);
    let room = Bounds2::new(Vec2::new(0.0, 0.0), Vec2::new(4000.0, 6000.0));
    for (v, height, b) in &t {
        assert_eq!(*height, 300.0);
        assert!(room.contains_box(b), "{v} at {b:?}");
    }
    assert!(!t[0].2.intersects(&t[1].2), "{t:?}");
    let rooms = tagged(&s, "room");
    assert_eq!(rooms.len(), 2);
    assert_eq!(
        tag_of(&s, rooms[0]).unwrap(),
        json!({"kind": "room", "id": "r1", "name": "PHÒNG NGỦ", "area": 24.0,
               "boundary": [[0.0, 0.0], [4000.0, 0.0], [4000.0, 6000.0], [0.0, 6000.0]], "holes": [],
               "source": "boundary", "text_height": 300.0})
    );
    assert_eq!(r["ops"][0]["id"], "r1");
}

#[test]
fn room_from_pick() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition()]));
    apply(&mut s, json!([{"op": "room", "name": "P1", "pick": [2000, 6000]}]));
    let t = texts(&s, "A-ROOM");
    let mut values: Vec<&str> = t.iter().map(|(v, _, _)| v.as_str()).collect();
    values.sort();
    assert_eq!(values, ["P1", "S = 43,5 m²"]);
    let left = Bounds2::new(Vec2::new(200.0, 200.0), Vec2::new(3950.0, 11800.0));
    for (v, _, b) in &t {
        assert!(left.contains_box(b), "{v} at {b:?}");
    }
    let area = tag_of(&s, tagged(&s, "room")[0]).unwrap()["area"].as_f64().unwrap();
    assert!((area - 43.5).abs() < 1e-6, "{area}");
}

#[test]
fn room_pick_outside_any_loop_errors() {
    let mut s = metric();
    let e = error(&mut s, json!([{"op": "room", "name": "P1", "pick": [0, 0]}]));
    assert!(e.contains("op 0 (room)") && e.contains("not inside"), "{e}");
    apply(&mut s, json!([closed_wall()]));
    let e = error(&mut s, json!([{"op": "room", "name": "P1", "pick": [20000, 20000]}]));
    assert!(e.contains("op 0 (room)") && e.contains("not inside"), "{e}");
    assert!(tagged(&s, "room").is_empty());
}

#[test]
fn a_shaft_inside_a_room_is_taken_out_of_its_area() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [6000, 0], [6000, 6000], [0, 6000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "wall", "path": [[2000, 2000], [3000, 2000], [3000, 3000], [2000, 3000]], "closed": true, "thickness": 100, "justify": "inside"},
            {"op": "room", "name": "P", "pick": [1000, 1000]}
        ]),
    );
    let t = texts(&s, "A-ROOM");
    assert!(t.iter().any(|(v, _, _)| v == "S = 30,4 m²"), "{t:?}");
    let holes = tag_of(&s, tagged(&s, "room")[0]).unwrap()["holes"].clone();
    let holes = holes.as_array().unwrap();
    assert_eq!(holes.len(), 1, "{holes:?}");
    assert_eq!(holes[0].as_array().unwrap().len(), 4, "{holes:?}");
}

/// An 8 x 6 m outer wall with partition `w2` stopping short of the top wall, and room `P` picked
/// left of it, with `close` when given.
fn room_beside_a_short_partition(s: &mut Session, close: Option<Value>) -> Value {
    let mut room = json!({"op": "room", "name": "P", "pick": [2000, 2000]});
    if let Some(close) = close {
        room["close"] = close;
    }
    apply(
        s,
        json!([
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "wall", "id": "w2", "path": [[4000, 200], [4000, 4000]], "thickness": 100},
            room
        ]),
    )
}

#[test]
fn a_room_open_to_another_warns_about_the_passage() {
    let mut s = metric();
    let r = room_beside_a_short_partition(&mut s, None);
    let w = r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == "ROOM_THROUGH_PASSAGE").unwrap_or_else(|| panic!("{r}"));
    let m = w["message"].as_str().unwrap();
    assert!(m.contains("`w2`") && m.contains("[4000, 4000]"), "{m}");
}

#[test]
fn close_splits_a_room_at_the_passage() {
    let mut s = metric();
    let r = room_beside_a_short_partition(&mut s, Some(json!([[[4000, 4000], [4000, 5800]]])));
    let t = texts(&s, "A-ROOM");
    assert!(t.iter().any(|(v, _, _)| v == "S = 21,1 m²"), "{t:?}");
    assert!(!has_warning(&r, "ROOM_THROUGH_PASSAGE"), "{r}");
}

#[test]
fn close_without_pick_is_refused() {
    let mut s = metric();
    let e = error(&mut s, json!([{"op": "room", "name": "P", "boundary": [[0, 0], [3000, 3000]], "close": [[[0, 0], [3000, 0]]]}]));
    assert!(e.contains("`close` needs `pick`"), "{e}");
}

/// What a linear dimension measures, along its direction.
fn measures(s: &Session, h: Handle) -> f64 {
    match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::Dimension(d) => match d.kind {
            DimKind::Linear { rotation } => (d.p14.xy() - d.p13.xy()).dot(Vec2::from_angle(rotation)).abs(),
            _ => panic!("not a linear dimension"),
        },
        _ => panic!("not a dimension"),
    }
}

fn is_associative(s: &Session, h: Handle) -> bool {
    matches!(&s.doc().unwrap().entity(h).unwrap().kind, EntityKind::Dimension(d) if !d.assoc.is_empty())
}

/// The face line of wall `id` lying along y = `y`.
fn face_along_y(s: &Session, id: &str, y: f64) -> Handle {
    *wall_handles(s, id).iter().find(|h| segment(s, **h).is_some_and(|(a, b)| (a.y - y).abs() < TOL && (b.y - y).abs() < TOL)).unwrap()
}

#[test]
fn dims_keep_their_measurement_when_a_later_batch_joins_or_cuts_their_wall() {
    let wall = json!({"op": "wall", "id": "w1", "path": [[0, 0], [5000, 0]], "thickness": 200, "justify": "left"});
    let dims = json!({"op": "dims", "points": [[0, 0], [5000, 0]], "offset": -800});
    let later = [
        ("an L mitre", json!({"op": "wall", "path": [[0, 0], [0, 4000]], "thickness": 200, "justify": "left"})),
        ("a T join", json!({"op": "wall", "path": [[2500, -3000], [2500, 0]], "thickness": 100})),
        ("a door", json!({"op": "opening", "type": "door", "at": [4000, 100], "width": 900, "wall": "w1"})),
    ];
    for (what, op) in later {
        let mut s = metric();
        let r = apply(&mut s, json!([wall, dims]));
        let ours = handles(&r, 1)[0];
        let face = face_along_y(&s, "w1", 0.0);
        let user = s.execute("dimlinear", &json!({"object": face.hex(), "at": [2500, -1600]})).unwrap();
        let user = Handle::parse_hex(user["handle"].as_str().unwrap()).unwrap();
        assert!(is_associative(&s, ours) && is_associative(&s, user), "{what}: both dimensions follow the wall face");
        let r = apply(&mut s, json!([op]));
        for (whose, h) in [("arch.apply's", ours), ("the user's", user)] {
            assert!((measures(&s, h) - 5000.0).abs() < TOL, "{what}: {whose} dimension now measures {}", measures(&s, h));
        }
        assert!(r["check"]["findings"].as_array().unwrap().iter().all(|f| f["code"] != "DIM_MISMATCH"), "{what}: {r}");
        let faces = wall_handles(&s, "w1").into_iter().filter_map(|h| segment(&s, h)).collect::<Vec<_>>();
        assert!(faces.len() >= 3, "{what}: the edited wall is still found by its tag: {faces:?}");
    }
}

/// The hatches on the wall fill layer.
fn fills(s: &Session) -> Vec<Hatch> {
    on_layer(s, "A-WALL-PATT")
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Hatch(h) => Some(h.clone()),
            _ => None,
        })
        .collect()
}

/// The area the hatches cover: each outer loop less its holes.
fn fill_area(hs: &[Hatch]) -> f64 {
    hs.iter()
        .flat_map(|h| &h.loops)
        .map(|l| {
            let a = shoelace(&l.vertices.iter().map(|v| v.p).collect::<Vec<_>>()).abs();
            if l.outer { a } else { -a }
        })
        .sum()
}

fn hatch_count(s: &Session) -> usize {
    s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Hatch(_))).count()
}

#[test]
fn walls_get_one_fill_per_piece() {
    let mut s = metric();
    let r = apply(&mut s, json!([closed_wall(), partition()]));
    let f = fills(&s);
    assert!(!f.is_empty() && f.iter().all(|h| h.solid), "{f:?}");
    let want = (8000.0 * 12000.0 - 7600.0 * 11600.0) + 100.0 * 11600.0;
    assert!((fill_area(&f) - want).abs() <= 1.0, "fill area {} want {want}", fill_area(&f));
    assert_eq!(r["fills"].as_array().map(Vec::len), Some(f.len()), "{r}");
}

#[test]
fn an_opening_cuts_the_fill() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition()]));
    let before = fill_area(&fills(&s));
    apply(&mut s, json!([{"op": "opening", "type": "door", "at": [2000, 100], "width": 900}]));
    let f = fills(&s);
    let after = fill_area(&f);
    assert!((before - after - 900.0 * 200.0).abs() <= 1.0, "fill area {before} then {after}");
    let in_gap = |p: Vec2| p.x > 1550.0 + TOL && p.x < 2450.0 - TOL && p.y > TOL && p.y < 200.0 - TOL;
    let points: Vec<Vec2> = f.iter().flat_map(|h| &h.loops).flat_map(|l| l.vertices.iter().map(|v| v.p)).collect();
    assert!(!points.iter().any(|p| in_gap(*p)), "{points:?}");
}

#[test]
fn wall_fill_none_draws_no_fill() {
    let mut s = metric();
    apply(&mut s, json!({"wall_fill": "none", "ops": [closed_wall(), partition()]}));
    assert_eq!(hatch_count(&s), 0);
}

#[test]
fn fills_are_one_undo_step_with_the_walls() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), partition()]));
    assert!(!fills(&s).is_empty());
    s.execute("undo", &json!({})).unwrap();
    assert!(tagged(&s, "wall").is_empty());
    assert_eq!(hatch_count(&s), 0);
}

#[test]
fn an_unknown_fill_pattern_is_refused() {
    let mut s = metric();
    let e = s.execute("arch.apply", &json!({"wall_fill": "NOPE", "ops": [closed_wall()]})).unwrap_err().to_string();
    assert!(e.contains("`wall_fill`: no hatch pattern `NOPE`"), "{e}");
    assert!(tagged(&s, "wall").is_empty());
}

#[test]
fn wall_with_one_point_or_zero_thickness_errors() {
    let mut s = metric();
    let e = error(&mut s, json!([straight("w1"), {"op": "wall", "path": [[0, 0]], "thickness": 200}]));
    assert!(e.contains("op 1 (wall)") && e.contains("path"), "{e}");
    let e = error(&mut s, json!([{"op": "wall", "path": [[0, 0], [1000, 0]], "thickness": 0}]));
    assert!(e.contains("op 0 (wall)") && e.contains("thickness"), "{e}");
    assert!(tagged(&s, "wall").is_empty());
}

/// The user's 6000 × 110 wall outline on `LPC Tuong`, untagged.
fn user_wall(s: &mut Session) -> Handle {
    let d = s.doc_mut().unwrap();
    d.ensure_layer("LPC Tuong");
    let vertices =
        [[0.0, 0.0], [6000.0, 0.0], [6000.0, 110.0], [0.0, 110.0]].iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    let outline = EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
    d.add(&Space::Model, Common { layer: "LPC Tuong".into(), ..Common::default() }, outline).unwrap()
}

fn path_of(s: &Session, id: &str) -> Vec<Vec2> {
    let h = wall_handles(s, id)[0];
    tag_of(s, h).unwrap()["path"].as_array().unwrap().iter().map(|p| Vec2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect()
}

fn warnings_with(r: &Value, code: &str) -> Vec<String> {
    r["warnings"].as_array().unwrap().iter().filter(|w| w["code"] == code).map(|w| w["message"].as_str().unwrap().to_string()).collect()
}

/// Whether a line tagged `id` runs across the wall end from [2950, y] to [3050, y].
fn capped_at(s: &Session, id: &str, y: f64) -> bool {
    let lines: Vec<(Vec2, Vec2)> = wall_handles(s, id).into_iter().filter_map(|h| segment(s, h)).collect();
    along_y(&lines, y).iter().any(|(a, b)| (a - 2950.0).abs() < TOL && (b - 3050.0).abs() < TOL)
}

#[test]
fn a_new_wall_butts_against_an_existing_wall_face() {
    let mut s = metric();
    let h = user_wall(&mut s);
    let before = s.doc().unwrap().entity(h).unwrap().clone();
    let r = apply(&mut s, json!([{"op": "wall", "path": [[3000, 2000], [3000, 300]], "thickness": 100}]));
    let path = path_of(&s, "w1");
    assert!(path.last().unwrap().dist(Vec2::new(3000.0, 110.0)) < TOL, "{path:?}");
    assert!(!capped_at(&s, "w1", 110.0), "{r}");
    assert_eq!(
        warnings_with(&r, "WALL_BUTTED"),
        ["wall `w1` ends against the existing wall on layer LPC Tuong at [3000, 110], which was left as drawn; adopt that wall to join it"],
        "{r}"
    );
    assert_eq!(s.doc().unwrap().entity(h).unwrap(), &before);
}

#[test]
fn a_wall_ending_inside_a_user_wall_is_trimmed_to_its_face() {
    let mut s = metric();
    user_wall(&mut s);
    let r = apply(&mut s, json!([{"op": "wall", "path": [[3000, 2000], [3000, 50]], "thickness": 100}]));
    let path = path_of(&s, "w1");
    assert!(path.last().unwrap().dist(Vec2::new(3000.0, 110.0)) < TOL, "{path:?}");
    assert!(!capped_at(&s, "w1", 110.0), "{r}");
    assert!(!capped_at(&s, "w1", 50.0), "{r}");
}

#[test]
fn a_far_wall_is_not_butted() {
    let mut s = metric();
    user_wall(&mut s);
    let r = apply(&mut s, json!([{"op": "wall", "path": [[3000, 2000], [3000, 600]], "thickness": 100}]));
    let path = path_of(&s, "w1");
    assert!(path.last().unwrap().dist(Vec2::new(3000.0, 600.0)) < TOL, "{path:?}");
    assert!(capped_at(&s, "w1", 600.0), "{r}");
    assert!(!has_warning(&r, "WALL_BUTTED"), "{r}");
}

/// A 4 x 5 m room loop with its lower-left centre-line corner at `x`.
fn room_loop(x: f64) -> Value {
    json!({"op": "wall", "path": [[x, 0.0], [x + 4000.0, 0.0], [x + 4000.0, 5000.0], [x, 5000.0]], "closed": true, "thickness": 200})
}

/// The straight walls the drawing's tagged walls draw, each centre-line segment once per wall.
fn wall_segments(s: &Session) -> Vec<(Vec2, Vec2)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for h in tagged(s, "wall") {
        let tag = tag_of(s, h).unwrap();
        if !seen.insert(tag["id"].as_str().unwrap().to_string()) {
            continue;
        }
        let pts: Vec<Vec2> = tag["path"].as_array().unwrap().iter().map(|p| Vec2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect();
        out.extend(pts.windows(2).map(|w| (w[0], w[1])));
        if tag["closed"] == true {
            out.push((pts[pts.len() - 1], pts[0]));
        }
    }
    out
}

fn assert_shared_once(s: &mut Session, r: &Value) {
    let segments = wall_segments(s);
    assert_eq!(segments.len(), 7, "two rooms sharing an edge are 7 walls: {segments:?}");
    let party = |(a, b): &(Vec2, Vec2)| (a.x - 4000.0).abs() < TOL && (b.x - 4000.0).abs() < TOL;
    assert_eq!(segments.iter().filter(|seg| party(seg)).count(), 1, "the shared edge is drawn once: {segments:?}");
    let codes = |r: &Value| -> Vec<String> { r["findings"].as_array().unwrap().iter().map(|f| f["code"].as_str().unwrap().to_string()).collect() };
    let batch = codes(&r["check"]);
    let all = codes(&s.execute("drawing.check", &json!({})).unwrap());
    for code in ["WALL_OVERLAP", "WALL_OPEN_END"] {
        assert!(!batch.iter().chain(&all).any(|c| c == code), "{code}: batch {batch:?}, drawing {all:?}");
    }
}

#[test]
fn room_loops_in_one_batch_share_their_common_wall() {
    let mut s = metric();
    let r = apply(&mut s, json!([room_loop(0.0), room_loop(4000.0)]));
    assert_shared_once(&mut s, &r);
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w["code"] == "WALL_SHARED"), "{r}");
}

#[test]
fn a_room_loop_beside_an_earlier_wall_shares_it() {
    let mut s = metric();
    apply(&mut s, json!([room_loop(0.0)]));
    let r = apply(&mut s, json!([room_loop(4000.0)]));
    assert_shared_once(&mut s, &r);
}

/// A closed 5000 x 18800 shell, 220 on its centre line, as floor T2 of the M9 run drew it.
fn shell() -> Value {
    json!({"op": "wall", "id": "shell", "path": [[0, 0], [5000, 0], [5000, 18800], [0, 18800]], "closed": true, "thickness": 220})
}

fn shell_lines(s: &Session) -> Vec<(Vec2, Vec2)> {
    wall_handles(s, "shell").into_iter().filter_map(|h| segment(s, h)).collect()
}

#[track_caller]
fn assert_no_findings(s: &mut Session, r: &Value, codes: &[&str]) {
    let all = s.execute("drawing.check", &json!({})).unwrap();
    for found in [&r["check"]["findings"], &all["findings"]] {
        let hit: Vec<&Value> = found.as_array().unwrap().iter().filter(|f| codes.is_empty() || codes.iter().any(|c| f["code"] == *c)).collect();
        assert!(hit.is_empty(), "{hit:?}");
    }
}

#[test]
fn partitions_ending_on_a_closed_shell_cut_its_inner_faces() {
    let mut s = metric();
    let partition = |y: f64| json!({"op": "wall", "path": [[0.0, y], [5000.0, y]], "thickness": 110});
    let r = apply(&mut s, json!([shell(), partition(4700.0), partition(9000.0), partition(13700.0)]));
    assert_no_findings(&mut s, &r, &["WALL_OPEN_END"]);
    let inner = [(110.0, 4645.0), (4755.0, 8945.0), (9055.0, 13645.0), (13755.0, 18690.0)];
    assert_spans(along_x(&shell_lines(&s), 110.0), &inner);
    assert_spans(along_x(&shell_lines(&s), 4890.0), &inner);
    for y in [4645.0, 4755.0, 8945.0, 9055.0, 13645.0, 13755.0] {
        assert_spans(along_y(&wall_lines(&s), y), &[(110.0, 4890.0)]);
    }
}

#[test]
fn a_balcony_loop_sharing_the_shell_front_keeps_the_shell_corners_closed() {
    let mut s = metric();
    let balcony = json!({"op": "wall", "id": "balcony", "path": [[0, -1200], [5000, -1200], [5000, 0], [0, 0]], "closed": true, "thickness": 110});
    let r = apply(&mut s, json!([shell(), balcony]));
    assert_no_findings(&mut s, &r, &[]);
    let lines = shell_lines(&s);
    assert_spans(along_y(&lines, 110.0), &[(110.0, 4890.0)]);
    for x in [110.0, 4890.0] {
        assert_spans(along_x(&lines, x), &[(110.0, 18690.0)]);
    }
    let front = along_y(&lines, -110.0);
    assert!((front[0].0 + 110.0).abs() < TOL && (front[front.len() - 1].1 - 5110.0).abs() < TOL, "{front:?}");
    for x in [-110.0, 5110.0] {
        assert_spans(along_x(&lines, x), &[(-110.0, 18910.0)]);
    }
}
