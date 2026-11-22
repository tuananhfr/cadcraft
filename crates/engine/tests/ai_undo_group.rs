//! The undo group of one pi-core agent turn: one undo takes back the whole turn, and a command the
//! user starts on the tab closes the group first, so the user's own steps stay their own.

use std::collections::BTreeSet;

use cadcraft_engine::doc::Handle;
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::remote::with_remote_input;
use cadcraft_engine::{Input, Session};
use serde_json::json;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn tab(s: &Session) -> u64 {
    s.state().unwrap().uid
}

/// A circle drawn by a pi-core request.
fn remote_circle(s: &mut Session, x: f64) {
    with_remote_input(|| s.execute("circle", &json!({"center": [x, 0], "radius": 5}))).unwrap();
}

fn handles(s: &Session) -> BTreeSet<Handle> {
    s.doc().unwrap().model.iter().map(|e| e.handle).collect()
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

fn group(s: &Session) -> Option<String> {
    s.state().unwrap().ai_group.clone()
}

#[test]
fn turn_group_undoes_as_one_step() {
    let mut s = metric();
    let uid = tab(&s);
    s.ai_group_touch("s").unwrap();
    for x in [0.0, 20.0, 40.0] {
        remote_circle(&mut s, x);
    }
    assert!(s.ai_group_end(uid, "s"));
    assert_eq!(group(&s), None);
    assert_eq!(handles(&s).len(), 3);
    assert_eq!(undo_len(&s), 1);
    s.undo().unwrap();
    assert!(handles(&s).is_empty(), "one undo removes the whole turn");
}

#[test]
fn user_command_closes_the_ai_group_first() {
    let mut s = metric();
    let uid = tab(&s);
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 0.0);
    remote_circle(&mut s, 20.0);
    let agents_first = handles(&s);
    s.start("line").unwrap();
    assert_eq!(group(&s), None, "the user's LINE closes the agent's group before it starts");
    s.input(Input::Point(Vec2::new(100.0, 100.0))).unwrap();
    s.input(Input::Point(Vec2::new(200.0, 100.0))).unwrap();
    s.input(Input::Enter).unwrap();
    assert!(s.running.is_none());
    let with_users_line = handles(&s);
    assert_eq!(with_users_line.len(), 3);
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 40.0);
    assert!(s.ai_group_end(uid, "s"));
    assert_eq!(undo_len(&s), 3);
    s.undo().unwrap();
    assert_eq!(handles(&s), with_users_line, "undo #1 removes the agent's last circle only");
    s.undo().unwrap();
    assert_eq!(handles(&s), agents_first, "undo #2 removes the user's line and nothing of the agent's");
    s.undo().unwrap();
    assert!(handles(&s).is_empty(), "undo #3 removes the agent's first two circles");
}

#[test]
fn remote_execute_does_not_close_the_group() {
    let mut s = metric();
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 0.0);
    with_remote_input(|| s.start("circle")).unwrap();
    with_remote_input(|| s.input(Input::Point(Vec2::new(50.0, 0.0)))).unwrap();
    with_remote_input(|| s.input(Input::Text("5".into()))).unwrap();
    assert_eq!(handles(&s).len(), 2);
    assert_eq!(group(&s).as_deref(), Some("s"));
    assert!(s.state().unwrap().undo_ctl.group.is_some());
    // Touching again in the same turn keeps the one group.
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 100.0);
    assert!(s.ai_group_end(tab(&s), "s"));
    assert_eq!(undo_len(&s), 1);
}

#[test]
fn a_users_edit_closes_the_group_but_a_query_does_not() {
    let mut s = metric();
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 0.0);
    // The interface reads the drawing on its own after edits; that is not the user's command.
    s.execute("drawing.inspect", &json!({})).unwrap();
    assert_eq!(group(&s).as_deref(), Some("s"));
    s.execute("circle", &json!({"center": [50, 50], "radius": 5})).unwrap();
    assert_eq!(group(&s), None);
    assert_eq!(undo_len(&s), 2, "the agent's step and the user's are apart");
}

#[test]
fn another_session_ends_the_first_group() {
    let mut s = metric();
    let uid = tab(&s);
    s.ai_group_touch("a").unwrap();
    remote_circle(&mut s, 0.0);
    remote_circle(&mut s, 20.0);
    s.ai_group_touch("b").unwrap();
    assert_eq!(group(&s).as_deref(), Some("b"));
    remote_circle(&mut s, 40.0);
    remote_circle(&mut s, 60.0);
    assert!(!s.ai_group_end(uid, "a"), "a's group was ended when b took the tab");
    assert!(s.ai_group_end(uid, "b"));
    assert_eq!(undo_len(&s), 2);
}

#[test]
fn ai_group_end_for_a_closed_or_foreign_group_is_false() {
    let mut s = metric();
    let uid = tab(&s);
    assert!(!s.ai_group_end(uid, "a"), "no group is open");
    s.ai_group_touch("a").unwrap();
    assert!(!s.ai_group_end(uid, "b"), "another session's group");
    assert!(!s.ai_group_end(uid + 1000, "a"), "no such tab");
    assert_eq!(group(&s).as_deref(), Some("a"));
    assert!(s.ai_group_end(uid, "a"));
    assert!(!s.ai_group_end(uid, "a"), "already closed");
    assert!(Session::empty().ai_group_touch("a").is_err(), "no drawing is open");
}

/// An AI circle, the user's `command` started and cancelled, then a second AI circle, all in turn
/// `s1`. Returns the session and the undo length before the turn.
fn turn_around_a_users_command(command: &str) -> (Session, usize) {
    let mut s = metric();
    let uid = tab(&s);
    let before = undo_len(&s);
    s.ai_group_touch("s1").unwrap();
    remote_circle(&mut s, 0.0);
    s.start(command).unwrap();
    s.cancel();
    s.ai_group_touch("s1").unwrap();
    remote_circle(&mut s, 20.0);
    assert!(s.ai_group_end(uid, "s1"));
    (s, before)
}

#[test]
fn a_users_zoom_mid_turn_keeps_the_group() {
    let (mut s, before) = turn_around_a_users_command("zoom");
    assert_eq!(handles(&s).len(), 2);
    assert_eq!(undo_len(&s), before + 1, "ZOOM does not split the turn");
    s.undo().unwrap();
    assert!(handles(&s).is_empty(), "one undo removes the whole turn");
}

#[test]
fn a_users_dist_mid_turn_keeps_the_group() {
    let (mut s, before) = turn_around_a_users_command("dist");
    assert_eq!(handles(&s).len(), 2);
    assert_eq!(undo_len(&s), before + 1, "DIST does not split the turn");
    s.undo().unwrap();
    assert!(handles(&s).is_empty(), "one undo removes the whole turn");
}

#[test]
fn a_users_line_mid_turn_still_splits_the_group() {
    let mut s = metric();
    let uid = tab(&s);
    let before = undo_len(&s);
    s.ai_group_touch("s1").unwrap();
    remote_circle(&mut s, 0.0);
    s.start("line").unwrap();
    s.input(Input::Point(Vec2::new(100.0, 100.0))).unwrap();
    s.input(Input::Point(Vec2::new(200.0, 100.0))).unwrap();
    s.input(Input::Enter).unwrap();
    let with_users_line = handles(&s);
    assert_eq!(with_users_line.len(), 2);
    s.ai_group_touch("s1").unwrap();
    remote_circle(&mut s, 20.0);
    assert!(s.ai_group_end(uid, "s1"));
    assert_eq!(undo_len(&s), before + 3, "AI, user, AI");
    s.undo().unwrap();
    assert_eq!(handles(&s), with_users_line, "one undo removes only the second AI circle");
}

#[test]
fn a_users_undo_mid_turn_closes_the_group() {
    let mut s = metric();
    let uid = tab(&s);
    let before = undo_len(&s);
    s.ai_group_touch("s1").unwrap();
    remote_circle(&mut s, 0.0);
    s.start("u").unwrap();
    assert_eq!(group(&s), None, "U closes the AI group before it undoes");
    assert!(handles(&s).is_empty(), "U took back the first group, the first circle");
    assert_eq!(undo_len(&s), before);
    s.ai_group_touch("s1").unwrap();
    remote_circle(&mut s, 20.0);
    assert_eq!(handles(&s).len(), 1);
    assert!(s.ai_group_end(uid, "s1"));
    assert_eq!(undo_len(&s), before + 1, "the second circle is a group of its own");
    s.undo().unwrap();
    assert!(handles(&s).is_empty());
    assert_eq!(undo_len(&s), before);
}
