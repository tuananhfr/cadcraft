//! Master V3 lát 2: command names typed with Vietnamese typing on (V3-IN-09) and several lines
//! pasted into the command line (V3-IN-10).

use cadcraft_engine::Session;
use cadcraft_ui_egui::wsprofile::store::MemoryStore;
use cadcraft_ui_egui::{CadApp, Services};
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::Harness;
use serde_json::json;

fn harness() -> Harness<'static, CadApp> {
    let mut app = CadApp::new(Session::default(), Services::default());
    app.skip_first_run_picker = true;
    app.attach_profile_store(Box::new(MemoryStore::default()));
    app.run("new", json!({})).unwrap();
    app.ui.start_tab = false;
    app.run("ui.workspace.select", json!({"id": "AUTOCAD_FAMILIAR"})).unwrap();
    let mut h = Harness::builder().with_size(vec2(1366.0, 768.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(&ui.ctx().clone());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(5);
    let at = h.state().canvas.rect.unwrap().center();
    h.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.run_steps(3);
    // A blank-canvas click can begin a selection window, which must not absorb the test's Enter.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.ctx.egui_wants_keyboard_input());
    assert!(h.state().session.pending_window.is_none());
    h
}

fn running(app: &CadApp) -> Option<&str> {
    app.session.running.as_ref().map(|command| command.id.as_str())
}

fn lines(app: &CadApp) -> usize {
    app.session
        .doc()
        .unwrap()
        .space(&cadcraft_engine::doc::Space::Model)
        .unwrap()
        .iter()
        .filter(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Line(_)))
        .count()
}

fn log_has(app: &CadApp, text: &str) -> bool {
    app.session.log.iter().any(|l| l.contains(text))
}

/// V3-IN-09: Telex turns MIRROR into MỈROR; the command still starts, and the line says why.
#[test]
fn a_command_name_rewritten_by_telex_still_runs() {
    let mut h = harness();
    {
        let app = h.state_mut();
        app.session.cmdline("LINE 1,0 2,0").unwrap();
        app.session.cmdline("").unwrap();
    }
    h.event(Event::Text("MỈROR".into()));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(running(h.state()), Some("mirror"), "{:?}", h.state().session.log.iter().rev().take(3).collect::<Vec<_>>());
    assert!(log_has(h.state(), "MIRROR"));
    // At MIRROR's Yes/No question Telex makes Yes into Yé: still Yes.
    {
        let app = h.state_mut();
        app.session.cmdline("L").unwrap();
        app.session.cmdline("").unwrap();
        app.session.cmdline("0,0 0,1").unwrap();
    }
    h.run_steps(2);
    h.event(Event::Text("Yé".into()));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(running(h.state()), None, "{}", h.state().session.prompt_text());
    assert_eq!(lines(h.state()), 1, "the source is erased, the mirror kept");
}

/// A word that is not a command with its marks taken off stays as typed (no guessing).
#[test]
fn other_vietnamese_words_are_not_guessed() {
    let mut h = harness();
    h.event(Event::Text("Người".into()));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(running(h.state()), None);
    assert!(!log_has(h.state(), "was read as"));
}

/// V3-IN-10: lines pasted at a prompt run one after another, as if typed.
#[test]
fn pasted_lines_run_in_order() {
    let mut h = harness();
    h.state_mut().session.cmdline("LINE").unwrap();
    h.run_steps(1);
    h.event(Event::Paste("0,0\n10,0\n10,10\n\n".into()));
    h.run_steps(8);
    assert_eq!(running(h.state()), None, "{}", h.state().session.prompt_text());
    assert_eq!(lines(h.state()), 2);
    assert!(h.state().cmd.pasted.is_empty());
}

/// V3-IN-10: Esc stops the pasted lines not yet run.
#[test]
fn esc_stops_pasted_lines() {
    let mut h = harness();
    h.state_mut().session.cmdline("LINE").unwrap();
    h.run_steps(1);
    h.event(Event::Paste("0,0\n1,0\n2,0\n3,0\n4,0\n5,0\n6,0\n".into()));
    h.run_steps(1);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().cmd.pasted.is_empty());
    assert!(lines(h.state()) < 6, "{}", lines(h.state()));
    assert!(log_has(h.state(), "pasted lines were not run"));
}

/// With nothing typed and no command asking, Ctrl+V still pastes into the drawing.
#[test]
fn a_paste_with_nothing_typed_is_not_a_command() {
    let mut h = harness();
    h.event(Event::Paste("LINE\n0,0\n1,1\n\n".into()));
    h.run_steps(4);
    assert_eq!(lines(h.state()), 0);
    assert!(h.state().cmd.pasted.is_empty());
}
