//! V6.6 D01: changing tabs at the same revision cannot reuse another drawing's font report.

use cadcraft_doc::Drawing;
use cadcraft_engine::Session;
use cadcraft_ui_egui::{CadApp, Services, fontmgr};

#[test]
fn font_report_follows_document_identity_without_modifying_font_references() {
    let mut s = Session::empty();
    let mut first = Drawing::new_metric();
    first.text_styles[0].font = "v66-first-missing.shx".into();
    let a = s.open_drawing(first, "first", None);
    let mut second = Drawing::new_metric();
    second.text_styles[0].font = "v66-second-missing.shx".into();
    let b = s.open_drawing(second, "second", None);
    let mut app = CadApp::new(s, Services::default());
    app.session.active = a;
    let rev = app.session.state().unwrap().revision;
    assert_eq!(fontmgr::report(&mut app)["styles"][0]["font"], "v66-first-missing.shx");
    app.session.active = b;
    assert_eq!(app.session.state().unwrap().revision, rev);
    let before = app.session.state().unwrap().doc.clone();
    assert_eq!(fontmgr::report(&mut app)["styles"][0]["font"], "v66-second-missing.shx");
    assert!(std::sync::Arc::ptr_eq(&app.session.state().unwrap().doc, &before));
    app.session.active = a;
    assert_eq!(fontmgr::report(&mut app)["styles"][0]["font"], "v66-first-missing.shx");
}

#[test]
fn font_report_identifies_affected_objects_without_rewriting_the_drawing() {
    let mut app = CadApp::new(Session::new(), Services::default());
    app.session.new_drawing(true);
    for i in 0..70 {
        app.run("text", serde_json::json!({"at":[i,0],"height":2,"text":"font sample"})).unwrap();
    }
    let before = app.session.state().unwrap().doc.clone();
    let report = fontmgr::report(&mut app);
    let row = report["styles"].as_array().unwrap().iter().find(|r| r["style"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("Standard"))).unwrap();
    assert_eq!(row["objectCount"], 70);
    assert_eq!(row["objectIds"].as_array().unwrap().len(), 64);
    assert_eq!(row["objectIdsTruncated"], true);
    assert!(std::sync::Arc::ptr_eq(&app.session.state().unwrap().doc, &before));
}

#[test]
fn font_folder_checks_duplicate_names_and_budgets_before_reading_bytes() {
    use cadcraft_ui_egui::fontmgr::FolderBudget;
    let mut budget = FolderBudget::default();
    assert!(!budget.accept("notes.txt", u64::MAX).unwrap());
    assert!(budget.accept("sub/Font.TTF", 10).unwrap());
    assert!(budget.accept("other/font.ttf", 10).unwrap_err().contains("Duplicate"));
    assert!(budget.accept("giant.otf", 49 << 20).is_err());
    let mut budget = FolderBudget::default();
    for i in 0..cadcraft_fonts::ttf::MAX_USER_FONTS {
        assert!(budget.accept(&format!("{i}.shx"), 1024).unwrap());
    }
    assert!(budget.accept("one-more.shx", 1).is_err());
    let mut budget = FolderBudget::default();
    for i in 0..cadcraft_fonts::ttf::MAX_USER_TOTAL_BYTES / (32 << 20) {
        assert!(budget.accept(&format!("{i}.ttf"), 32 << 20).unwrap());
    }
    assert!(budget.accept("extra.ttf", 1).is_err());
}

#[test]
fn staging_rollback_switches_survive_restart_without_touching_the_drawing() {
    let mut app = CadApp::new(Session::new(), Services::default());
    app.session.new_drawing(true);
    let doc = app.session.state().unwrap().doc.clone();
    app.run("options", serde_json::json!({"fileTabsAtTop":false,"coalesceNavigation":false})).unwrap();
    assert!(std::sync::Arc::ptr_eq(&doc, &app.session.state().unwrap().doc));
    let prefs = app.prefs_json();
    let mut restored = CadApp::new(Session::new(), Services::default());
    restored.load_prefs(&prefs);
    assert!(!restored.ui.file_tabs_at_top && !restored.ui.coalesce_navigation);
    restored.run("options", serde_json::json!({"reset":true})).unwrap();
    assert!(restored.ui.file_tabs_at_top && restored.ui.coalesce_navigation);
}

#[test]
fn font_dialog_escape_closes_without_changing_the_drawing() {
    let mut app = CadApp::new(Session::new(), Services::default());
    app.session.new_drawing(true);
    let before = app.session.state().unwrap().doc.clone();
    let ctx = egui::Context::default();
    let mut open = true;
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut output = ctx.run_ui(input, |ui| fontmgr::dialog(&mut app, ui.ctx(), &mut open));
    output.textures_delta.clear(); // This contract has no renderer.
    assert!(!open);
    assert!(std::sync::Arc::ptr_eq(&before, &app.session.state().unwrap().doc));
}
