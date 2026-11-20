//! `drawing.query`: counts and compact pages, never full geometry.

use std::collections::HashSet;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{Common, DimKind, Dimension, EntityKind, HAlign, Insert, Line, MText, Space, Text, TextStyle, VAlign};
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn put(s: &mut Session, layer: &str, k: EntityKind) {
    let common = Common { layer: layer.into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, k).unwrap();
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
    EntityKind::Insert(Insert {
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
