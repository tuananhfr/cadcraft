//! V6.6 C03: units, WCS/base point, explicit decisions and atomic cancellation.

use cadcraft_doc::EntityKind;
use cadcraft_engine::{Input, Session};
use cadcraft_geom::Vec2;
use serde_json::json;

fn copied() -> Session {
    let mut s = Session::empty();
    s.new_drawing(true); // metric/mm
    s.execute("line", &json!({"points":[[25.4,50.8],[50.8,50.8]]})).unwrap();
    let handles: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    s.execute("copybase", &json!({"base":[25.4,50.8],"handles":handles})).unwrap();
    s.new_drawing(false); // imperial/inches
    s
}

fn ends(s: &Session) -> (Vec2, Vec2) {
    match &s.doc().unwrap().model.iter().last().unwrap().kind {
        EntityKind::Line(line) => (line.a.xy(), line.b.xy()),
        _ => panic!("line expected"),
    }
}

#[test]
fn mm_to_inch_preserves_base_point_and_undo_is_one_transaction() {
    let mut s = copied();
    let r = s.execute("pasteclip", &json!({"at":[10,20]})).unwrap();
    assert!((r["unitScale"].as_f64().unwrap() - 1.0 / 25.4).abs() < 1e-12);
    let (a, b) = ends(&s);
    assert!(a.near(Vec2::new(10.0, 20.0), 1e-9) && b.near(Vec2::new(11.0, 20.0), 1e-9));
    assert_eq!(s.state().unwrap().undo.len(), 1);
    s.execute("u", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), 0);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(ends(&s), (a, b));
}

#[test]
fn paste_original_converts_wcs_coordinates_and_block_keeps_its_definition() {
    let mut s = copied();
    s.execute("pasteorig", &json!({})).unwrap();
    let (a, b) = ends(&s);
    assert!(a.near(Vec2::new(1.0, 2.0), 1e-9) && b.near(Vec2::new(2.0, 2.0), 1e-9));
    let r = s.execute("pasteblock", &json!({"at":[30,40]})).unwrap();
    let e = s.doc().unwrap().model.iter().last().unwrap();
    let EntityKind::Insert(insert) = &e.kind else { panic!("block expected") };
    assert_eq!(insert.insert.xy(), Vec2::new(30.0, 40.0));
    assert!((insert.scale.x - 1.0 / 25.4).abs() < 1e-12);
    assert!(s.doc().unwrap().block(r["block"].as_str().unwrap()).is_some());
}

#[test]
fn missing_units_require_confirmation_and_esc_changes_nothing() {
    let mut s = copied();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 0);
    let before = s.state().unwrap().doc.clone();
    assert!(s.execute("pasteclip", &json!({"at":[0,0]})).unwrap_err().to_string().contains("unitScale"));
    assert!(std::sync::Arc::ptr_eq(&s.state().unwrap().doc, &before));
    s.start("pasteclip").unwrap();
    assert!(s.prompt_text().contains("units unknown"));
    s.input(Input::Cancel).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), 0);
    s.start("pasteclip").unwrap();
    s.input(Input::Text("1".into())).unwrap();
    s.input(Input::Point(Vec2::ZERO)).unwrap();
    let (a, b) = ends(&s);
    assert!(a.near(Vec2::ZERO, 1e-9) && b.near(Vec2::new(25.4, 0.0), 1e-9));
}

#[test]
fn preview_and_final_paste_use_the_same_unit_conversion_in_rotated_ucs() {
    let mut s = copied();
    s.cmdline("ucs z 30").unwrap();
    s.start("pasteclip").unwrap();
    let at = Vec2::new(80.0, 90.0);
    let preview = s.preview(at);
    let EntityKind::Line(line) = &preview.last().unwrap().kind else { panic!("line preview expected") };
    let expected = (line.a.xy(), line.b.xy());
    s.input(Input::Point(at)).unwrap();
    assert_eq!(ends(&s), expected);
}

#[test]
fn dimension_text_and_arrows_convert_units_and_keep_source_header_scale() {
    let mut s = Session::empty();
    s.new_drawing(true);
    s.doc_mut().unwrap().header.set_f64("DIMSCALE", 10.0);
    for style in &mut s.doc_mut().unwrap().dim_styles {
        style.scale = 0.0;
    }
    s.doc_mut().unwrap().text_styles[0].font = "V66-dimension-font.ttf".into();
    let r = s.execute("dimlinear", &json!({"p1":[0,0],"p2":[25.4,0],"at":[12.7,5]})).unwrap();
    let dim_handle = cadcraft_doc::Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
    s.doc_mut().unwrap().model.modify(dim_handle, |entity| {
        if let EntityKind::Dimension(dim) = &mut entity.kind {
            dim.overrides.remove("scale");
            dim.overrides.insert("textStyle".into(), json!("Standard"));
        }
    });
    let handle = r["handle"].clone();
    let source = s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::Dimension(d) = &e.kind { Some(d.clone()) } else { None }).unwrap();
    let original = cadcraft_render::dimension_in(s.doc().unwrap(), &source);
    s.execute("copybase", &json!({"handles":[handle],"base":[0,0]})).unwrap();
    s.new_drawing(false);
    s.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
    let pasted = s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::Dimension(d) = &e.kind { Some(d) } else { None }).unwrap();
    let rendered = cadcraft_render::dimension_in(s.doc().unwrap(), pasted);
    assert!((rendered.text_height - original.text_height / 25.4).abs() < 1e-9, "{} -> {}", original.text_height, rendered.text_height);
    let st = s.doc().unwrap().dim_style(&pasted.style).unwrap().with_overrides(&pasted.overrides);
    assert_eq!(s.doc().unwrap().text_style(&st.text_style).unwrap().font, "V66-dimension-font.ttf");
    let src = s.docs[0].doc.dim_style(&source.style).unwrap().with_overrides(&source.overrides);
    assert!((st.arrow_size * st.effective_scale(1.0) - src.arrow_size * src.effective_scale(10.0) / 25.4).abs() < 1e-9);
}

#[test]
fn same_drawing_paste_keeps_inherited_dimension_scale() {
    let mut s = Session::empty();
    s.new_drawing(true);
    s.doc_mut().unwrap().header.set_f64("DIMSCALE", 10.0);
    for style in &mut s.doc_mut().unwrap().dim_styles {
        style.scale = 0.0;
    }
    let r = s.execute("dimlinear", &json!({"p1":[0,0],"p2":[25,0],"at":[12,5]})).unwrap();
    // DIMLINEAR captures current system-variable overrides. Model an imported
    // dimension that inherits its style/header instead.
    let handle = cadcraft_doc::Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
    s.doc_mut().unwrap().model.modify(handle, |entity| {
        if let EntityKind::Dimension(dim) = &mut entity.kind {
            dim.overrides.remove("scale");
        }
    });
    s.execute("copybase", &json!({"handles":[r["handle"]],"base":[0,0]})).unwrap();
    s.execute("pasteclip", &json!({"at":[100,0]})).unwrap();
    let handle = s.selection()[0];
    s.doc_mut().unwrap().header.set_f64("DIMSCALE", 20.0);
    let entity = s.doc().unwrap().model.iter().find(|e| e.handle == handle).unwrap();
    let EntityKind::Dimension(dim) = &entity.kind else { panic!("dimension expected") };
    assert!(!dim.overrides.contains_key("scale"));
    assert_eq!(cadcraft_render::dimension_in(s.doc().unwrap(), dim).text_height, 50.0);
}

#[test]
fn unrepresentable_unit_conversion_is_rejected_before_destination_changes() {
    let mut s = Session::empty();
    s.new_drawing(true);
    let r = s.execute("line", &json!({"points":[[1e300,0],[1e300,1]]})).unwrap();
    s.execute("copybase", &json!({"handles":r["handles"],"base":[0,0]})).unwrap();
    s.new_drawing(true);
    let before = s.state().unwrap().doc.clone();
    assert!(s.execute("pasteclip", &json!({"at":[0,0],"unitScale":1e12})).unwrap_err().to_string().contains("finite drawing"));
    assert!(std::sync::Arc::ptr_eq(&s.state().unwrap().doc, &before));
}
