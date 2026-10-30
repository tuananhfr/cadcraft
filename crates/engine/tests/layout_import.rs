//! LAYOUT Template (`layout.import`): a template's layouts arrive with what they use (blocks,
//! layers), under a free name, as one undo step. The file reader is replaced by one returning a
//! drawing made here, so this binary has its own process-wide IO hooks.

use std::sync::OnceLock;

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, base64_encode, set_io};
use cadcraft_engine::doc::{Drawing, EntityKind};
use serde_json::json;

static TEMPLATE: OnceLock<Drawing> = OnceLock::new();

/// A drawing whose layout "A1 Sheet" holds a TitleBlock reference drawn on layer Frame.
fn template() -> Drawing {
    let mut s = Session::new();
    s.execute("layer.new", &json!({ "name": "Frame", "color": 3, "current": true })).unwrap();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let h = s.doc().unwrap().model.iter().last().unwrap().handle.hex();
    s.execute("block", &json!({ "name": "TitleBlock", "base": [0, 0], "handles": [h] })).unwrap();
    s.execute("layout.new", &json!({ "name": "A1 Sheet", "viewport": false })).unwrap();
    s.execute("layout.set", &json!({ "name": "A1 Sheet" })).unwrap();
    s.execute("insert", &json!({ "name": "TitleBlock", "at": [5, 5] })).unwrap();
    s.doc().unwrap().clone()
}

fn hooks() {
    TEMPLATE.get_or_init(template);
    set_io(IoHooks { read: |_, _| TEMPLATE.get().cloned().ok_or_else(|| "no template".to_string()), write: |_, _| Ok(Vec::new()), plot: None });
}

#[test]
fn a_template_layout_arrives_with_its_blocks_and_layers() {
    hooks();
    let mut s = Session::new();
    assert!(s.doc().unwrap().block("TitleBlock").is_none());
    let data = base64_encode(b"template bytes");
    let r = s.execute("layout.import", &json!({ "data": data, "name": "C:/sheets/Office.dwt", "layouts": ["a1 sheet"] })).unwrap();
    assert_eq!(r["imported"], json!(["A1 Sheet"]));
    let d = s.doc().unwrap();
    let sheet = d.layout("A1 Sheet").expect("layout added");
    assert!(
        sheet.entities.iter().any(|e| matches!(&e.kind, EntityKind::Insert(i) if i.block == "TitleBlock") && e.common.layer == "Frame"),
        "the title block reference came with the layout"
    );
    assert!(d.block("TitleBlock").is_some(), "with its block definition");
    assert!(d.layers.iter().any(|l| l.name == "Frame"), "and its layer");
    assert!(s.log.iter().any(|l| l.contains("Office.dwt")), "{:?}", s.log);

    // Again: a free name, the existing block kept.
    let r = s.execute("layout.import", &json!({ "data": data, "name": "Office.dwt", "layouts": ["A1 Sheet"] })).unwrap();
    assert_eq!(r["imported"], json!(["A1 Sheet (2)"]));
    assert_eq!(s.doc().unwrap().blocks.keys().filter(|k| k.eq_ignore_ascii_case("TitleBlock")).count(), 1);

    assert!(s.execute("layout.import", &json!({ "data": data, "layouts": ["Nope"] })).is_err());
    assert!(s.execute("layout.import", &json!({})).is_err());

    // One undo step each.
    s.execute("undo", &json!({})).unwrap();
    assert!(s.doc().unwrap().layout("A1 Sheet (2)").is_none());
    assert!(s.doc().unwrap().layout("A1 Sheet").is_some());
}
