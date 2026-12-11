//! V21-106: the font report names the characters of a missing font's text that no font here draws, so the notice after
//! opening can say a symbol would be lost instead of dropping it silently.

use cadcraft_engine::Session;
use serde_json::json;

#[test]
fn a_missing_fonts_lost_characters_are_reported() {
    let _serial = cadcraft_engine::cmd::fonts::test_lock();
    let mut s = Session::new();
    s.execute("style", &json!({ "name": "VhTime", "font": "vhtime-106b.shx" })).unwrap();
    s.execute("text", &json!({ "at": [0, 0], "height": 2.5, "text": "C1 \u{10FFFD} \u{10FFFD}" })).unwrap();
    let report = cadcraft_engine::cmd::fonts::report(&s);
    let rows = report["styles"].as_array().unwrap();
    let row = rows.iter().find(|r| r["style"] == "VhTime").unwrap();
    assert_eq!((row["state"].as_str(), row["used"].as_bool()), (Some("missing"), Some(true)), "{row}");
    assert_eq!(row["lost"], json!(["\u{10FFFD}"]));
    // A font that is here draws its own text: nothing is reported lost for it.
    let found = rows.iter().filter(|r| r["state"] != "missing");
    assert!(found.into_iter().all(|r| r["lost"] == json!([])), "{report}");
}
