//! `drawing.query`: counts and compact pages, never full geometry.

use std::collections::HashSet;
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::{PolyVertex, Vec2, Vec3};
use cadcraft_engine::doc::{
    Block, Common, DimKind, Dimension, Entity, EntityKind, HAlign, Handle, Insert, Line, LwPolyline, MText, Space, Text, TextStyle, VAlign,
};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn put(s: &mut Session, layer: &str, k: EntityKind) -> Handle {
    let common = Common { layer: layer.into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, k).unwrap()
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(x0, y0, 0.0), b: Vec3::new(x1, y1, 0.0) })
}

fn text(value: &str) -> EntityKind {
    EntityKind::Text(Text {
        insert: Vec3::new(0.0, 0.0, 0.0),
        align_pt: None,
        height: 2.5,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::default(),
        valign: VAlign::default(),
    })
}

fn mtext(value: &str) -> EntityKind {
    EntityKind::MText(MText {
        insert: Vec3::new(10.0, 10.0, 0.0),
        height: 2.5,
        width: 0.0,
        attach: 1,
        rotation: 0.0,
        style: "Standard".into(),
        contents: value.into(),
        line_spacing: 1.0,
        line_spacing_exact: false,
        columns: None,
    })
}

fn insert(block: &str) -> EntityKind {
    EntityKind::Insert(Insert { clip: None,
        block: block.into(),
        insert: Vec3::new(0.0, 0.0, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    })
}

fn query(s: &mut Session, p: Value) -> Value {
    s.execute("drawing.query", &p).unwrap()
}

#[test]
fn count_groups_by_layer() {
    let mut s = metric();
    for i in 0..2 {
        put(&mut s, "A1", line(0.0, f64::from(i), 5.0, f64::from(i)));
    }
    for i in 0..3 {
        put(&mut s, "A2", line(0.0, f64::from(i), 5.0, f64::from(i)));
    }
    put(&mut s, "B", line(0.0, 0.0, 1.0, 0.0));
    let out = query(&mut s, json!({"layer": "A*", "group_by": "layer"}));
    assert_eq!(out, json!({"total": 5, "groups": {"A1": 2, "A2": 3}}));
}

#[test]
fn text_filter_is_case_insensitive_contains() {
    let mut s = metric();
    put(&mut s, "0", text("PHÒNG NGỦ"));
    put(&mut s, "0", mtext("Phòng khách"));
    put(&mut s, "0", text("BẾP"));
    let out = query(&mut s, json!({"text": "phòng", "mode": "list"}));
    let items = out["items"].as_array().unwrap();
    assert_eq!(out["total"], 2);
    assert_eq!(items.len(), 2);
    for it in items {
        for key in ["handle", "type", "layer", "bbox", "text"] {
            assert!(it.get(key).is_some(), "{key} missing in {it}");
        }
        assert!(it.get("geometry").is_none());
    }
    assert_eq!(items[0]["text"], "PHÒNG NGỦ");
    assert_eq!(items[1]["text"], "Phòng khách");
}

#[test]
fn window_is_crossing() {
    let mut s = metric();
    put(&mut s, "0", line(-50.0, 5.0, 5.0, 5.0));
    put(&mut s, "0", line(100.0, 100.0, 200.0, 100.0));
    let out = query(&mut s, json!({"window": [[0, 0], [10, 10]]}));
    assert_eq!(out["total"], 1);
}

#[test]
fn block_filter_matches_inserts() {
    let mut s = metric();
    put(&mut s, "0", insert("DOOR90"));
    put(&mut s, "0", insert("DOOR120"));
    put(&mut s, "0", insert("WINDOW"));
    put(&mut s, "0", line(0.0, 0.0, 1.0, 0.0));
    let out = query(&mut s, json!({"block": "DOOR*"}));
    assert_eq!(out["total"], 2);
}

#[test]
fn list_pages_with_cursor() {
    let mut s = metric();
    for i in 0..250 {
        put(&mut s, "0", line(0.0, f64::from(i), 1.0, f64::from(i)));
    }
    let mut seen = HashSet::new();
    let mut sizes = Vec::new();
    let mut nexts = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let out = query(&mut s, json!({"mode": "list", "limit": 100, "cursor": cursor}));
        let items = out["items"].as_array().unwrap();
        sizes.push(items.len());
        for it in items {
            assert!(seen.insert(it["handle"].as_str().unwrap().to_string()), "handle repeated");
        }
        nexts.push(out["next"].clone());
        if out["next"].is_null() {
            break;
        }
        cursor = out["next"].clone();
    }
    assert_eq!(sizes, [100, 100, 50]);
    assert!(nexts[0].is_string() && nexts[1].is_string() && nexts[2].is_null());
}

#[test]
fn list_page_stops_at_the_byte_limit() {
    let mut s = metric();
    for i in 0..500 {
        put(&mut s, "0", text(&format!("{i:03}{}", "x".repeat(197))));
    }
    let out = query(&mut s, json!({"mode": "list", "limit": 500}));
    assert!(serde_json::to_string(&out).unwrap().len() <= 20_000);
    assert!(!out["next"].is_null());
}

#[test]
fn limit_above_500_is_capped() {
    let mut s = metric();
    for i in 0..600 {
        put(&mut s, "0", line(0.0, f64::from(i), 1.0, f64::from(i)));
    }
    let out = query(&mut s, json!({"mode": "list", "limit": 10_000}));
    assert!(out["items"].as_array().unwrap().len() <= 500);
}

#[test]
fn unknown_layout_is_an_error() {
    let mut s = metric();
    let err = s.execute("drawing.query", &json!({"layout": "Nope"})).unwrap_err();
    assert!(err.to_string().contains("Nope"), "{err}");
}

/// A drawing with style `VN` on the TCVN3 font `.VnTime` and the TEXT `phßng ngñ` (phòng ngủ) in it.
fn tcvn3_drawing() -> Session {
    let mut s = metric();
    s.doc_mut().unwrap().text_styles.push(TextStyle { name: "VN".into(), font: ".VnTime".into(), ..TextStyle::default() });
    let EntityKind::Text(mut t) = text("phßng ngñ") else { unreachable!() };
    t.style = "VN".into();
    put(&mut s, "0", EntityKind::Text(t));
    s
}

#[test]
fn tcvn3_text_is_found_and_shown_in_unicode() {
    let mut s = tcvn3_drawing();
    let out = query(&mut s, json!({"text": "phòng", "mode": "list"}));
    let items = out["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{out}");
    assert!(items[0]["text"].as_str().unwrap().starts_with("phòng"), "{out}");
    assert_eq!(items[0]["legacy"], "TCVN3");
    assert_eq!(query(&mut s, json!({"text": "phßng"}))["total"], 1);
}

fn linear_dim(text: &str) -> EntityKind {
    EntityKind::Dimension(Dimension {
        kind: DimKind::Linear { rotation: 0.0 },
        defpt: Vec3::new(0.0, -800.0, 0.0),
        text_mid: Vec3::new(1800.0, -800.0, 0.0),
        p13: Vec3::new(0.0, 0.0, 0.0),
        p14: Vec3::new(3600.0, 0.0, 0.0),
        p15: Vec3::ZERO,
        p16: Vec3::ZERO,
        text: text.into(),
        style: "Standard".into(),
        measurement: 0.0,
        text_rotation: 0.0,
        user_text_pos: false,
        block: None,
        overrides: Default::default(),
        assoc: Vec::new(),
        marks: Default::default(),
    })
}

#[test]
fn dimension_values_are_searchable() {
    let mut s = metric();
    put(&mut s, "DIM", linear_dim(""));
    let out = query(&mut s, json!({"text": "3600", "mode": "list"}));
    let items = out["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{out}");
    assert_eq!(items[0]["type"], "Dimension");
    assert!(items[0]["text"].as_str().unwrap().contains("3600"), "{out}");

    let mut s = metric();
    put(&mut s, "DIM", linear_dim("<> TT"));
    let out = query(&mut s, json!({"text": "3600", "mode": "list"}));
    let items = out["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{out}");
    assert!(items[0]["text"].as_str().unwrap().ends_with(" TT"), "{out}");
}

/// `texts` names the readable value `text`.
#[test]
fn texts_decode_legacy_values() {
    let mut s = tcvn3_drawing();
    let out = s.execute("texts", &json!({"contains": "phòng"})).unwrap();
    let texts = out["texts"].as_array().unwrap();
    assert_eq!(texts.len(), 1, "{out}");
    assert!(texts[0]["text"].as_str().unwrap().starts_with("phòng"), "{out}");
    assert_eq!(texts[0]["legacy"], "TCVN3");
}

fn insert_at(block: &str, x: f64, y: f64) -> EntityKind {
    let EntityKind::Insert(mut i) = insert(block) else { unreachable!() };
    i.insert = Vec3::new(x, y, 0.0);
    EntityKind::Insert(i)
}

/// Defines block `name` holding `ents` (layer, kind); returns their handles.
fn block(s: &mut Session, name: &str, ents: Vec<(&str, EntityKind)>) -> Vec<Handle> {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new(name);
    b.anonymous = name.starts_with('*');
    let mut handles = Vec::new();
    for (layer, kind) in ents {
        d.ensure_layer(layer);
        let handle = d.new_handle();
        b.entities.push(Entity { handle, common: Common { layer: layer.into(), ..Common::default() }, kind });
        handles.push(handle);
    }
    d.blocks.insert(name.into(), Arc::new(b));
    handles
}

/// Block `COL` (a closed 400×400 polyline on `S-COL`) inserted seven times on `A-SYM`, at x = 0, 1000, … 6000.
fn columns() -> (Session, Vec<Handle>) {
    let mut s = metric();
    let vertices =
        [(0.0, 0.0), (400.0, 0.0), (400.0, 400.0), (0.0, 400.0)].iter().map(|&(x, y)| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    let square = EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
    block(&mut s, "COL", vec![("S-COL", square)]);
    let inserts = (0..7).map(|i| put(&mut s, "A-SYM", insert_at("COL", 1000.0 * f64::from(i), 0.0))).collect();
    (s, inserts)
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-6)
}

#[test]
fn blocks_true_counts_inside_references() {
    let (mut s, _) = columns();
    assert_eq!(query(&mut s, json!({"layer": "S-COL"}))["total"], 0);
    let out = query(&mut s, json!({"layer": "S-COL", "blocks": true}));
    assert_eq!(out["total"], 7, "{out}");
    assert_eq!(out["blocks"], true);
}

#[test]
fn nested_items_name_their_insert() {
    let (mut s, inserts) = columns();
    let out = query(&mut s, json!({"layer": "S-COL", "blocks": true, "mode": "list"}));
    let items = out["items"].as_array().unwrap();
    assert_eq!(items.len(), 7, "{out}");
    for it in items {
        let path = it["in"].as_array().unwrap();
        assert_eq!(path.len(), 1, "{it}");
        let at = inserts.iter().position(|h| path[0] == h.hex()).unwrap_or_else(|| panic!("{it} names no insert"));
        let x = 1000.0 * at as f64;
        let bbox = &it["bbox"];
        assert!(close(&bbox[0][0], x) && close(&bbox[0][1], 0.0) && close(&bbox[1][0], x + 400.0) && close(&bbox[1][1], 400.0), "{it}");
    }
}

#[test]
fn layer_0_takes_the_reference_layer() {
    let mut s = metric();
    block(&mut s, "BX", vec![("0", line(0.0, 0.0, 100.0, 0.0))]);
    put(&mut s, "A-COL", insert_at("BX", 0.0, 0.0));
    assert_eq!(query(&mut s, json!({"layer": "A-COL", "type": "LINE", "blocks": true}))["total"], 1);
}

#[test]
fn text_inside_blocks_matches() {
    let mut s = metric();
    block(&mut s, "*U4", vec![("0", text("B"))]);
    put(&mut s, "A-SYMBOLS", insert_at("*U4", 0.0, 0.0));
    put(&mut s, "A-SYMBOLS", insert_at("*U4", 6000.0, 0.0));
    let out = query(&mut s, json!({"text": "B", "blocks": true, "mode": "list"}));
    assert_eq!(out["items"].as_array().unwrap().len(), 2, "{out}");
}

#[test]
fn nested_two_levels() {
    let mut s = metric();
    block(&mut s, "A", vec![("L-A", line(0.0, 0.0, 10.0, 0.0))]);
    let inner = block(&mut s, "B", vec![("0", insert_at("A", 100.0, 0.0))]);
    let outer = put(&mut s, "0", insert_at("B", 1000.0, 0.0));
    let out = query(&mut s, json!({"layer": "L-A", "blocks": true, "mode": "list"}));
    let items = out["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{out}");
    assert_eq!(items[0]["in"], json!([outer.hex(), inner[0].hex()]));
    assert!(close(&items[0]["bbox"][0][0], 1100.0) && close(&items[0]["bbox"][1][0], 1110.0), "{out}");
}

#[test]
fn blocks_false_keeps_old_results() {
    let (mut s, _) = columns();
    let plain = query(&mut s, json!({}));
    let off = query(&mut s, json!({"blocks": false}));
    assert_eq!(plain, off);
    assert!(plain.get("blocks").is_none() && off.get("blocks").is_none(), "{plain}");
}

#[test]
fn the_budget_marks_truncated() {
    let mut s = metric();
    block(&mut s, "L", (0..1000).map(|i| ("0", line(0.0, f64::from(i), 10.0, f64::from(i)))).collect());
    block(&mut s, "M", (0..250).map(|i| ("0", insert_at("L", 20.0 * f64::from(i), 0.0))).collect());
    put(&mut s, "0", insert_at("M", 0.0, 0.0));
    let out = query(&mut s, json!({"blocks": true}));
    assert_eq!(out["truncated"], true, "{out}");
}
