//! `markup_of`: a revision cloud the user drew and the note written by it.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::{Markup, markup_of};
use cadcraft_engine::doc::Handle;
use serde_json::{Value, json};

/// `revcloud` arcs of chord 200 with bulge 0.5 rise 200 × 0.5 / 2 off the boundary.
const ARC_HEIGHT: f64 = 50.0;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn handle(r: &Value) -> Handle {
    r["handle"].as_str().and_then(Handle::parse_hex).unwrap_or_else(|| panic!("no handle in {r}"))
}

fn cloud(s: &mut Session) -> Handle {
    handle(&s.execute("revcloud", &json!({"p1": [0, 0], "p2": [1000, 1000], "arcLength": 200})).unwrap())
}

fn text(s: &mut Session, at: [f64; 2], value: &str) {
    s.execute("text", &json!({"at": at, "text": value, "height": 100})).unwrap();
}

fn markup(s: &Session, h: Handle) -> Option<Markup> {
    markup_of(s.doc().unwrap(), h)
}

fn note(s: &Session, h: Handle) -> String {
    markup(s, h).expect("the cloud is a markup").note
}

#[test]
fn a_revcloud_is_a_markup() {
    let mut s = metric();
    let h = cloud(&mut s);
    let m = markup(&s, h).expect("a revision cloud is a markup");
    assert_eq!(m.handle, h);
    let (min, max) = m.bbox;
    for (got, want) in [(min.x, 0.0), (min.y, 0.0), (max.x, 1000.0), (max.y, 1000.0)] {
        assert!((got - want).abs() <= ARC_HEIGHT + 1e-6, "bbox {min:?} – {max:?}");
    }
}

#[test]
fn the_note_is_the_nearby_text() {
    let mut s = metric();
    let h = cloud(&mut s);
    text(&mut s, [1200.0, 500.0], "dời cửa sang phải 500");
    assert_eq!(note(&s, h), "dời cửa sang phải 500");
}

#[test]
fn two_texts_join_nearest_first() {
    let mut s = metric();
    let h = cloud(&mut s);
    text(&mut s, [1400.0, 500.0], "b");
    text(&mut s, [500.0, 500.0], "a");
    assert_eq!(note(&s, h), "a | b");
}

#[test]
fn a_far_text_is_not_the_note() {
    let mut s = metric();
    let h = cloud(&mut s);
    text(&mut s, [5000.0, 5000.0], "xa");
    assert_eq!(note(&s, h), "");
}

#[test]
fn a_plain_rectangle_is_not_a_markup() {
    let mut s = metric();
    let r = s.execute("pline", &json!({"vertices": [[0, 0], [1000, 0], [1000, 1000], [0, 1000]], "closed": true})).unwrap();
    assert!(markup(&s, handle(&r)).is_none());
}

#[test]
fn a_long_note_is_cut_to_300_chars() {
    let mut s = metric();
    let h = cloud(&mut s);
    let long: String = "dời cửa sang phải ".chars().cycle().take(400).collect();
    text(&mut s, [500.0, 500.0], &long);
    assert_eq!(note(&s, h).chars().count(), 300);
}
