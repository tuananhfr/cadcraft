use super::*;
use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::base64_decode;
use cadcraft_engine::remote::REFUSAL;
use cadcraft_ui_egui::Services;

fn app() -> CadApp {
    crate::install_io();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.session.new_drawing(true);
    app
}

fn run(runner: &mut Runner, app: &mut CadApp, session: &str, tool: &str, args: Value) -> Reply {
    runner.run(app, &egui::Context::default(), session, tool, &args)
}

/// The text of a successful reply.
fn done(reply: &Reply) -> String {
    let Reply::Done { result, .. } = reply else { panic!("refused: {reply:?}") };
    assert!(!is_error(result), "{result}");
    texts(result)
}

fn texts(result: &Value) -> String {
    result["content"].as_array().unwrap().iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
}

fn refused(reply: &Reply) -> (ErrorCode, String) {
    let Reply::Refused { error, message } = reply else { panic!("not refused: {reply:?}") };
    (*error, message.clone())
}

fn entities(app: &CadApp, index: usize) -> usize {
    app.session.docs[index].doc.entity_count()
}

/// A bound tab of its own for session `s1`, active; returns its index.
fn bound(runner: &mut Runner, app: &mut CadApp) -> usize {
    done(&run(runner, app, "s1", "new_drawing", json!({"metric": true})));
    app.session.active
}

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ubotcad-picore-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_drawing_binds_new_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let before = app.session.docs.len();
    let index = bound(&mut runner, &mut app);
    assert_eq!(app.session.docs.len(), before + 1);
    assert_eq!(runner.bindings.get("s1"), Some(&app.session.docs[index].uid));
}

#[test]
fn command_runs_on_bound_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!(entities(&app, index), 1);
    assert_eq!(entities(&app, 0), 0);
}

#[test]
fn other_tab_is_refused() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let title = app.session.docs[index].title.clone();
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    let (error, message) = refused(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!(error, ErrorCode::OtherTab);
    assert_eq!(message, format!("The user is on another drawing in UbotCAD; ask them to switch back to the tab \"{title}\"."));
    assert_eq!(entities(&app, 0), 0);
    assert_eq!(entities(&app, index), 0);
    assert_eq!(app.session.active, 0, "the app never switches tabs for pi-core");
}

#[test]
fn save_as_by_user_keeps_binding() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let doc = &mut app.session.docs[index];
    doc.path = Some("C:\\proj\\renamed.dwg".into());
    doc.title = "renamed.dwg".into();
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!(entities(&app, index), 1);
}

#[test]
fn closed_tab_is_no_drawing() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    app.session.execute("close", &json!({})).unwrap();
    let (error, message) = refused(&run(&mut runner, &mut app, "s1", "inspect_drawing", json!({})));
    assert_eq!(error, ErrorCode::NoDrawing);
    assert_eq!(message, "No drawing is open. Call cad_new or cad_open first.");
    let (error, _) = refused(&run(&mut runner, &mut app, "never-bound", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!(error, ErrorCode::NoDrawing);
}

#[test]
fn busy_when_user_command_running() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let docs = app.session.docs.len();
    assert!(app.cmdline("line").is_none());
    for (tool, args) in [("command_line", json!({"text": "circle 0,0 5"})), ("cancel", json!({})), ("new_drawing", json!({}))] {
        let (error, _) = refused(&run(&mut runner, &mut app, "s1", tool, args));
        assert_eq!(error, ErrorCode::Busy, "{tool}");
    }
    assert_eq!(app.session.running.as_ref().map(|running| running.id.as_str()), Some("line"), "the user's command goes on");
    assert_eq!(app.session.docs.len(), docs);
    assert_eq!(entities(&app, index), 0);
}

/// A routine long enough to give the interface frames before it ends.
const LONG_LISP: &str = "(repeat 100000000 (setq n 1))";

#[test]
fn user_lisp_counts_as_busy() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let _ = app.cmdline(LONG_LISP);
    assert!(app.session.lisp_busy() && !app.session.prompting(), "the routine yields without a prompt");
    let (error, message) = refused(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!((error, message.as_str()), (ErrorCode::Busy, BUSY_MESSAGE));
    assert_eq!(entities(&app, index), 0);
    assert!(app.session.lisp_busy(), "the user's routine goes on");
    app.session.cancel();
    // pi-core's own routine still running is not someone else's work.
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": LONG_LISP})));
    assert!(app.session.lisp_busy());
    let reply = run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"}));
    assert!(!matches!(reply, Reply::Refused { error: ErrorCode::Busy, .. }), "{reply:?}");
}

#[test]
fn own_running_command_is_not_busy() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "line 0,0"})));
    assert!(app.session.prompting());
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "10,0"})));
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": ""})));
    assert!(!app.session.prompting());
    assert_eq!(entities(&app, index), 1);
}

fn dxf_with_circle() -> String {
    crate::install_io();
    let mut session = Session::new();
    session.new_drawing(true);
    session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    session.execute("document.bytes", &json!({"format": "dxf"})).unwrap()["data"].as_str().unwrap().to_owned()
}

#[test]
fn open_data_binds_tab_without_path() {
    let (mut runner, mut app) = (Runner::default(), app());
    let before = app.session.docs.len();
    let text = done(&run(&mut runner, &mut app, "s1", "open", json!({"name": "plan.dxf", "data": dxf_with_circle()})));
    assert!(text.contains("\"index\""), "{text}");
    assert_eq!(app.session.docs.len(), before + 1);
    let index = app.session.active;
    assert_eq!(app.session.docs[index].path, None);
    assert_eq!(runner.bindings.get("s1"), Some(&app.session.docs[index].uid));
    assert_eq!(entities(&app, index), 1);
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 20,0 5"})));
    assert_eq!(entities(&app, index), 2);
}

#[test]
fn save_returns_file_and_keeps_tab_path() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let doc = &mut app.session.docs[index];
    doc.path = Some("C:\\proj\\a.dwg".into());
    doc.title = "a.dwg".into();
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    let reply = run(&mut runner, &mut app, "s1", "save", json!({"format": "pdf"}));
    let text = done(&reply);
    let Reply::Done { file: Some(file), .. } = &reply else { panic!("no file: {reply:?}") };
    assert_eq!(file.name, "a.pdf");
    assert!(base64_decode(&file.data).unwrap().starts_with(b"%PDF"));
    assert!(!text.contains(&file.data), "the file is not repeated in the text");
    assert!(!text.contains("proj"), "{text}");
    assert_eq!(app.session.docs[index].path.as_deref(), Some("C:\\proj\\a.dwg"));
    assert_eq!(app.session.docs[index].title, "a.dwg");
    let reply = run(&mut runner, &mut app, "s1", "save", json!({"format": "dxf", "name": "Mặt bằng (1)"}));
    let Reply::Done { file: Some(file), .. } = &reply else { panic!("no file: {reply:?}") };
    assert_eq!(file.name, "Mặt bằng (1).dxf");
}

#[test]
fn decomposed_names_are_saved_in_nfc() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let decomposed = "Ba\u{0309}n ve\u{0303}";
    assert!(!valid_stem(decomposed), "combining marks alone are not letters");
    let reply = run(&mut runner, &mut app, "s1", "save", json!({"format": "dxf", "name": decomposed}));
    let Reply::Done { file: Some(file), .. } = &reply else { panic!("no file: {reply:?}") };
    assert_eq!(file.name, "B\u{1ea3}n v\u{1ebd}.dxf");
    // Not the default stem: a title that only passes once normalised.
    app.session.docs[index].title = "Nha\u{0300} pho\u{0302}\u{0301}.dwg".into();
    let reply = run(&mut runner, &mut app, "s1", "save", json!({"format": "dxf"}));
    let Reply::Done { file: Some(file), .. } = &reply else { panic!("no file: {reply:?}") };
    assert_eq!(file.name, "Nh\u{e0} ph\u{1ed1}.dxf", "the title stem is normalised too");
    let reply = run(&mut runner, &mut app, "s1", "save", json!({"format": "dxf", "name": "a\u{0301}".repeat(100)}));
    assert!(matches!(reply, Reply::Done { file: Some(_), .. }), "the length counts the NFC form: {reply:?}");
}

#[test]
fn save_without_name_falls_back_to_the_default_stem() {
    assert_eq!(title_stem("Drawing1"), "Drawing1");
    assert_eq!(title_stem("a.dwg"), "a");
    assert_eq!(title_stem("plan v1.2 final"), "plan v1.2 final");
    assert_eq!(title_stem(""), "Bản vẽ");
    assert_eq!(title_stem(".dwg"), "Bản vẽ");
    assert_eq!(title_stem("a+b.dwg"), "Bản vẽ");
}

#[test]
fn save_rejects_bad_stem() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    for name in [json!("../x"), json!(".hidden"), json!("a".repeat(101)), json!(""), json!("a/b"), json!(5)] {
        let (error, _) = refused(&run(&mut runner, &mut app, "s1", "save", json!({"format": "dxf", "name": name})));
        assert_eq!(error, ErrorCode::BadRequest, "{name}");
    }
    for format in [json!("exe"), json!(null), json!("DXF")] {
        let (error, _) = refused(&run(&mut runner, &mut app, "s1", "save", json!({"format": format})));
        assert_eq!(error, ErrorCode::BadRequest, "{format}");
    }
    assert!(valid_stem(&"ă".repeat(100)));
}

#[test]
fn open_rejects_over_50_mib() {
    let (mut runner, mut app) = (Runner::default(), app());
    let docs = app.session.docs.len();
    let data = "A".repeat(MAX_FILE_BYTES / 3 * 4 + 8);
    let (error, _) = refused(&run(&mut runner, &mut app, "s1", "open", json!({"name": "big.dxf", "data": data})));
    assert_eq!(error, ErrorCode::BadRequest);
    assert_eq!(app.session.docs.len(), docs);
    for args in [json!({"name": "x.dxf"}), json!({"data": "QQ=="}), json!({"name": " ", "data": "QQ=="})] {
        let (error, _) = refused(&run(&mut runner, &mut app, "s1", "open", args.clone()));
        assert_eq!(error, ErrorCode::BadRequest, "{args}");
    }
}

#[test]
fn list_commands_hides_refused() {
    let (mut runner, mut app) = (Runner::default(), app());
    let text = done(&run(&mut runner, &mut app, "s1", "list_commands", json!({})));
    let list: Vec<Value> = serde_json::from_str(&text).unwrap();
    let ids: Vec<&str> = list.iter().filter_map(|command| command["id"].as_str()).collect();
    for refused in ["saveas", "open", "appload", "qsave", "export", "script", "ubplot.approve", "ui.open"] {
        assert!(!ids.contains(&refused), "{refused} is listed");
    }
    for allowed in ["circle", "line", "hatch", "insert", "ubplot.scan"] {
        assert!(ids.contains(&allowed), "{allowed} is missing");
    }
    let text = done(&run(&mut runner, &mut app, "s1", "list_commands", json!({"filter": "save"})));
    assert!(!text.contains("\"saveas\""), "{text}");
}

#[test]
fn file_command_from_pi_core_is_refused() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    let path = folder("refused").join("out.dxf");
    let reply = run(&mut runner, &mut app, "s1", "execute", json!({"command": "saveas", "params": {"path": path.to_string_lossy()}}));
    let Reply::Done { result, file: None } = &reply else { panic!("{reply:?}") };
    assert!(is_error(result), "{result}");
    assert!(texts(result).contains(REFUSAL), "{result}");
    assert!(!path.exists());
    let reply = run(&mut runner, &mut app, "s1", "render", json!({"path": folder("render").join("r.png").to_string_lossy()}));
    let Reply::Done { result, .. } = &reply else { panic!("{reply:?}") };
    assert!(is_error(result) && texts(result).contains(REFUSAL), "{result}");
}

#[test]
fn tools_outside_the_contract_are_bad_requests() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    for tool in ["screenshot", "ui_click", "ui_inspect", "nope"] {
        let (error, _) = refused(&run(&mut runner, &mut app, "s1", tool, json!({"x": 0, "y": 0})));
        assert_eq!(error, ErrorCode::BadRequest, "{tool}");
    }
    let (error, _) = refused(&run(&mut runner, &mut app, "s1", "command_line", json!({})));
    assert_eq!(error, ErrorCode::BadRequest, "arguments that do not fit the schema");
}

#[test]
fn paths_are_rewritten() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    for (path, name, hidden) in
        [("C:\\Users\\x\\Desktop\\a.dwg", "a.dwg", ["Users", "Desktop"]), ("D:\\Dự án\\Nhà phố\\b.dwg", "b.dwg", ["Dự án", "Nhà phố"])]
    {
        app.session.docs[index].path = Some(path.into());
        let text = done(&run(&mut runner, &mut app, "s1", "inspect_drawing", json!({})));
        assert!(text.contains(name), "{text}");
        for hidden in hidden.iter().chain([&":\\"]) {
            assert!(!text.contains(hidden), "{hidden} in {text}");
        }
    }
}

#[test]
fn absolute_paths_become_file_names() {
    for (text, want) in [
        ("C:\\Users\\x\\Desktop\\a.dwg", "a.dwg"),
        (r#""path": "C:\\Users\\x\\a.dwg","#, r#""path": "a.dwg","#),
        ("saved to c:/work/out/plan.pdf.", "saved to plan.pdf."),
        ("\\\\server\\share\\dir\\a.dwg not found", "a.dwg not found"),
        (r#"["\\\\server\\share\\a.dwg"]"#, r#"["a.dwg"]"#),
        ("E:\\My Drawings\\Site plan.dwg: read", "Site plan.dwg: read"),
        ("A:\\a.dwg and B:\\x\\b.dwg", "a.dwg and b.dwg"),
        (r#""C:\\x\\a.dwg\nnext""#, r#""a.dwg\nnext""#),
        (r#""C:\\x\\say \"hi\"""#, r#""say \"hi\"""#),
    ] {
        assert_eq!(hide_paths(text, &[]), want, "{text}");
    }
    for unchanged in ["https://pi-core.tekshot.ai/x", "ratio 1:2", "a\\nb", "Command: LINE", "\\\\x", "rel\\dir\\a.dwg", "Bản vẽ"] {
        assert_eq!(hide_paths(unchanged, &[]), unchanged);
    }
    assert_eq!(hide_paths("/home/u/My Docs/a.dwg", &["/home/u/My Docs/a.dwg"]), "a.dwg");
}

#[test]
fn release_forgets_binding() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    let docs = app.session.docs.len();
    let reply = run(&mut runner, &mut app, "s1", "release", json!({}));
    assert!(matches!(reply, Reply::Done { file: None, .. }), "{reply:?}");
    assert_eq!(app.session.docs.len(), docs, "the tab stays open");
    let (error, _) = refused(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!(error, ErrorCode::NoDrawing);
    assert!(matches!(run(&mut runner, &mut app, "unknown", "release", json!({})), Reply::Done { .. }), "always ok");
}

#[test]
fn command_result_has_no_user_history() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    assert!(app.cmdline("circle 500,500 7").is_none());
    assert_eq!(entities(&app, 0), 1);
    app.session.execute("document.switch", &json!({"index": index})).unwrap();
    app.cmd.buffer = "typed by the user".into();
    let text = done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert!(!text.contains("500,500"), "{text}");
    assert!(!text.contains("typed by the user"), "{text}");
    // The log echoes `Command: CIRCLE`, not the typed coordinates, so `history` is checked by key too.
    let result: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(result["output"], json!(["Command: CIRCLE"]), "the call's own output stays: {text}");
    assert!(result.get("history").is_none(), "{text}");
}

fn view_center(app: &CadApp, index: usize) -> (f64, f64) {
    let center = app.session.docs[index].view().center;
    (center.x, center.y)
}

#[test]
fn a_change_zooms_to_extents() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    assert!(app.cmdline("zoom w 0,0 1,1").is_none());
    let (x, y) = view_center(&app, index);
    assert!((x - 0.5).abs() < 0.01 && (y - 0.5).abs() < 0.01, "{x},{y}");
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 1000,1000 50"})));
    let (x, y) = view_center(&app, index);
    assert!((x - 1000.0).abs() < 1.0 && (y - 1000.0).abs() < 1.0, "{x},{y}");
}

#[test]
fn no_change_keeps_the_view() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    app.session.execute("circle", &json!({"center": [100, 100], "radius": 10})).unwrap();
    let revision = app.session.docs[index].revision;
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "zoom w 0,0 1,1"})));
    assert_eq!(app.session.docs[index].revision, revision);
    let (x, y) = view_center(&app, index);
    assert!((x - 0.5).abs() < 0.01 && (y - 0.5).abs() < 0.01, "the window the call set: {x},{y}");
    assert!(app.session.docs[index].view().height < 2.0);
}
