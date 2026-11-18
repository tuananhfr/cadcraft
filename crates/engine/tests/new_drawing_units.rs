//! NEW without parameters starts a metric drawing; imperial is asked for explicitly.

use cadcraft_engine::Session;
use serde_json::json;

#[test]
fn new_without_parameters_is_metric() {
    let mut s = Session::new();
    s.execute("new", &json!({})).unwrap();
    let h = &s.doc().unwrap().header;
    assert_eq!(h.i64("MEASUREMENT", 0), 1);
    assert_eq!(h.i64("INSUNITS", 0), 4);
    assert_eq!(h.str("DIMSTYLE", ""), "ISO-25");
}

#[test]
fn new_with_metric_false_is_imperial() {
    let mut s = Session::new();
    s.execute("new", &json!({"metric": false})).unwrap();
    let h = &s.doc().unwrap().header;
    assert_eq!(h.i64("MEASUREMENT", 1), 0);
    assert_eq!(h.i64("INSUNITS", 0), 1);
}
