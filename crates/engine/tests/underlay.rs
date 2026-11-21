//! CALIBRATE scales objects so two picked points are a given length apart, the step an underlay
//! picture or an imported PDF needs before it is drawn over.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::empty();
    s.new_drawing(true);
    s
}

/// A metric session with the line `L` from (10,10) to (110,10).
fn with_line() -> (Session, Handle) {
    let mut s = metric();
    let r = s.execute("line", &json!({ "points": [[10, 10], [110, 10]] })).unwrap();
    let h = Handle::parse_hex(r["handles"][0].as_str().unwrap()).unwrap();
    (s, h)
}

fn ends(s: &Session, h: Handle) -> (Vec2, Vec2) {
    match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::Line(l) => (l.a.xy(), l.b.xy()),
        k => panic!("not a line: {k:?}"),
    }
}

fn calibrate(s: &mut Session, h: Handle, p2: [f64; 2], distance: f64) -> cadcraft_engine::Result<Value> {
    s.execute("calibrate", &json!({ "handles": [h.hex()], "p1": [10, 10], "p2": p2, "distance": distance }))
}

#[test]
fn calibrate_scales_about_the_first_point() {
    let (mut s, l) = with_line();
    let r = calibrate(&mut s, l, [60.0, 10.0], 500.0).unwrap();
    assert!((r["factor"].as_f64().unwrap() - 10.0).abs() < 1e-9, "{r}");
    assert_eq!(r["handles"], json!([l.hex()]));
    let (a, b) = ends(&s, l);
    assert!(a.near(Vec2::new(10.0, 10.0), 1e-6), "{a:?}");
    assert!(b.near(Vec2::new(1010.0, 10.0), 1e-6), "{b:?}");
}

#[test]
fn calibrate_refuses_coincident_points() {
    let (mut s, l) = with_line();
    let e = calibrate(&mut s, l, [10.0, 10.0], 500.0).unwrap_err().to_string();
    assert!(e.contains("`p1` and `p2` must differ"), "{e}");
    assert!(ends(&s, l).1.near(Vec2::new(110.0, 10.0), 1e-9));
}

#[test]
fn calibrate_refuses_a_non_positive_distance() {
    let (mut s, l) = with_line();
    let e = calibrate(&mut s, l, [60.0, 10.0], 0.0).unwrap_err().to_string();
    assert!(e.contains("`distance` must be positive"), "{e}");
}

#[test]
fn calibrate_is_one_undo_step() {
    let (mut s, l) = with_line();
    calibrate(&mut s, l, [60.0, 10.0], 500.0).unwrap();
    s.execute("u", &json!({})).unwrap();
    assert!(ends(&s, l).1.near(Vec2::new(110.0, 10.0), 1e-9));
}

#[test]
fn calibrate_interactive_uses_the_selection() {
    let (mut s, l) = with_line();
    s.set_selection(vec![l]);
    s.start("calibrate").unwrap();
    s.cmdline("10,10").unwrap();
    s.cmdline("60,10").unwrap();
    s.cmdline("500").unwrap();
    assert!(s.running.is_none());
    assert!(ends(&s, l).1.near(Vec2::new(1010.0, 10.0), 1e-6), "{:?}", ends(&s, l));
}
