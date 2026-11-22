//! The erase guard: during an AI turn, a pi-core request may not erase, replace or purge what was
//! in the drawing before the turn unless the user approved it, and it may not undo or redo.

use std::collections::BTreeSet;
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::Handle;
use cadcraft_engine::remote::{with_confirmed, with_remote_input};
use serde_json::{Value, json};

const GUARD: &str = "ERASE_GUARD: this would erase or replace 1 object(s) (layer \"0\": 1) that were in the drawing before your turn; \
                     nothing was changed. Only if the user asked for this, call the same tool again with confirm_erase: true; \
                     the user will be asked to approve.";

const UNDO_REFUSED: &str = "Undo is the user's: ask them to press Ctrl+Z or Discard in the panel.";

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn tab(s: &Session) -> u64 {
    s.state().unwrap().uid
}

fn handles(s: &Session) -> BTreeSet<Handle> {
    s.doc().unwrap().model.iter().map(|e| e.handle).collect()
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

/// The one model-space object `run` added.
fn added(s: &mut Session, run: impl FnOnce(&mut Session)) -> Handle {
    let before = handles(s);
    run(s);
    let new: Vec<Handle> = handles(s).difference(&before).copied().collect();
    assert_eq!(new.len(), 1, "{new:?}");
    new[0]
}

/// A line the user draws on the current layer, `0`.
fn users_line(s: &mut Session) -> Handle {
    added(s, |s| {
        s.execute("line", &json!({"points": [[0, 0], [100, 0]]})).unwrap();
    })
}

fn remote_circle(s: &mut Session, x: f64) -> Handle {
    added(s, |s| {
        with_remote_input(|| s.execute("circle", &json!({"center": [x, 0], "radius": 5}))).unwrap();
    })
}

fn erase(h: Handle) -> Value {
    json!({"handles": [h.hex()]})
}

#[test]
fn erasing_the_users_objects_is_refused_and_undone() {
    let mut s = metric();
    let line = users_line(&mut s);
    s.ai_group_touch("s").unwrap();
    let steps = undo_len(&s);
    let refused = with_remote_input(|| s.execute("erase", &erase(line))).unwrap_err();
    assert_eq!(refused.to_string(), GUARD);
    assert!(handles(&s).contains(&line), "the line is still there");
    assert_eq!(undo_len(&s), steps);
}

#[test]
fn the_ais_own_objects_erase_freely() {
    let mut s = metric();
    users_line(&mut s);
    s.ai_group_touch("s").unwrap();
    let circle = remote_circle(&mut s, 50.0);
    with_remote_input(|| s.execute("erase", &erase(circle))).unwrap();
    assert!(!handles(&s).contains(&circle));
}

#[test]
fn a_confirmed_erase_runs() {
    let mut s = metric();
    let line = users_line(&mut s);
    s.ai_group_touch("s").unwrap();
    with_confirmed(&["erase"], || with_remote_input(|| s.execute("erase", &erase(line)))).unwrap();
    assert!(!handles(&s).contains(&line), "the line is gone");
}

#[test]
fn purging_a_users_layer_is_refused() {
    let mut s = metric();
    s.execute("layer.new", &json!({"name": "OLD"})).unwrap();
    s.ai_group_touch("s").unwrap();
    let refused = with_remote_input(|| s.execute("purge", &json!({"type": "layers", "names": "OLD"}))).unwrap_err().to_string();
    assert!(refused.contains("remove 1 record(s) (layer \"OLD\")"), "{refused}");
    assert!(s.doc().unwrap().layer("OLD").is_some(), "the layer is still there");
}

#[test]
fn exploding_a_users_block_is_refused() {
    let mut s = metric();
    let line = users_line(&mut s);
    s.execute("block", &json!({"name": "B", "base": [0, 0], "handles": [line.hex()], "keep": "delete"})).unwrap();
    let insert = added(&mut s, |s| {
        s.execute("insert", &json!({"name": "B", "at": [500, 0]})).unwrap();
    });
    s.ai_group_touch("s").unwrap();
    let refused = with_remote_input(|| s.execute("explode", &json!({"handles": [insert.hex()]}))).unwrap_err().to_string();
    assert!(refused.starts_with("ERASE_GUARD:"), "{refused}");
    assert!(handles(&s).contains(&insert));
}

#[test]
fn the_user_erases_freely() {
    let mut s = metric();
    let line = users_line(&mut s);
    s.ai_group_touch("s").unwrap();
    s.execute("erase", &erase(line)).unwrap();
    assert!(!handles(&s).contains(&line));
}

#[test]
fn undo_from_pi_core_is_refused() {
    let mut s = metric();
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 0.0);
    for command in ["undo", "redo"] {
        let refused = with_remote_input(|| s.execute(command, &json!({}))).unwrap_err();
        assert_eq!(refused.to_string(), UNDO_REFUSED, "{command}");
    }
    assert_eq!(handles(&s).len(), 1, "nothing was undone");
}

#[test]
fn the_base_moves_on_at_the_next_turn() {
    let mut s = metric();
    let uid = tab(&s);
    s.ai_group_touch("s").unwrap();
    let circle = remote_circle(&mut s, 0.0);
    assert!(s.ai_group_end(uid, "s"));
    assert!(s.ai_base().is_none(), "no turn, no snapshot");
    s.ai_group_touch("s").unwrap();
    let refused = with_remote_input(|| s.execute("erase", &erase(circle))).unwrap_err().to_string();
    assert!(refused.starts_with("ERASE_GUARD:"), "{refused}");
}

#[test]
fn deleting_a_pre_turn_ai_wall_needs_confirmation() {
    let mut s = metric();
    let uid = tab(&s);
    let wall = json!({"ops": [{"op": "wall", "path": [[0, 0], [6000, 0]], "thickness": 200}]});
    s.ai_group_touch("s").unwrap();
    with_remote_input(|| s.execute("arch.apply", &wall)).unwrap();
    assert!(s.ai_group_end(uid, "s"));
    s.ai_group_touch("s").unwrap();
    let drawn = handles(&s);
    let delete = json!({"ops": [{"op": "delete", "kind": "wall", "id": "w1"}]});
    let refused = with_remote_input(|| s.execute("arch.apply", &delete)).unwrap_err().to_string();
    assert!(refused.starts_with("ERASE_GUARD:"), "{refused}");
    assert_eq!(handles(&s), drawn, "nothing was changed");
    with_confirmed(&["erase"], || with_remote_input(|| s.execute("arch.apply", &delete))).unwrap();
    assert!(handles(&s).is_disjoint(&drawn), "the wall is gone");
}

#[test]
fn the_snapshot_is_taken_once_per_turn() {
    let mut s = metric();
    let start = s.state().unwrap().doc.clone();
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 0.0);
    let first = s.ai_base().unwrap();
    s.ai_group_touch("s").unwrap();
    remote_circle(&mut s, 20.0);
    let second = s.ai_base().unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&first, &start), "the drawing before the turn's first edit");
}
