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
    turn.draft = Some(AiDraft { turn: run.into(), base_revision, ..AiDraft::default() });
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

// ---------------- AI Draft v2 ----------------

use std::collections::BTreeSet;
use std::sync::Arc;

use cadcraft_engine::doc::{AssocSnap, Common, DimAssoc, DimKind, DimMarks, Dimension, Drawing, EntityKind, Line, Space};
use cadcraft_engine::geom::Vec3;

/// The AI's turn `run` edits the active tab's drawing with `edit`, as one undo step; it ended.
fn ai_edit(app: &mut CadApp, run: &str, edit: impl FnOnce(&mut Drawing)) {
    let uid = active_uid(app);
    let base_revision = app.drawing_revision(uid).unwrap();
    let before = app.session.state().unwrap().doc.clone();
    let mut doc = (*before).clone();
    edit(&mut doc);
    let after = Arc::new(doc);
    let st = app.session.state_mut().unwrap();
    st.push_undo(cadcraft_engine::Snapshot { label: "AI".into(), doc: before.clone(), selection: Vec::new() });
    st.doc = after.clone();
    st.revision += 1;
    let turn = app.ai_turn_mut(uid, "chat");
    turn.ledger.record(&before, &after);
    turn.from_turn = true;
    turn.status = AiTurnStatus::Completed;
    if turn.draft.is_none() {
        turn.draft = Some(AiDraft { turn: run.into(), base_revision, ..AiDraft::default() });
    }
}

fn add_line(d: &mut Drawing, y: f64) -> Handle {
    d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(0.0, y, 0.0), b: Vec3::new(100.0, y, 0.0) })).unwrap()
}

fn add_dim(d: &mut Drawing, on: Handle) -> Handle {
    let dim = Dimension {
        kind: DimKind::Aligned,
        defpt: Vec3::new(0.0, 20.0, 0.0),
        text_mid: Vec3::new(50.0, 20.0, 0.0),
        p13: Vec3::ZERO,
        p14: Vec3::new(100.0, 0.0, 0.0),
        p15: Vec3::ZERO,
        p16: Vec3::ZERO,
        text: String::new(),
        style: "Standard".into(),
        measurement: 100.0,
        text_rotation: 0.0,
        user_text_pos: false,
        block: None,
        overrides: serde_json::Map::new(),
        assoc: vec![DimAssoc { point: "p13".into(), handle: on, snap: AssocSnap::Start }],
        marks: DimMarks::default(),
    };
    d.add(&Space::Model, Common::default(), EntityKind::Dimension(dim)).unwrap()
}

fn add_circle(d: &mut Drawing, x: f64) -> Handle {
    let circle = cadcraft_engine::doc::Circle { center: Vec3::new(x, 0.0, 0.0), radius: 5.0 };
    d.add(&Space::Model, Common::default(), EntityKind::Circle(circle)).unwrap()
}

fn has(app: &CadApp, h: Handle) -> bool {
    app.session.state().unwrap().doc.entity(h).is_some()
}

/// The AI draws a line, a dimension bound to it and a circle; their handles.
fn line_dim_circle(app: &mut CadApp) -> (Handle, Handle, Handle) {
    let (mut l, mut d, mut c) = (Handle(0), Handle(0), Handle(0));
    ai_edit(app, "run-1", |doc| {
        l = add_line(doc, 0.0);
        d = add_dim(doc, l);
        c = add_circle(doc, 300.0);
    });
    (l, d, c)
}

#[test]
fn v3_t14_a_rejected_draft_never_reaches_the_saved_drawing() {
    use cadcraft_engine::cmd::file::{IoHooks, set_io};
    set_io(IoHooks { read: |_, _| Err("no reader in tests".into()), write: |d, _| Ok(cadcraft_io::write_dxf(d).into_bytes()), plot: None });
    let mut app = app();
    let path = std::env::temp_dir().join(format!("ubotcad-v3-t14-{}.dxf", std::process::id()));
    app.session.execute("line", &json!({"points": [[0.0, 0.0], [10.0, 0.0]]})).unwrap();
    app.session.execute("saveas", &json!({"path": path.to_string_lossy()})).unwrap();
    let saved = std::fs::read(&path).unwrap();
    let model_before: Vec<_> = app.session.state().unwrap().doc.model.iter().cloned().collect();
    // The turn opens on the saved drawing, as the runner opens it before the first write.
    let uid = active_uid(&app);
    let base_revision = app.drawing_revision(uid).unwrap();
    app.ai_turn_mut(uid, "chat");
    let before = app.session.state().unwrap().doc.clone();
    app.session.execute("circle", &json!({"center": [50.0, 0.0], "radius": 5.0})).unwrap();
    let after = app.session.state().unwrap().doc.clone();
    let turn = app.ai_turn_mut(uid, "chat");
    turn.ledger.record(&before, &after);
    turn.status = AiTurnStatus::Completed;
    turn.draft = Some(AiDraft { turn: "run-1".into(), base_revision, ..AiDraft::default() });
    assert!(app.session.state().unwrap().is_dirty());
    // A save the person starts asks first, and writes nothing meanwhile.
    app.start("qsave");
    assert!(app.ai_draft_ask.is_some());
    answer(&mut app, Answer::Cancel);
    assert_eq!(std::fs::read(&path).unwrap(), saved, "the draft is not on disk");
    app.run(REJECT, json!({})).unwrap();
    let model_after: Vec<_> = app.session.state().unwrap().doc.model.iter().cloned().collect();
    assert_eq!(model_after, model_before, "the drawing is the saved one again");
    assert!(!app.session.state().unwrap().is_dirty(), "nothing left to save");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unchecking_geometry_unchecks_what_is_bound_to_it_and_a_partial_apply_is_one_undo_step() {
    let mut app = app();
    let (l, d, c) = line_dim_circle(&mut app);
    let undo = app.session.state().unwrap().undo.len();
    let scope = app.ai_draft_scope(0).unwrap();
    assert_eq!(scope.needs(d), BTreeSet::from([l]));
    let mut h = Harness::builder().with_size(vec2(360.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| panel::body(ui, app), app);
    h.run_steps(2);
    let line_row = format!("{} {}", crate::i18n::t("Line"), l.hex());
    // Uncheck the lines through their kind's check box.
    h.get_by_label(&format!("{} (1) +1", crate::i18n::t("Line"))).click();
    h.run_steps(2);
    let left_out = h.state().ai_turns[0].draft.as_ref().unwrap().left_out.clone();
    assert_eq!(left_out, BTreeSet::from([l, d]), "the dimension follows its line");
    assert!(h.state().ai_draft_panel.note.is_some(), "the panel says what the closure moved");
    assert!(h.query_by_label(&line_row).is_some());
    h.get_by_label("Áp dụng phần đã chọn").click();
    h.run_steps(2);
    let app = h.into_state();
    assert!(app.ai_turns.is_empty(), "the draft is decided");
    assert!(has(&app, c) && !has(&app, l) && !has(&app, d));
    let decided = app.ai_draft_out.last().unwrap();
    assert_eq!(decided.decision, Decision::Apply);
    assert_eq!(decided.applied, Some(cadcraft_engine::live_draft::Applied { added: 1, changed: 0, removed: 0 }));
    let mut app = app;
    assert_eq!(app.session.state().unwrap().undo.len(), undo + 1, "one undo step");
    app.session.undo().unwrap();
    assert!(has(&app, c) && has(&app, l) && has(&app, d), "one undo brings the whole draft back");
}

#[test]
fn keeping_a_dimension_keeps_its_line_and_says_so() {
    let mut app = app();
    let (l, d, c) = line_dim_circle(&mut app);
    let result = app.run(APPLY_SELECTED, json!({"keep": [d.hex()]})).unwrap();
    assert_eq!(result["closure"], json!([l.hex()]));
    assert_eq!(result["applied"], json!({"added": 2, "changed": 0, "removed": 0}));
    assert!(has(&app, l) && has(&app, d) && !has(&app, c));
    assert!(app.status.as_ref().is_some_and(|(s, _)| s.contains('1')), "{:?}", app.status);
}

#[test]
fn keeping_all_is_apply_and_keeping_none_is_reject() {
    let mut app = app();
    let (l, d, c) = line_dim_circle(&mut app);
    let all = app.run(APPLY_SELECTED, json!({})).unwrap();
    assert_eq!((all["decision"].as_str(), all["applied"].is_null()), (Some("apply"), true));
    assert!(has(&app, l) && has(&app, d) && has(&app, c));
    let mut app = self::app();
    let (l, ..) = line_dim_circle(&mut app);
    let none = app.run(APPLY_SELECTED, json!({"keep": []})).unwrap();
    assert_eq!(none["decision"], "reject");
    assert!(!has(&app, l));
    assert!(app.run(APPLY_SELECTED, json!({"keep": ["zz"]})).is_err(), "handles are hex");
}

#[test]
fn a_row_selects_its_object_and_a_canvas_selection_lights_its_row() {
    let mut app = app();
    let (l, _, c) = line_dim_circle(&mut app);
    let mut h = Harness::builder().with_size(vec2(360.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| panel::body(ui, app), app);
    h.run_steps(2);
    h.get_by_label(&format!("{} {}", crate::i18n::t("Circle"), c.hex())).click();
    h.run_steps(2);
    assert_eq!(h.state().session.state().unwrap().selection, vec![c], "the row selects by id");
    assert!(panel::lit(h.state(), c) && !panel::lit(h.state(), l));
    // Selected on the canvas: the row of the same id lights.
    h.state_mut().run("select", json!({"handles": [l.hex()]})).unwrap();
    h.run_steps(2);
    assert!(panel::lit(h.state(), l) && !panel::lit(h.state(), c));
}

#[test]
fn a_removed_objects_row_stays_lit_and_shows_its_ghost() {
    let mut app = app();
    let mut gone = Handle(0);
    app.session.execute("line", &json!({"points": [[0.0, 0.0], [10.0, 0.0]]})).unwrap();
    let existing = app.session.state().unwrap().doc.model.iter().next().unwrap().handle;
    ai_edit(&mut app, "run-1", |doc| {
        doc.model.remove(existing);
        gone = existing;
    });
    let mut h = Harness::builder().with_size(vec2(360.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| panel::body(ui, app), app);
    h.run_steps(2);
    h.get_by_label(&format!("{} {}", crate::i18n::t("Line"), gone.hex())).click();
    h.run_steps(2);
    assert!(h.state().session.state().unwrap().selection.is_empty());
    assert!(panel::lit(h.state(), gone));
}

#[test]
fn before_shows_the_base_and_refuses_edits_until_after() {
    let mut app = app();
    let (l, ..) = line_dim_circle(&mut app);
    let uid = active_uid(&app);
    app.run(BEFORE, json!({"on": true})).unwrap();
    assert!(app.draft_before_shown(uid));
    let base = app.ai_turns[0].ledger.base().clone();
    let shown = crate::canvas::ai_draft_marks::shown_drawing(&app).unwrap();
    assert!(Arc::ptr_eq(&shown, &base), "the canvas draws the draft's base");
    let refused = app.session.execute("circle", &json!({"center": [0.0, 0.0], "radius": 1.0}));
    assert!(refused.is_err(), "no edit while Trước is shown");
    assert!(app.cmdline("u").is_some() || has(&app, l), "nor an undo");
    assert!(has(&app, l), "the drawing itself is unchanged");
    assert_eq!(app.ai_turns.len(), 1);
    app.run(BEFORE, json!({"on": false})).unwrap();
    assert!(crate::canvas::ai_draft_marks::shown_drawing(&app).is_none());
    app.session.execute("circle", &json!({"center": [0.0, 0.0], "radius": 1.0})).unwrap();
    // A decision goes back to Sau.
    let mut app = self::app();
    line_dim_circle(&mut app);
    app.run(BEFORE, json!({})).unwrap();
    app.run(APPLY, json!({})).unwrap();
    assert_eq!(app.session.draft_before, None);
}

#[test]
fn the_chat_is_blocked_while_the_turn_draws_or_a_command_runs_or_the_person_edited_its_objects() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.ai_turns[0].status = AiTurnStatus::Open;
    assert_eq!(app.ai_draft_blocked(0, Decision::Apply), Some(Blocked::Busy), "no turn_end yet");
    app.ai_turns[0].status = AiTurnStatus::Completed;
    assert_eq!(app.ai_draft_blocked(0, Decision::Apply), None);
    app.session.start("line").unwrap();
    assert_eq!(app.ai_draft_blocked(0, Decision::Reject), Some(Blocked::Busy));
    assert_eq!(app.ai_draft_blocked(0, Decision::Apply), None, "applying changes nothing");
    app.session.cancel();
    let circle = app.session.state().unwrap().doc.model.iter().next().unwrap().handle;
    app.session.execute("move", &json!({"handles": [circle.hex()], "delta": [5, 5]})).unwrap();
    assert_eq!(app.ai_draft_blocked(0, Decision::Reject), Some(Blocked::PersonEdited));
    assert_eq!(app.ai_draft_blocked(5, Decision::Reject), Some(Blocked::NoDraft));
}

fn panel_and_legend_in(theme: egui::Theme) {
    crate::theme::set_active(theme);
    let mut app = app();
    let (l, ..) = line_dim_circle(&mut app);
    let mut h = Harness::builder().with_size(vec2(360.0, 700.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            crate::canvas::ai_draft_marks::legend_contents(ui, false);
            panel::body(ui, app);
        },
        app,
    );
    h.run_steps(2);
    for label in ["Trước", "Sau", "Áp dụng phần đã chọn", "Từ chối"] {
        h.get_by_label(label);
    }
    for mark in cadcraft_engine::live_draft::scope::Mark::ALL {
        h.get_by_label(panel::mark_words(mark));
    }
    h.get_by_label(&format!("{} {}", crate::i18n::t("Line"), l.hex()));
    h.get_by_label("Đang xem: Sau (có bản nháp)");
    h.get_by_label("Trước").click();
    h.run_steps(2);
    assert!(h.state().draft_before_shown(active_uid(h.state())));
    h.get_by_label("Đang xem Trước: bản vẽ không sửa được cho đến khi chọn Sau.");
    crate::theme::set_active(egui::Theme::Dark);
}

#[test]
fn the_panel_and_legend_read_in_the_dark_theme() {
    panel_and_legend_in(egui::Theme::Dark);
}

#[test]
fn the_panel_and_legend_read_in_the_light_theme() {
    panel_and_legend_in(egui::Theme::Light);
    let (light, dark) = (crate::theme::Tokens::LIGHT, crate::theme::Tokens::DARK);
    assert_eq!(light.draft_added, dark.draft_added, "the drawing area keeps its colours in the light chrome");
    let on_white = crate::theme::Tokens::DARK.with_model_background(egui::Color32::WHITE);
    assert_ne!(on_white.draft_added, dark.draft_added, "a light drawing area gets darker marks");
}

#[test]
fn the_bar_opens_the_panel_again() {
    let mut app = app();
    ai_circle(&mut app, "chat", "run-1", 0.0);
    app.run(PANEL, json!({"open": false})).unwrap();
    let mut h = Harness::builder().with_size(vec2(900.0, 120.0)).build_ui_state(|ui, app: &mut CadApp| bar_body(ui, app), app);
    h.run_steps(2);
    h.get_by_label("Chi tiết").click();
    h.run_steps(2);
    let key = panel::key_of(&h.state().ai_turns[0]).unwrap();
    assert!(h.state().ai_draft_panel.is_open(&key));
}
