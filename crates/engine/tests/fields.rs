//! FIELD (UbotCAD V5.8.1 feedback #30 "area and coordinate fields that update themselves"): a
//! text or block attribute showing an object's area, length or position follows the object as
//! it is edited; a level mark's attribute follows its own block, copies included.

use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Attrib, Block, Entity, EntityKind, FieldNode, FieldProp, Handle, Text};
use cadcraft_engine::geom::Vec3;
use serde_json::{Value, json};

fn handle(v: &Value) -> Handle {
    let h = v["handles"][0].as_str().or_else(|| v["handle"].as_str()).unwrap();
    Handle::parse_hex(h).unwrap()
}

fn text(s: &Session, h: Handle) -> String {
    match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::MText(m) => m.contents.clone(),
        EntityKind::Text(t) => t.value.clone(),
        k => panic!("not a text: {k:?}"),
    }
}

fn attrib(s: &Session, h: Handle) -> (String, bool) {
    let Some(EntityKind::Insert(i)) = s.doc().unwrap().entity(h).map(|e| e.kind.clone()) else { panic!("not a block") };
    (i.attribs[0].text.value.clone(), i.attribs[0].field.is_some())
}

#[test]
fn an_area_field_follows_its_object() {
    let mut s = Session::new();
    let r = handle(&s.execute("rectang", &json!({ "p1": [0, 0], "p2": [2000, 3000] })).unwrap());
    let f = s
        .execute(
            "field",
            &json!({ "object": r.hex(), "property": "area", "at": [0, -500], "factor": 1e-6, "precision": 2, "prefix": "S = ", "suffix": " m2" }),
        )
        .unwrap();
    assert_eq!(f["value"], "S = 6.00 m2");
    let t = handle(&f);
    assert_eq!(text(&s, t), "S = 6.00 m2");

    // Stretched to 4000 wide, the area doubles.
    s.execute("stretch", &json!({ "window": [[1900, -10], [2100, 3010]], "delta": [2000, 0] })).unwrap();
    assert_eq!(text(&s, t), "S = 12.00 m2");

    // Erased, the field shows #### (prefix and suffix too, as AutoCAD); undone, the value again.
    s.execute("erase", &json!({ "handles": [r.hex()] })).unwrap();
    assert_eq!(text(&s, t), "####");
    s.execute("u", &json!({})).unwrap();
    assert_eq!(text(&s, t), "S = 12.00 m2");
}

#[test]
fn position_and_length_fields_and_a_field_in_an_existing_text() {
    let mut s = Session::new();
    let c = handle(&s.execute("circle", &json!({ "center": [10, 20], "radius": 5 })).unwrap());
    let l = handle(&s.execute("line", &json!({ "points": [[0, 0], [3, 4]] })).unwrap());
    let pos = handle(&s.execute("field", &json!({ "object": c.hex(), "property": "coordinates", "at": [0, 0], "precision": 1 })).unwrap());
    let existing = handle(&s.execute("text", &json!({ "at": [0, 10], "text": "old", "height": 1 })).unwrap());
    s.execute("field", &json!({ "object": l.hex(), "property": "length", "text": existing.hex(), "precision": 3, "prefix": "L=" })).unwrap();
    let end = handle(&s.execute("field", &json!({ "object": l.hex(), "property": "endPoint", "at": [0, 0], "precision": 0 })).unwrap());
    assert_eq!(text(&s, pos), "10.0, 20.0");
    assert_eq!(text(&s, existing), "L=5.000");
    assert_eq!(text(&s, end), "3, 4");

    s.execute("move", &json!({ "handles": [c.hex(), l.hex()], "from": [0, 0], "to": [1, 0] })).unwrap();
    assert_eq!(text(&s, pos), "11.0, 20.0");
    s.execute("scale", &json!({ "handles": [l.hex()], "base": [1, 0], "factor": 2 })).unwrap();
    assert_eq!(text(&s, existing), "L=10.000");
    assert_eq!(text(&s, end), "7, 8");

    // A line has no area.
    assert!(s.execute("field", &json!({ "object": l.hex(), "property": "area", "at": [0, 0] })).is_err());
}

#[test]
fn field_command_line_and_updatefield() {
    let mut s = Session::new();
    let c = handle(&s.execute("circle", &json!({ "center": [0, 0], "radius": 1 })).unwrap());
    s.set_selection(vec![]);
    s.script("FIELD\n0,1\nRadius\n5,5\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    let d = s.doc().unwrap();
    let (t, f) = d.fields.iter().next().map(|(t, f)| (*t, f.clone())).unwrap();
    assert!(matches!(&f.nodes[..], [FieldNode::Prop { object, prop: FieldProp::Radius, .. }] if *object == c));
    assert_eq!(text(&s, t), "1.0000");

    let r = s.execute("updatefield", &json!({})).unwrap();
    assert_eq!(r["updated"], 0);
}

/// A drawing with a level mark block LEVEL: one attribute H.
fn level_session() -> Session {
    let mut d = cadcraft_engine::doc::Drawing::new_metric();
    let def = Attrib {
        tag: "H".into(),
        text: Text {
            insert: Vec3::ZERO,
            align_pt: None,
            height: 250.0,
            value: "0.000".into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        },
        invisible: false,
        constant: false,
        prompt: "Level".into(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
        field: None,
    };
    let mut b = Block::new("LEVEL");
    let h = d.new_handle();
    b.entities.push(Entity::new(h, EntityKind::AttDef(def)));
    d.blocks.insert("LEVEL".into(), Arc::new(b));
    let mut s = Session::empty();
    s.open_drawing(d, "levels", None);
    s
}

#[test]
fn a_level_mark_follows_its_block_and_its_copies() {
    let mut s = level_session();
    let mark = handle(&s.execute("insert", &json!({ "name": "LEVEL", "at": [0, 3000] })).unwrap());
    let r = s
        .execute(
            "field",
            &json!({ "object": mark.hex(), "insert": mark.hex(), "tag": "H", "property": "y", "factor": 0.001, "precision": 3, "prefix": "+" }),
        )
        .unwrap();
    assert_eq!(r["value"], "+3.000");
    assert_eq!(attrib(&s, mark), ("+3.000".into(), true));

    s.execute("move", &json!({ "handles": [mark.hex()], "delta": [0, 500] })).unwrap();
    assert_eq!(attrib(&s, mark).0, "+3.500");

    // A copy shows its own height.
    let copy = handle(&s.execute("copy", &json!({ "handles": [mark.hex()], "delta": [0, -1000] })).unwrap());
    assert_ne!(copy, mark);
    assert_eq!(attrib(&s, copy).0, "+2.500");
    assert_eq!(attrib(&s, mark).0, "+3.500");

    // A value typed by hand is kept: the field goes.
    s.doc_mut()
        .unwrap()
        .modify_entity(copy, |e| {
            if let EntityKind::Insert(i) = &mut e.kind {
                i.attribs[0].text.value = "+9.999".into();
            }
        })
        .unwrap();
    s.execute("move", &json!({ "handles": [copy.hex()], "delta": [0, 100] })).unwrap();
    assert_eq!(attrib(&s, copy), ("+9.999".into(), false));
    assert_eq!(attrib(&s, mark), ("+3.500".into(), true));
}
