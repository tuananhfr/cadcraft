//! The user's own files and definitions through dialogs instead of typed paths: APPLOAD's
//! Load/Unload Applications (Browse…, History), the Linetype Manager's and the Hatch dialog's
//! `.lin` / `.pat` files and forms, and the Block Authoring palette's one-click tools.

use std::cell::RefCell;
use std::rc::Rc;

use cadcraft_engine::{Input, Session, lisp};
use cadcraft_ui_egui::{CadApp, FileKind, Services};
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

fn harness(app: CadApp) -> Harness<'static, CadApp> {
    let mut h = Harness::builder().with_size(vec2(1366.0, 768.0)).with_step_dt(1.0 / 60.0).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(&ui.ctx().clone());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(5);
    h
}

/// A file in its own temporary folder.
fn temp_file(name: &str, text: &str) -> String {
    let dir = std::env::temp_dir().join(format!("cadcraft-user-libraries-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

/// Services whose kind picker returns `path` and records the kinds asked for.
fn picking(path: &str) -> (Services, Rc<RefCell<Vec<FileKind>>>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let (seen, path) = (asked.clone(), path.to_string());
    let services = Services {
        pick_open_kind: Some(Box::new(move |kind| {
            seen.borrow_mut().push(*kind);
            Some(path.clone())
        })),
        ..Services::default()
    };
    (services, asked)
}

#[test]
fn appload_typed_alone_opens_its_dialog_and_with_a_path_still_loads() {
    let mut app = CadApp::new(Session::new(), Services::default());
    for typed in ["APPLOAD", "ap"] {
        app.ui.dialog = None;
        app.cmdline(typed);
        assert_eq!(app.ui.dialog.as_deref(), Some("appload"), "{typed}");
    }
    app.ui.dialog = None;
    let text = "(setq ubb_typed_path 7)";
    assert!(lisp::trust::approve(&lisp::trust::source_sha(text)));
    let path = temp_file("typed.lsp", text);
    app.cmdline(&format!("appload \"{path}\""));
    assert!(app.ui.dialog.is_none(), "a typed path loads without the dialog");
    app.run("appload", json!({ "name": "json.lsp", "text": text })).unwrap();
    assert!(app.ui.dialog.is_none(), "JSON calls never open it");
    assert!(lisp::loaded_files(&app.session).iter().any(|f| f == "json.lsp"));
}

#[test]
fn browse_loads_the_picked_lisp_file_and_history_loads_it_again() {
    let text = "(setq ubb_browsed 1)";
    assert!(lisp::trust::approve(&lisp::trust::source_sha(text)));
    let path = temp_file("browsed.lsp", text);
    let (services, asked) = picking(&path);
    let mut app = CadApp::new(Session::new(), services);
    app.cmdline("appload");
    let mut h = harness(app);
    h.get_by_label("Browse...").click();
    h.run_steps(3);
    assert_eq!(
        asked.borrow().first().map(|k| k.extensions.first().copied()),
        Some(Some("lsp")),
        "the picker lists AutoLISP first, then the application files it explains"
    );
    let app = h.state();
    assert!(app.ui.dialog.is_none(), "loading closes the dialog");
    assert!(lisp::loaded_files(&app.session).iter().any(|f| f == "browsed.lsp"));
    assert_eq!(app.ui.recent_lisp, std::slice::from_ref(&path));
    // The History survives a restart and loads the file again with one click.
    let mut restored = CadApp::new(Session::new(), Services::default());
    restored.load_prefs(&app.prefs_json());
    assert_eq!(restored.ui.recent_lisp, std::slice::from_ref(&path));
    restored.cmdline("appload");
    let mut h = harness(restored);
    // The path field's Load comes first; the History's own is below it.
    h.get_all_by_label("Load").last().expect("the History entry's Load").click();
    h.run_steps(3);
    assert!(lisp::loaded_files(&h.state().session).iter().any(|f| f == "browsed.lsp"));
}

#[test]
fn a_lin_file_from_the_linetype_manager_offers_its_linetypes_to_load() {
    let path = temp_file("lpc.lin", "*LPC_NUOC,Ong nuoc ---N---\nA,10,-3,[\"N\",Standard,S=2,R=0,X=-1,Y=-1],-3\n*LPC_RANH,Ranh\nA,6,-2,0,-2\n");
    let (services, asked) = picking(&path);
    let mut app = CadApp::new(Session::new(), services);
    app.ui.dialog = Some("linetype".into());
    let mut h = harness(app);
    h.get_by_label("Load File...").click();
    h.run_steps(3);
    assert_eq!(asked.borrow().first().map(|k| k.extensions), Some(&["lin"][..]));
    assert!(h.query_by_label("Load or Reload Linetypes").is_some(), "the file's linetypes to choose from");
    h.get_by_label("OK").click();
    h.run_steps(3);
    let d = h.state().session.doc().unwrap();
    let nuoc = d.linetype("LPC_NUOC").expect("loaded");
    assert_eq!(nuoc.pattern[1].text.as_deref(), Some("N"));
    assert!(d.linetype("LPC_RANH").is_some());
}

#[test]
fn the_linetype_manager_and_hatch_dialog_open_their_forms() {
    let mut app = CadApp::new(Session::new(), Services::default());
    app.ui.dialog = Some("linetype".into());
    let mut h = harness(app);
    assert!(h.query_by_label("Load File...").is_none(), "no picker, no file button");
    h.get_by_label("New...").click();
    h.run_steps(3);
    assert!(h.query_by_label("New Linetype").is_some());
    let mut app = CadApp::new(Session::new(), Services::default());
    app.run("rectang", json!({ "p1": [0, 0], "p2": [10, 10] })).unwrap();
    app.cmdline("hatch");
    assert_eq!(app.ui.dialog.as_deref(), Some("hatch"));
    let mut h = harness(app);
    h.get_by_label("New...").click();
    h.run_steps(3);
    assert!(h.query_by_label("New Hatch Pattern").is_some());
}

#[test]
fn a_pat_file_from_the_hatch_dialog_joins_the_patterns_and_is_chosen() {
    let path = temp_file("lpc.pat", "*LPC_GACH_TEST,Gach\n0,0,0,0,2\n90,0,0,2,2,2,-2\n");
    let (services, asked) = picking(&path);
    let mut app = CadApp::new(Session::new(), services);
    app.run("rectang", json!({ "p1": [0, 0], "p2": [10, 10] })).unwrap();
    app.cmdline("hatch");
    let mut h = harness(app);
    h.get_by_label("Load File...").click();
    h.run_steps(3);
    assert_eq!(asked.borrow().first().map(|k| k.extensions), Some(&["pat"][..]));
    let app = h.state();
    assert!(cadcraft_engine::pattern_choices().iter().any(|c| c.name == "LPC_GACH_TEST"));
    assert_eq!(app.hatch_dlg.as_ref().map(|s| s.fill.pattern.as_str()), Some("LPC_GACH_TEST"), "the dialog takes the new pattern");
    assert!(app.prefs_json().contains("LPC_GACH_TEST"), "kept for the next start");
}

fn app_in_block_editor() -> CadApp {
    let mut app = CadApp::new(Session::new(), Services::default());
    let l = app.run("line", json!({ "points": [[0, 0], [20, 0]] })).unwrap()["handles"][0].clone();
    app.run("block", json!({ "name": "Door", "base": [0, 0], "handles": [l] })).unwrap();
    app.session.set_selection(Vec::new());
    app.run("bedit", json!({ "name": "Door" })).unwrap();
    app
}

/// The palette's button `label` (the ribbon and tool sets have buttons of the same names).
fn palette_button<'a>(h: &'a Harness<'static, CadApp>, label: &'a str) -> egui_kittest::Node<'a> {
    let palette = h.get_by_label("Block Authoring").rect();
    h.get_all_by_label(label).find(|n| (n.rect().left() - palette.left()).abs() < 40.0).expect("the palette's button")
}

fn prompt(app: &CadApp) -> String {
    app.session.current_prompt().map(|p| p.message).unwrap_or_default()
}

#[test]
fn the_block_authoring_palette_starts_each_tool_with_its_type_chosen() {
    let mut h = harness(app_in_block_editor());
    assert!(h.query_by_label("Block Authoring").is_some());
    assert!(h.query_by_label("Add a Linear or Point parameter first").is_some());
    palette_button(&h, "Linear").click();
    h.run_steps(2);
    assert_eq!(h.state().session.running.as_ref().map(|c| c.id.as_str()), Some("bparameter"));
    assert_eq!(prompt(h.state()), "Specify start point");
    h.state_mut().session.input(Input::Cancel).unwrap();
    h.state_mut().run("bparameter", json!({ "type": "linear", "base": [0, 0], "end": [20, 0], "label": "Width" })).unwrap();
    h.run_steps(3);
    palette_button(&h, "Stretch").click();
    h.run_steps(2);
    // Type and parameter answered: the drawing asks which grip the action follows.
    assert_eq!(h.state().session.running.as_ref().map(|c| c.id.as_str()), Some("baction"));
    assert_eq!(prompt(h.state()), "Specify parameter point to associate with action");
    h.state_mut().session.input(Input::Cancel).unwrap();
    h.state_mut().run("bparameter", json!({ "type": "visibility", "at": [5, 5] })).unwrap();
    h.run_steps(3);
    assert!(h.query_by_label("Make Invisible").is_some(), "visibility states are edited in the palette");
}
