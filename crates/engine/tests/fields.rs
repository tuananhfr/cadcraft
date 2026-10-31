//! FIELD (UbotCAD V5.8.1 feedback #30 "area and coordinate fields that update themselves"): a
//! text showing an object's area, length or position follows the object as it is edited.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle};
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

    // Erased, the field shows ####; undone, the value again.
    s.execute("erase", &json!({ "handles": [r.hex()] })).unwrap();
    assert_eq!(text(&s, t), "S = #### m2");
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
    assert_eq!(text(&s, pos), "10.0, 20.0");
    assert_eq!(text(&s, existing), "L=5.000");

    s.execute("move", &json!({ "handles": [c.hex(), l.hex()], "from": [0, 0], "to": [1, 0] })).unwrap();
    assert_eq!(text(&s, pos), "11.0, 20.0");
    s.execute("scale", &json!({ "handles": [l.hex()], "base": [1, 0], "factor": 2 })).unwrap();
    assert_eq!(text(&s, existing), "L=10.000");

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
    assert_eq!((f.object, f.prop), (c, cadcraft_engine::doc::FieldProp::Radius));
    assert_eq!(text(&s, t), "1.0000");

    let r = s.execute("updatefield", &json!({})).unwrap();
    assert_eq!(r["updated"], 0);
}
