//! `drawing.profile`: the whole drawing in one small answer.

use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{Block, Circle, Common, DimStyle, EntityKind, HAlign, Insert, Line, Space, Text, TextStyle, VAlign};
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

fn line(x: f64, len: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x + len, 0.0, 0.0) })
}

fn text(value: &str, height: f64) -> EntityKind {
    EntityKind::Text(Text {
        insert: Vec3::new(0.0, 0.0, 0.0),
        align_pt: None,
        height,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::default(),
        valign: VAlign::default(),
    })
}

fn profile(s: &mut Session) -> Value {
    s.execute("drawing.profile", &json!({})).unwrap()
}

#[test]
fn profile_of_an_empty_drawing() {
    let mut s = metric();
    let out = profile(&mut s);
    assert_eq!(out["units"], json!({"insunits": 4, "measurement": 1, "name": "mm", "inferred": false}));
    assert_eq!(out["extents"], Value::Null);
    assert_eq!(out["entityCount"], 0);
}

#[test]
fn profile_counts_by_type_and_layer() {
    let mut s = metric();
    for i in 0..3 {
        put(&mut s, "A", line(f64::from(i) * 10.0, 5.0));
    }
    for i in 0..2 {
        put(&mut s, "B", EntityKind::Circle(Circle { center: Vec3::new(f64::from(i) * 10.0, 5.0, 0.0), radius: 2.0 }));
    }
    let out = profile(&mut s);
    assert_eq!(out["counts"], json!({"Line": 3, "Circle": 2}));
    assert_eq!(out["layers"][0]["name"], "A");
    assert_eq!(out["layers"][0]["count"], 3);
    assert_eq!(out["layers"][1]["name"], "B");
    assert_eq!(out["layers"][1]["count"], 2);
}

#[test]
fn unitless_drawing_infers_mm_from_extents() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 0);
    put(&mut s, "0", line(0.0, 12_000.0));
    let u = profile(&mut s)["units"].clone();
    assert_eq!((u["name"].as_str(), u["inferred"].as_bool()), (Some("mm"), Some(true)));

    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 0);
    put(&mut s, "0", line(0.0, 12.0));
    assert_eq!(profile(&mut s)["units"]["name"], "unknown");
}

#[test]
fn labels_are_the_tallest_texts_merged() {
    let mut s = metric();
    for h in 1..=60 {
        put(&mut s, "0", text(&format!("T{h}"), f64::from(h)));
    }
    put(&mut s, "0", text("MẶT BẰNG", 500.0));
    put(&mut s, "0", text("MẶT BẰNG", 500.0));
    let labels = profile(&mut s)["labels"].as_array().unwrap().clone();
    assert_eq!(labels.len(), 50);
    assert_eq!(labels[0]["text"], "MẶT BẰNG");
    assert_eq!(labels[0]["count"], 2);
}

#[test]
fn profile_of_a_huge_drawing_fits_the_limit() {
    let mut s = metric();
    let d = s.doc_mut().unwrap();
    for i in 0..400 {
        let name = format!("BLOCK_{i:03}");
        d.blocks.insert(name.clone(), Arc::new(Block::new(&name)));
    }
    for i in 0..50_000u32 {
        let common = Common { layer: format!("LAYER_{:03}_WITH_A_LONG_NAME", i % 300), ..Common::default() };
        d.add(&Space::Model, common, line(f64::from(i % 1000), 1.0)).unwrap();
    }
    for i in 0..2_000u32 {
        d.add(&Space::Model, Common::default(), text(&format!("Label number {i}"), 1.0 + f64::from(i % 50))).unwrap();
    }
    for i in 0..400 {
        let ins = Insert {
            block: format!("BLOCK_{i:03}"),
            insert: Vec3::new(f64::from(i), 0.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
        };
        d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).unwrap();
    }
    let out = profile(&mut s);
    let size = serde_json::to_string(&out).unwrap().len();
    assert!(size <= 20_000, "{size} bytes");
    let dropped = &out["dropped"];
    let total: u64 = ["layers", "blocks", "labels"].iter().map(|k| dropped[*k].as_u64().unwrap()).sum();
    assert!(total > 0, "{dropped}");
    assert_eq!(out["entityCount"], 52_400);
}

#[test]
fn profile_with_hundreds_of_styles_fits_the_limit() {
    let mut s = metric();
    let d = s.doc_mut().unwrap();
    for i in 0..1_500 {
        d.text_styles.push(TextStyle { name: format!("SITE_PLAN_XREF_DRAWING|TEXT_STYLE_{i:04}"), ..TextStyle::default() });
        d.dim_styles.push(DimStyle { name: format!("SITE_PLAN_XREF_DRAWING|DIM_STYLE_{i:04}"), ..DimStyle::default() });
    }
    for i in 0..20 {
        put(&mut s, &format!("LAYER_{i}"), line(f64::from(i), 1.0));
    }
    let out = profile(&mut s);
    let size = serde_json::to_string(&out).unwrap().len();
    assert!(size <= 20_000, "{size} bytes");
    let dropped = &out["dropped"];
    assert!(dropped["textStyles"].as_u64().unwrap() > 0 && dropped["dimStyles"].as_u64().unwrap() > 0, "{dropped}");
    assert_eq!(dropped["layers"], 0, "the layers still fit: {dropped}");
    assert!(out["layers"].as_array().unwrap().len() > 20, "{}", out["layers"]);
}
