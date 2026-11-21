//! CALIBRATE scales objects so two picked points are a given length apart, the step an underlay
//! picture or an imported PDF needs before it is drawn over. UNDERLAY places a faded,
//! non-plotting picture behind the drawing and calibrates it.

use cadcraft_engine::cmd::file::base64_encode;
use cadcraft_engine::doc::{EntityKind, Handle, Image};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::remote::{REFUSAL, refusal};
use cadcraft_engine::{Session, UNDERLAY_LAYER};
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

/// A `w` × `h` PNG.
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut p = tiny_skia::Pixmap::new(w, h).unwrap();
    p.fill(tiny_skia::Color::from_rgba8(200, 100, 50, 255));
    p.encode_png().unwrap()
}

fn underlay(s: &mut Session, extra: Value) -> Value {
    let mut p = json!({ "data": base64_encode(&png(100, 50)), "at": [0, 0], "width": 100 });
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.execute("underlay", &p).unwrap()
}

fn images(s: &Session) -> Vec<(String, Image)> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| if let EntityKind::Image(i) = &e.kind { Some((e.common.layer.clone(), i.clone())) } else { None })
        .collect()
}

#[test]
fn underlay_is_faded_on_its_layer_and_behind() {
    let mut s = metric();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let r = underlay(&mut s, json!({}));
    let h = Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
    let d = s.doc().unwrap();
    let e = d.entity(h).unwrap();
    assert_eq!(e.common.layer, UNDERLAY_LAYER);
    assert_eq!(UNDERLAY_LAYER, "UNDERLAY");
    let EntityKind::Image(i) = &e.kind else { panic!("not an image") };
    assert_eq!(i.fade, 50);
    let layer = d.layer("UNDERLAY").unwrap();
    assert_eq!(layer.color, cadcraft_color::Color::Index(8));
    assert!(!layer.plot);
    let first = d.model.iter().next().unwrap();
    assert_eq!(first.handle, h, "the picture is first in the draw order");
    assert!(matches!(d.model.iter().nth(1).unwrap().kind, EntityKind::Line(_)));
}

#[test]
fn underlay_calibrates_with_two_points() {
    let mut s = metric();
    let r = underlay(&mut s, json!({ "p1": [0, 0], "p2": [10, 0], "distance": 1000 }));
    assert!((r["unitsPerPixel"].as_f64().unwrap() - 100.0).abs() < 1e-9, "{r}");
    assert!((r["width"].as_f64().unwrap() - 10000.0).abs() < 1e-6, "{r}");
    assert!((r["height"].as_f64().unwrap() - 5000.0).abs() < 1e-6, "{r}");
    assert_eq!(r["calibrated"], true);
}

#[test]
fn underlay_without_points_is_not_calibrated() {
    let mut s = metric();
    let r = underlay(&mut s, json!({}));
    assert_eq!(r["calibrated"], false);
    assert!((r["unitsPerPixel"].as_f64().unwrap() - 1.0).abs() < 1e-9, "{r}");
}

#[test]
fn an_existing_underlay_layer_is_kept() {
    let mut s = metric();
    s.execute("layer.new", &json!({ "name": "UNDERLAY", "color": 3 })).unwrap();
    underlay(&mut s, json!({}));
    assert_eq!(s.doc().unwrap().layer("UNDERLAY").unwrap().color, cadcraft_color::Color::Index(3));
}

#[test]
fn underlay_is_refused_from_pi_core() {
    assert_eq!(refusal("underlay", &json!({ "data": "x" })).as_deref(), Some(REFUSAL));
}

#[test]
fn the_done_record_is_taken_once() {
    let mut s = metric();
    underlay(&mut s, json!({}));
    let done = s.take_underlay_done().expect("a record");
    assert_eq!(done.name, "image.png");
    assert!(!done.calibrated);
    assert!(s.take_underlay_done().is_none());
}

#[test]
fn underlay_interactive_places_then_calibrates() {
    let mut s = metric();
    s.start_underlay_from_bytes("plan.png", png(100, 50)).unwrap();
    s.cmdline("0,0").unwrap();
    assert!(s.take_underlay_done().is_none(), "not handed out while the command runs");
    s.cmdline("0,0").unwrap();
    s.cmdline("10,0").unwrap();
    s.cmdline("1000").unwrap();
    assert!(s.running.is_none());
    let done = s.take_underlay_done().unwrap();
    assert!(done.calibrated);
    assert_eq!(done.name, "plan.png");
    assert!((done.units_per_pixel * 100.0 - done.width).abs() < 1e-6);
}

#[test]
fn underlay_interactive_escape_keeps_it_uncalibrated() {
    let mut s = metric();
    s.start_underlay_from_bytes("plan.png", png(100, 50)).unwrap();
    s.cmdline("0,0").unwrap();
    s.cancel();
    let on_layer: Vec<_> = images(&s).into_iter().filter(|(l, _)| l == "UNDERLAY").collect();
    assert_eq!(on_layer.len(), 1);
    assert!(!s.take_underlay_done().unwrap().calibrated);
}
