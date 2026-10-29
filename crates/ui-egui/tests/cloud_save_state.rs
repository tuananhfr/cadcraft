//! A drawing saved through the host's store shows "saving to Cloud" until the page answers, and a
//! failed or unanswered save is reported (UbotCAD Cloud, embedded mode).

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, StoreRequest, Stored, WriterLosses, pending_store, set_io, set_store_drawing, set_write_reported};
use cadcraft_engine::doc::Drawing;
use cadcraft_ui_egui::wsprofile::save_state::DrawingSave;
use cadcraft_ui_egui::{CadApp, Services};
use serde_json::json;

const SERVER_ERROR: &str = "Bạn không còn giữ quyền sửa bản vẽ này.";

fn app_with_pending_save() -> CadApp {
    set_io(IoHooks { read: |_, _| Err("no reader".into()), write: |_, _| Ok(b"PLAIN".to_vec()), plot: None });
    set_write_reported(|_, _, _| Ok((b"NEW".to_vec(), WriterLosses::default())));
    set_store_drawing(|_: &StoreRequest<'_>| Ok(Stored::Pending(7)));
    let mut app = CadApp::new(Session::empty(), Services::default());
    app.session.open_drawing(Drawing::new_metric(), "Drawing1", None);
    app.session.execute("line", &json!({ "points": [[0, 0], [5, 5]] })).unwrap();
    app.session.execute("saveas", &json!({ "path": "a.dwg" })).unwrap();
    app
}

fn last_line(app: &CadApp) -> &str {
    app.session.log.last().map_or("", String::as_str)
}

#[test]
fn a_pending_save_shows_saving_to_cloud_then_saved() {
    let mut app = app_with_pending_save();
    assert_eq!(DrawingSave::from_app(&app), DrawingSave::SavingHost);
    assert_eq!(DrawingSave::SavingHost.as_str(), "saving_host");
    assert_eq!(DrawingSave::SavingHost.label(), "Saving to UbotCAD Cloud…");

    app.push_host_save(7, Ok(()));
    app.settle_host_saves(1_000.0);
    assert_eq!(DrawingSave::from_app(&app), DrawingSave::Saved);
    assert_eq!(last_line(&app), "Saved to UbotCAD Cloud");
    assert!(app.ui.cloud_save_errors.is_empty());
}

#[test]
fn a_refused_save_is_dirty_and_the_server_text_is_shown_once() {
    let mut app = app_with_pending_save();
    app.push_host_save(7, Err(SERVER_ERROR.into()));
    app.settle_host_saves(1_000.0);
    assert_eq!(DrawingSave::from_app(&app), DrawingSave::Dirty);
    let message = format!("Could not save to UbotCAD Cloud: {SERVER_ERROR}");
    assert_eq!(last_line(&app), message);
    assert_eq!(app.ui.cloud_save_errors, vec![message]);

    // A repeated answer for the same id has nothing left to settle.
    app.push_host_save(7, Err(SERVER_ERROR.into()));
    app.settle_host_saves(2_000.0);
    assert_eq!(app.ui.cloud_save_errors.len(), 1);
}

#[test]
fn an_unanswered_save_expires_after_three_minutes() {
    let mut app = app_with_pending_save();
    app.settle_host_saves(1_000.0);
    app.settle_host_saves(1_000.0 + 180_000.0);
    assert_eq!(DrawingSave::from_app(&app), DrawingSave::SavingHost);
    app.settle_host_saves(1_000.0 + 180_001.0);
    assert_eq!(DrawingSave::from_app(&app), DrawingSave::Dirty);
    let message = "The page holding this drawing did not answer; it was not saved.";
    assert_eq!(last_line(&app), message);
    assert_eq!(app.ui.cloud_save_errors, vec![message.to_string()]);
    assert_eq!(pending_store(&app.session, app.session.state().unwrap().uid), None);
}

#[test]
fn the_frame_tick_settles_answers_the_bridge_queued() {
    let mut app = app_with_pending_save();
    app.push_host_save(7, Ok(()));
    app.autosave_tick(&egui::Context::default());
    assert_eq!(DrawingSave::from_app(&app), DrawingSave::Saved);
}

#[test]
fn the_cloud_strings_are_translated() {
    for source in [
        "Saving to UbotCAD Cloud…",
        "Saved to UbotCAD Cloud",
        "Could not save to UbotCAD Cloud: {0}",
        "The page holding this drawing did not answer; it was not saved.",
    ] {
        for language in ["vi", "uk"] {
            assert_ne!(cadcraft_ui_egui::i18n::tr(language, source), source, "{language}: {source}");
        }
    }
}
