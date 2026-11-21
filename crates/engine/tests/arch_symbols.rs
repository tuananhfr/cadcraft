//! Drafting symbols drawn by `arch.apply` (design §4.5): the door and window tags of marked
//! openings, from the standard's block or built in.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Entity, EntityKind, Handle};
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn closed_wall() -> Value {
    json!({"op": "wall", "path": [[0, 0], [6000, 0], [6000, 4000], [0, 4000]], "closed": true, "thickness": 200})
}

fn marked_door() -> Value {
    json!({"op": "opening", "type": "door", "at": [3000, 0], "width": 900, "mark": "D1", "height": 2200})
}

/// A closed 6000 × 4000 wall w1, 200 thick, with door o1 marked `D1` in its bottom side.
fn plan() -> Session {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), marked_door()]));
    s
}

fn entity(s: &Session, h: Handle) -> Entity {
    (**s.doc().unwrap().entity(h).unwrap()).clone()
}

fn symbols(s: &Session) -> Vec<Entity> {
    tagged(s, "symbol").into_iter().map(|h| entity(s, h)).collect()
}

/// The centres of the circles among the tags.
fn tag_circles(s: &Session) -> Vec<([f64; 2], f64)> {
    symbols(s)
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(([c.center.x, c.center.y], c.radius)),
            _ => None,
        })
        .collect()
}

fn members_of(s: &Session, kind: &str, id: &str) -> Vec<Handle> {
    tagged(s, kind).into_iter().filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id)).collect()
}

fn opening_tag(s: &Session, id: &str) -> Value {
    members_of(s, "opening", id).first().and_then(|h| tag_of(s, *h)).unwrap_or_else(|| panic!("no opening {id}"))
}

fn warning<'a>(r: &'a Value, code: &str) -> Option<&'a Value> {
    r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == code)
}

fn hexes(hs: &[Handle]) -> Vec<String> {
    hs.iter().map(|h| h.hex()).collect()
}

/// Block `VTK_Cua`: a circle and the attribute definitions `SYMBOL` and `900`.
fn with_tag_block(s: &mut Session) {
    let id = |v: Value| v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap().to_string();
    let circle = id(s.execute("circle", &json!({"center": [0, 0], "radius": 4})).unwrap());
    let mark = id(s.execute("attdef", &json!({"tag": "SYMBOL", "at": [-2, 0], "height": 2.5})).unwrap());
    let size = id(s.execute("attdef", &json!({"tag": "900", "at": [-2, -6], "height": 2.5})).unwrap());
    s.execute("block", &json!({"name": "VTK_Cua", "base": [0, 0], "handles": [circle, mark, size], "keep": "delete"})).unwrap();
}

fn lpc_standard() -> Value {
    json!({
        "id": "lpc",
        "layers": {"symbol": "A-SYMBOLS"},
        "symbols": {"door_tag": {"block": "VTK_Cua", "attributes": {"mark": "SYMBOL", "size": "900"}}},
    })
}

#[test]
fn a_marked_door_gets_a_builtin_tag() {
    let s = plan();
    let tags = symbols(&s);
    assert!(!tags.is_empty());
    for e in &tags {
        let t = tag_of(&s, e.handle).unwrap();
        assert_eq!((t["symbol"].as_str(), t["of"].as_str()), (Some("door_tag"), Some("o1")), "{t}");
        assert_eq!(e.common.layer, "A-SYMB");
    }
    let circles = tag_circles(&s);
    assert_eq!(circles.len(), 1, "{circles:?}");
    let (centre, radius) = circles[0];
    assert!((radius - 400.0).abs() <= TOL, "radius {radius}");
    assert!(tags.iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value == "D1")));
    let d = s.doc().unwrap();
    let arc = members_of(&s, "opening", "o1")
        .into_iter()
        .find_map(|h| match &d.entity(h)?.kind {
            EntityKind::Arc(a) => Some(a.clone()),
            _ => None,
        })
        .expect("the door's swing");
    let mid = (arc.start + arc.end) / 2.0;
    let swing_y = arc.center.y + arc.radius * mid.sin();
    assert!(swing_y * centre[1] < 0.0, "swing at y {swing_y}, tag at y {}", centre[1]);
    assert!((centre[0] - 3000.0).abs() <= TOL && (centre[1].abs() - 700.0).abs() <= TOL, "{centre:?}");
}

#[test]
fn a_tag_moves_off_a_text_but_not_towards_the_wall() {
    let mut s = metric();
    let note = json!({"op": "text", "at": [2800, -760], "text": "NOTE"});
    let r = apply(&mut s, json!([closed_wall(), note, marked_door()]));
    assert!(warning(&r, "LABEL_MOVED").is_some(), "{r}");
    let (centre, _) = tag_circles(&s)[0];
    assert!(centre[1] < -700.0 - TOL, "{centre:?}");
}

#[test]
fn an_unmarked_door_has_no_tag() {
    let mut s = metric();
    apply(&mut s, json!([closed_wall(), {"op": "opening", "type": "door", "at": [3000, 0], "width": 900}]));
    assert!(tagged(&s, "symbol").is_empty());
}

#[test]
fn opening_tag_keeps_mark_height_sill() {
    let mut s = plan();
    let o1 = opening_tag(&s, "o1");
    assert_eq!((o1["mark"].as_str(), o1["height"].as_f64()), (Some("D1"), Some(2200.0)), "{o1}");
    apply(&mut s, json!([{"op": "opening", "type": "window", "at": [6000, 2000], "width": 1200, "sill": 900, "id": "o2"}]));
    assert_eq!(opening_tag(&s, "o2")["sill"].as_f64(), Some(900.0));
}

#[test]
fn the_standard_tag_block_is_used() {
    let mut s = metric();
    with_tag_block(&mut s);
    apply(&mut s, json!({"standard": lpc_standard(), "ops": [closed_wall(), marked_door()]}));
    let inserts: Vec<Entity> = s.doc().unwrap().model.iter().filter(|e| matches!(&e.kind, EntityKind::Insert(_))).map(|e| (**e).clone()).collect();
    assert_eq!(inserts.len(), 1);
    let EntityKind::Insert(i) = &inserts[0].kind else { unreachable!() };
    assert_eq!(i.block, "VTK_Cua");
    assert!((i.scale.x - 100.0).abs() <= TOL && (i.scale.y - 100.0).abs() <= TOL, "{:?}", i.scale);
    assert_eq!(inserts[0].common.layer, "A-SYMBOLS");
    let value = |tag: &str| i.attribs.iter().find(|a| a.tag == tag).map(|a| a.text.value.clone());
    assert_eq!(value("SYMBOL").as_deref(), Some("D1"));
    assert_eq!(value("900").as_deref(), Some("900x2200"));
    assert_eq!(tag_of(&s, inserts[0].handle).unwrap()["symbol"], "door_tag");
}

#[test]
fn a_missing_standard_block_falls_back() {
    let mut s = metric();
    let r = apply(&mut s, json!({"standard": lpc_standard(), "ops": [closed_wall(), marked_door()]}));
    assert_eq!(tag_circles(&s).len(), 1);
    let w = warning(&r, "SYMBOL_BUILTIN").unwrap_or_else(|| panic!("{r}"));
    assert!(w["message"].as_str().unwrap().contains("VTK_Cua"), "{w}");
}

#[test]
fn mark_must_be_one_short_line() {
    for mark in [String::new(), "A".repeat(17)] {
        let mut s = metric();
        let door = json!({"op": "opening", "type": "door", "at": [3000, 0], "width": 900, "mark": mark});
        let e = s.execute("arch.apply", &json!({"ops": [closed_wall(), door]})).unwrap_err().to_string();
        assert!(e.contains("`mark` must be 1 to 16 characters on one line"), "{e}");
        assert!(s.doc().unwrap().model.is_empty(), "nothing is drawn");
    }
}

#[test]
fn a_tag_follows_its_door_when_the_wall_moves() {
    let mut s = plan();
    let (before, _) = tag_circles(&s)[0];
    apply(&mut s, json!([{"op": "move", "kind": "wall", "id": "w1", "by": [0, 500]}]));
    let circles = tag_circles(&s);
    assert_eq!(circles.len(), 1, "{circles:?}");
    let (after, _) = circles[0];
    assert!((after[0] - before[0]).abs() <= TOL && (after[1] - before[1] - 500.0).abs() <= TOL, "{before:?} → {after:?}");
}

#[test]
fn deleting_a_door_deletes_its_tag() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "delete", "kind": "opening", "id": "o1"}]));
    assert!(tagged(&s, "symbol").is_empty());
}

#[test]
fn deleting_a_wall_deletes_the_tags_of_its_doors() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "delete", "kind": "wall", "id": "w1"}]));
    assert!(tagged(&s, "symbol").is_empty());
}

#[test]
fn an_edited_door_redraws_its_tag() {
    let mut s = plan();
    let id = tag_of(&s, tagged(&s, "symbol")[0]).unwrap()["id"].clone();
    apply(&mut s, json!([{"op": "edit", "kind": "opening", "id": "o1", "type": "window"}]));
    let tags: Vec<Value> = tagged(&s, "symbol").into_iter().filter_map(|h| tag_of(&s, h)).collect();
    assert!(!tags.is_empty());
    assert!(tags.iter().all(|t| t["symbol"] == "window_tag" && t["id"] == id && t["of"] == "o1"), "{tags:?}");
    assert!(tag_circles(&s).is_empty(), "the door tag's circle went");
}

#[test]
fn editing_a_mark_redraws_the_tag() {
    let mut s = plan();
    let id = tag_of(&s, tagged(&s, "symbol")[0]).unwrap()["id"].clone();
    apply(&mut s, json!([{"op": "edit", "kind": "opening", "id": "o1", "mark": "D2", "height": 2100, "sill": 0}]));
    assert_eq!(tag_circles(&s).len(), 1);
    let texts: Vec<String> = symbols(&s)
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["D2"]);
    assert!(tagged(&s, "symbol").into_iter().all(|h| tag_of(&s, h).unwrap()["id"] == id));
    let o1 = opening_tag(&s, "o1");
    assert_eq!((o1["mark"].as_str(), o1["height"].as_f64(), o1["sill"].as_f64()), (Some("D2"), Some(2100.0), Some(0.0)), "{o1}");
}

#[test]
fn an_edited_mark_is_checked() {
    let mut s = plan();
    let e =
        s.execute("arch.apply", &json!({"ops": [{"op": "edit", "kind": "opening", "id": "o1", "mark": "A".repeat(17)}]})).unwrap_err().to_string();
    assert!(e.contains("`mark` must be 1 to 16 characters on one line"), "{e}");
}

#[test]
fn a_tag_moved_by_hand_is_not_stale() {
    let mut s = plan();
    s.execute("move", &json!({"handles": hexes(&tagged(&s, "symbol")), "delta": [300, 0]})).unwrap();
    let r = s.execute("drawing.check", &json!({})).unwrap();
    let stale: Vec<&Value> = r["findings"].as_array().unwrap().iter().filter(|f| f["code"] == "ARCH_STALE").collect();
    assert!(stale.is_empty(), "{stale:?}");
}

#[test]
fn a_door_copied_with_its_tag_owns_the_copy() {
    let mut s = plan();
    let mut all = members_of(&s, "wall", "w1");
    all.extend(members_of(&s, "opening", "o1"));
    all.extend(tagged(&s, "symbol"));
    s.execute("copy", &json!({"handles": hexes(&all), "delta": [10000, 0]})).unwrap();
    let owners: Vec<String> = tagged(&s, "symbol").into_iter().filter_map(|h| Some(tag_of(&s, h)?["of"].as_str()?.to_string())).collect();
    let copied = tagged(&s, "opening").into_iter().filter_map(|h| tag_of(&s, h)).find(|t| t["id"] != "o1").expect("the copied opening");
    assert!(owners.contains(&"o1".to_string()) && owners.contains(&copied["id"].as_str().unwrap().to_string()), "{owners:?}");
}
