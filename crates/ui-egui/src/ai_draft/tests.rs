use cadcraft_engine::Session;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::{AiDraft, Services};

fn app() -> CadApp {
    let mut app = CadApp::new(Session::empty(), Services::default());
    app.session.new_drawing(true);
    app
}

fn active_uid(app: &CadApp) -> u64 {
    app.session.state().unwrap().uid
}

/// The AI draws a circle in the active tab as turn `run` of chat `root`; the turn ended and waits.
fn ai_circle(app: &mut CadApp, root: &str, run: &str, x: f64) {
    let uid = active_uid(app);
    let base_revision = app.drawing_revision(uid).unwrap();
    let before = app.session.state().unwrap().doc.clone();
    app.session.execute("circle", &json!({"center": [x, 0.0], "radius": 5.0})).unwrap();
    let after = app.session.state().unwrap().doc.clone();
    let turn = app.ai_turn_mut(uid, root);
    turn.ledger.record(&before, &after);
    turn.from_turn = true;
    turn.status = AiTurnStatus::Completed;
    turn.draft = Some(AiDraft { turn: run.into(), base_revision, proposed: None });
}

fn entities(app: &CadApp) -> usize {
    app.session.state().unwrap().doc.entity_count()
}

#[test]
fn apply_keeps_the_ai_objects_and_queues_the_decision() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    let uid = active_uid(&app);
    let expected = app.ai_draft_report(0).unwrap();
    assert_eq!((expected.added.len(), expected.model.clone()), (1, uid.to_string()));
    let result = app.run(APPLY, json!({})).unwrap();
    assert_eq!(result["decision"], "apply");
    assert_eq!(result["previewHash"], json!(expected.preview_hash()));
    assert!(app.ai_turns.is_empty());
    assert_eq!(entities(&app), 1, "the AI's circle stays");
    assert_eq!(app.session.state().unwrap().undo.len(), 1, "an ordinary undo step");
    let decided = app.ai_draft_out.pop().unwrap();
    assert_eq!((decided.decision, decided.by), (Decision::Apply, By::App));
    assert_eq!(decided.report, expected);
    assert_eq!(decided.revision.to_string(), expected.revision, "applying leaves the drawing as it is");
    assert!(app.ai_discards.is_empty(), "a draft is never told as `discarded`");
}

#[test]
fn reject_takes_the_ai_objects_back_and_keeps_the_persons_edits() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.session.execute("line", &json!({"points": [[0.0, 50.0], [100.0, 50.0]]})).unwrap();
    assert_eq!(entities(&app), 2);
    let before = app.drawing_revision(active_uid(&app)).unwrap();
    app.run(REJECT, json!({"tab": active_uid(&app).to_string()})).unwrap();
    assert_eq!(entities(&app), 1, "only the person's line is left");
    assert!(app.session.state().unwrap().doc.model.iter().all(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Line(_))));
    let decided = app.ai_draft_out.pop().unwrap();
    assert_eq!(decided.decision, Decision::Reject);
    assert_eq!(decided.report.revision, before.to_string(), "the hash is of the draft the person saw");
    assert!(decided.revision > before, "the reject changed the drawing");
    assert!(app.ai_discards.is_empty());
}

#[test]
fn no_draft_is_an_error_and_pi_core_cannot_decide() {
    let mut app = app();
    assert!(app.run(APPLY, json!({})).is_err());
    ai_circle(&mut app, "chat", "run-1", 0.0);
    let refused = cadcraft_engine::remote::with_remote_input(|| app.run(APPLY, json!({})));
    assert!(refused.is_err(), "the agent never decides a draft");
    assert_eq!(app.ai_turns.len(), 1);
}

#[test]
fn a_newer_turn_of_the_chat_keeps_the_pending_draft() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    let uid = active_uid(&app);
    app.ai_turn_mut(uid, "chat");
    assert_eq!(app.ai_turns.len(), 2, "making the next turn does not keep the draft for the person");
    assert!(app.ai_turns[0].draft_pending());
}

#[test]
fn the_bar_applies() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    let mut h = Harness::builder().with_size(vec2(900.0, 120.0)).build_ui_state(|ui, app: &mut CadApp| bar_body(ui, app), app);
    h.run_steps(2);
    h.get_by_label("Bản nháp AI · 1 thay đổi");
    h.get_by_label("Áp dụng").click();
    h.run_steps(2);
    assert!(h.state().ai_turns.is_empty());
    assert_eq!(h.state().ai_draft_out.len(), 1);
    assert_eq!(h.state().ai_draft_out[0].decision, Decision::Apply);
    assert!(h.query_by_label("Áp dụng").is_none(), "the bar goes with the draft");
}

#[test]
fn the_bar_waits_for_the_turn_to_end() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.ai_turns[0].status = AiTurnStatus::Open;
    let mut h = Harness::builder().with_size(vec2(900.0, 120.0)).build_ui_state(|ui, app: &mut CadApp| bar_body(ui, app), app);
    h.run_steps(2);
    assert!(h.query_by_label("Áp dụng").is_none());
}

#[test]
fn saving_asks_first_then_saves() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    let waiting = app.run("qsave", Value::Null).unwrap();
    assert_eq!(waiting["cancelled"], true);
    assert_eq!(app.ai_draft_ask, Some(Ask { uid: active_uid(&app), then: Then::Save("qsave".into()) }));
    assert_eq!(app.ai_turns.len(), 1, "nothing decided yet");
    answer(&mut app, Answer::Decide(Decision::Reject));
    assert!(app.ai_draft_ask.is_none());
    assert!(app.ai_turns.is_empty());
    assert_eq!(entities(&app), 0);
    assert_eq!(app.ai_draft_out.len(), 1);
}

#[test]
fn a_programmatic_save_never_asks() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    let _ = app.run("qsave", json!({}));
    assert!(app.ai_draft_ask.is_none());
}

#[test]
fn cancel_keeps_the_draft_and_drops_the_save() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.start("qsave");
    assert!(app.ai_draft_ask.is_some());
    answer(&mut app, Answer::Cancel);
    assert!(app.ai_draft_ask.is_none());
    assert_eq!(app.ai_turns.len(), 1);
    assert!(app.ai_draft_out.is_empty());
}

#[test]
fn closing_asks_about_the_draft_before_the_changes() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.request_close(None);
    assert_eq!(app.ai_draft_ask.as_ref().map(|ask| &ask.then), Some(&Then::Close));
    assert_eq!(app.close_prompt(), None, "the draft comes first");
    answer(&mut app, Answer::Decide(Decision::Apply));
    assert!(app.ai_turns.is_empty());
    assert!(app.close_prompt().is_some(), "then: save changes?");
}

#[test]
fn exiting_with_a_draft_asks_and_cancel_keeps_the_app_open() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.session.docs[0].saved = app.session.docs[0].doc.clone();
    assert!(!app.has_unsaved_drawings());
    assert!(app.request_quit(), "a draft alone holds the exit");
    assert!(app.ai_draft_ask.is_some());
    answer(&mut app, Answer::Cancel);
    assert!(app.closing.is_none());
    assert!(!app.quit_requested);
    assert_eq!(app.ai_turns.len(), 1);
}
