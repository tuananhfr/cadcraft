//! V6.6 F02/F03 synthetic contracts. These prove data preservation, not professional UAT.

use cadcraft_doc::{EntityKind, Space};
use cadcraft_engine::{Session, cmd::fonts, lisp};
use serde_json::json;
use std::sync::Arc;

#[test]
fn missing_font_block_clipboard_dwg_reopen_and_pdf_keep_source_font() {
    let _fonts = fonts::test_lock();
    let mut s = Session::empty();
    s.new_drawing(true);
    s.doc_mut().unwrap().text_styles[0].font = "V66-missing-font.ttf".into();
    let line = s.execute("line", &json!({"points":[[0,0],[10,0]]})).unwrap()["handles"][0].clone();
    let text = s.execute("text", &json!({"at":[0,2],"height":1,"text":"Thep Ø12 ±5"})).unwrap()["handle"].clone();
    s.execute("block", &json!({"name":"V66Pilot","base":[0,0],"handles":[line,text],"keep":"delete"})).unwrap();
    let h = s.execute("insert", &json!({"name":"V66Pilot","at":[0,0]})).unwrap()["handle"].clone();
    let source = s.state().unwrap().doc.clone();
    s.execute("copybase", &json!({"base":[0,0],"handles":[h]})).unwrap();
    assert!(Arc::ptr_eq(&source, &s.state().unwrap().doc));
    s.new_drawing(true);
    let target_font = s.doc().unwrap().text_style("Standard").unwrap().font.clone();
    s.execute("pasteclip", &json!({"at":[100,50]})).unwrap();
    let style_count = s.doc().unwrap().text_styles.len();
    s.execute("pasteclip", &json!({"at":[200,50]})).unwrap();
    assert_eq!(s.doc().unwrap().text_styles.len(), style_count, "repeated paste must reuse the imported style");
    assert_eq!(s.doc().unwrap().text_style("Standard").unwrap().font, target_font, "destination style remains intact");
    let block = s.doc().unwrap().block("V66Pilot").unwrap();
    let text = block.entities.iter().find_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t) } else { None }).unwrap();
    assert_ne!(text.style, "Standard");
    assert_eq!(s.doc().unwrap().text_style(&text.style).unwrap().font, "V66-missing-font.ttf");
    for ext in ["dxf", "dwg"] {
        let name = format!("v66-fidelity.{ext}");
        let bytes = cadcraft_io::write(s.doc().unwrap(), &name).unwrap();
        let reopened = cadcraft_io::read(&bytes, &name).unwrap();
        let block = reopened.block("V66Pilot").unwrap();
        let text = block.entities.iter().find_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t) } else { None }).unwrap();
        assert_eq!(reopened.text_style(&text.style).unwrap().font, "V66-missing-font.ttf", "{ext}");
        assert_eq!(text.value, "Thep Ø12 ±5", "{ext}");
        assert_eq!(reopened.model.len(), 2, "{ext}");
        let pdf = cadcraft_io::pdf(&reopened, &Space::Model, &cadcraft_io::PdfOptions::default()).unwrap();
        assert!(pdf.starts_with(b"%PDF-") && pdf.len() > 100);
    }
}

#[test]
fn reviewed_unicode_named_lisp_run_navigation_undo_and_dwg_reopen_are_one_workflow() {
    cadcraft_engine::cmd::file::set_entity_codec(cadcraft_engine::cmd::file::EntityCodec {
        groups: cadcraft_io::entity_groups,
        entity: cadcraft_io::entity_from_groups,
        records: cadcraft_io::entity_records,
        attrib: cadcraft_io::attrib_from_groups,
    });
    let mut s = Session::empty();
    s.new_drawing(true);
    let source = "(defun c:V66PILOT () (entmake '((0 . \"LINE\") (10 0 0 0) (11 100 0 0))))";
    assert!(lisp::trust::approve(&lisp::trust::source_sha(source)));
    assert!(matches!(s.lisp_load("Thư mục kỹ sư/pilot-v66.lsp", source, true).unwrap(), Some(Ok(_))));
    s.cmdline("V66PILOT").unwrap();
    for _ in 0..4 {
        s.lisp_tick();
    }
    assert_eq!(s.doc().unwrap().model.len(), 1);
    let before = s.state().unwrap().doc.clone();
    s.zoom_extents().unwrap();
    for i in 0..200 {
        s.zoom_about(if i % 2 == 0 { 1.1 } else { 1.0 / 1.1 }, cadcraft_geom::Vec2::new(50.0, 0.0)).unwrap();
    }
    assert!(Arc::ptr_eq(&before, &s.state().unwrap().doc));
    s.execute("u", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), 0);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), 1);
    let bytes = cadcraft_io::write(s.doc().unwrap(), "pilot.dwg").unwrap();
    let reopened = cadcraft_io::read(&bytes, "pilot.dwg").unwrap();
    assert_eq!(reopened.model.len(), 1);
}

#[test]
fn thousand_object_system_clipboard_converts_units_and_undoes_as_one_transaction() {
    use cadcraft_doc::{Common, Drawing, Line};
    use cadcraft_geom::Vec3;
    cadcraft_engine::cmd::file::set_io(cadcraft_engine::cmd::file::IoHooks {
        read: |bytes, name| cadcraft_io::read(bytes, name).map_err(|e| e.to_string()),
        write: |drawing, name| cadcraft_io::write(drawing, name).map_err(|e| e.to_string()),
        plot: None,
    });
    let mut drawing = Drawing::new_metric();
    let mut handles = Vec::new();
    for i in 0..1000 {
        let x = f64::from(i) * 25.4;
        handles.push(
            drawing
                .add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x + 25.4, 0.0, 0.0) }))
                .unwrap()
                .hex(),
        );
    }
    let mut source = Session::empty();
    source.open_drawing(drawing, "Thư mục kỹ sư/1000 đối tượng", None);
    source.execute("copybase", &json!({"base":[0,0],"handles":handles})).unwrap();
    let original = source.state().unwrap().doc.clone();
    let text = cadcraft_engine::cmd::clipboard::system_text(&source).unwrap();
    let mut target = Session::empty();
    target.new_drawing(false);
    assert!(cadcraft_engine::cmd::clipboard::load_system_text(&mut target, &text));
    target.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
    assert_eq!(target.doc().unwrap().model.len(), 1000);
    assert_eq!(target.state().unwrap().undo.len(), 1);
    let max_x = target
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| if let EntityKind::Line(line) = &e.kind { Some(line.b.x) } else { None })
        .fold(0.0_f64, f64::max);
    assert!((max_x - 1000.0).abs() < 1e-9);
    target.execute("u", &json!({})).unwrap();
    assert!(target.doc().unwrap().model.is_empty());
    target.execute("redo", &json!({})).unwrap();
    assert_eq!(target.doc().unwrap().model.len(), 1000);
    assert!(Arc::ptr_eq(&original, &source.state().unwrap().doc));
}
