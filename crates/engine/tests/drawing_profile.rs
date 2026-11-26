//! `drawing.profile`: the whole drawing in one small answer.

use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{
    Block, Circle, Common, DimStyle, EntityKind, HAlign, Insert, Layer, Line, Lineweight, Space, Text, TextStyle, VAlign, XrefStatus, valid_agent_key,
};
use cadcraft_fonts::LegacyVi;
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
fn profile_labels_are_decoded() {
    let mut s = metric();
    s.doc_mut().unwrap().text_styles.push(TextStyle { name: "VNH".into(), font: ".VnArialH".into(), ..TextStyle::default() });
    let stored: String = "MẶT BẰNG TẦNG 1".chars().map(|c| LegacyVi::unicode_to_tcvn3(c, true).unwrap_or(c)).collect();
    let EntityKind::Text(mut t) = text(&stored, 500.0) else { unreachable!() };
    t.style = "VNH".into();
    put(&mut s, "0", EntityKind::Text(t));
    put(&mut s, "0", text("GHI CHÚ", 100.0));
    let labels = profile(&mut s)["labels"].as_array().unwrap().clone();
    assert_eq!(labels[0]["text"], "MẶT BẰNG TẦNG 1");
    assert_eq!(labels[0]["legacy"], "TCVN3");
    assert!(labels[1].get("legacy").is_none(), "{labels:?}");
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
        let ins = Insert { clip: None,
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

fn apply(s: &mut Session, params: Value) {
    s.execute("arch.apply", &params).unwrap_or_else(|e| panic!("arch.apply failed: {e}"));
}

fn t1_batch() -> Value {
    json!({
        "region": {"name": "T1", "label": "Tầng 1", "origin": [0, 0], "size": [8000, 12000]},
        "ops": [
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 200},
            {"op": "opening", "type": "door", "at": [2000, 0], "width": 900},
            {"op": "room", "name": "P", "boundary": [[100, 100], [7900, 11900]]},
            {"op": "text", "at": [4000, 3000], "text": "A"},
        ],
    })
}

#[test]
fn profile_lists_ai_regions_and_objects() {
    let mut s = metric();
    apply(&mut s, t1_batch());
    let agent = profile(&mut s)["agent"].clone();
    // The wall's four segments count once, and its fills (no id) not at all.
    let objects = json!({"wall": 1, "opening": 1, "room": 1, "text": 1});
    assert_eq!(
        agent["regions"],
        json!([{"name": "T1", "label": "Tầng 1", "origin": [0.0, 0.0], "size": [8000.0, 12000.0], "objects": objects}]),
        "{agent}"
    );
    assert_eq!(agent["objects"], objects, "{agent}");
    assert!(agent["key"].as_str().is_some_and(valid_agent_key), "{agent}");
    assert!(agent.get("outsideRegions").is_none(), "{agent}");
    assert!(agent.get("droppedRegions").is_none(), "{agent}");
}

#[test]
fn objects_outside_regions_are_counted_apart() {
    let mut s = metric();
    apply(&mut s, t1_batch());
    apply(&mut s, json!({"ops": [{"op": "wall", "path": [[20000, 0], [25000, 0]], "thickness": 200}]}));
    let agent = profile(&mut s)["agent"].clone();
    assert_eq!(agent["outsideRegions"], json!({"wall": 1}), "{agent}");
    assert_eq!(agent["objects"], json!({"wall": 2, "opening": 1, "room": 1, "text": 1}), "{agent}");
    assert_eq!(agent["regions"][0]["objects"], json!({"wall": 1, "opening": 1, "room": 1, "text": 1}), "{agent}");
}

#[test]
fn a_drawing_without_ai_work_has_only_its_key() {
    let mut s = metric();
    let key = s.doc().unwrap().agent.key.clone().unwrap();
    assert_eq!(profile(&mut s)["agent"], json!({"key": key}));

    s.doc_mut().unwrap().agent.key = None;
    let out = profile(&mut s);
    assert!(out.get("agent").is_none(), "{out}");
}

#[test]
fn regions_beyond_50_are_counted() {
    let mut s = metric();
    for i in 0..52 {
        let region = json!({"name": format!("R{i}"), "origin": [0, 0], "size": [1, 1]});
        apply(&mut s, json!({"region": region, "ops": [{"op": "text", "at": [f64::from(i) * 5000.0, 0], "text": "A"}]}));
    }
    let agent = profile(&mut s)["agent"].clone();
    let regions = agent["regions"].as_array().unwrap();
    assert_eq!(regions.len(), 50, "{agent}");
    assert_eq!((&regions[0]["name"], &regions[49]["name"]), (&json!("R0"), &json!("R49")));
    assert!(regions.iter().all(|r| r.get("label").is_none() && r["objects"] == json!({"text": 1})), "{agent}");
    assert_eq!(agent["droppedRegions"], 2, "{agent}");
    assert_eq!(agent["objects"], json!({"text": 52}), "{agent}");
}

fn row<'a>(out: &'a Value, layer: &str) -> &'a Value {
    out["layers"].as_array().unwrap().iter().find(|r| r["name"] == layer).unwrap_or_else(|| panic!("no layer {layer}: {out}"))
}

#[test]
fn profile_layers_have_linetype_and_lineweight() {
    let mut s = metric();
    let grid = Layer { name: "A-GRID".into(), linetype: "CENTER".into(), lineweight: Lineweight::Mm100(15), ..Layer::default() };
    assert_eq!(grid.lineweight.name(), "0.15 mm");
    s.doc_mut().unwrap().layers.push(grid);
    put(&mut s, "A-GRID", line(0.0, 1000.0));
    let out = profile(&mut s);
    let grid = row(&out, "A-GRID");
    assert_eq!((&grid["linetype"], &grid["lineweight"]), (&json!("CENTER"), &json!("0.15 mm")), "{grid}");
    let zero = row(&out, "0");
    assert_eq!((&zero["linetype"], &zero["lineweight"]), (&json!("Continuous"), &json!("Default")), "{zero}");
}

#[test]
fn profile_reports_a_rotated_ucs() {
    let mut s = metric();
    s.execute("ucs", &json!({"origin": [1000, 2000], "xPoint": [1000, 3000]})).unwrap();
    let ucs = profile(&mut s)["ucs"].clone();
    assert_eq!(ucs["origin"], json!([1000.0, 2000.0]), "{ucs}");
    assert!((ucs["angle"].as_f64().unwrap() - 90.0).abs() < 1e-9, "{ucs}");
    assert_eq!(ucs["name"], Value::Null, "{ucs}");
}

#[test]
fn profile_has_no_ucs_in_world() {
    let mut s = metric();
    let out = profile(&mut s);
    assert!(out.get("ucs").is_none(), "{out}");
}

#[test]
fn profile_lists_xrefs() {
    let mut s = metric();
    let out = profile(&mut s);
    assert!(out.get("xrefs").is_none(), "{out}");

    let khung = Block { xref_path: Some("KHUNG.dwg".into()), xref_status: XrefStatus::NotFound, ..Block::new("KHUNG") };
    s.doc_mut().unwrap().blocks.insert("KHUNG".into(), Arc::new(khung));
    let ins = Insert { clip: None,
        block: "KHUNG".into(),
        insert: Vec3::new(0.0, 0.0, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    };
    put(&mut s, "0", EntityKind::Insert(ins));
    let out = profile(&mut s);
    assert_eq!(out["xrefs"], json!([{"name": "KHUNG", "status": "Not Found", "references": 1}]), "{out}");
}
