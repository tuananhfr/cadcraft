//! V6.6 A01/E01/E02: real event routing, capture, camera history and deferred rendering.

use cadcraft_engine::Session;
use cadcraft_ui_egui::{CadApp, Services};
use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use serde_json::json;
use std::sync::Arc;

fn harness(width: f32, height: f32) -> Harness<'static, CadApp> {
    let mut app = CadApp::new(Session::new(), Services::default());
    app.skip_first_run_picker = true;
    app.run("new", json!({})).unwrap();
    app.run("circle", json!({"center":[0,0],"radius":10})).unwrap();
    app.run("selectall", json!({})).unwrap();
    app.ui.start_tab = false;
    app.ui.in_window_menu = true;
    let mut h = Harness::builder().with_size(vec2(width, height)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(&ui.ctx().clone());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(12);
    h
}

fn wheel(h: &mut Harness<'_, CadApp>, dy: f32) {
    h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: TouchPhase::Move, modifiers: Modifiers::NONE });
    h.run_steps(1);
}

#[test]
fn two_hundred_wheel_events_keep_anchor_history_selection_and_geometry() {
    let mut h = harness(1440.0, 900.0);
    let point = h.state().canvas.rect.unwrap().center() + vec2(45.0, 35.0);
    h.event(Event::PointerMoved(point));
    h.run_steps(2);
    let before = h.state().session.state().unwrap().clone();
    let initial = before.view();
    let anchor = h.state().canvas.xf.unwrap().to_world(point);
    let builds = h.state().canvas.rebuild_count();
    for i in 0..200 {
        wheel(&mut h, if i % 40 < 20 { 30.0 } else { -30.0 });
        let pixel = h.state().canvas.xf.unwrap().to_screen(anchor);
        assert!(pixel.distance(point) <= 1.0, "step {i}: {pixel:?} versus {point:?}");
    }
    assert!(h.state().canvas.rebuild_count() <= builds + 1, "moving camera must not repeatedly tessellate");
    h.run_steps(20);
    h.state_mut().run("zoom.previous", json!({})).unwrap();
    assert_eq!(h.state().session.state().unwrap().view(), initial);
    let after = h.state().session.state().unwrap();
    assert!(Arc::ptr_eq(&after.doc, &before.doc));
    assert_eq!((after.revision, after.undo.len(), after.selection.clone()), (before.revision, before.undo.len(), before.selection));
}

#[test]
fn middle_pan_stays_captured_outside_canvas_but_cancels_on_pointer_loss() {
    let mut h = harness(1440.0, 900.0);
    let canvas = h.state().canvas.rect.unwrap();
    let start = canvas.center();
    let before = h.state().session.state().unwrap().view();
    h.event(Event::PointerMoved(start));
    h.run_steps(2);
    h.event(Event::PointerButton { pos: start, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(1);
    for i in 1..=100 {
        h.event(Event::PointerMoved(start + vec2(i as f32, 20.0)));
        h.run_steps(1);
    }
    let panned = h.state().session.state().unwrap().view();
    assert_ne!(panned, before);
    h.event(Event::PointerMoved(pos2(canvas.left() - 20.0, start.y)));
    h.run_steps(1);
    let outside = h.state().session.state().unwrap().view();
    assert_ne!(outside, panned);
    h.event(Event::PointerGone);
    h.run_steps(1);
    h.event(Event::PointerMoved(start));
    h.run_steps(1);
    assert_eq!(h.state().session.state().unwrap().view(), outside, "pointer return must not resume cancelled drag");
    h.event(Event::PointerButton { pos: start, button: PointerButton::Middle, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(1);
    h.state_mut().run("zoom.previous", json!({})).unwrap();
    assert_eq!(h.state().session.state().unwrap().view(), before);
}

#[test]
fn closed_panels_release_real_canvas_and_do_not_capture_wheel_at_all_resolutions() {
    for (width, height) in [(1366.0, 768.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
        let mut h = harness(width, height);
        let before = h.state().canvas.rect.unwrap();
        for panel in ["properties", "layers", "toolSets"] {
            h.state_mut().run("ui.dock", json!({"operation":"close","panel":panel})).unwrap();
        }
        h.run_steps(12);
        let after = h.state().canvas.rect.unwrap();
        assert!(after.width() > before.width() + 100.0, "{width}: {before:?} -> {after:?}");
        let point = pos2(after.right() - 20.0, after.center().y);
        h.event(Event::PointerMoved(point));
        h.run_steps(2);
        let old = h.state().session.state().unwrap().view();
        wheel(&mut h, 30.0);
        assert_ne!(h.state().session.state().unwrap().view().height, old.height, "closed panel must not own input");
    }
}

#[test]
fn loss_of_focus_or_document_switch_releases_pan_capture() {
    let mut h = harness(1440.0, 900.0);
    let p = h.state().canvas.rect.unwrap().center();
    h.event(Event::PointerMoved(p));
    h.run_steps(2);
    h.event(Event::PointerButton { pos: p, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(1);
    h.event(Event::PointerMoved(p + vec2(20.0, 0.0)));
    h.run_steps(1);
    h.input_mut().focused = false;
    h.event(Event::WindowFocused(false));
    h.run_steps(1);
    let view = h.state().session.state().unwrap().view();
    h.input_mut().focused = true;
    h.event(Event::WindowFocused(true));
    h.event(Event::PointerMoved(p));
    h.run_steps(1);
    assert_eq!(h.state().session.state().unwrap().view(), view);
    h.state_mut().session.new_drawing(true);
    let new = h.state().session.state().unwrap().view();
    h.event(Event::PointerMoved(p + vec2(40.0, 0.0)));
    h.run_steps(1);
    assert_eq!(h.state().session.state().unwrap().view(), new);
}
