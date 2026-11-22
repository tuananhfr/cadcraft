//! `drawing.basis_extract`: the grid axes, rooms and structural members `arch.apply` tagged, which
//! pi-core compares against a project's design basis.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Common, EntityKind, Line, RawTag, Space};
use cadcraft_engine::geom::Vec3;
use common::arch::{apply, plan_op};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn extract(s: &mut Session, params: Value) -> Value {
    s.execute("drawing.basis_extract", &params).unwrap_or_else(|e| panic!("drawing.basis_extract failed: {e}"))
}

/// A model-space line from `a` to `b` carrying `tag` as its `PICORE_ARCH` xdata.
fn tagged_line(s: &mut Session, a: [f64; 2], b: [f64; 2], tag: &Value) -> String {
    let xdata = vec![RawTag { code: 1001, value: "PICORE_ARCH".into() }, RawTag { code: 1000, value: tag.to_string() }];
    let line = Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) };
    let common = Common { xdata, ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, EntityKind::Line(line)).unwrap().hex()
}

fn list<'a>(r: &'a Value, key: &str) -> &'a Vec<Value> {
    r[key].as_array().unwrap_or_else(|| panic!("no `{key}` list: {r}"))
}

#[test]
fn basis_extract_lists_grid_axes() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000, 12000], "ys": [0, 5000]}]));
    let r = extract(&mut s, json!({}));
    let grids = list(&r, "grids");
    assert_eq!(grids.len(), 5, "{r}");
    let two = grids.iter().find(|g| g["label"] == "2").unwrap();
    assert_eq!((&two["label"], &two["dir"], &two["coord"]), (&json!("2"), &json!("X"), &json!(6000.0)), "{two}");
    assert!(two["handle"].as_str().is_some_and(|h| !h.is_empty()), "{two}");
    let a = grids.iter().find(|g| g["label"] == "A").unwrap();
    assert_eq!((&a["dir"], &a["coord"]), (&json!("Y"), &json!(0.0)), "{a}");
}

/// A grid whose level axes are `1`, `2`, `3` at y = 0, 4500, 9000, as G-L1 labels them.
fn numbered_level_grid(s: &mut Session) {
    apply(s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 4500, 9000], "labels_x": ["A", "B"], "labels_y": ["1", "2", "3"]}]));
}

fn axis_coords(r: &Value) -> Vec<(String, f64)> {
    let mut coords: Vec<(String, f64)> =
        list(r, "grids").iter().map(|g| (g["label"].as_str().unwrap().to_owned(), g["coord"].as_f64().unwrap())).collect();
    coords.sort_by(|a, b| a.0.cmp(&b.0));
    coords
}

fn axis_handle(r: &Value, label: &str) -> String {
    let axis = list(r, "grids").iter().find(|g| g["label"] == label).unwrap_or_else(|| panic!("no axis {label}: {r}"));
    axis["handle"].as_str().unwrap().to_owned()
}

#[test]
fn basis_extract_reads_a_moved_axis_where_its_line_is() {
    let mut s = metric();
    numbered_level_grid(&mut s);
    let three = axis_handle(&extract(&mut s, json!({})), "3");
    s.execute("move", &json!({"handles": [three], "delta": [0, 150]})).unwrap();
    let r = extract(&mut s, json!({}));
    let want = [("1", 0.0), ("2", 4500.0), ("3", 9150.0), ("A", 0.0), ("B", 6000.0)].map(|(l, c)| (l.to_owned(), c));
    assert_eq!(axis_coords(&r), want, "{r}");
}

#[test]
fn basis_extract_keeps_the_tag_of_a_rotated_axis_line() {
    let mut s = metric();
    numbered_level_grid(&mut s);
    let three = axis_handle(&extract(&mut s, json!({})), "3");
    s.execute("rotate", &json!({"handles": [three], "base": [3000, 9000], "angle": 10})).unwrap();
    let r = extract(&mut s, json!({}));
    let coords = axis_coords(&r);
    assert!(coords.contains(&("3".to_owned(), 9000.0)), "{r}");
}

#[test]
fn basis_extract_lists_each_room_once() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "room", "name": "Ngủ 2", "boundary": [[0, 0], [4000, 0], [4000, 3000], [0, 3000]]}]));
    let r = extract(&mut s, json!({}));
    let rooms = list(&r, "rooms");
    assert_eq!(rooms.len(), 1, "the name and area texts are one room: {r}");
    assert_eq!(rooms[0]["name"], "Ngủ 2");
    assert!((rooms[0]["areaM2"].as_f64().unwrap() - 12.0).abs() < 1e-9, "{r}");
    assert!(rooms[0]["handle"].as_str().is_some(), "{r}");
}

#[test]
fn basis_extract_copies_member_tags() {
    let mut s = metric();
    let column = json!({"kind": "column", "id": "k1", "mark": "C3", "level": "T2", "at": [6000, 0], "bx": 250, "by": 300});
    let beam = json!({"kind": "beam", "id": "b1", "mark": "B1", "from": [0, 0], "to": [6000, 0], "b": 220, "h": 400});
    let footing = json!({"kind": "footing", "id": "f1", "mark": "M1", "at": [0, 0], "lx": 1200, "ly": 1500, "h": 500});
    let handles = [
        tagged_line(&mut s, [5875.0, -150.0], [6125.0, 150.0], &column),
        tagged_line(&mut s, [0.0, 0.0], [6000.0, 0.0], &beam),
        tagged_line(&mut s, [-600.0, -750.0], [600.0, 750.0], &footing),
    ];
    let r = extract(&mut s, json!({}));
    let members = list(&r, "members");
    assert_eq!(members.len(), 3, "{r}");
    for (tag, handle) in [column, beam, footing].iter().zip(handles) {
        let found = members.iter().find(|m| m["mark"] == tag["mark"]).unwrap_or_else(|| panic!("{tag} missing: {r}"));
        for (key, value) in tag.as_object().unwrap().iter().filter(|(key, _)| key.as_str() != "id") {
            assert_eq!(&found[key], value, "{key} of {found}");
        }
        assert_eq!(found["handle"], handle);
        assert!(found.get("id").is_none(), "{found}");
    }
}

#[test]
fn basis_extract_lists_members_drawn_by_mark() {
    let mut s = metric();
    let schedule = json!({
        "op": "schedule", "id": "bt1", "kind": "members", "at": [20000, 0],
        "source": {"system": "ubotbuild", "project_id": 7, "jobs": ["123"], "calculation_ids": [], "reviewed": false},
        "rows": [
            {"key": "C1", "cells": {"member": "column", "b": 220, "h": 300, "concrete": "B20", "rebar": "4Ø16", "element": "C1", "module": "M-COL"}},
            {"key": "D1", "cells": {"member": "beam", "b": 220, "h": 400, "concrete": "B20", "rebar": "3Ø18", "element": "D1", "module": "M10"}},
            {"key": "M1", "cells": {"member": "footing", "B": 1500, "L": 1200, "H": 500, "concrete": "B20", "rebar": "Ø12a150", "element": "M1", "module": "M01"}},
        ],
    });
    apply(
        &mut s,
        json!([
            plan_op("S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure"),
            plan_op("S-MONG", ("M", -1500.0, Some(1500.0)), [0.0, 0.0], "structure"),
            schedule,
            {"op": "column", "mark": "C1", "at": [6000, 0], "plan": "S-T2"},
            {"op": "beam", "mark": "D1", "path": [[0, 0], [6000, 0]], "plan": "S-T2"},
            {"op": "footing", "mark": "M1", "at": [0, 0], "plan": "S-MONG"},
        ]),
    );
    let r = extract(&mut s, json!({}));
    let members = list(&r, "members");
    assert_eq!(members.len(), 3, "one entry per member, not per entity: {r}");
    let of = |kind: &str| members.iter().find(|m| m["kind"] == kind).unwrap_or_else(|| panic!("no {kind}: {r}"));
    let column = of("column");
    assert_eq!((&column["mark"], &column["level"], &column["at"]), (&json!("C1"), &json!("L2"), &json!([6000.0, 0.0])), "{column}");
    assert_eq!((&column["bx"], &column["by"]), (&json!(220.0), &json!(300.0)), "{column}");
    let beam = of("beam");
    assert_eq!(
        (&beam["mark"], &beam["level"], &beam["from"], &beam["to"]),
        (&json!("D1"), &json!("L2"), &json!([0.0, 0.0]), &json!([6000.0, 0.0])),
        "{beam}"
    );
    assert_eq!((&beam["b"], &beam["h"]), (&json!(220.0), &json!(400.0)), "{beam}");
    let footing = of("footing");
    assert_eq!((&footing["mark"], &footing["at"]), (&json!("M1"), &json!([0.0, 0.0])), "{footing}");
    assert_eq!((&footing["lx"], &footing["ly"], &footing["h"]), (&json!(1500.0), &json!(1200.0), &json!(500.0)), "{footing}");
    assert!(footing.get("level").is_none(), "a basis footing has no level: {footing}");
    assert!(members.iter().all(|m| m["handle"].as_str().is_some_and(|h| !h.is_empty())), "{r}");
}

#[test]
fn basis_extract_lists_members_without_a_mark() {
    let mut s = metric();
    let handle =
        tagged_line(&mut s, [0.0, 0.0], [1.0, 1.0], &json!({"kind": "column", "id": "k1", "level": "T1", "at": [0, 0], "bx": 250, "by": 250}));
    // A structure plan refuses a column without a mark; a marked one is in the tests above.
    apply(&mut s, json!([{"op": "column", "at": [6000, 0], "size": [220, 300]}]));
    let r = extract(&mut s, json!({}));
    let members = list(&r, "members");
    assert_eq!(members.len(), 2, "one entry per member: {r}");
    let tagged = members.iter().find(|m| m["handle"] == handle).unwrap_or_else(|| panic!("the tagged column: {r}"));
    let fields = |m: &Value| ["kind", "mark", "level", "at", "bx", "by", "source"].map(|key| m.get(key).cloned());
    let tagged_fields = [json!("column"), Value::Null, json!("T1"), json!([0, 0]), json!(250), json!(250), json!("tagged")].map(Some);
    assert_eq!(fields(tagged), tagged_fields, "{tagged}");
    let drawn = members.iter().find(|m| m["at"] == json!([6000.0, 0.0])).unwrap_or_else(|| panic!("the column drawn without a mark: {r}"));
    let drawn_fields =
        [Some(json!("column")), Some(Value::Null), None, Some(json!([6000.0, 0.0])), Some(json!(220.0)), Some(json!(300.0)), Some(json!("tagged"))];
    assert_eq!(fields(drawn), drawn_fields, "drawn on no plan, it has no level: {drawn}");
}

#[test]
fn basis_extract_window_limits_the_scope() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 5000]}]));
    apply(&mut s, json!([{"op": "grid", "xs": [26000, 32000], "ys": [0, 5000], "labels_x": ["5", "6"]}]));
    let r = extract(&mut s, json!({"window": [[25000, -1000], [33000, 6000]]}));
    let mut labels: Vec<&str> = list(&r, "grids").iter().map(|g| g["label"].as_str().unwrap()).collect();
    labels.sort_unstable();
    // The level axes A and B of the second grid run through the window; the first grid's do not reach it.
    assert_eq!(labels, ["5", "6", "A", "B"], "{r}");
}

#[test]
fn basis_extract_on_an_untagged_drawing_is_empty() {
    let mut s = metric();
    s.execute("line", &json!({"points": [[0, 0], [1000, 0]]})).unwrap();
    s.execute("text", &json!({"at": [0, 500], "height": 250, "text": "A"})).unwrap();
    let r = extract(&mut s, json!({}));
    for key in ["grids", "rooms", "members"] {
        assert!(list(&r, key).is_empty(), "{key}: {r}");
    }
    assert_eq!(r["dropped"], 0);
}

#[test]
fn basis_extract_reports_mm_per_unit() {
    let mut s = metric();
    let r = extract(&mut s, json!({}));
    assert_eq!((&r["units"], &r["mmPerUnit"]), (&json!("mm"), &json!(1.0)), "{r}");
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    let r = extract(&mut s, json!({}));
    assert_eq!((&r["units"], &r["mmPerUnit"]), (&json!("m"), &json!(1000.0)), "{r}");
}

#[test]
fn basis_extract_stays_under_the_read_limit() {
    let mut s = metric();
    for n in 0..3000 {
        let x = f64::from(n) * 1000.0;
        let tag = json!({"kind": "column", "id": format!("k{n}"), "mark": format!("C{n}"), "level": "T1", "at": [x, 0], "bx": 250, "by": 250});
        tagged_line(&mut s, [x, 0.0], [x + 1.0, 1.0], &tag);
    }
    let r = extract(&mut s, json!({}));
    assert!(r.to_string().len() < 20_000, "{} bytes", r.to_string().len());
    assert!(r["dropped"].as_u64().is_some_and(|n| n > 0), "{}", r["dropped"]);
    assert!(!list(&r, "members").is_empty());
}

#[test]
fn basis_extract_does_not_change_the_drawing() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "grid", "xs": [0, 6000], "ys": [0, 5000]}]));
    let before = s.doc().unwrap().clone();
    let undo = s.state().unwrap().undo.len();
    extract(&mut s, json!({}));
    assert_eq!(*s.doc().unwrap(), before);
    assert_eq!(s.state().unwrap().undo.len(), undo);
}

#[test]
fn basis_extract_refuses_unknown_parameters() {
    let mut s = metric();
    let e = s.execute("drawing.basis_extract", &json!({"rules": []})).unwrap_err().to_string();
    assert!(e.contains("unknown parameter `rules`"), "{e}");
    let e = s.execute("drawing.basis_extract", &json!({"window": [[0, 0]]})).unwrap_err().to_string();
    assert!(e.contains("`window` must be two corner points"), "{e}");
}

fn sources(items: &[Value]) -> Vec<&str> {
    let mut v: Vec<&str> = items.iter().map(|i| i["source"].as_str().unwrap_or("-")).collect();
    v.dedup();
    v
}

#[test]
fn basis_extract_reads_an_untagged_plan() {
    let mut s = metric();
    common::untagged::two_room_plan(&mut s);
    let r = extract(&mut s, json!({}));
    let walls = list(&r, "walls");
    assert!(walls.len() >= 5, "the outer walls and the party wall: {r}");
    assert_eq!(sources(walls), ["detected"], "{r}");
    assert!(walls.iter().all(|w| (w["thickness"].as_f64().unwrap() - 220.0).abs() < 1e-6), "{r}");
    let grids = list(&r, "grids");
    assert_eq!(sources(grids), ["detected"], "{r}");
    let mut axes: Vec<(&str, &str, f64)> =
        grids.iter().map(|g| (g["label"].as_str().unwrap(), g["dir"].as_str().unwrap(), g["coord"].as_f64().unwrap())).collect();
    axes.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(axes, [("1", "X", 0.0), ("2", "X", 8000.0), ("A", "Y", 0.0), ("B", "Y", 5000.0)], "{r}");
    assert!(grids.iter().all(|g| g["handle"].as_str().is_some_and(|h| !h.is_empty())), "{r}");
    let rooms = list(&r, "rooms");
    assert_eq!(sources(rooms), ["detected"], "{r}");
    let mut names: Vec<&str> = rooms.iter().map(|r| r["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["BẾP", "P. NGỦ"], "BAN CÔNG lies outside the walls: {r}");
    for room in rooms {
        assert!((room["areaM2"].as_f64().unwrap() - 3.78 * 4.78).abs() < 1e-6, "{room}");
    }
}

#[test]
fn basis_extract_of_a_tagged_drawing_is_unchanged() {
    let mut s = metric();
    common::untagged::two_room_plan(&mut s);
    apply(
        &mut s,
        json!([
            {"op": "grid", "xs": [20000, 26000], "ys": [0]},
            {"op": "wall", "path": [[20000, 0], [26000, 0]], "thickness": 200},
            {"op": "room", "name": "Ngủ 2", "boundary": [[20000, 100], [24000, 100], [24000, 3100], [20000, 3100]]},
        ]),
    );
    let r = extract(&mut s, json!({}));
    let mut labels: Vec<&str> = list(&r, "grids").iter().map(|g| g["label"].as_str().unwrap()).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["1", "2", "A"], "only the tagged grid: {r}");
    let rooms = list(&r, "rooms");
    assert_eq!(rooms.len(), 1, "only the tagged room: {r}");
    assert_eq!(rooms[0]["name"], "Ngủ 2");
    let walls = list(&r, "walls");
    assert_eq!(walls.len(), 1, "only the tagged wall: {r}");
    for key in ["grids", "rooms", "walls"] {
        assert_eq!(sources(list(&r, key)), ["tagged"], "{key}: {r}");
    }
}

#[test]
fn drawing_detect_reads_the_untagged_plan() {
    let mut s = metric();
    common::untagged::two_room_plan(&mut s);
    let out = s.execute("drawing.detect", &json!({"kinds": ["axes", "rooms"]})).unwrap();
    let mut labels: Vec<&str> = list(&out, "axes").iter().filter_map(|a| a["label"].as_str()).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["1", "2", "A", "B"], "{out}");
    let mut texts: Vec<&str> = list(&out, "labels").iter().map(|l| l["text"].as_str().unwrap()).collect();
    texts.sort_unstable();
    assert_eq!(texts, ["BAN CÔNG", "BẾP", "P. NGỦ"], "{out}");
    assert!(list(&out, "labels").iter().all(|l| l["at"].as_array().is_some_and(|p| p.len() == 2)), "{out}");
}

#[test]
fn basis_extract_reads_rooms_from_a_layout_of_named_outlines() {
    let mut s = metric();
    common::untagged::layout_plan(&mut s);
    let r = extract(&mut s, json!({}));
    let rooms = list(&r, "rooms");
    assert_eq!(sources(rooms), ["detected"], "{r}");
    let mut found: Vec<(&str, f64)> = rooms.iter().map(|r| (r["name"].as_str().unwrap(), r["areaM2"].as_f64().unwrap())).collect();
    found.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(found.len(), common::untagged::LAYOUT_ROOMS.len(), "{r}");
    for ((name, area), (want, want_area)) in found.iter().zip(common::untagged::LAYOUT_ROOMS) {
        assert_eq!(*name, want, "{r}");
        assert!((area - want_area).abs() < 1e-6, "{name}: {area}, want {want_area}");
    }
}
