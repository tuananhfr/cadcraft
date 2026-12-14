//! `arch.apply` ops that change what an earlier batch drew, by kind and id.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle, Hatch, entity_bounds};
use cadcraft_engine::geom::shoelace;
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn outer() -> Value {
    json!({"op": "wall", "path": [[0, 0], [9000, 0], [9000, 6000], [0, 6000]], "closed": true, "thickness": 200})
}

fn partition() -> Value {
    json!({"op": "wall", "path": [[4500, 0], [4500, 6000]], "thickness": 100})
}

/// Closed wall w1, 9000 × 6000 on its centre line, 200 thick, and partition w2 across it, 100 thick.
fn plan() -> Session {
    let mut s = metric();
    apply(&mut s, json!([outer(), partition()]));
    s
}

fn delete(kind: &str, id: &str) -> Value {
    json!({"op": "delete", "kind": kind, "id": id})
}

fn count(s: &Session) -> usize {
    s.doc().unwrap().model.len()
}

/// The ids of every tagged entity.
fn tag_ids(s: &Session) -> Vec<String> {
    s.doc().unwrap().model.iter().filter_map(|e| tag_of(s, e.handle)?.get("id")?.as_str().map(str::to_string)).collect()
}

/// The lines of wall `id` lying along y = `y`, as [x_min, x_max], sorted.
fn face_at_y(s: &Session, id: &str, y: f64) -> Vec<[f64; 2]> {
    let d = s.doc().unwrap();
    let mut out: Vec<[f64; 2]> = tagged(s, "wall")
        .into_iter()
        .filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id))
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Line(l) if (l.a.y - y).abs() <= TOL && (l.b.y - y).abs() <= TOL => Some([l.a.x.min(l.b.x), l.a.x.max(l.b.x)]),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    out
}

fn assert_one_line(s: &Session, id: &str, y: f64, from: f64, to: f64) {
    let lines = face_at_y(s, id, y);
    assert!(
        lines.len() == 1 && (lines[0][0] - from).abs() <= TOL && (lines[0][1] - to).abs() <= TOL,
        "face y = {y} of {id}: {lines:?}, want one line from {from} to {to}"
    );
}

/// The tagged wall fills.
fn fills(s: &Session) -> Vec<Hatch> {
    tagged(s, "wall_fill")
        .into_iter()
        .filter_map(|h| match &s.doc().unwrap().entity(h)?.kind {
            EntityKind::Hatch(h) => Some(h.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn no_wall_fill_survives_a_later_door_edit() {
    let mut s = metric();
    apply(&mut s, json!({"wall_fill": "none", "ops": [outer()]}));
    assert!(fills(&s).is_empty());
    apply(&mut s, json!([{"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]));
    assert!(fills(&s).is_empty(), "adding a door must keep the user's no-fill choice");
    apply(&mut s, json!([{"op": "edit", "kind": "opening", "id": "o1", "width": 1000}]));
    assert!(fills(&s).is_empty(), "editing a door must not recreate a removed wall hatch");
}

#[test]
fn removing_wall_fill_is_remembered_but_can_be_explicitly_reenabled() {
    let mut s = metric();
    apply(&mut s, json!([outer()]));
    assert!(!fills(&s).is_empty());
    apply(&mut s, json!({"wall_fill": "none", "ops": [{"op": "edit", "kind": "wall", "id": "w1", "thickness": 200}]}));
    assert!(fills(&s).is_empty());
    apply(&mut s, json!([{"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]));
    assert!(fills(&s).is_empty(), "an explicit no-fill edit must outlive its batch");
    apply(&mut s, json!({"wall_fill": "solid", "ops": [{"op": "edit", "kind": "opening", "id": "o1", "width": 1000}]}));
    assert!(!fills(&s).is_empty(), "explicit fill still works after disabling it");
    apply(&mut s, json!([{"op": "edit", "kind": "opening", "id": "o1", "width": 900}]));
    assert!(!fills(&s).is_empty(), "the explicit re-enable is retained");
}

#[test]
fn repointing_a_door_to_an_explicit_wall_heals_the_old_gap_and_keeps_its_id() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op":"wall", "path":[[0,0],[6000,0]], "thickness":200},
            {"op":"wall", "path":[[0,3000],[6000,3000]], "thickness":200},
            {"op":"opening", "type":"door", "wall":"w1", "at":[2000,0], "width":900}
        ]),
    );
    let before = face_at_y(&s, "w1", 100.0);
    assert_eq!(before.len(), 2);
    apply(&mut s, json!([{"op":"edit", "kind":"opening", "id":"o1", "wall":"w2", "at":[2500,3000]}]));
    assert_one_line(&s, "w1", 100.0, 0.0, 6000.0);
    assert_eq!(face_at_y(&s, "w2", 3100.0).len(), 2);
    let openings = tagged(&s, "opening");
    assert!(!openings.is_empty());
    for h in openings {
        let t = tag_of(&s, h).unwrap();
        assert_eq!(t["id"], "o1");
        assert_eq!(t["wall"], "w2");
        assert_eq!(t["at"], json!([2500.0, 3000.0]));
    }
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(face_at_y(&s, "w1", 100.0), before);
    assert_one_line(&s, "w2", 3100.0, 0.0, 6000.0);
}

#[test]
fn a_new_bare_wall_keeps_the_existing_wall_fill_at_their_join() {
    let mut s = metric();
    apply(&mut s, json!([{"op":"wall", "path":[[0,0],[6000,0]], "thickness":200}]));
    let old_area = fill_area(&fills(&s));
    assert!((old_area - 1_200_000.0).abs() < 1.0);
    apply(&mut s, json!([{"op":"wall", "path":[[3000,0],[3000,3000]], "thickness":200,"fill":false}]));
    let area = fill_area(&fills(&s));
    assert!((area - old_area).abs() < 1.0, "new bare branch must not clear or extend the existing fill: {area}");
    apply(&mut s, json!([{"op":"opening","type":"door","wall":"w2","at":[3000,1500],"width":900}]));
    assert!((fill_area(&fills(&s)) - old_area).abs() < 1.0);
}

#[test]
fn removing_one_walls_fill_does_not_clear_its_neighbours() {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op":"wall","path":[[0,0],[6000,0]],"thickness":200},
            {"op":"wall","path":[[3000,0],[3000,3000]],"thickness":200}
        ]),
    );
    let filled = fill_area(&fills(&s));
    apply(&mut s, json!([{"op":"edit","kind":"wall","id":"w2","fill":false}]));
    assert!((fill_area(&fills(&s)) - 1_200_000.0).abs() < 1.0);
    apply(&mut s, json!([{"op":"edit","kind":"wall","id":"w2","thickness":200}]));
    assert!((fill_area(&fills(&s)) - 1_200_000.0).abs() < 1.0);
    apply(&mut s, json!([{"op":"edit","kind":"wall","id":"w2","fill":true}]));
    assert!((fill_area(&fills(&s)) - filled).abs() < 1.0);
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

#[test]
fn delete_a_partition_heals_the_outer_wall() {
    let mut s = plan();
    let ring = 9200.0 * 6200.0 - 8800.0 * 5800.0;
    let before = fill_area(&fills(&s));
    assert!((before - (ring + 100.0 * 5800.0)).abs() <= 1.0, "fill area before {before}");
    let r = apply(&mut s, json!([delete("wall", "w2")]));
    let op = &r["ops"][0];
    assert_eq!((&op["op"], &op["kind"], &op["id"]), (&json!("delete"), &json!("wall"), &json!("w2")), "{r}");
    assert!(!tag_ids(&s).iter().any(|id| id == "w2"), "{:?}", tag_ids(&s));
    assert_one_line(&s, "w1", 100.0, 100.0, 8900.0);
    assert_one_line(&s, "w1", 5900.0, 100.0, 8900.0);
    // The partition's fill goes with it; the outer wall's ring is filled whole.
    let after = fill_area(&fills(&s));
    assert!((after - ring).abs() <= 1.0, "fill area after {after}, want {ring}");
}

#[test]
fn delete_a_lone_wall_takes_its_fill() {
    let mut s = metric();
    apply(&mut s, json!([outer(), {"op": "wall", "path": [[20000, 0], [26000, 0]], "thickness": 200}]));
    let ring = 9200.0 * 6200.0 - 8800.0 * 5800.0;
    let before = fill_area(&fills(&s));
    assert!((before - (ring + 200.0 * 6000.0)).abs() <= 1.0, "fill area before {before}");
    apply(&mut s, json!([delete("wall", "w2")]));
    let after = fill_area(&fills(&s));
    assert!((after - ring).abs() <= 1.0, "fill area after {after}, want {ring}");
}

#[test]
fn delete_a_wall_takes_its_openings() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "opening", "type": "door", "wall": "w2", "at": [4500, 3000], "width": 900}]));
    assert!(tag_ids(&s).iter().any(|id| id == "o1"));
    apply(&mut s, json!([delete("wall", "w2")]));
    assert!(!tag_ids(&s).iter().any(|id| id == "o1"), "{:?}", tag_ids(&s));
}

#[test]
fn delete_an_opening_closes_the_gap() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]));
    assert_eq!(face_at_y(&s, "w1", -100.0).len(), 2);
    apply(&mut s, json!([delete("opening", "o1")]));
    assert_one_line(&s, "w1", -100.0, -100.0, 9100.0);
    assert!(!tag_ids(&s).iter().any(|id| id == "o1"), "{:?}", tag_ids(&s));
}

#[test]
fn delete_a_room_removes_its_texts() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "room", "name": "P. NGỦ 1", "pick": [2000, 3000]}]));
    apply(&mut s, json!([delete("room", "r1")]));
    let d = s.doc().unwrap();
    let left: Vec<_> = tagged(&s, "room")
        .into_iter()
        .filter(|h| matches!(d.entity(*h).map(|e| &e.kind), Some(EntityKind::Text(_) | EntityKind::MText(_))))
        .filter(|h| tag_of(&s, *h).is_some_and(|t| t["id"] == "r1"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn delete_a_dims_chain() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "dims", "points": [[0, 0], [9000, 0]], "offset": -800}]));
    let dims = |s: &Session| s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Dimension(_))).count();
    assert!(dims(&s) > 0);
    apply(&mut s, json!([delete("dims", "d1")]));
    assert_eq!(dims(&s), 0);
}

#[test]
fn delete_an_unknown_id_fails() {
    let mut s = plan();
    let n = count(&s);
    let e = s.execute("arch.apply", &json!({"ops": [delete("wall", "w9")]})).unwrap_err().to_string();
    assert!(e.contains("there is no wall `w9` drawn by arch.apply in the drawing"), "{e}");
    assert_eq!(count(&s), n);
}

#[test]
fn delete_is_one_undo_step() {
    let mut s = plan();
    let n = count(&s);
    let w2 = |s: &Session| tagged(s, "wall").into_iter().filter_map(|h| tag_of(s, h)).find(|t| t["id"] == "w2");
    let tag = w2(&s).unwrap();
    apply(&mut s, json!([delete("wall", "w2")]));
    assert!(w2(&s).is_none());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(count(&s), n);
    assert_eq!(w2(&s), Some(tag));
}

#[test]
fn rebuilt_walls_keep_their_layer_and_region() {
    let mut s = metric();
    let region = json!({"name": "T1", "origin": [-1000, -1000], "size": [11000, 8000]});
    apply(&mut s, json!({"layers": {"wall": "LPC Tuong"}, "region": region, "ops": [outer(), partition()]}));
    apply(&mut s, json!({"layers": {"wall": "LPC Tuong"}, "ops": [{"op": "opening", "type": "door", "at": [2000, 0], "width": 900}]}));
    apply(&mut s, json!([delete("opening", "o1")]));
    let d = s.doc().unwrap();
    for h in tagged(&s, "wall") {
        let e = d.entity(h).unwrap();
        assert_eq!(e.common.layer, "LPC Tuong");
        assert_eq!(tag_of(&s, h).unwrap()["region"], "T1", "{:?}", tag_of(&s, h));
    }
    assert!(d.layer("A-WALL").is_none(), "the delete batch made layer A-WALL");
}

/// Wall w1 from [0, 0] to [6000, 0], 200 thick, and w2 from its middle up to [3000, 4000], 100 thick.
fn tee() -> Session {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [6000, 0]], "thickness": 200},
            {"op": "wall", "path": [[3000, 0], [3000, 4000]], "thickness": 100},
        ]),
    );
    s
}

/// The tag of wall `id`'s first line.
fn wall_tag(s: &Session, id: &str) -> Value {
    tagged(s, "wall").into_iter().filter_map(|h| tag_of(s, h)).find(|t| t["id"] == id).unwrap_or_else(|| panic!("no wall {id}"))
}

/// The lines of wall `id` lying along x = `x`, as [y_min, y_max], sorted.
fn face_at_x(s: &Session, id: &str, x: f64) -> Vec<[f64; 2]> {
    let d = s.doc().unwrap();
    let mut out: Vec<[f64; 2]> = tagged(s, "wall")
        .into_iter()
        .filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id))
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Line(l) if (l.a.x - x).abs() <= TOL && (l.b.x - x).abs() <= TOL => Some([l.a.y.min(l.b.y), l.a.y.max(l.b.y)]),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    out
}

fn assert_spans(got: &[[f64; 2]], want: &[[f64; 2]], what: &str) {
    let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g[0] - w[0]).abs() <= TOL && (g[1] - w[1]).abs() <= TOL);
    assert!(same, "{what}: {got:?}, want {want:?}");
}

fn first_point(t: &Value) -> [f64; 2] {
    [t["path"][0][0].as_f64().unwrap(), t["path"][0][1].as_f64().unwrap()]
}

#[test]
fn move_a_partition_sideways_keeps_it_wall_to_wall() {
    let mut s = plan();
    let r = apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w2", "by": [500, 0]}]));
    let op = &r["ops"][0];
    assert_eq!((&op["op"], &op["kind"], &op["id"]), (&json!("move"), &json!("wall"), &json!("w2")), "{r}");
    assert_eq!(wall_tag(&s, "w2")["path"], json!([[5000.0, 0.0], [5000.0, 6000.0]]));
    // The old T at x = 4500 healed; the new one breaks the inner face exactly across w2.
    assert_spans(&face_at_y(&s, "w1", 100.0), &[[100.0, 4950.0], [5050.0, 8900.0]], "w1 face y = 100");
    assert_spans(&face_at_y(&s, "w1", 5900.0), &[[100.0, 4950.0], [5050.0, 8900.0]], "w1 face y = 5900");
    for x in [4950.0, 5050.0] {
        assert_spans(&face_at_x(&s, "w2", x), &[[100.0, 5900.0]], &format!("w2 face x = {x}"));
    }
    assert_eq!(wall_tag(&s, "w2")["seq"], 2);
    let ring = 9200.0 * 6200.0 - 8800.0 * 5800.0;
    let fill = fill_area(&fills(&s));
    assert!((fill - (ring + 100.0 * 5800.0)).abs() <= 1.0, "fill area {fill}");
}

#[test]
fn move_a_wall_extends_the_walls_that_end_on_it() {
    let mut s = tee();
    apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w1", "by": [0, -500]}]));
    assert_eq!(first_point(&wall_tag(&s, "w2")), [3000.0, -500.0]);
    assert_eq!(wall_tag(&s, "w1")["path"], json!([[0.0, -500.0], [6000.0, -500.0]]));
}

#[test]
fn edit_wall_thickness_rebuilds_faces() {
    let mut s = plan();
    let r = apply(&mut s, json!([{"op": "edit", "kind": "wall", "id": "w2", "thickness": 220}]));
    assert_eq!(r["ops"][0]["op"], "edit", "{r}");
    for x in [4390.0, 4610.0] {
        assert_spans(&face_at_x(&s, "w2", x), &[[100.0, 5900.0]], &format!("w2 face x = {x}"));
    }
    assert!(face_at_x(&s, "w2", 4450.0).is_empty());
    assert_eq!(wall_tag(&s, "w2")["thickness"], json!(220.0));
    let ring = 9200.0 * 6200.0 - 8800.0 * 5800.0;
    let fill = fill_area(&fills(&s));
    assert!((fill - (ring + 220.0 * 5800.0)).abs() <= 1.0, "fill area {fill}");
}

#[test]
fn edit_wall_path_reattaches_walls_ending_on_it() {
    let mut s = tee();
    apply(&mut s, json!([{"op": "edit", "kind": "wall", "id": "w1", "path": [[0, 300], [6000, 300]]}]));
    assert_eq!(first_point(&wall_tag(&s, "w2")), [3000.0, 300.0]);
}

#[test]
fn an_end_that_cannot_follow_warns_detached() {
    let mut s = tee();
    let r = apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w1", "by": [10000, 0]}]));
    let warning = r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == "WALL_DETACHED").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(warning["message"], "the end of wall `w2` at [3000, 0] no longer meets wall `w1` after the edit; extend or move it");
    assert_eq!(wall_tag(&s, "w2")["path"], json!([[3000.0, 0.0], [3000.0, 4000.0]]));
}

#[test]
fn edit_rejects_a_field_of_another_kind() {
    let mut s = plan();
    let e = s.execute("arch.apply", &json!({"ops": [{"op": "edit", "kind": "room", "id": "r1", "thickness": 200}]})).unwrap_err().to_string();
    assert!(e.contains("op 0: `thickness` does not apply to a room"), "{e}");
}

#[test]
fn move_a_room_is_refused_by_the_schema() {
    let mut s = plan();
    let n = count(&s);
    let e = s.execute("arch.apply", &json!({"ops": [{"op": "move", "kind": "room", "id": "r1", "by": [1, 0]}]})).unwrap_err().to_string();
    assert!(e.contains("room"), "{e}");
    assert_eq!(count(&s), n);
}

fn shift(kind: &str, id: &str, by: [f64; 2]) -> Value {
    json!({"op": "move", "kind": kind, "id": id, "by": by})
}

/// A 900 door on partition w2, half way up it.
fn door_on_w2() -> Value {
    json!({"op": "opening", "type": "door", "wall": "w2", "at": [4500, 3000], "width": 900})
}

/// A 900 door on the bottom side of w1.
fn door_on_w1() -> Value {
    json!({"op": "opening", "type": "door", "at": [2000, 0], "width": 900})
}

/// The entities tagged `kind` with `id`.
fn members_of(s: &Session, kind: &str, id: &str) -> Vec<Handle> {
    tagged(s, kind).into_iter().filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id)).collect()
}

fn tag_with(s: &Session, kind: &str, id: &str) -> Value {
    members_of(s, kind, id).first().and_then(|h| tag_of(s, *h)).unwrap_or_else(|| panic!("no {kind} {id}"))
}

fn warning<'a>(r: &'a Value, code: &str) -> &'a Value {
    r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == code).unwrap_or_else(|| panic!("no {code} in {r}"))
}

fn fails(s: &mut Session, ops: Value) -> String {
    s.execute("arch.apply", &json!({"ops": ops})).unwrap_err().to_string()
}

/// The texts of room `id`.
fn room_texts(s: &Session, id: &str) -> Vec<String> {
    let d = s.doc().unwrap();
    members_of(s, "room", id)
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect()
}

/// What each dimension of chain `id` measures, sorted.
fn measures(s: &Session, id: &str) -> Vec<f64> {
    let d = s.doc().unwrap();
    let mut out: Vec<f64> = members_of(s, "dims", id)
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Dimension(dm) => Some(dm.p13.xy().dist(dm.p14.xy())),
            _ => None,
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out
}

fn chain_over_w2() -> Value {
    json!({"op": "dims", "points": [[0, 0], [4500, 0], [9000, 0]], "offset": -800})
}

#[test]
fn a_door_moves_with_its_wall() {
    let mut s = plan();
    apply(&mut s, json!([door_on_w2()]));
    let boxes = |s: &Session| {
        let d = s.doc().unwrap();
        let mut out: Vec<[f64; 4]> = members_of(s, "opening", "o1")
            .into_iter()
            .map(|h| {
                let b = entity_bounds(d, d.entity(h).unwrap(), 0);
                [b.min.x, b.min.y, b.max.x, b.max.y]
            })
            .collect();
        out.sort_by(|a, b| a.iter().zip(b).map(|(p, q)| p.total_cmp(q)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
        out
    };
    let before = boxes(&s);
    assert_eq!(before.len(), 4, "two jambs, a leaf and its swing: {before:?}");
    apply(&mut s, json!([shift("wall", "w2", [500.0, 0.0])]));
    assert_eq!(tag_with(&s, "opening", "o1")["at"], json!([5000.0, 3000.0]));
    let after = boxes(&s);
    let want: Vec<[f64; 4]> = before.iter().map(|b| [b[0] + 500.0, b[1], b[2] + 500.0, b[3]]).collect();
    let same = after.len() == want.len() && after.iter().zip(&want).all(|(a, w)| a.iter().zip(w).all(|(p, q)| (p - q).abs() <= TOL));
    assert!(same, "door entities {after:?}, want {want:?}");
}

#[test]
fn move_an_opening_slides_it_along_the_wall() {
    let mut s = plan();
    apply(&mut s, json!([door_on_w1()]));
    let r = apply(&mut s, json!([shift("opening", "o1", [1000.0, 0.0])]));
    let op = &r["ops"][0];
    assert_eq!((&op["op"], &op["kind"], &op["id"]), (&json!("move"), &json!("opening"), &json!("o1")), "{r}");
    assert_eq!(tag_with(&s, "opening", "o1")["at"], json!([3000.0, 0.0]));
    assert_spans(&face_at_y(&s, "w1", -100.0), &[[-100.0, 2550.0], [3450.0, 9100.0]], "w1 face y = -100");
}

#[test]
fn moving_an_opening_off_its_wall_fails() {
    let mut s = plan();
    apply(&mut s, json!([door_on_w1()]));
    let n = count(&s);
    let e = fails(&mut s, json!([shift("opening", "o1", [0.0, 500.0])]));
    assert!(e.contains("an opening moves only along its wall; use edit with wall and at to place it in another wall"), "{e}");
    assert_eq!(count(&s), n);
}

#[test]
fn an_opening_that_no_longer_fits_fails_the_batch() {
    let mut s = plan();
    apply(&mut s, json!([door_on_w2()]));
    let (n, w2, o1) = (count(&s), wall_tag(&s, "w2"), tag_with(&s, "opening", "o1"));
    let e = fails(&mut s, json!([{"op": "edit", "kind": "wall", "id": "w2", "path": [[4500, 0], [4500, 800]]}]));
    assert!(e.contains("after this op, opening `o1` (900 wide) no longer fits on wall `w2`; move, resize or delete it first"), "{e}");
    assert_eq!((count(&s), wall_tag(&s, "w2"), tag_with(&s, "opening", "o1")), (n, w2, o1));
}

#[test]
fn edit_an_opening_width_and_type() {
    let mut s = plan();
    apply(&mut s, json!([door_on_w1()]));
    let r = apply(&mut s, json!([{"op": "edit", "kind": "opening", "id": "o1", "width": 1200, "type": "window"}]));
    assert_eq!((&r["ops"][0]["op"], &r["ops"][0]["kind"]), (&json!("edit"), &json!("opening")), "{r}");
    let t = tag_with(&s, "opening", "o1");
    assert_eq!((t["width"].as_f64(), &t["type"]), (Some(1200.0), &json!("window")), "{t}");
    let d = s.doc().unwrap();
    let arcs = members_of(&s, "opening", "o1").into_iter().filter(|h| matches!(d.entity(*h).unwrap().kind, EntityKind::Arc(_))).count();
    assert_eq!(arcs, 0, "the door leaf's swing is gone");
    assert_spans(&face_at_y(&s, "w1", -100.0), &[[-100.0, 1400.0], [2600.0, 9100.0]], "w1 face y = -100");
}

#[test]
fn pick_rooms_follow_a_moved_wall() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "room", "name": "P. NGỦ 1", "pick": [2000, 3000]}, {"op": "room", "name": "P. NGỦ 2", "pick": [7000, 3000]}]));
    let area = |s: &Session, id: &str| tag_with(s, "room", id)["area"].as_f64().unwrap();
    let (a1, a2) = (area(&s, "r1"), area(&s, "r2"));
    apply(&mut s, json!([shift("wall", "w2", [1000.0, 0.0])]));
    let (b1, b2) = (area(&s, "r1"), area(&s, "r2"));
    assert!((b1 - a1 - 5.80).abs() <= 0.01 && (b1 - 31.03).abs() <= 0.01, "r1 {a1} → {b1}");
    assert!((a2 - b2 - 5.80).abs() <= 0.01, "r2 {a2} → {b2}");
    for (id, area) in [("r1", b1), ("r2", b2)] {
        let label = format!("S = {area:.1} m²").replace('.', ",");
        let texts = room_texts(&s, id);
        assert!(texts.contains(&label), "room {id}: {texts:?}, want {label}");
    }
}

#[test]
fn boundary_rooms_warn_not_updated() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "room", "name": "KHO", "boundary": [[100, 100], [4450, 5900]], "id": "r3"}]));
    let before = tag_with(&s, "room", "r3");
    let r = apply(&mut s, json!([shift("wall", "w2", [1000.0, 0.0])]));
    let w = warning(&r, "ROOM_NOT_UPDATED");
    assert_eq!(w["message"], "room `r3` has a fixed boundary and was not updated; edit its boundary or redraw it with pick");
    assert_eq!(tag_with(&s, "room", "r3"), before);
}

#[test]
fn dims_follow_a_moved_wall() {
    let mut s = plan();
    apply(&mut s, json!([chain_over_w2()]));
    apply(&mut s, json!([shift("wall", "w2", [1000.0, 0.0])]));
    assert_eq!(tag_with(&s, "dims", "d1")["points"], json!([[0.0, 0.0], [5500.0, 0.0], [9000.0, 0.0]]));
    let m = measures(&s, "d1");
    assert!(m.len() == 2 && (m[0] - 3500.0).abs() <= TOL && (m[1] - 5500.0).abs() <= TOL, "{m:?}");
}

#[test]
fn a_dims_point_on_a_deleted_wall_is_dropped() {
    let mut s = plan();
    apply(&mut s, json!([chain_over_w2()]));
    let r = apply(&mut s, json!([delete("wall", "w2")]));
    assert_eq!(tag_with(&s, "dims", "d1")["points"], json!([[0.0, 0.0], [9000.0, 0.0]]));
    let w = warning(&r, "DIMS_POINT_DROPPED");
    assert_eq!(w["message"], "dimension chain `d1` lost the point at [4500, 0] because wall `w2` was deleted");
    let m = measures(&s, "d1");
    assert!(m.len() == 1 && (m[0] - 9000.0).abs() <= TOL, "{m:?}");
}

#[test]
fn move_a_dims_chain() {
    let mut s = plan();
    apply(&mut s, json!([chain_over_w2()]));
    let points = tag_with(&s, "dims", "d1")["points"].clone();
    let r = apply(&mut s, json!([shift("dims", "d1", [0.0, -500.0])]));
    assert_eq!((&r["ops"][0]["op"], &r["ops"][0]["kind"]), (&json!("move"), &json!("dims")), "{r}");
    let t = tag_with(&s, "dims", "d1");
    assert_eq!((t["offset"].as_f64(), &t["points"]), (Some(-1300.0), &points));
    let d = s.doc().unwrap();
    for h in members_of(&s, "dims", "d1") {
        let EntityKind::Dimension(dm) = &d.entity(h).unwrap().kind else { panic!("not a dimension") };
        assert!((dm.defpt.y + 1300.0).abs() <= TOL, "dimension line at y = {}", dm.defpt.y);
    }
}

#[test]
fn edit_a_room_name() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "room", "name": "P. NGỦ 1", "pick": [2000, 3000]}]));
    let area = tag_with(&s, "room", "r1")["area"].as_f64().unwrap();
    apply(&mut s, json!([{"op": "edit", "kind": "room", "id": "r1", "name": "P. KHÁCH"}]));
    let texts = room_texts(&s, "r1");
    assert!(texts.iter().any(|t| t.starts_with("P. KHÁCH")), "{texts:?}");
    let t = tag_with(&s, "room", "r1");
    assert!((t["area"].as_f64().unwrap() - area).abs() <= 1e-9, "{t}");
    assert_eq!(texts.len(), 2, "{texts:?}");
}
