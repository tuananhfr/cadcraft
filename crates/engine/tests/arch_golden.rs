//! Golden snapshots and pictures of `arch.apply` drawings (`tests/golden/`); run with
//! `UBOTCAD_GOLDEN=update` to rewrite them after a deliberate change.

mod common;

use cadcraft_engine::Session;
use common::golden::{assert_golden, assert_golden_png, compare_png, run_case, snapshot};
use serde_json::{Value, json};
use tiny_skia::{Color, Pixmap, Rect, Transform};

#[track_caller]
fn golden_case(name: &str) {
    let s = run_case(name);
    assert_golden(name, s.doc().unwrap());
    assert_golden_png(name, s.doc().unwrap(), 800);
}

#[test]
fn room_4x6_clear() {
    golden_case("room-4x6-clear");
}

#[test]
fn grid_6x4() {
    golden_case("grid-6x4");
}

#[test]
fn house_8x12() {
    golden_case("house-8x12");
}

#[test]
fn continuation_220_110() {
    golden_case("continuation-220-110");
}

#[test]
fn room_with_shaft() {
    golden_case("room-with-shaft");
}

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn line(s: &mut Session, to: [f64; 2]) -> Value {
    s.execute("line", &json!({"points": [[0.0, 0.0], to]})).unwrap()
}

/// A drawing whose only entity is a line to `to`, drawn after `erased` lines came and went.
fn line_after_erasing(erased: usize, to: [f64; 2]) -> Value {
    let mut s = metric();
    for _ in 0..erased {
        let r = line(&mut s, [10.0, 10.0]);
        s.execute("erase", &json!({"handles": r["handles"]})).unwrap();
    }
    line(&mut s, to);
    snapshot(s.doc().unwrap())
}

#[test]
fn snapshot_ignores_handles() {
    assert_eq!(line_after_erasing(1, [1000.0, 0.0]), line_after_erasing(4, [1000.0, 0.0]));
}

#[test]
fn snapshot_rounds_to_a_hundredth() {
    assert_eq!(line_after_erasing(0, [1000.004, 0.0]), line_after_erasing(0, [1000.0, 0.0]));
    assert_ne!(line_after_erasing(0, [1000.02, 0.0]), line_after_erasing(0, [1000.0, 0.0]));
}

fn white_png_with_block(side: f32) -> Vec<u8> {
    let mut p = Pixmap::new(800, 600).unwrap();
    p.fill(Color::WHITE);
    if side > 0.0 {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(Color::BLACK);
        p.fill_rect(Rect::from_xywh(100.0, 100.0, side, side).unwrap(), &paint, Transform::identity(), None);
    }
    p.encode_png().unwrap()
}

#[test]
fn png_compare_tolerates_nothing_bigger_than_its_threshold() {
    let plain = white_png_with_block(0.0);
    assert!(compare_png(&plain, &plain).is_ok());
    assert!(compare_png(&plain, &white_png_with_block(10.0)).is_ok(), "0.02% of the pixels may differ");
    let m = compare_png(&plain, &white_png_with_block(100.0)).expect_err("2% of the pixels may not differ");
    assert!(m.diff.is_some(), "{}", m.message);
}
