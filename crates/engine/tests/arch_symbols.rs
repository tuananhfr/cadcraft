//! Drafting symbols drawn by `arch.apply` (design §4.5): the door and window tags of marked
//! openings, level marks, the north arrow, view titles and section, elevation and detail marks,
//! from the standard's block or built in, the door and window schedules, and blocks inserted by
//! name.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::cmd::level_text;
use cadcraft_engine::doc::{Entity, EntityKind, Handle, Text};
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

/// The texts among the symbols.
fn symbol_texts(s: &Session) -> Vec<Text> {
    symbols(s)
        .into_iter()
        .filter_map(|e| match e.kind {
            EntityKind::Text(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn inserts_of(s: &Session, block: &str) -> Vec<Entity> {
    s.doc().unwrap().model.iter().filter(|e| matches!(&e.kind, EntityKind::Insert(i) if i.block == block)).map(|e| (**e).clone()).collect()
}

#[test]
fn level_text_formats() {
    assert_eq!(level_text(0.0), "±0.000");
    assert_eq!(level_text(3300.0), "+3.300");
    assert_eq!(level_text(-450.0), "-0.450");
    assert_eq!(level_text(0.3), "±0.000");
}

#[test]
fn a_builtin_level_mark() {
    let mut s = metric();
    apply(&mut s, json!({"scale": "1:100", "ops": [{"op": "level", "at": [0, 0], "value": 3300, "name": "TẦNG 2"}]}));
    let texts = symbol_texts(&s);
    for value in ["+3.300", "TẦNG 2"] {
        let t = texts.iter().find(|t| t.value == value).unwrap_or_else(|| panic!("no text {value}: {texts:?}"));
        assert!((t.height - 250.0).abs() <= TOL, "{value} height {}", t.height);
    }
    let made = symbols(&s);
    assert!(made.iter().any(|e| matches!(&e.kind, EntityKind::Hatch(h) if h.solid && h.loops.len() == 1 && h.loops[0].vertices.len() == 3)));
    for e in &made {
        assert_eq!(tag_of(&s, e.handle).unwrap()["symbol"], "level");
    }
}

#[test]
fn the_standard_level_block_maps_attributes() {
    let mut s = metric();
    let id = |v: Value| v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap().to_string();
    let floor = id(s.execute("attdef", &json!({"tag": "FINISHFLOORLEVEL", "at": [0, -4], "height": 2.5})).unwrap());
    let name = id(s.execute("attdef", &json!({"tag": "NAMEOFLEVEL", "at": [0, 1], "height": 2.5})).unwrap());
    s.execute("block", &json!({"name": "VTK_Cote", "base": [0, 0], "handles": [floor, name], "keep": "delete"})).unwrap();
    let standard = json!({
        "id": "lpc",
        "symbols": {"level": {"block": "VTK_Cote", "attributes": {"value": "NAMEOFLEVEL", "name": "FINISHFLOORLEVEL"}}},
    });
    apply(&mut s, json!({"standard": standard, "ops": [{"op": "level", "at": [0, 0], "value": 3300, "name": "TẦNG 2"}]}));
    let inserts = inserts_of(&s, "VTK_Cote");
    assert_eq!(inserts.len(), 1);
    let EntityKind::Insert(i) = &inserts[0].kind else { unreachable!() };
    let value = |tag: &str| i.attribs.iter().find(|a| a.tag == tag).map(|a| a.text.value.clone());
    assert_eq!(value("NAMEOFLEVEL").as_deref(), Some("+3.300"));
    assert_eq!(value("FINISHFLOORLEVEL").as_deref(), Some("TẦNG 2"));
    assert_eq!(tag_of(&s, inserts[0].handle).unwrap()["symbol"], "level");
}

#[test]
fn north_arrow_points_north() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "north_arrow", "at": [0, 0], "angle": 90}]));
    let n = symbol_texts(&s).into_iter().find(|t| t.value == "N").expect("a text N");
    assert!(n.insert.y > 0.0, "{:?}", n.insert);
    let circles = tag_circles(&s);
    assert!(circles.iter().any(|(_, r)| (r - 750.0).abs() <= TOL), "{circles:?}");
}

fn title_format() -> Value {
    json!({"id": "lpc", "formats": {"view_title_scale": "TỈ LỆ: 1/{n}"}})
}

#[test]
fn view_title_shows_the_scale() {
    let mut s = metric();
    let title = json!({"op": "view_title", "at": [0, -2000], "title": "MẶT BẰNG TẦNG 1", "number": "1"});
    apply(&mut s, json!({"scale": "1:100", "standard": title_format(), "ops": [title]}));
    let texts = symbol_texts(&s);
    assert!(texts.iter().any(|t| t.value == "TỈ LỆ: 1/100"), "{texts:?}");
}

#[test]
fn view_title_scale_param_wins() {
    let mut s = metric();
    let title = json!({"op": "view_title", "at": [0, -2000], "title": "MẶT BẰNG TẦNG 1", "number": "1", "scale": "1:50"});
    apply(&mut s, json!({"scale": "1:100", "standard": title_format(), "ops": [title]}));
    let texts = symbol_texts(&s);
    assert!(texts.iter().any(|t| t.value == "TỈ LỆ: 1/50"), "{texts:?}");
}

#[test]
fn a_symbol_id_given_twice_is_refused() {
    let mut s = metric();
    let r = apply(&mut s, json!([{"op": "level", "at": [0, 0], "value": 0, "id": "L1"}]));
    assert_eq!(r["ops"][0]["id"], "L1");
    assert!(symbols(&s).iter().all(|e| tag_of(&s, e.handle).unwrap()["id"] == "L1"));
    let again = json!({"ops": [{"op": "north_arrow", "at": [5000, 0], "id": "L1"}]});
    let e = s.execute("arch.apply", &again).unwrap_err().to_string();
    assert!(e.contains("a symbol with id `L1` is already in the drawing"), "{e}");
}

#[test]
fn symbols_join_the_batch_region() {
    let mut s = metric();
    let region = json!({"name": "T1", "origin": [-5000, -5000], "size": [10000, 10000]});
    apply(&mut s, json!({"region": region, "ops": [{"op": "north_arrow", "at": [0, 0]}]}));
    let made = symbols(&s);
    assert!(!made.is_empty());
    assert!(made.iter().all(|e| tag_of(&s, e.handle).unwrap()["region"] == "T1"));
}

fn section_a() -> Value {
    json!({"op": "section_mark", "from": [0, 0], "to": [6000, 0], "label": "A", "sheet": "KT-201"})
}

/// The corners of each solid fill among the symbols.
fn arrow_fills(s: &Session) -> Vec<Vec<[f64; 2]>> {
    symbols(s)
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Hatch(h) if h.solid => Some(h.loops.iter().flat_map(|l| l.vertices.iter().map(|v| [v.p.x, v.p.y])).collect()),
            _ => None,
        })
        .collect()
}

fn refusal(ops: Value) -> String {
    let mut s = metric();
    let e = s.execute("arch.apply", &json!({"ops": ops})).unwrap_err().to_string();
    assert!(s.doc().unwrap().model.is_empty(), "nothing is drawn");
    e
}

#[test]
fn section_mark_draws_two_heads_and_a_line() {
    let mut s = metric();
    apply(&mut s, json!([section_a()]));
    let texts = symbol_texts(&s);
    assert_eq!(texts.iter().filter(|t| t.value == "A").count(), 2, "{texts:?}");
    let made = symbols(&s);
    let cut = made.iter().any(|e| {
        matches!(&e.kind, EntityKind::Line(l) if l.a.xy().near(cadcraft_engine::geom::Vec2::new(0.0, 0.0), TOL)
            && l.b.xy().near(cadcraft_engine::geom::Vec2::new(6000.0, 0.0), TOL))
    });
    assert!(cut, "no cut line from [0,0] to [6000,0]");
    for e in &made {
        assert_eq!(tag_of(&s, e.handle).unwrap()["symbol"], "section");
    }
}

#[test]
fn section_look_right_flips_the_heads() {
    for (look, up) in [("left", true), ("right", false)] {
        let mut s = metric();
        let mut op = section_a();
        op["look"] = json!(look);
        apply(&mut s, json!([op]));
        let fills = arrow_fills(&s);
        assert_eq!(fills.len(), 2, "{look}: {fills:?}");
        for corners in &fills {
            let tip = corners.iter().copied().max_by(|a, b| a[1].abs().total_cmp(&b[1].abs())).unwrap();
            assert_eq!(tip[1] > 0.0, up, "{look}: tip {tip:?}");
            assert!(tip[1].abs() > TOL, "{look}: tip {tip:?}");
        }
    }
}

#[test]
fn section_with_the_standard_head_block() {
    let mut s = metric();
    let id = |v: Value| v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap().to_string();
    let circle = id(s.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap());
    let label = id(s.execute("attdef", &json!({"tag": "VIEW-NUMBER1", "at": [0, 1], "height": 2.5})).unwrap());
    let sheet = id(s.execute("attdef", &json!({"tag": "SHEET-NUMBER1", "at": [0, -4], "height": 2.5})).unwrap());
    s.execute("block", &json!({"name": "HEAD", "base": [0, 0], "handles": [circle, label, sheet], "keep": "delete"})).unwrap();
    let standard = json!({
        "id": "lpc",
        "symbols": {"section_head": {"block": "HEAD", "attributes": {"label": "VIEW-NUMBER1", "sheet": "SHEET-NUMBER1"}, "scaled": false}},
    });
    apply(&mut s, json!({"standard": standard, "ops": [section_a()]}));
    let heads = inserts_of(&s, "HEAD");
    assert_eq!(heads.len(), 2);
    for head in &heads {
        let EntityKind::Insert(i) = &head.kind else { unreachable!() };
        assert!((i.scale.x - 1.0).abs() <= TOL && (i.scale.y - 1.0).abs() <= TOL, "{:?}", i.scale);
        let value = |tag: &str| i.attribs.iter().find(|a| a.tag == tag).map(|a| a.text.value.clone());
        assert_eq!(value("VIEW-NUMBER1").as_deref(), Some("A"));
        assert_eq!(value("SHEET-NUMBER1").as_deref(), Some("KT-201"));
        assert_eq!(tag_of(&s, head.handle).unwrap()["symbol"], "section");
    }
}

#[test]
fn elevation_mark_needs_a_label() {
    let e = refusal(json!([{"op": "elevation_mark", "at": [0, 0], "labels": {}}]));
    assert!(e.contains("`labels` needs at least one of up, down, left, right"), "{e}");
}

#[test]
fn elevation_mark_draws_given_directions() {
    let mut s = metric();
    apply(&mut s, json!([{"op": "elevation_mark", "at": [0, 0], "labels": {"up": "1", "right": "2"}}]));
    let texts = symbol_texts(&s);
    for label in ["1", "2"] {
        assert!(texts.iter().any(|t| t.value == label), "no text {label}: {texts:?}");
    }
    assert_eq!(arrow_fills(&s).len(), 2);
}

#[test]
fn detail_mark_with_area_circle() {
    let mut s = metric();
    let detail = json!({"op": "detail_mark", "at": [5000, 3500], "label": "1", "sheet": "KT-501", "around": {"center": [3000, 2000], "radius": 800}});
    apply(&mut s, json!({"scale": "1:100", "ops": [detail]}));
    let circles = tag_circles(&s);
    assert!(circles.iter().any(|(c, r)| (r - 800.0).abs() <= TOL && (c[0] - 3000.0).abs() <= TOL && (c[1] - 2000.0).abs() <= TOL), "{circles:?}");
    assert!(circles.iter().any(|(c, r)| (r - 500.0).abs() <= TOL && (c[0] - 5000.0).abs() <= TOL && (c[1] - 3500.0).abs() <= TOL), "{circles:?}");
    let texts = symbol_texts(&s);
    assert!(texts.iter().any(|t| t.value == "1") && texts.iter().any(|t| t.value == "KT-501"), "{texts:?}");
    assert!(symbols(&s).iter().all(|e| tag_of(&s, e.handle).unwrap()["symbol"] == "detail"));
}

#[test]
fn section_from_equal_to_is_refused() {
    let e = refusal(json!([{"op": "section_mark", "from": [100, 100], "to": [100, 100], "label": "A"}]));
    assert!(e.contains("`from` and `to` must differ"), "{e}");
}

fn door(at: [f64; 2], width: f64, mark: Option<&str>, height: f64) -> Value {
    let mut op = json!({"op": "opening", "type": "door", "at": at, "width": width, "height": height});
    if let Some(mark) = mark {
        op["mark"] = json!(mark);
    }
    op
}

/// Doors `D1` (900 × 2200) twice and `D2` (800 × 2100) once, and window `S1` (1200 × 1400).
fn openings() -> Vec<Value> {
    vec![
        closed_wall(),
        door([1500.0, 0.0], 900.0, Some("D1"), 2200.0),
        door([4500.0, 0.0], 900.0, Some("D1"), 2200.0),
        door([3000.0, 4000.0], 800.0, Some("D2"), 2100.0),
        json!({"op": "opening", "type": "window", "at": [6000, 2000], "width": 1200, "height": 1400, "mark": "S1"}),
    ]
}

fn schedule(kind: &str) -> Value {
    json!({"op": "schedule", "kind": kind, "at": [0, -3000]})
}

fn tables(s: &Session) -> Vec<Entity> {
    s.doc().unwrap().model.iter().filter(|e| matches!(&e.kind, EntityKind::Table(_))).map(|e| (**e).clone()).collect()
}

fn the_table(s: &Session) -> (Entity, cadcraft_engine::doc::Table) {
    let all = tables(s);
    assert_eq!(all.len(), 1, "one table");
    let EntityKind::Table(t) = &all[0].kind else { unreachable!() };
    (all[0].clone(), t.clone())
}

fn texts_of(row: &[cadcraft_engine::doc::TableCell]) -> Vec<String> {
    row.iter().map(|c| c.text.clone()).collect()
}

/// The rows after the title and the header.
fn schedule_rows(s: &Session) -> Vec<Vec<String>> {
    let (_, t) = the_table(s);
    assert!(t.title && t.header);
    t.cells[2..].iter().map(|r| texts_of(r)).collect()
}

#[test]
fn schedule_groups_doors_by_mark() {
    let mut s = metric();
    let mut ops = openings();
    ops.push(schedule("door"));
    apply(&mut s, json!(ops));
    assert_eq!(schedule_rows(&s), [["D1", "900x2200", "2", ""], ["D2", "800x2100", "1", ""]]);
    let (_, t) = the_table(&s);
    assert_eq!(t.cells[0][0].text, "BẢNG THỐNG KÊ CỬA");
    assert_eq!(texts_of(&t.cells[1]), ["KÝ HIỆU", "KÍCH THƯỚC", "SỐ LƯỢNG", "QUY CÁCH"]);
}

#[test]
fn schedule_all_lists_windows_too() {
    let mut s = metric();
    let mut ops = openings();
    ops.push(schedule("all"));
    apply(&mut s, json!(ops));
    let rows = schedule_rows(&s);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!((rows[0][0].as_str(), rows[1][0].as_str()), ("D1", "D2"));
    assert_eq!(rows[2], ["S1", "1200x1400", "1", ""]);
}

#[test]
fn schedule_window_lists_windows_only() {
    let mut s = metric();
    let mut ops = openings();
    ops.push(schedule("window"));
    apply(&mut s, json!(ops));
    assert_eq!(schedule_rows(&s), [["S1", "1200x1400", "1", ""]]);
}

#[test]
fn marks_sort_naturally() {
    let mut s = metric();
    let ops = json!([
        closed_wall(),
        door([1000.0, 0.0], 900.0, Some("D10"), 2200.0),
        door([3000.0, 0.0], 900.0, Some("D2"), 2200.0),
        door([5000.0, 0.0], 900.0, Some("D1"), 2200.0),
        schedule("door"),
    ]);
    apply(&mut s, ops);
    let marks: Vec<String> = schedule_rows(&s).into_iter().map(|r| r[0].clone()).collect();
    assert_eq!(marks, ["D1", "D2", "D10"]);
}

#[test]
fn unmarked_openings_are_listed_under_a_dash() {
    let mut s = metric();
    let ops = json!([closed_wall(), door([1500.0, 0.0], 900.0, Some("D1"), 2200.0), door([4500.0, 0.0], 800.0, None, 2100.0), schedule("door")]);
    let r = apply(&mut s, ops);
    let rows = schedule_rows(&s);
    assert_eq!(rows[0][0], "D1");
    assert_eq!(rows[1], ["—", "800x2100", "1", ""]);
    let w = warning(&r, "UNMARKED_OPENINGS").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(w["message"], "1 openings have no mark; they are listed under —");
}

#[test]
fn same_mark_different_sizes_warns() {
    let mut s = metric();
    let ops =
        json!([closed_wall(), door([1500.0, 0.0], 900.0, Some("D1"), 2200.0), door([4500.0, 0.0], 1000.0, Some("D1"), 2200.0), schedule("door")]);
    let r = apply(&mut s, ops);
    let w = warning(&r, "MARK_SIZES_DIFFER").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(w["message"], "openings marked D1 have different sizes: 900x2200, 1000x2200");
    assert_eq!(schedule_rows(&s), [["D1", "900x2200, 1000x2200", "2", ""]]);
}

#[test]
fn standard_header_is_used() {
    let mut s = metric();
    let mut ops = openings();
    ops.push(schedule("door"));
    let standard = json!({"id": "lpc", "schedules": {"door": {"title": "T", "header": ["a", "b", "c", "d"]}}});
    apply(&mut s, json!({"standard": standard, "ops": ops}));
    let (_, t) = the_table(&s);
    assert_eq!(t.cells[0][0].text, "T");
    assert_eq!(texts_of(&t.cells[1]), ["a", "b", "c", "d"]);
}

#[test]
fn no_openings_refused() {
    let e = refusal(json!([schedule("door")]));
    assert!(e.contains("there is no tagged door to list"), "{e}");
}

#[test]
fn a_schedule_is_a_tagged_table_on_the_table_layer() {
    let mut s = metric();
    let mut ops = openings();
    let mut op = schedule("door");
    op["id"] = json!("DS1");
    ops.push(op);
    let region = json!({"name": "T1", "origin": [-5000, -9000], "size": [20000, 20000]});
    let r = apply(&mut s, json!({"scale": "1:100", "region": region, "ops": ops}));
    assert_eq!(r["ops"][5]["id"], "DS1");
    let (e, t) = the_table(&s);
    assert_eq!(e.common.layer, "A-TABL");
    assert!((t.text_height - 250.0).abs() <= TOL, "text height {}", t.text_height);
    assert!((t.insert.x - 0.0).abs() <= TOL && (t.insert.y + 3000.0).abs() <= TOL, "{:?}", t.insert);
    let tag = tag_of(&s, e.handle).unwrap();
    assert_eq!((tag["kind"].as_str(), tag["symbol"].as_str(), tag["id"].as_str()), (Some("symbol"), Some("schedule"), Some("DS1")), "{tag}");
    assert_eq!((tag["lists"].as_str(), tag["region"].as_str()), (Some("door"), Some("T1")), "{tag}");
    let again = json!({"ops": [{"op": "north_arrow", "at": [0, 0], "id": "DS1"}]});
    let err = s.execute("arch.apply", &again).unwrap_err().to_string();
    assert!(err.contains("a symbol with id `DS1` is already in the drawing"), "{err}");
}

/// Block `B`: a circle and the attribute definition `MARK`.
fn with_block_b(s: &mut Session) {
    let id = |v: Value| v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap().to_string();
    let circle = id(s.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap());
    let mark = id(s.execute("attdef", &json!({"tag": "MARK", "at": [0, 0], "height": 2.5})).unwrap());
    s.execute("block", &json!({"name": "B", "base": [0, 0], "handles": [circle, mark], "keep": "delete"})).unwrap();
}

fn the_insert(s: &Session, block: &str) -> (Entity, cadcraft_engine::doc::Insert) {
    let inserts = inserts_of(s, block);
    assert_eq!(inserts.len(), 1, "{inserts:?}");
    let EntityKind::Insert(i) = &inserts[0].kind else { unreachable!() };
    (inserts[0].clone(), i.clone())
}

#[test]
fn block_inserts_at_annotation_scale() {
    let mut s = metric();
    with_block_b(&mut s);
    apply(&mut s, json!({"scale": "1:100", "ops": [{"op": "block", "name": "B", "at": [100, 200]}]}));
    let (e, i) = the_insert(&s, "B");
    assert!((i.insert.x - 100.0).abs() <= TOL && (i.insert.y - 200.0).abs() <= TOL, "{:?}", i.insert);
    assert!((i.scale.x - 100.0).abs() <= TOL && (i.scale.y - 100.0).abs() <= TOL, "{:?}", i.scale);
    assert_eq!(e.common.layer, "A-SYMB");
    assert_eq!(tag_of(&s, e.handle).unwrap()["symbol"], "block");
}

#[test]
fn block_unscaled_on_a_layer() {
    let mut s = metric();
    with_block_b(&mut s);
    apply(&mut s, json!({"scale": "1:100", "ops": [{"op": "block", "name": "B", "at": [0, 0], "scaled": false, "layer": "A-FURN"}]}));
    let (e, i) = the_insert(&s, "B");
    assert!((i.scale.x - 1.0).abs() <= TOL && (i.scale.y - 1.0).abs() <= TOL, "{:?}", i.scale);
    assert_eq!(e.common.layer, "A-FURN");
    assert!(s.doc().unwrap().layer("A-FURN").is_some());
}

#[test]
fn block_attributes_are_set() {
    let mut s = metric();
    with_block_b(&mut s);
    apply(&mut s, json!([{"op": "block", "name": "B", "at": [0, 0], "attributes": {"MARK": "X"}}]));
    let (_, i) = the_insert(&s, "B");
    assert_eq!(i.attribs.iter().find(|a| a.tag == "MARK").map(|a| a.text.value.as_str()), Some("X"));
}

#[test]
fn unknown_attribute_warns() {
    let mut s = metric();
    with_block_b(&mut s);
    let r = apply(&mut s, json!([{"op": "block", "name": "B", "at": [0, 0], "attributes": {"NOPE": "1", "MARK": "X"}}]));
    let w = warning(&r, "UNKNOWN_ATTRIBUTE").unwrap_or_else(|| panic!("{r}"));
    assert!(w["message"].as_str().unwrap().contains("NOPE"), "{w}");
    let (_, i) = the_insert(&s, "B");
    assert_eq!(i.attribs.iter().find(|a| a.tag == "MARK").map(|a| a.text.value.as_str()), Some("X"));
}

#[test]
fn missing_block_is_refused() {
    let e = refusal(json!([{"op": "block", "name": "NOPE", "at": [0, 0]}]));
    assert!(e.contains("there is no block `NOPE` in the drawing or the standard"), "{e}");
}

#[test]
fn a_block_takes_its_id_as_a_symbol() {
    let mut s = metric();
    with_block_b(&mut s);
    let region = json!({"name": "T1", "origin": [-5000, -5000], "size": [10000, 10000]});
    let r = apply(&mut s, json!({"region": region, "ops": [{"op": "block", "name": "B", "at": [0, 0], "id": "F1"}]}));
    assert_eq!(r["ops"][0]["id"], "F1");
    let (e, _) = the_insert(&s, "B");
    let tag = tag_of(&s, e.handle).unwrap();
    assert_eq!((tag["kind"].as_str(), tag["id"].as_str(), tag["block"].as_str()), (Some("symbol"), Some("F1"), Some("B")), "{tag}");
    assert_eq!(tag["region"], "T1");
    let again = json!({"ops": [{"op": "block", "name": "B", "at": [500, 0], "id": "F1"}]});
    let err = s.execute("arch.apply", &again).unwrap_err().to_string();
    assert!(err.contains("a symbol with id `F1` is already in the drawing"), "{err}");
}
