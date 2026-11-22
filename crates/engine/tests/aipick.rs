//! AIPICK: the points and regions the user picks for the AI assistant are kept in the session for
//! the panel; the drawing and its undo stack never change.

use cadcraft_engine::geom::Vec2;
use cadcraft_engine::remote::{REFUSAL, with_remote_input};
use cadcraft_engine::{AiPick, Input, Session};
use serde_json::json;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

fn remote_circle(s: &mut Session, x: f64) {
    with_remote_input(|| s.execute("circle", &json!({"center": [x, 0], "radius": 5}))).unwrap();
}

#[test]
fn json_points_are_stored() {
    let mut s = metric();
    s.execute("aipick", &json!({"mode": "point", "points": [[1, 2], [3.5, -4]]})).unwrap();
    assert_eq!(s.ai_picks(), [AiPick::Point(Vec2::new(1.0, 2.0)), AiPick::Point(Vec2::new(3.5, -4.0))]);
    assert_eq!(s.take_ai_picks().len(), 2);
    assert!(s.ai_picks().is_empty(), "taking empties the session's picks");
}

#[test]
fn json_regions_are_stored() {
    let mut s = metric();
    s.execute("aipick", &json!({"mode": "region", "windows": [[[0, 0], [10, 5]], [[20, 20], [15, 30]]]})).unwrap();
    assert_eq!(
        s.ai_picks(),
        [AiPick::Region(Vec2::new(0.0, 0.0), Vec2::new(10.0, 5.0)), AiPick::Region(Vec2::new(20.0, 20.0), Vec2::new(15.0, 30.0))]
    );
    for bad in [json!({"mode": "region", "windows": [[[0, 0]]]}), json!({"mode": "line", "points": [[0, 0]]}), json!({"mode": "point"})] {
        assert!(s.execute("aipick", &bad).is_err(), "{bad}");
    }
}

#[test]
fn interactive_picks_append_as_they_are_made() {
    let mut s = metric();
    s.start("aipick").unwrap();
    s.input(Input::Keyword("Point".into())).unwrap();
    assert_eq!(s.current_prompt().unwrap().display(), "Chọn điểm cho AI <Enter để xong>:");
    s.input(Input::Point(Vec2::new(5.0, 6.0))).unwrap();
    assert_eq!(s.ai_picks(), [AiPick::Point(Vec2::new(5.0, 6.0))], "each pick is there before the command ends");
    s.input(Input::Enter).unwrap();
    assert!(s.running.is_none());

    s.start("aipick").unwrap();
    s.input(Input::Keyword("Region".into())).unwrap();
    assert_eq!(s.current_prompt().unwrap().display(), "Chọn vùng cho AI <Enter để xong>:");
    s.input(Input::Point(Vec2::new(0.0, 0.0))).unwrap();
    s.input(Input::Point(Vec2::new(10.0, 10.0))).unwrap();
    s.input(Input::Cancel).unwrap();
    assert_eq!(s.ai_picks(), [AiPick::Point(Vec2::new(5.0, 6.0)), AiPick::Region(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0))]);
}

#[test]
fn aipick_is_not_undoable() {
    let mut s = metric();
    s.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    let before = undo_len(&s);
    let revision = s.state().unwrap().revision;
    s.execute("aipick", &json!({"mode": "point", "points": [[1, 1]]})).unwrap();
    s.start("aipick").unwrap();
    s.input(Input::Keyword("Point".into())).unwrap();
    s.input(Input::Point(Vec2::new(2.0, 2.0))).unwrap();
    s.input(Input::Enter).unwrap();
    assert_eq!(undo_len(&s), before);
    assert_eq!(s.state().unwrap().revision, revision, "the drawing is untouched");
}

#[test]
fn aipick_in_a_layout_is_refused() {
    let mut s = metric();
    s.execute("layout.set", &json!({"name": "Layout1"})).unwrap();
    let e = s.execute("aipick", &json!({"mode": "point", "points": [[1, 1]]})).unwrap_err().to_string();
    assert_eq!(e, "Chuyển sang Model để chỉ cho AI");
    let e = s.start("aipick").unwrap_err().to_string();
    assert_eq!(e, "Chuyển sang Model để chỉ cho AI");
    assert!(s.ai_picks().is_empty());
}

#[test]
fn aipick_is_refused_to_remote_callers() {
    let mut s = metric();
    let e = with_remote_input(|| s.execute("aipick", &json!({"mode": "point", "points": [[1, 1]]}))).unwrap_err().to_string();
    assert_eq!(e, REFUSAL);
    assert!(with_remote_input(|| s.start("aipick")).is_err());
    assert!(s.ai_picks().is_empty());
}

#[test]
fn aipick_keeps_the_ai_group() {
    let mut s = metric();
    let uid = s.state().unwrap().uid;
    let before = undo_len(&s);
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 0.0);
    s.start("aipick").unwrap();
    s.input(Input::Keyword("Point".into())).unwrap();
    s.input(Input::Point(Vec2::new(50.0, 50.0))).unwrap();
    s.input(Input::Enter).unwrap();
    assert_eq!(s.state().unwrap().ai_group.as_deref(), Some("s"), "pointing is not the user's work on the drawing");
    remote_circle(&mut s, 20.0);
    assert!(s.ai_group_end(uid, "s"));
    assert_eq!(undo_len(&s), before + 1, "both AI circles are one undo step");
    s.undo().unwrap();
    assert_eq!(s.doc().unwrap().model.iter().count(), 0);
}
