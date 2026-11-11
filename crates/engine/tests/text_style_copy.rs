//! The Text Style dialog's New copies the selected style; Delete refuses what AutoCAD refuses.

use cadcraft_engine::Session;
use serde_json::json;

#[test]
fn a_new_style_copies_the_one_named_in_copy_from() {
    let mut s = Session::new();
    s.execute("style", &json!({ "name": "Ketcau 2", "font": "romans.shx", "bigFont": "vns.shx", "height": 250, "widthFactor": 0.6, "oblique": 15 }))
        .unwrap();
    s.execute("style", &json!({ "name": "Ketcau 3", "copyFrom": "ketcau 2", "current": false })).unwrap();
    let d = s.doc().unwrap();
    let (a, b) = (d.text_style("Ketcau 2").unwrap(), d.text_style("Ketcau 3").unwrap());
    assert_eq!(b.name, "Ketcau 3");
    assert_eq!(
        (b.font.as_str(), b.big_font.as_str(), b.height, b.width_factor, b.oblique),
        (a.font.as_str(), a.big_font.as_str(), a.height, a.width_factor, a.oblique)
    );
    // An existing style is changed, not copied over; an unknown source starts from the defaults.
    s.execute("style", &json!({ "name": "Ketcau 3", "copyFrom": "Standard", "height": 100 })).unwrap();
    assert_eq!(s.doc().unwrap().text_style("Ketcau 3").unwrap().width_factor, 0.6);
    s.execute("style", &json!({ "name": "Other", "copyFrom": "no such style" })).unwrap();
    assert_eq!(s.doc().unwrap().text_style("Other").unwrap().height, 0.0);
}

#[test]
fn delete_keeps_standard_the_current_style_and_styles_in_use() {
    let mut s = Session::new();
    s.execute("style", &json!({ "name": "Spare" })).unwrap();
    s.execute("style", &json!({ "name": "Used" })).unwrap();
    s.execute("style.current", &json!({ "name": "Used" })).unwrap();
    s.execute("text", &json!({ "at": [0, 0], "height": 2.5, "text": "A" })).unwrap();
    assert!(s.execute("style.delete", &json!({ "name": "Used" })).is_err());
    s.execute("style.current", &json!({ "name": "Standard" })).unwrap();
    assert!(s.execute("style.delete", &json!({ "name": "Standard" })).is_err());
    assert!(s.execute("style.delete", &json!({ "name": "Used" })).is_err());
    s.execute("style.delete", &json!({ "name": "Spare" })).unwrap();
    assert!(s.doc().unwrap().text_style("Spare").is_none());
}
