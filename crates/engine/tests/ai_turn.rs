//! The record of one AI turn on a tab and its discard: exactly the turn's edits go, the user's own
//! edits made in between stay.

mod common;

use std::sync::Arc;

use cadcraft_engine::ai_turn::{TurnLedger, model_diff, outside_model, with_turn};
use cadcraft_engine::doc::{Common, Drawing, EntityKind, Handle, Line, Space};
use cadcraft_engine::geom::{Vec2, Vec3};
use cadcraft_engine::remote::{REFUSAL, refusal, with_remote_input};
use cadcraft_engine::{EngineError, Input, Session};
use common::arch::apply;
use serde_json::json;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn tab(s: &Session) -> u64 {
    s.state().unwrap().uid
}

fn doc(s: &Session) -> Arc<Drawing> {
    s.state().unwrap().doc.clone()
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

fn add_line(d: &mut Drawing, x: f64) -> Handle {
    d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x, 10.0, 0.0) })).unwrap()
}

fn move_line(d: &mut Drawing, h: Handle, dx: f64) {
    d.modify_entity(h, |e| {
        if let EntityKind::Line(l) = &mut e.kind {
            l.a.x += dx;
            l.b.x += dx;
        }
    })
    .unwrap();
}

fn count(s: &Session, kind: &str) -> usize {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| match kind {
            "circle" => matches!(e.kind, EntityKind::Circle(_)),
            _ => matches!(e.kind, EntityKind::Line(_)),
        })
        .count()
}

/// A ledger opened on the tab as it is now, as the runner opens one before the turn's first edit.
fn ledger(s: &Session) -> TurnLedger {
    TurnLedger::new(doc(s), undo_len(s))
}

/// One edit of the AI turn, run as a pi-core request and recorded in `ledger`.
fn ai_edit(s: &mut Session, ledger: &mut TurnLedger, command: &str, params: serde_json::Value) {
    s.ai_group_touch("s").unwrap();
    let before = doc(s);
    with_remote_input(|| s.execute(command, &params)).unwrap();
    ledger.record(&before, &doc(s));
}

fn ai_circle(s: &mut Session, ledger: &mut TurnLedger, x: f64) {
    ai_edit(s, ledger, "circle", json!({"center": [x, 0], "radius": 5}));
}

fn users_line(s: &mut Session, from: [f64; 2], to: [f64; 2]) -> Handle {
    s.start("line").unwrap();
    s.input(Input::Point(Vec2::new(from[0], from[1]))).unwrap();
    s.input(Input::Point(Vec2::new(to[0], to[1]))).unwrap();
    s.input(Input::Enter).unwrap();
    s.doc().unwrap().model.last().unwrap().handle
}

fn line_start(s: &Session, h: Handle) -> Vec2 {
    match &s.doc().unwrap().model.get(h).unwrap().kind {
        EntityKind::Line(l) => l.a.xy(),
        other => panic!("not a line: {other:?}"),
    }
}

fn disabled_text(r: Result<impl std::fmt::Debug, EngineError>) -> String {
    match r {
        Err(EngineError::Disabled(_, message)) => message,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn model_diff_sees_added_changed_erased() {
    let mut d = Drawing::new_metric();
    let a = add_line(&mut d, 0.0);
    let b = add_line(&mut d, 10.0);
    let before = d.clone();
    move_line(&mut d, a, 5.0);
    d.remove_entity(b).unwrap();
    let c = add_line(&mut d, 20.0);
    let diff = model_diff(&before, &d);
    assert_eq!(diff.added, vec![c]);
    assert_eq!(diff.changed, vec![a]);
    assert_eq!(diff.erased, vec![b]);
}

#[test]
fn outside_model_is_false_for_a_plain_arch_apply() {
    let mut s = metric();
    let before = doc(&s);
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [4000, 0], [4000, 6000], [0, 6000]], "closed": true, "thickness": 200, "justify": "inside"},
            {"op": "room", "name": "P1", "pick": [2000, 3000]}
        ]),
    );
    let after = doc(&s);
    assert!(!model_diff(&before, &after).added.is_empty());
    assert!(!outside_model(&before, &after), "new layers and styles are records the turn added");
}

#[test]
fn discard_puts_back_the_annotation_scale_the_turn_drew_at() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_edit(&mut s, &mut turn, "arch.apply", json!({"scale": "1:50", "ops": [{"op": "text", "at": [0, 0], "text": "A"}]}));
    assert_eq!(s.doc().unwrap().header.str("CANNOSCALE", "1:1"), "1:50");
    users_line(&mut s, [100.0, 100.0], [200.0, 100.0]);
    ai_circle(&mut s, &mut turn, 20.0);
    assert!(s.ai_group_end(uid, "s"));
    let report = s.ai_turn_discard(uid, &turn).unwrap();
    assert!(!report.exact && !report.partial, "{report:?}");
    assert_eq!(s.doc().unwrap().header.str("CANNOSCALE", "1:1"), "1:1");
    assert_eq!(count(&s, "circle"), 0);
    assert_eq!(count(&s, "line"), 1);
}

#[test]
fn a_standard_scale_is_not_outside_model() {
    let mut s = metric();
    let mut turn = ledger(&s);
    ai_edit(&mut s, &mut turn, "standard.apply", json!({"id": "t", "scale": "1:200"}));
    assert_eq!(s.doc().unwrap().header.str("CANNOSCALE", "1:1"), "1:200");
    assert!(!turn.outside_model(), "a scale the turn added and made current is the turn's record");
}

#[test]
fn outside_model_is_true_when_a_layout_changes() {
    let before = Drawing::new_metric();
    let mut after = before.clone();
    after.layouts[0].name = "Sheet A".into();
    assert!(outside_model(&before, &after));
}

#[test]
fn ledger_add_then_erase_is_nothing() {
    let b0 = Arc::new(Drawing::new_metric());
    let mut d = (*b0).clone();
    let c = add_line(&mut d, 0.0);
    let b1 = Arc::new(d.clone());
    d.remove_entity(c).unwrap();
    let b2 = Arc::new(d);
    let mut ledger = TurnLedger::new(b0.clone(), 0);
    ledger.record(&b0, &b1);
    ledger.record(&b1, &b2);
    let summary = ledger.summary();
    assert!(summary.added.is_empty() && summary.changed.is_empty() && summary.erased.is_empty(), "{summary:?}");
    assert!(ledger.is_empty());
}

#[test]
fn ledger_keeps_the_first_before_of_a_changed_object() {
    let mut d = Drawing::new_metric();
    let a = add_line(&mut d, 0.0);
    let b0 = Arc::new(d.clone());
    let original = b0.model.get(a).unwrap().clone();
    move_line(&mut d, a, 5.0);
    let b1 = Arc::new(d.clone());
    move_line(&mut d, a, 5.0);
    let b2 = Arc::new(d);
    let mut ledger = TurnLedger::new(b0.clone(), 0);
    ledger.record(&b0, &b1);
    ledger.record(&b1, &b2);
    assert_eq!(ledger.before()[&a], original);
    assert_eq!(ledger.summary().changed, vec![a]);
    assert!(!ledger.interleaved());
}

#[test]
fn ledger_marks_interleaving() {
    let mut d = Drawing::new_metric();
    let b0 = Arc::new(d.clone());
    add_line(&mut d, 0.0);
    let b1 = Arc::new(d.clone());
    add_line(&mut d, 10.0);
    let b2 = Arc::new(d.clone());
    add_line(&mut d, 20.0);
    let b3 = Arc::new(d);
    let mut ledger = TurnLedger::new(b0.clone(), 0);
    ledger.record(&b0, &b1);
    assert!(!ledger.interleaved());
    ledger.record(&b2, &b3);
    assert!(ledger.interleaved(), "someone changed the tab between the two AI edits");
}

#[test]
fn discard_on_a_contiguous_turn_is_exact() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    ai_circle(&mut s, &mut turn, 20.0);
    assert!(s.ai_group_end(uid, "s"));
    let report = s.ai_turn_discard(uid, &turn).unwrap();
    assert!(report.exact && !report.partial, "{report:?}");
    assert_eq!(report.objects, 2);
    assert_eq!(count(&s, "circle"), 0);
    s.redo().unwrap();
    assert_eq!(count(&s, "circle"), 2, "redo brings the whole turn back");
}

#[test]
fn discard_keeps_the_users_line_drawn_mid_turn() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    users_line(&mut s, [100.0, 100.0], [200.0, 100.0]);
    ai_circle(&mut s, &mut turn, 20.0);
    assert!(s.ai_group_end(uid, "s"));
    let report = s.ai_turn_discard(uid, &turn).unwrap();
    assert!(!report.exact, "{report:?}");
    assert_eq!(report.objects, 2);
    assert_eq!(count(&s, "circle"), 0);
    assert_eq!(count(&s, "line"), 1);
    s.undo().unwrap();
    assert_eq!(count(&s, "circle"), 2, "one undo takes the discard back");
    assert_eq!(count(&s, "line"), 1);
}

#[test]
fn discard_puts_back_a_wall_the_turn_moved() {
    let mut s = metric();
    let uid = tab(&s);
    let l = users_line(&mut s, [0.0, 0.0], [100.0, 0.0]);
    let mut turn = ledger(&s);
    ai_edit(&mut s, &mut turn, "move", json!({"handles": [l.hex()], "delta": [50, 50]}));
    assert_eq!(line_start(&s, l), Vec2::new(50.0, 50.0));
    let m = users_line(&mut s, [0.0, 200.0], [100.0, 200.0]);
    assert!(!s.ai_group_end(uid, "s"), "the user's LINE closed the AI group");
    let report = s.ai_turn_discard(uid, &turn).unwrap();
    assert!(!report.exact);
    assert_eq!(line_start(&s, l), Vec2::new(0.0, 0.0), "the line is back where it was, under its handle");
    assert!(s.doc().unwrap().model.contains(m), "the user's own line stays");
}

#[test]
fn discard_while_a_command_runs_is_refused() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    s.start("line").unwrap();
    assert_eq!(disabled_text(s.ai_turn_discard(uid, &turn)), "Finish the running command, then discard.");
    assert_eq!(count(&s, "circle"), 1);
}

#[test]
fn discard_while_another_ai_turn_draws_is_refused() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    s.ai_group_touch("other").unwrap();
    assert_eq!(disabled_text(s.ai_turn_discard(uid, &turn)), "Another AI turn is drawing in this drawing.");
    assert_eq!(count(&s, "circle"), 1);
}

#[test]
fn discard_in_the_block_editor_is_refused() {
    let mut s = metric();
    let uid = tab(&s);
    let l = users_line(&mut s, [0.0, 0.0], [100.0, 0.0]);
    s.execute("block", &json!({"name": "B", "base": [0, 0], "handles": [l.hex()]})).unwrap();
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    s.execute("bedit", &json!({"name": "B"})).unwrap();
    let before = doc(&s);
    let undo_before = undo_len(&s);
    assert_eq!(disabled_text(s.ai_turn_discard(uid, &turn)), "Not available in the Block Editor (editing \"B\"); close it first (BCLOSE).");
    assert!(Arc::ptr_eq(&doc(&s), &before), "the drawing is unchanged");
    assert_eq!(undo_len(&s), undo_before);
    let host = s.state().unwrap().drawing().clone();
    assert_eq!(host.model.iter().filter(|e| matches!(e.kind, EntityKind::Circle(_))).count(), 1);
}

#[test]
fn ai_discard_is_refused_to_remote_callers() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    assert_eq!(refusal("ai.discard", &json!({})).as_deref(), Some(REFUSAL));
    let r = with_turn(&turn, || with_remote_input(|| s.execute("ai.discard", &json!({}))));
    assert!(matches!(&r, Err(EngineError::Other(m)) if m == REFUSAL), "{r:?}");
    assert_eq!(count(&s, "circle"), 1);
}

#[test]
fn ai_discard_discards_the_turn_it_is_given() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    assert!(s.execute("ai.discard", &json!({})).is_err(), "no turn is given");
    let r = with_turn(&turn, || s.execute("ai.discard", &json!({}))).unwrap();
    assert_eq!(r, json!({"exact": true, "objects": 1, "partial": false}));
    assert_eq!(count(&s, "circle"), 0);
}

#[test]
fn conflicts_lists_objects_the_user_changed() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    let c = s.doc().unwrap().model.last().unwrap().handle;
    assert!(turn.conflicts(s.doc().unwrap()).is_empty());
    s.execute("move", &json!({"handles": [c.hex()], "delta": [10, 0]})).unwrap();
    assert_eq!(turn.conflicts(s.doc().unwrap()), vec![c]);
}

// ---------------- AI Draft v2: partial apply ----------------

fn circles(s: &Session) -> Vec<Handle> {
    s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Circle(_))).map(|e| e.handle).collect()
}

#[test]
fn a_partial_apply_keeps_the_chosen_objects_and_takes_the_rest_back_in_one_step() {
    use std::collections::BTreeSet;
    let mut s = metric();
    let uid = tab(&s);
    let l = users_line(&mut s, [0.0, 0.0], [100.0, 0.0]);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    ai_circle(&mut s, &mut turn, 20.0);
    let [a, b] = circles(&s)[..] else { panic!("two circles") };
    ai_edit(&mut s, &mut turn, "move", json!({"handles": [l.hex()], "delta": [50, 50]}));
    ai_edit(&mut s, &mut turn, "group", json!({"name": "PAIR", "handles": [a.hex(), b.hex()]}));
    assert!(s.ai_group_end(uid, "s"));
    let mine = users_line(&mut s, [0.0, 300.0], [10.0, 300.0]);
    let steps = undo_len(&s);
    let report = s.ai_turn_apply_part(uid, &turn, &BTreeSet::from([a])).unwrap();
    assert_eq!(report.reverted, vec![l, b].into_iter().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>());
    assert_eq!(circles(&s), vec![a], "the kept circle stays, the other goes");
    assert_eq!(line_start(&s, l), Vec2::new(0.0, 0.0), "the move left out is taken back");
    assert!(s.doc().unwrap().model.contains(mine), "the person's own line stays");
    let group = s.doc().unwrap().groups.iter().find(|g| g.name == "PAIR").cloned().unwrap();
    assert_eq!(group.members, vec![a], "the group follows its members");
    assert_eq!(undo_len(&s), steps + 1, "one undo step");
    s.undo().unwrap();
    assert_eq!(circles(&s).len(), 2, "one undo brings the whole draft back");
    assert_eq!(line_start(&s, l), Vec2::new(50.0, 50.0));
    let all: BTreeSet<Handle> = turn.summary().added.into_iter().chain(turn.summary().changed).collect();
    assert_eq!(s.ai_turn_apply_part(uid, &turn, &all).unwrap().reverted, Vec::<Handle>::new(), "keeping all changes nothing");
    assert_eq!(undo_len(&s), steps);
}

#[test]
fn a_partial_apply_while_a_command_runs_is_refused() {
    let mut s = metric();
    let uid = tab(&s);
    let mut turn = ledger(&s);
    ai_circle(&mut s, &mut turn, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    s.start("line").unwrap();
    assert_eq!(disabled_text(s.ai_turn_apply_part(uid, &turn, &Default::default())), "Finish the running command, then discard.");
    assert_eq!(count(&s, "circle"), 1);
}
