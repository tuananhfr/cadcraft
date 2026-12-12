use std::collections::BTreeSet;

use super::*;
use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::base64_decode;
use cadcraft_engine::doc::Handle;
use cadcraft_engine::remote::REFUSAL;
use cadcraft_ui_egui::Services;

fn app() -> CadApp {
    crate::install_io();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.session.new_drawing(true);
    app
}

use crate::picore::protocol::{PROTOCOL_1, PROTOCOL_2, PROTOCOL_3, PROTOCOL_4, PROTOCOL_5, PROTOCOL_6, TurnStatus};
use cadcraft_ui_egui::{AiDiscard, AiTurnStatus};

fn request(session: &str, tool: &str, args: Value, drawing: Option<String>) -> Request {
    Request {
        id: "r".into(),
        session: session.into(),
        tool: tool.into(),
        arguments: args,
        drawing,
        background: false,
        turn: None,
        confirm: Vec::new(),
        drawing_key: None,
        check: None,
        expected_revision: None,
        draft: None,
        inline: false,
    }
}

/// A protocol-1 request, with the chat's binding.
fn run(runner: &mut Runner, app: &mut CadApp, session: &str, tool: &str, args: Value) -> Reply {
    runner.run(app, &egui::Context::default(), PROTOCOL_1, &request(session, tool, args, None)).reply
}

/// A protocol-2 request for the tab `drawing`, or the active tab.
fn run2(runner: &mut Runner, app: &mut CadApp, tool: &str, args: Value, drawing: Option<u64>) -> Answer {
    runner.run(app, &egui::Context::default(), PROTOCOL_2, &request("s1", tool, args, drawing.map(|uid| uid.to_string())))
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

/// The saved file of a successful reply: its name and bytes.
fn saved(reply: &Reply) -> (String, Vec<u8>) {
    done(reply);
    let Reply::Done { file: Some(file), .. } = reply else { panic!("no file: {reply:?}") };
    (file.name.clone(), base64_decode(&file.data).unwrap())
}

#[test]
fn save_as_xlsx_returns_the_table_the_agent_gave() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    let args = json!({
        "format": "xlsx",
        "name": "Thống kê cửa",
        "title": "Cửa",
        "columns": ["Loại", "Số lượng", "Diện tích (m2)", "Có kính"],
        "rows": [["D1 900×2100", 3, 1.89, true], ["Cửa sổ S1", 2, null, false]],
    });
    let (name, bytes) = saved(&run(&mut runner, &mut app, "s1", "save", args));
    assert_eq!(name, "Thống kê cửa.xlsx");
    let opened = cadcraft_engine::cmd::clipboard::xlsx::read(&bytes, None, None).unwrap();
    assert_eq!(opened.sheets, vec!["Cửa".to_string()]);
    let shown: Vec<Vec<String>> = opened.table.cells.iter().map(|r| r.iter().map(|c| c.display.clone()).collect()).collect();
    assert_eq!(shown[0], ["Loại", "Số lượng", "Diện tích (m2)", "Có kính"]);
    assert_eq!(shown[1], ["D1 900×2100", "3", "1.89", "Có"]);
    assert_eq!(shown[2][..2], ["Cửa sổ S1", "2"]);
}

#[test]
fn save_as_docx_without_content_reports_the_drawings_blocks() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    // An empty drawing has nothing to report: the agent is told to give the rows itself.
    let reply = run(&mut runner, &mut app, "s1", "save", json!({"format": "docx"}));
    let Reply::Done { result, file: None } = &reply else { panic!("{reply:?}") };
    assert!(is_error(result) && texts(result).contains("columns and rows"), "{result}");
    let s = &mut app.session;
    s.execute("attdef", &json!({"tag": "LOAI", "default": "", "at": [0, 0], "height": 0.5})).unwrap();
    s.execute("circle", &json!({"center": [0, 0], "radius": 1})).unwrap();
    let handles: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    s.execute("block", &json!({"name": "CUA", "base": [0, 0], "handles": handles, "keep": "delete"})).unwrap();
    for x in [0.0, 10.0] {
        s.execute("insert", &json!({"name": "CUA", "at": [x, 0], "attribs": {"LOAI": "D1"}})).unwrap();
    }
    let (name, bytes) = saved(&run(&mut runner, &mut app, "s1", "save", json!({"format": "docx", "name": "Bao cao"})));
    assert_eq!(name, "Bao cao.docx");
    assert!(bytes.starts_with(b"PK"));
    // The parts are stored, not compressed: the text reads straight from the bytes.
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("word/document.xml") && text.contains("Thống kê khối và thuộc tính"), "{text}");
    assert!(text.contains(">CUA<") && text.contains(">D1<") && text.contains(">2<"), "{text}");
    assert!(app.session.docs[app.session.active].path.is_none(), "nothing written for the tab");
}

#[test]
fn office_content_is_checked() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    for args in [
        json!({"format": "dxf", "rows": [[1]]}),
        json!({"format": "xlsx", "text": "ghi chú", "rows": [[1]]}),
        json!({"format": "xlsx", "title": "Chỉ có tên"}),
        json!({"format": "xlsx", "rows": [[{"a": 1}]]}),
        json!({"format": "docx", "columns": "A,B"}),
        json!({"format": "docx", "rows": [1, 2]}),
    ] {
        let (error, _) = refused(&run(&mut runner, &mut app, "s1", "save", args.clone()));
        assert_eq!(error, ErrorCode::BadRequest, "{args}");
    }
    // A Word document of text alone is fine.
    let (name, bytes) = saved(&run(&mut runner, &mut app, "s1", "save", json!({"format": "docx", "title": "Ghi chú", "text": ["Một", "Hai"]})));
    assert!(name.ends_with(".docx"));
    assert!(String::from_utf8_lossy(&bytes).contains(">Hai<"));
}

/// A `save` on the active tab at `protocol`.
fn save_at(runner: &mut Runner, app: &mut CadApp, protocol: u32, args: Value) -> Reply {
    runner.run(app, &egui::Context::default(), protocol, &request("s1", "save", args, None)).reply
}

/// A tab with a circle and a layout `KT-101`; returns its save stem.
fn with_sheet(app: &mut CadApp) -> String {
    app.session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    app.session.execute("layout.new", &json!({"name": "KT-101"})).unwrap();
    title_stem(&app.session.state().unwrap().title)
}

#[test]
fn save_prints_a_layout() {
    let (mut runner, mut app) = (Runner::default(), app());
    let stem = with_sheet(&mut app);
    let reply = save_at(&mut runner, &mut app, PROTOCOL_4, json!({"format": "pdf", "layout": "KT-101"}));
    let text = done(&reply);
    let Reply::Done { file: Some(file), .. } = &reply else { panic!("no file: {reply:?}") };
    assert_eq!(file.name, format!("{stem}.pdf"));
    assert!(base64_decode(&file.data).unwrap().starts_with(b"%PDF"));
    assert!(text.contains("KT-101"), "{text}");
    assert!(!text.contains(&file.data), "the file is not repeated in the text");
}

#[test]
fn save_layout_needs_pdf() {
    let (mut runner, mut app) = (Runner::default(), app());
    let stem = with_sheet(&mut app);
    let (error, message) = refused(&save_at(&mut runner, &mut app, PROTOCOL_4, json!({"format": "dwg", "layout": "KT-101"})));
    assert_eq!((error, message.as_str()), (ErrorCode::BadRequest, "`layout` needs format pdf."));
    // pi-core sends `layout` only to a protocol-4 app; an older request saves as before.
    let reply = save_at(&mut runner, &mut app, PROTOCOL_3, json!({"format": "dwg", "layout": "KT-101"}));
    let Reply::Done { file: Some(file), .. } = &reply else { panic!("no file: {reply:?}") };
    assert_eq!(file.name, format!("{stem}.dwg"));
}

#[test]
fn save_unknown_layout_is_an_error_result() {
    let (mut runner, mut app) = (Runner::default(), app());
    with_sheet(&mut app);
    let reply = save_at(&mut runner, &mut app, PROTOCOL_4, json!({"format": "pdf", "layout": "NOPE"}));
    let text = error_text(&reply);
    assert!(text.contains("NOPE"), "{text}");
    assert!(matches!(reply, Reply::Done { file: None, .. }), "{reply:?}");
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

/// Tab A (index 0, made active) and tab B (index 1) of [`app`]; returns their uids.
fn two_tabs(app: &mut CadApp) -> (u64, u64) {
    assert_eq!(app.session.docs.len(), 2);
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    (app.session.docs[0].uid, app.session.docs[1].uid)
}

fn running_id(app: &CadApp) -> Option<&str> {
    app.session.running.as_ref().map(|running| running.id.as_str())
}

#[test]
fn background_run_keeps_the_users_prompt_and_view() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    assert!(app.cmdline("zoom w 0,0 100,100").is_none());
    app.session.execute("circle", &json!({"center": [50, 50], "radius": 5})).unwrap();
    let selected = app.session.docs[0].selection.clone();
    assert!(app.cmdline("line").is_none());
    assert!(app.cmdline("10,10").is_none());
    let prompt = app.session.current_prompt();
    assert_eq!(prompt.as_ref().and_then(|prompt| prompt.base), Some(cadcraft_engine::geom::Vec2::new(10.0, 10.0)), "the rubber band's origin");
    let (view, last_point) = (app.session.docs[0].view(), app.session.last_point);
    let answer = run2(&mut runner, &mut app, "command_line", json!({"text": "circle 0,0 5"}), Some(b));
    done(&answer.reply);
    assert_eq!(answer.drawing, Some(b));
    assert_eq!(app.session.active, 0, "the user still looks at A");
    assert_eq!(running_id(&app), Some("line"), "the user's LINE goes on");
    assert_eq!(app.session.current_prompt(), prompt);
    assert_eq!(app.session.docs[0].view(), view);
    assert_eq!(app.session.docs[0].selection, selected);
    assert_eq!(app.session.last_point, last_point);
    assert_eq!((entities(&app, 0), entities(&app, 1)), (1, 1), "B has the circle");
    // The user finishes the line they started, relative to their own last point.
    assert!(app.cmdline("@20,0").is_none());
    assert!(app.cmdline("").is_none());
    assert_eq!(entities(&app, 0), 2);
    let text = done(&run2(&mut runner, &mut app, "query_entities", json!({"type": "LINE"}), Some(a)).reply);
    assert!(text.contains("30"), "the line ends at 30,10: {text}");
}

#[test]
fn list_drawings_lists_tabs_in_order_with_viewing() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    app.session.docs[1].title = "Mặt bằng.dwg".into();
    app.session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    let answer = run2(&mut runner, &mut app, "list_drawings", json!({}), None);
    assert_eq!(answer.drawing, None);
    let list: Value = serde_json::from_str(&done(&answer.reply)).unwrap();
    let title = app.session.docs[0].title.clone();
    let key = |index: usize| app.session.docs[index].doc.agent.key.clone();
    assert!(key(0).is_some() && key(0) != key(1), "every tab has its own drawing key");
    assert_eq!(
        list,
        json!({"drawings": [
            {"id": a.to_string(), "title": title, "modified": true, "viewing": true, "key": key(0)},
            {"id": b.to_string(), "title": "Mặt bằng.dwg", "modified": false, "viewing": false, "key": key(1)},
        ]})
    );
    let mut empty = CadApp::new(Session::empty(), Services::default());
    let list: Value = serde_json::from_str(&done(&run2(&mut runner, &mut empty, "list_drawings", json!({}), None).reply)).unwrap();
    assert_eq!(list, json!({"drawings": []}));
    let (error, _) = refused(&run(&mut runner, &mut app, "s1", "list_drawings", json!({})));
    assert_eq!(error, ErrorCode::BadRequest, "protocol 1 has no list_drawings");
}

#[test]
fn a_request_without_drawing_runs_on_the_active_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, _) = two_tabs(&mut app);
    let answer = run2(&mut runner, &mut app, "command_line", json!({"text": "circle 0,0 5"}), None);
    done(&answer.reply);
    assert_eq!(answer.drawing, Some(a));
    assert_eq!((entities(&app, 0), entities(&app, 1)), (1, 0));
    let mut empty = CadApp::new(Session::empty(), Services::default());
    let answer = run2(&mut runner, &mut empty, "command_line", json!({"text": "circle 0,0 5"}), None);
    assert_eq!(refused(&answer.reply), (ErrorCode::NoDrawing, NO_DRAWING_MESSAGE.to_owned()));
}

#[test]
fn a_request_names_a_closed_tab_gets_no_drawing() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    app.session.execute("document.switch", &json!({"index": 1})).unwrap();
    app.session.execute("close", &json!({})).unwrap();
    let answer = run2(&mut runner, &mut app, "command_line", json!({"text": "circle 0,0 5"}), Some(b));
    assert_eq!(refused(&answer.reply), (ErrorCode::NoDrawing, NO_DRAWING_MESSAGE.to_owned()));
    assert_eq!(answer.drawing, None);
    let named = request("s1", "inspect_drawing", json!({}), Some("x1".into()));
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_2, &named);
    assert_eq!(refused(&answer.reply).0, ErrorCode::NoDrawing);
    assert_eq!(entities(&app, 0), 0);
}

#[test]
fn res_carries_the_tab_it_ran_on() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    assert_eq!(run2(&mut runner, &mut app, "inspect_drawing", json!({}), Some(b)).drawing, Some(b));
    assert_eq!(run2(&mut runner, &mut app, "render", json!({"width": 32, "height": 32}), None).drawing, Some(a));
    let saved = run2(&mut runner, &mut app, "save", json!({"format": "dxf"}), Some(b));
    assert!(matches!(saved.reply, Reply::Done { file: Some(_), .. }), "{saved:?}");
    assert_eq!(saved.drawing, Some(b));
    assert_eq!(run2(&mut runner, &mut app, "save", json!({"format": "exe"}), Some(b)).drawing, None, "a refusal names no tab");
    assert_eq!(run2(&mut runner, &mut app, "list_commands", json!({}), None).drawing, None);
}

#[test]
fn new_drawing_while_the_user_is_mid_command_is_busy() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    assert!(app.cmdline("line").is_none());
    for (tool, args) in [("new_drawing", json!({})), ("open", json!({"name": "plan.dxf", "data": dxf_with_circle()}))] {
        let answer = run2(&mut runner, &mut app, tool, args, None);
        assert_eq!(refused(&answer.reply), (ErrorCode::Busy, BUSY_MESSAGE.to_owned()), "{tool}");
    }
    assert_eq!(app.session.docs.len(), 2);
    assert_eq!((app.session.active, running_id(&app)), (0, Some("line")));
}

#[test]
fn new_drawing_switches_to_the_new_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    let answer = run2(&mut runner, &mut app, "new_drawing", json!({"metric": true}), None);
    done(&answer.reply);
    assert_eq!(app.session.active, 2);
    assert_eq!(answer.drawing, Some(app.session.docs[2].uid));
    let answer = run2(&mut runner, &mut app, "open", json!({"name": "plan.dxf", "data": dxf_with_circle()}), None);
    done(&answer.reply);
    assert_eq!(app.session.active, 3);
    assert_eq!(answer.drawing, Some(app.session.docs[3].uid));
    assert_eq!(entities(&app, 3), 1);
}

#[test]
fn busy_only_for_the_users_work_on_the_target_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    assert!(app.cmdline("line").is_none());
    for drawing in [Some(a), None] {
        let answer = run2(&mut runner, &mut app, "command_line", json!({"text": "circle 0,0 5"}), drawing);
        assert_eq!(refused(&answer.reply), (ErrorCode::Busy, BUSY_MESSAGE.to_owned()), "{drawing:?}");
    }
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": "circle 0,0 5"}), Some(b)).reply);
    assert_eq!((entities(&app, 0), entities(&app, 1)), (0, 1));
    assert_eq!(running_id(&app), Some("line"));
}

#[test]
fn a_routine_in_progress_keeps_background_requests_waiting() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    let _ = app.cmdline(LONG_LISP);
    assert!(app.session.lisp_running());
    let answer = run2(&mut runner, &mut app, "command_line", json!({"text": "circle 0,0 5"}), Some(b));
    assert_eq!(refused(&answer.reply), (ErrorCode::Busy, BUSY_MESSAGE.to_owned()));
    assert_eq!(entities(&app, 1), 0);
    assert!(app.session.lisp_busy(), "the user's routine goes on");
    app.session.cancel();
}

#[test]
fn a_prompt_left_on_a_background_tab_is_cancelled_with_the_exact_text() {
    assert_eq!(
        BACKGROUND_PROMPT_MESSAGE,
        "The command stopped at a prompt on a drawing the user is not looking at, so it was cancelled. Send the whole command in one cad_command."
    );
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    for (text, user_command) in [("line 0,0 10,0", None), ("line 20,0 30,0", Some("circle")), (LONG_LISP, None)] {
        if let Some(command) = user_command {
            assert!(app.cmdline(command).is_none());
        }
        let answer = run2(&mut runner, &mut app, "command_line", json!({"text": text}), Some(b));
        let Reply::Done { result, file: None } = &answer.reply else { panic!("{answer:?}") };
        assert!(is_error(result), "{result}");
        assert_eq!(texts(result), BACKGROUND_PROMPT_MESSAGE);
        assert_eq!(answer.drawing, Some(b));
        assert_eq!(app.session.active, 0);
        assert_eq!(running_id(&app), user_command, "{text}");
        assert!(!app.session.lisp_running(), "{text}");
        app.session.cancel();
    }
    assert!(!app.session.prompting());
    // Each cancelled LINE kept the segment it had drawn, as Esc does.
    assert_eq!(entities(&app, 1), 2);
}

#[test]
fn the_active_tab_may_keep_the_agents_own_prompt() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, _) = two_tabs(&mut app);
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": "line 0,0"}), None).reply);
    assert!(app.session.prompting(), "pi-core's own LINE waits for its next point");
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": "10,0"}), Some(a)).reply);
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": ""}), None).reply);
    assert!(!app.session.prompting());
    assert_eq!(entities(&app, 0), 1);
}

#[test]
fn zoom_extents_only_for_the_tab_in_view() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    for index in [1, 0] {
        app.session.execute("document.switch", &json!({"index": index})).unwrap();
        assert!(app.cmdline("zoom w 0,0 1,1").is_none());
    }
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": "circle 1000,1000 50"}), Some(b)).reply);
    let (x, y) = view_center(&app, 1);
    assert!((x - 0.5).abs() < 0.01 && (y - 0.5).abs() < 0.01, "B is not in view, so it keeps its view: {x},{y}");
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": "circle 1000,1000 50"}), Some(a)).reply);
    let (x, y) = view_center(&app, 0);
    assert!((x - 1000.0).abs() < 1.0 && (y - 1000.0).abs() < 1.0, "A is in view: {x},{y}");
}

#[test]
fn render_answers_with_a_job() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, _) = two_tabs(&mut app);
    app.session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    let answer = run3(&mut runner, &mut app, "s1", "render", json!({"width": 64, "height": 64}), Some(a));
    assert_eq!(answer.drawing, Some(a));
    let job = answer.render.expect("a render job");
    let content = cadcraft_mcp::render_content(job.run());
    let items = content["content"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{content}");
    assert_eq!(items[0]["type"], "image", "{content}");
}

#[test]
fn render_on_another_tab_is_still_refused_at_once() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let title = app.session.docs[index].title.clone();
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_1, &request("s1", "render", json!({"width": 64, "height": 64}), None));
    assert!(answer.render.is_none());
    let (error, message) = refused(&answer.reply);
    assert_eq!(error, ErrorCode::OtherTab);
    assert_eq!(message, format!("The user is on another drawing in UbotCAD; ask them to switch back to the tab \"{title}\"."));
}

#[test]
fn protocol_1_keeps_binding_and_other_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = bound(&mut runner, &mut app);
    let uid = app.session.docs[index].uid;
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    // A protocol-1 connection never targets a tab, even if a frame names one.
    let named = request("s1", "command_line", json!({"text": "circle 0,0 5"}), Some(uid.to_string()));
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_1, &named);
    assert_eq!(answer.drawing, None);
    assert_eq!(refused(&answer.reply).0, ErrorCode::OtherTab);
    assert_eq!((entities(&app, 0), entities(&app, index)), (0, 0));
    app.session.execute("document.switch", &json!({"index": index})).unwrap();
    done(&run(&mut runner, &mut app, "s1", "command_line", json!({"text": "circle 0,0 5"})));
    assert_eq!(entities(&app, index), 1);
    assert!(matches!(run(&mut runner, &mut app, "s1", "release", json!({})), Reply::Done { .. }));
    assert_eq!(refused(&run(&mut runner, &mut app, "s1", "inspect_drawing", json!({}))).0, ErrorCode::NoDrawing);
}

/// A protocol-3 request of `session` for the tab `drawing`, or the active tab.
fn run3(runner: &mut Runner, app: &mut CadApp, session: &str, tool: &str, args: Value, drawing: Option<u64>) -> Answer {
    runner.run(app, &egui::Context::default(), PROTOCOL_3, &request(session, tool, args, drawing.map(|uid| uid.to_string())))
}

fn circle_at(x: f64) -> Value {
    json!({"command": "circle", "params": {"center": [x, 0], "radius": 5}})
}

fn model(app: &CadApp, index: usize) -> BTreeSet<Handle> {
    app.session.docs[index].doc.model.iter().map(|entity| entity.handle).collect()
}

/// The world rectangle the tab shows.
fn shown(app: &CadApp, index: usize) -> ((f64, f64), (f64, f64)) {
    let view = app.session.docs[index].view();
    let (width, height) = app.session.viewport_px;
    let half = (view.height * width / height / 2.0, view.height / 2.0);
    ((view.center.x - half.0, view.center.y - half.1), (view.center.x + half.0, view.center.y + half.1))
}

#[test]
fn protocol_3_execute_opens_a_group_and_turn_end_closes_it() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    for x in [0.0, 20.0] {
        done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(x), None).reply);
        assert_eq!(app.session.docs[index].ai_group.as_deref(), Some("s1"));
    }
    runner.turn_end(&mut app, "s2", None, false);
    assert_eq!(app.session.docs[index].ai_group.as_deref(), Some("s1"), "another session's turn_end");
    runner.turn_end(&mut app, "s1", None, false);
    assert_eq!(app.session.docs[index].ai_group, None);
    assert_eq!(entities(&app, index), 2);
    assert_eq!(app.session.docs[index].undo.len(), 1);
    app.session.undo().unwrap();
    assert_eq!(entities(&app, index), 0, "one undo removes the turn");
}

#[test]
fn protocol_2_does_not_group() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    for x in [0.0, 20.0] {
        done(&run2(&mut runner, &mut app, "execute", circle_at(x), None).reply);
    }
    runner.turn_end(&mut app, "s1", None, false);
    assert_eq!(app.session.docs[index].ai_group, None);
    assert_eq!(app.session.docs[index].undo.len(), 2);
    assert!(app.ai_turns.is_empty(), "protocol 2 keeps no turn");
}

#[test]
fn apply_zooms_to_its_bbox_on_protocol_3() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    assert!(app.cmdline("zoom w 0,0 100,100").is_none());
    let grid = json!({"command": "arch.apply", "params": {"ops": [{"op": "grid", "xs": [50000, 56000], "ys": [50000, 54000]}]}});
    let result: Value = serde_json::from_str(&done(&run3(&mut runner, &mut app, "s1", "execute", grid, None).reply)).unwrap();
    let corner = |i: usize| (result["bbox"][i][0].as_f64().unwrap(), result["bbox"][i][1].as_f64().unwrap());
    let ((x0, y0), (x1, y1)) = (corner(0), corner(1));
    let (mx, my) = ((x1 - x0) * 0.1, (y1 - y0) * 0.1);
    let ((left, bottom), (right, top)) = shown(&app, index);
    let eps = 1e-6 * (x1 - x0).max(y1 - y0);
    assert!(
        left <= x0 - mx + eps && bottom <= y0 - my + eps && right >= x1 + mx - eps && top >= y1 + my - eps,
        "{} not in {:?}",
        result["bbox"],
        shown(&app, index)
    );
    let view = app.session.docs[index].view();
    let inside = json!({"command": "arch.apply", "params": {"ops": [{"op": "text", "at": [view.center.x, view.center.y], "text": "A"}]}});
    done(&run3(&mut runner, &mut app, "s1", "execute", inside, None).reply);
    assert_eq!(app.session.docs[index].view(), view, "a batch already in view keeps the view");
}

#[test]
fn protocol_2_keeps_zoom_extents() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    assert!(app.cmdline("zoom w 0,0 1,1").is_none());
    done(&run2(&mut runner, &mut app, "command_line", json!({"text": "circle 1000,1000 50"}), None).reply);
    let (x, y) = view_center(&app, index);
    assert!((x - 1000.0).abs() < 1.0 && (y - 1000.0).abs() < 1.0, "protocol 2 zooms to extents: {x},{y}");
    assert!(app.cmdline("zoom w 0,0 1,1").is_none());
    let circle = json!({"command": "circle", "params": {"center": [2000, 2000], "radius": 50}});
    done(&run3(&mut runner, &mut app, "s1", "execute", circle, None).reply);
    let (x, y) = view_center(&app, index);
    assert!((x - 0.5).abs() < 0.01 && (y - 0.5).abs() < 0.01, "protocol 3 zooms only to a batch: {x},{y}");
}

#[test]
fn background_new_drawing_keeps_active_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, _) = two_tabs(&mut app);
    assert!(app.cmdline("line").is_none());
    assert!(app.cmdline("10,10").is_none());
    for (tool, args) in [("new_drawing", json!({"metric": true})), ("open", json!({"name": "plan.dxf", "data": dxf_with_circle()}))] {
        let docs = app.session.docs.len();
        let background = Request { background: true, ..request("s1", tool, args, None) };
        let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_3, &background);
        done(&answer.reply);
        assert_eq!(app.session.docs.len(), docs + 1, "{tool}");
        assert_eq!(app.session.state().unwrap().uid, a, "{tool}: the user still looks at their tab");
        assert_eq!(answer.drawing, Some(app.session.docs[docs].uid), "{tool}: res.drawing names the new tab");
        assert_eq!(running_id(&app), Some("line"), "{tool}: the user's LINE goes on");
    }
    app.session.cancel();
    let answer = run2(&mut runner, &mut app, "new_drawing", json!({}), None);
    done(&answer.reply);
    assert_eq!(app.session.state().unwrap().uid, answer.drawing.unwrap(), "protocol 2 switches to the new tab");
}

#[test]
fn highlight_holds_this_turns_new_and_changed_handles() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let uid = app.session.docs[index].uid;
    app.session.execute("line", &json!({"points": [[0, 0], [100, 0]]})).unwrap();
    let line = *model(&app, index).iter().next().unwrap();
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(500.0), None).reply);
    let circle = *model(&app, index).iter().find(|handle| **handle != line).unwrap();
    let moved = json!({"command": "move", "params": {"handles": [line.hex()], "delta": [0, 50]}});
    done(&run3(&mut runner, &mut app, "s1", "execute", moved, None).reply);
    done(&run3(&mut runner, &mut app, "s1", "inspect_drawing", json!({}), None).reply);
    let highlighted = |app: &CadApp| {
        assert_eq!(app.ai_turns.len(), 1, "one turn");
        let turn = &app.ai_turns[0];
        assert_eq!((turn.uid, turn.root.as_str()), (uid, "s1"));
        let summary = turn.ledger.summary();
        summary.added.iter().chain(&summary.changed).copied().collect::<BTreeSet<_>>()
    };
    assert_eq!(highlighted(&app), BTreeSet::from([circle, line]));
    runner.turn_end(&mut app, "s1", None, false);
    runner.observe(&mut app);
    assert_eq!(highlighted(&app), BTreeSet::from([circle, line]), "the turn stays after its end");
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(900.0), None).reply);
    let second = *model(&app, index).iter().find(|handle| ![line, circle].contains(handle)).unwrap();
    assert_eq!(highlighted(&app), BTreeSet::from([second]), "the next turn's first edit keeps the ended one");
    runner.observe(&mut app);
    app.start("line");
    runner.observe(&mut app);
    assert_eq!(highlighted(&app), BTreeSet::from([second]), "the user's LINE keeps the turn");
    app.session.cancel();
}

#[test]
fn reconnect_and_tab_close_end_the_group() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(0.0), Some(a)).reply);
    done(&run3(&mut runner, &mut app, "s2", "execute", circle_at(0.0), Some(b)).reply);
    assert_eq!(app.session.active, 0, "the request on B ran in the background");
    assert_eq!(app.session.docs[0].ai_group.as_deref(), Some("s1"));
    assert_eq!(app.session.docs[1].ai_group.as_deref(), Some("s2"));
    runner.turns_cut(&mut app);
    assert_eq!((app.session.docs[0].ai_group.as_deref(), app.session.docs[1].ai_group.as_deref()), (None, None));
    assert_eq!((app.session.docs[0].undo.len(), app.session.docs[1].undo.len()), (1, 1));
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(20.0), Some(b)).reply);
    assert_eq!(app.session.docs[1].ai_group.as_deref(), Some("s1"));
    assert!(app.ai_turns.iter().any(|turn| turn.uid == b && turn.root == "s1"));
    app.session.execute("document.switch", &json!({"index": 1})).unwrap();
    app.session.execute("close", &json!({})).unwrap();
    assert!(app.session.docs.iter().all(|doc| doc.uid != b));
    assert!(!app.session.ai_group_end(b, "s1"), "the group went with its tab");
    runner.turn_end(&mut app, "s1", None, false);
    runner.observe(&mut app);
    assert!(app.ai_turns.iter().all(|turn| turn.uid != b), "the turns of the closed tab are gone");
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(40.0), None).reply);
    assert_eq!(app.session.state().unwrap().uid, a);
    assert_eq!(app.session.state().unwrap().ai_group.as_deref(), Some("s1"));
}

#[test]
fn apply_in_a_layout_keeps_the_sheet_view() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    app.session.execute("layout.set", &json!({"name": "Layout1"})).unwrap();
    let sheet = app.session.docs[index].view();
    let grid = json!({"command": "arch.apply", "params": {"ops": [{"op": "grid", "xs": [50000, 56000], "ys": [50000, 54000]}]}});
    done(&run3(&mut runner, &mut app, "s1", "execute", grid, None).reply);
    assert_eq!(app.session.docs[index].view(), sheet, "the batch is in model space: the sheet stays where the user left it");
}

#[test]
fn a_read_only_execute_opens_no_group() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let read = |command: &str| json!({"command": command, "params": {}});
    for command in ["drawing.profile", "drawing.query", "drawing.check"] {
        done(&run3(&mut runner, &mut app, "s1", "execute", read(command), None).reply);
        assert_eq!(app.session.docs[index].ai_group, None, "{command}");
    }
    assert!(app.ai_turns.is_empty());
    done(&run3(&mut runner, &mut app, "s2", "execute", circle_at(0.0), None).reply);
    done(&run3(&mut runner, &mut app, "s1", "execute", read("drawing.profile"), None).reply);
    assert_eq!(app.session.docs[index].ai_group.as_deref(), Some("s2"), "a read leaves another session's group open");
    assert_eq!(app.ai_turns.iter().map(|turn| turn.root.as_str()).collect::<Vec<_>>(), vec!["s2"]);
}

#[test]
fn a_request_long_after_the_last_one_starts_a_new_highlight() {
    use std::time::{Duration, Instant};

    let mut app = app();
    let index = app.session.active;
    let uid = app.session.docs[index].uid;
    let draw = |app: &mut CadApp, x: f64, at: Instant| {
        let before = app.session.docs[index].doc.clone();
        turn::begin_edit(app, uid, "s1", false, at);
        app.session.execute("circle", &json!({"center": [x, 0], "radius": 5})).unwrap();
        turn::record_edit(app, uid, "s1", &before, at);
        app.ai_turns.iter().map(|turn| (turn.status, turn.ledger.summary().added.len())).collect::<Vec<_>>()
    };
    let start = Instant::now();
    assert_eq!(draw(&mut app, 0.0, start), vec![(AiTurnStatus::Open, 1)]);
    // pi-core lost this turn's `turn_end`.
    let later = start + Duration::from_secs(30);
    assert_eq!(draw(&mut app, 20.0, later), vec![(AiTurnStatus::Open, 2)], "the same turn adds to it");
    assert_eq!(
        draw(&mut app, 40.0, later + turn::TURN_GAP + Duration::from_secs(1)),
        vec![(AiTurnStatus::Open, 1)],
        "a request that late ends the first turn, and the chat's next turn on the tab keeps it"
    );
}

#[test]
fn reads_do_not_change_the_drawing() {
    assert!(!changes_drawing("query_entities", &json!({})));
    assert!(!changes_drawing("render", &json!({"width": 64})));
    assert!(!changes_drawing("execute", &json!({"command": "drawing.profile"})));
    assert!(changes_drawing("execute", &json!({"command": "arch.apply", "params": {}})));
    assert!(changes_drawing("command_line", &json!({"text": "LINE"})));
}

/// A protocol-4 `execute` of `session` on the active tab, part of `root`'s turn.
fn run4(runner: &mut Runner, app: &mut CadApp, session: &str, root: &str, args: Value) -> Answer {
    let request = Request { turn: Some(root.to_owned()), ..request(session, "execute", args, None) };
    runner.run(app, &egui::Context::default(), PROTOCOL_4, &request)
}

#[test]
fn delegates_of_one_chat_share_a_turn() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    for (session, x) in [("c1", 0.0), ("c2", 20.0)] {
        done(&run4(&mut runner, &mut app, session, "root", circle_at(x)).reply);
        assert_eq!(app.session.docs[index].ai_group.as_deref(), Some("root"), "{session}");
    }
    assert_eq!(app.ai_turns.len(), 1);
    assert_eq!(app.ai_turns[0].root, "root");
    assert_eq!(app.ai_turns[0].ledger.summary().added.len(), 2);
    runner.turn_end(&mut app, "root", None, false);
    assert_eq!(app.session.docs[index].ai_group, None);
    assert_eq!(app.session.docs[index].undo.len(), 1, "one undo group");
}

#[test]
fn turn_end_of_the_root_sets_the_status() {
    let (mut runner, mut app) = (Runner::default(), app());
    done(&run4(&mut runner, &mut app, "c1", "root", circle_at(0.0)).reply);
    assert_eq!(app.ai_turns[0].status, AiTurnStatus::Open);
    runner.turn_end(&mut app, "root", Some(TurnStatus::Aborted), false);
    assert_eq!(app.ai_turns[0].status, AiTurnStatus::Aborted);
}

#[test]
fn turn_end_of_a_child_does_not_end_the_root_turn() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&run4(&mut runner, &mut app, "c1", "root", circle_at(0.0)).reply);
    runner.turn_end(&mut app, "c1", None, false);
    assert_eq!(app.ai_turns[0].status, AiTurnStatus::Open);
    assert_eq!(app.session.docs[index].ai_group.as_deref(), Some("root"));
}

#[test]
fn a_users_line_keeps_the_turn() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(0.0), None).reply);
    for text in ["line", "0,100", "100,100", ""] {
        assert!(app.cmdline(text).is_none(), "{text}");
        runner.observe(&mut app);
    }
    assert_eq!(entities(&app, index), 2);
    assert_eq!(app.ai_turns.len(), 1, "the turn is still there");
    assert_eq!(app.ai_turns[0].ledger.summary().added.len(), 1);
}

#[test]
fn keep_clears_the_turn() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(0.0), None).reply);
    runner.turn_end(&mut app, "s1", None, false);
    app.ai_turn_keep(0);
    runner.observe(&mut app);
    assert!(app.ai_turns.is_empty());
    assert_eq!(entities(&app, index), 1, "the AI's circle stays");
    assert!(app.ai_discards.is_empty(), "keeping tells pi-core nothing");
}

#[test]
fn discard_removes_the_ai_objects_and_queues_a_notice() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let uid = app.session.docs[index].uid;
    done(&run4(&mut runner, &mut app, "c1", "root", circle_at(0.0)).reply);
    runner.turn_end(&mut app, "root", None, false);
    let report = app.ai_turn_discard(0).unwrap();
    assert_eq!(report.objects, 1);
    assert_eq!(entities(&app, index), 0);
    assert!(app.ai_turns.is_empty());
    assert_eq!(app.ai_discards, vec![AiDiscard { session: "root".into(), drawing: uid.to_string(), objects: 1, partial: false }]);
    app.ai_discards.clear();
    done(&run3(&mut runner, &mut app, "s1", "execute", circle_at(0.0), None).reply);
    runner.turn_end(&mut app, "s1", None, false);
    app.ai_turn_discard(0).unwrap();
    assert_eq!(entities(&app, index), 0);
    assert!(app.ai_discards.is_empty(), "a turn without `req.turn` is not told to pi-core");
}

#[test]
fn a_ninth_turn_drops_the_oldest() {
    let (mut runner, mut app) = (Runner::default(), app());
    for i in 0..9 {
        let session = format!("r{i}");
        done(&run3(&mut runner, &mut app, &session, "execute", circle_at(f64::from(i) * 20.0), None).reply);
        runner.turn_end(&mut app, &session, None, false);
    }
    let roots: Vec<&str> = app.ai_turns.iter().map(|turn| turn.root.as_str()).collect();
    assert_eq!(roots, vec!["r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8"]);
    assert_eq!(entities(&app, app.session.active), 9, "the oldest is kept, not discarded");
}

fn mark_args(marks: Value) -> Value {
    json!({"command": "ai.mark", "params": {"marks": marks}})
}

/// The text of a reply the app answered with an error result.
fn error_text(reply: &Reply) -> String {
    let Reply::Done { result, .. } = reply else { panic!("refused: {reply:?}") };
    assert!(is_error(result), "not an error: {result}");
    texts(result)
}

#[test]
fn ai_mark_is_answered_by_the_app() {
    use cadcraft_engine::geom::Vec2;
    use cadcraft_ui_egui::{AiMark, AiMarkShape};

    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let uid = app.session.docs[index].uid;
    app.session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    let circle = *model(&app, index).iter().next().unwrap();
    let (revision, undo) = (app.session.docs[index].revision, app.session.docs[index].undo.len());
    let marks = json!([{"label": "Chỗ hở tường trục B", "at": [10, 20]}, {"label": "Cột tròn", "handles": [circle.hex()]}]);
    let answer = run4(&mut runner, &mut app, "c1", "root", mark_args(marks));
    let reply: Value = serde_json::from_str(&done(&answer.reply)).unwrap();
    assert_eq!(reply, json!({"marked": 2}));
    assert_eq!(answer.drawing, Some(uid));
    assert!(cadcraft_engine::cmd::find_command("ai.mark").is_none(), "not an engine command");
    assert_eq!((app.session.docs[index].revision, app.session.docs[index].undo.len()), (revision, undo), "the engine is untouched");
    assert_eq!(app.ai_turns.len(), 1);
    let turn = &app.ai_turns[0];
    assert_eq!((turn.uid, turn.root.as_str(), turn.from_turn), (uid, "root", true));
    assert!(turn.ledger.is_empty());
    assert_eq!(
        turn.marks,
        vec![
            AiMark { label: "Chỗ hở tường trục B".into(), shape: AiMarkShape::At(Vec2::new(10.0, 20.0)) },
            AiMark { label: "Cột tròn".into(), shape: AiMarkShape::Handles(vec![circle]) },
        ]
    );
    runner.turn_end(&mut app, "root", None, false);
    assert_eq!(app.ai_turns.len(), 1, "a turn that only marked stays for its card");
    assert_eq!(app.ai_turns[0].status, AiTurnStatus::Completed);
    done(&run4(&mut runner, &mut app, "c2", "other", mark_args(json!([{"label": "B", "window": [[0, 0], [10, 10]]}]))).reply);
    done(&run4(&mut runner, &mut app, "c1", "root", circle_at(50.0)).reply);
    let root = app.ai_turns.iter().find(|turn| turn.root == "root").unwrap();
    assert!(root.marks.is_empty(), "the chat's next turn keeps the one that marked");
}

#[test]
fn ai_mark_with_a_missing_handle_is_an_error() {
    let (mut runner, mut app) = (Runner::default(), app());
    let missing = mark_args(json!([{"label": "A", "at": [0, 0]}, {"label": "B", "handles": ["FFFF"]}]));
    let text = error_text(&run3(&mut runner, &mut app, "s1", "execute", missing, None).reply);
    assert!(text.contains("mark 2") && text.contains("FFFF"), "{text}");
    let two_shapes = mark_args(json!([{"label": "A", "at": [0, 0], "window": [[0, 0], [1, 1]]}]));
    let text = error_text(&run3(&mut runner, &mut app, "s1", "execute", two_shapes, None).reply);
    assert!(text.contains("exactly one"), "{text}");
    assert!(app.ai_turns.is_empty(), "nothing is marked");
}

#[test]
fn ai_mark_opens_no_group() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    let mark = mark_args(json!([{"label": "A", "at": [0, 0]}]));
    assert!(!changes_drawing("execute", &mark), "the status bar does not say the AI is drawing");
    assert!(app.cmdline("line").is_none());
    done(&run3(&mut runner, &mut app, "s1", "execute", mark.clone(), None).reply);
    done(&run3(&mut runner, &mut app, "s1", "execute", mark, Some(b)).reply);
    assert_eq!(running_id(&app), Some("line"), "the user's LINE goes on");
    assert_eq!(app.session.state().unwrap().uid, a, "a mark on another tab does not switch to it");
    assert_eq!((app.session.docs[0].ai_group.as_deref(), app.session.docs[1].ai_group.as_deref()), (None, None));
    assert_eq!(app.ai_turns.iter().map(|turn| (turn.uid, turn.marks.len())).collect::<Vec<_>>(), vec![(a, 1), (b, 1)]);
    app.session.cancel();
}

/// A protocol-4 erase of `handle` from session `s`, carrying the user's approvals `confirm`.
fn erase_request(handle: Handle, confirm: Vec<String>) -> Request {
    Request { confirm, ..request("s", "execute", json!({"command": "erase", "params": {"handles": [handle.hex()]}}), None) }
}

/// A tab with one line the user drew; returns its index and the line.
fn users_line(app: &mut CadApp) -> (usize, Handle) {
    let index = app.session.active;
    app.session.execute("line", &json!({"points": [[0, 0], [100, 0]]})).unwrap();
    let line = *model(app, index).iter().next().unwrap();
    (index, line)
}

#[test]
fn unconfirmed_erase_of_user_objects_is_refused() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (index, line) = users_line(&mut app);
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &erase_request(line, Vec::new()));
    let text = error_text(&answer.reply);
    assert!(text.starts_with("ERASE_GUARD:"), "{text}");
    assert_eq!(entities(&app, index), 1);
}

#[test]
fn confirmed_erase_runs() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (index, line) = users_line(&mut app);
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &erase_request(line, vec!["erase".into()]));
    done(&answer.reply);
    assert_eq!(entities(&app, index), 0);
}

#[test]
fn the_users_command_is_named() {
    let (mut runner, mut app) = (Runner::default(), app());
    bound(&mut runner, &mut app);
    assert_eq!(users_command(&app), None);
    assert!(app.cmdline("line").is_none());
    assert_eq!(users_command(&app), Some("LINE".into()));
    app.session.cancel();
    assert_eq!(users_command(&app), None);
}

fn dxf_with_two_circles() -> String {
    crate::install_io();
    let mut session = Session::new();
    session.new_drawing(true);
    session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    session.execute("circle", &json!({"center": [20, 0], "radius": 5})).unwrap();
    session.execute("document.bytes", &json!({"format": "dxf"})).unwrap()["data"].as_str().unwrap().to_owned()
}

#[test]
fn open_of_an_open_file_reuses_its_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (data, before) = (dxf_with_circle(), app.session.docs.len());
    let first = run2(&mut runner, &mut app, "open", json!({"name": "plan.dxf", "data": data}), None);
    done(&first.reply);
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    let again = run2(&mut runner, &mut app, "open", json!({"name": "plan.dxf", "data": data}), None);
    let text = done(&again.reply);
    assert!(text.contains("\"alreadyOpen\": true"), "{text}");
    assert_eq!(app.session.docs.len(), before + 1, "one tab");
    assert_eq!(again.drawing, first.drawing, "same id");
    assert_eq!(Some(app.session.state().unwrap().uid), first.drawing, "its tab is active again");
}

#[test]
fn open_reuses_a_tab_the_user_opened_from_disk() {
    let (mut runner, mut app) = (Runner::default(), app());
    let data = dxf_with_circle();
    let path = folder("reopen-disk").join("Plan.dxf");
    std::fs::write(&path, base64_decode(&data).unwrap()).unwrap();
    app.session.execute("open", &json!({"path": path.to_str().unwrap()})).unwrap();
    let (index, docs) = (app.session.active, app.session.docs.len());
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    let answer = run2(&mut runner, &mut app, "open", json!({"name": "plan.dxf", "data": data}), None);
    done(&answer.reply);
    assert_eq!(app.session.docs.len(), docs, "no second tab");
    assert_eq!(answer.drawing, Some(app.session.docs[index].uid));
    assert_eq!(app.session.active, index);
}

#[test]
fn open_of_a_same_named_file_with_other_bytes_opens_a_new_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let data = dxf_with_circle();
    let first = run2(&mut runner, &mut app, "open", json!({"name": "plan.dxf", "data": data}), None);
    done(&first.reply);
    let path = folder("reopen-other").join("plan.dxf");
    std::fs::write(&path, base64_decode(&data).unwrap()).unwrap();
    app.session.execute("open", &json!({"path": path.to_str().unwrap()})).unwrap();
    let docs = app.session.docs.len();
    let other = run2(&mut runner, &mut app, "open", json!({"name": "plan.dxf", "data": dxf_with_two_circles()}), None);
    done(&other.reply);
    assert_eq!(app.session.docs.len(), docs + 1, "a new tab");
    assert_ne!(other.drawing, first.drawing);
    assert_eq!(entities(&app, app.session.active), 2);
}

/// A protocol-5 request of session `s1` for the tab `drawing`, or none.
fn req5(tool: &str, args: Value, drawing: Option<u64>) -> Request {
    request("s1", tool, args, drawing.map(|uid| uid.to_string()))
}

fn run5(runner: &mut Runner, app: &mut CadApp, request: &Request) -> Answer {
    runner.run(app, &egui::Context::default(), PROTOCOL_5, request)
}

fn key_of(app: &CadApp, index: usize) -> String {
    app.session.docs[index].drawing().agent.key.clone().unwrap()
}

fn line_args() -> Value {
    json!({"command": "line", "params": {"points": [[0, 0], [100, 0]]}})
}

#[test]
fn a_keyed_request_draws_in_the_keyed_tab_while_the_user_looks_at_the_other_one() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    let keyed = Request { drawing_key: Some(key_of(&app, 1)), ..req5("execute", line_args(), None) };
    let answer = run5(&mut runner, &mut app, &keyed);
    done(&answer.reply);
    assert_eq!(answer.drawing, Some(b));
    assert_eq!((entities(&app, 0), entities(&app, 1)), (0, 1), "the keyed tab has the line, the active tab none");
    assert_eq!(app.session.active, 0, "the user still looks at A");
    let named_elsewhere = Request { drawing_key: Some(key_of(&app, 1)), ..req5("execute", line_args(), Some(a)) };
    done(&run5(&mut runner, &mut app, &named_elsewhere).reply);
    assert_eq!((entities(&app, 0), entities(&app, 1)), (0, 2), "a named tab holding another drawing is passed over");
}

#[test]
fn a_keyed_request_with_the_drawing_closed_draws_nowhere() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    let key = key_of(&app, 1);
    app.session.execute("document.switch", &json!({"index": 1})).unwrap();
    app.session.execute("close", &json!({})).unwrap();
    assert_eq!(app.session.docs.len(), 1);
    for drawing in [Some(b), None] {
        let keyed = Request { drawing_key: Some(key.clone()), ..req5("execute", line_args(), drawing) };
        let answer = run5(&mut runner, &mut app, &keyed);
        assert_eq!(refused(&answer.reply), (ErrorCode::DrawingClosed, DRAWING_CLOSED_MESSAGE.to_owned()));
        assert_eq!((answer.drawing, answer.edited), (None, Some(false)));
    }
    assert_eq!(entities(&app, 0), 0, "nothing was drawn in the tab left open");
    assert!(app.ai_turns.is_empty());
}

#[test]
fn two_open_copies_of_the_keyed_drawing_are_ambiguous() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    let key = key_of(&app, 0);
    app.session.docs[1].doc = Arc::new(app.session.docs[0].doc.as_ref().clone());
    let keyed = Request { drawing_key: Some(key), ..req5("execute", line_args(), None) };
    let answer = run5(&mut runner, &mut app, &keyed);
    assert_eq!(refused(&answer.reply), (ErrorCode::AmbiguousDrawing, AMBIGUOUS_DRAWING_MESSAGE.to_owned()));
    assert_eq!((entities(&app, 0), entities(&app, 1)), (0, 0));
}

#[test]
fn protocol_4_ignores_drawing_key() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, _) = two_tabs(&mut app);
    let keyed = Request { drawing_key: Some(key_of(&app, 1)), ..request("s1", "execute", line_args(), None) };
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &keyed);
    done(&answer.reply);
    assert_eq!(answer.drawing, Some(a));
    assert_eq!((entities(&app, 0), entities(&app, 1)), (1, 0), "the active tab, as before");
}

#[test]
fn edited_is_true_after_a_line_and_false_after_an_inspect() {
    let (mut runner, mut app) = (Runner::default(), app());
    let answer = run5(&mut runner, &mut app, &req5("execute", line_args(), None));
    done(&answer.reply);
    assert_eq!(answer.edited, Some(true));
    for (tool, args) in [("inspect_drawing", json!({})), ("execute", json!({"command": "drawing.profile", "params": {}}))] {
        let answer = run5(&mut runner, &mut app, &req5(tool, args, None));
        done(&answer.reply);
        assert_eq!(answer.edited, Some(false), "{tool}");
    }
}

#[test]
fn a_protocol_4_reply_has_no_edited() {
    let (mut runner, mut app) = (Runner::default(), app());
    let answer = run4(&mut runner, &mut app, "s1", "s1", line_args());
    done(&answer.reply);
    assert_eq!(answer.edited, None);
    assert_eq!(entities(&app, app.session.active), 1);
}

/// A protocol-5 request of the check `check` on tab `drawing`.
fn check_req(check: &str, args: Value, drawing: Option<u64>) -> Request {
    Request { check: Some(check.to_owned()), ..req5("execute", args, drawing) }
}

fn mark_at(label: &str) -> Value {
    mark_args(json!([{"label": label, "at": [0, 0]}]))
}

fn check_labels(app: &CadApp, uid: u64) -> Option<(String, Vec<String>)> {
    app.ai_checks.get(&uid).map(|held| (held.check.clone(), held.marks.iter().map(|mark| mark.label.clone()).collect()))
}

#[test]
fn a_checks_mark_is_stored_for_its_tab_and_not_in_a_turn() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    let answer = run5(&mut runner, &mut app, &check_req("c1", mark_at("A"), Some(b)));
    assert_eq!(serde_json::from_str::<Value>(&done(&answer.reply)).unwrap(), json!({"marked": 1}));
    assert_eq!(answer.drawing, Some(b));
    assert_eq!(check_labels(&app, b), Some(("c1".into(), vec!["A".into()])));
    assert!(app.ai_turns.is_empty(), "no turn holds the check's marks");
    assert_eq!((app.session.docs[0].ai_group.as_deref(), app.session.docs[1].ai_group.as_deref()), (None, None));
}

#[test]
fn a_second_mark_of_the_same_check_is_added() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid;
    done(&run5(&mut runner, &mut app, &check_req("c1", mark_at("A"), None)).reply);
    done(&run5(&mut runner, &mut app, &check_req("c1", mark_at("B"), None)).reply);
    assert_eq!(check_labels(&app, uid), Some(("c1".into(), vec!["A".into(), "B".into()])));
}

#[test]
fn a_newer_check_replaces_the_marks() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid;
    done(&run5(&mut runner, &mut app, &check_req("c1", mark_at("A"), None)).reply);
    done(&run5(&mut runner, &mut app, &check_req("c2", mark_at("B"), None)).reply);
    assert_eq!(check_labels(&app, uid), Some(("c2".into(), vec!["B".into()])));
}

#[test]
fn keeping_or_discarding_the_drafters_turn_leaves_the_checks_marks() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid;
    done(&run4(&mut runner, &mut app, "drafter", "root", circle_at(0.0)).reply);
    done(&run5(&mut runner, &mut app, &check_req("c1", mark_at("A"), None)).reply);
    let held = check_labels(&app, uid);
    assert_eq!(held, Some(("c1".into(), vec!["A".into()])));
    runner.turn_end(&mut app, "root", None, false);
    app.ai_turn_keep(0);
    runner.observe(&mut app);
    assert_eq!(check_labels(&app, uid), held, "keep");
    done(&run4(&mut runner, &mut app, "drafter", "root", circle_at(20.0)).reply);
    assert_eq!(check_labels(&app, uid), held, "the next turn");
    runner.turn_end(&mut app, "root", None, false);
    app.ai_turn_discard(0).unwrap();
    runner.observe(&mut app);
    assert_eq!(check_labels(&app, uid), held, "discard");
    for i in 0..9 {
        let session = format!("r{i}");
        done(&run3(&mut runner, &mut app, &session, "execute", circle_at(f64::from(i) * 20.0), None).reply);
        runner.turn_end(&mut app, &session, None, false);
    }
    assert_eq!(check_labels(&app, uid), held, "the turn limit");
}

#[test]
fn closing_the_tab_drops_them() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (a, b) = two_tabs(&mut app);
    done(&run5(&mut runner, &mut app, &check_req("c1", mark_at("A"), Some(a))).reply);
    done(&run5(&mut runner, &mut app, &check_req("c1", mark_at("B"), Some(b))).reply);
    app.session.execute("document.switch", &json!({"index": 1})).unwrap();
    app.session.execute("close", &json!({})).unwrap();
    runner.observe(&mut app);
    assert!(check_labels(&app, b).is_none());
    assert!(check_labels(&app, a).is_some(), "the open tab keeps its marks");
}

#[test]
fn a_check_cannot_draw() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    let undo = |app: &CadApp| (app.session.docs[0].undo.len(), app.session.docs[1].undo.len());
    let steps = undo(&app);
    let cases = [
        ("execute", line_args(), None),
        ("execute", line_args(), Some(b)),
        ("command_line", json!({"text": "circle 0,0 5"}), None),
        ("script", json!({"text": "circle 0,0 5\n"}), Some(b)),
    ];
    for (tool, args, drawing) in cases {
        let request = Request { check: Some("c1".into()), ..req5(tool, args, drawing) };
        let answer = run5(&mut runner, &mut app, &request);
        assert_eq!(refused(&answer.reply), (ErrorCode::BadRequest, "A check only reads the drawing.".to_owned()), "{tool}");
        assert_eq!(answer.edited, Some(false));
    }
    assert_eq!((entities(&app, 0), entities(&app, 1)), (0, 0), "the tabs are unchanged");
    assert_eq!(undo(&app), steps);
    assert_eq!((app.session.docs[0].ai_group.as_deref(), app.session.docs[1].ai_group.as_deref()), (None, None), "no undo group opened");
    assert!(app.ai_turns.is_empty());
}

#[test]
fn a_checks_read_opens_no_undo_group() {
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    done(&run4(&mut runner, &mut app, "drafter", "root", circle_at(0.0)).reply);
    let turns = app.ai_turns.iter().map(|turn| (turn.uid, turn.root.clone(), turn.ledger.summary().added.len())).collect::<Vec<_>>();
    for drawing in [None, Some(b)] {
        for command in ["drawing.check", "drawing.profile"] {
            let answer = run5(&mut runner, &mut app, &check_req("c1", json!({"command": command, "params": {}}), drawing));
            done(&answer.reply);
            assert_eq!(answer.edited, Some(false));
        }
        let answer = run5(&mut runner, &mut app, &Request { check: Some("c1".into()), ..req5("query_entities", json!({}), drawing) });
        done(&answer.reply);
    }
    assert_eq!(app.session.docs[0].ai_group.as_deref(), Some("root"), "the drafter's group stays as it was");
    assert_eq!(app.session.docs[1].ai_group, None);
    let after = app.ai_turns.iter().map(|turn| (turn.uid, turn.root.clone(), turn.ledger.summary().added.len())).collect::<Vec<_>>();
    assert_eq!(after, turns, "no turn recorded the check's reads");
}

/// Tab B, behind the tab the user looks at, holding what was there before the delegate's turn:
/// a line the user drew and a wall an earlier AI turn drew. Returns B's uid, the line and the
/// wall's objects.
fn drawn_before_the_turn(runner: &mut Runner, app: &mut CadApp) -> (u64, Handle, BTreeSet<Handle>) {
    let (_, b) = two_tabs(app);
    app.session.execute("document.switch", &json!({"index": 1})).unwrap();
    let (_, line) = users_line(app);
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    let wall = json!({"command": "arch.apply", "params": {"ops": [{"op": "wall", "path": [[0, 1000], [6000, 1000]], "thickness": 200}]}});
    let earlier = Request { turn: Some("earlier".into()), ..request("earlier", "execute", wall, Some(b.to_string())) };
    let reply: Value = serde_json::from_str(&done(&runner.run(app, &egui::Context::default(), PROTOCOL_4, &earlier).reply)).unwrap();
    assert_eq!(reply["ops"][0]["id"], "w1", "{reply}");
    runner.turn_end(app, "earlier", None, false);
    let mut walls = model(app, 1);
    walls.remove(&line);
    assert!(!walls.is_empty());
    (b, line, walls)
}

/// What a delegate of the chat `parent` sends for tab `b`, as pi-core does after the user
/// approved (`confirm: ["erase"]`) or before.
fn delegate_erase(args: Value, b: u64, confirm: &[&str]) -> Request {
    Request {
        turn: Some("parent".into()),
        confirm: confirm.iter().map(|what| (*what).to_owned()).collect(),
        ..request("delegate", "execute", args, Some(b.to_string()))
    }
}

/// The text pi-core gets back: a result's text or a refusal's message.
fn answer_text(reply: &Reply) -> String {
    match reply {
        Reply::Done { result, .. } => texts(result),
        Reply::Refused { message, .. } => message.clone(),
    }
}

#[test]
fn an_approved_erase_by_a_delegate_on_a_background_tab_erases() {
    type Args = fn(Handle) -> Value;
    let cases: [(&str, Args, bool); 4] = [
        ("erase", |line| json!({"command": "erase", "params": {"handles": [line.hex()]}}), false),
        ("erase.selection", |_| json!({"command": "erase.selection", "params": {}}), false),
        ("arch.apply delete", |_| json!({"command": "arch.apply", "params": {"ops": [{"op": "delete", "kind": "wall", "id": "w1"}]}}), true),
        (
            "arch.apply raw erase",
            |line| json!({"command": "arch.apply", "params": {"ops": [{"op": "raw", "command": "erase", "params": {"handles": [line.hex()]}}]}}),
            false,
        ),
    ];
    // The tab in the background as in the real calls, then the same with the user looking at it.
    for user_on_b in [false, true] {
        for (name, args, erases_wall) in cases {
            let (mut runner, mut app) = (Runner::default(), app());
            let (b, line, walls) = drawn_before_the_turn(&mut runner, &mut app);
            app.session.docs[1].selection = vec![line];
            if user_on_b {
                app.session.execute("document.switch", &json!({"index": 1})).unwrap();
            }
            let gone: BTreeSet<Handle> = if erases_wall { walls.clone() } else { BTreeSet::from([line]) };
            let case = format!("{name}, user on B: {user_on_b}");
            let refused = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &delegate_erase(args(line), b, &[]));
            let text = answer_text(&refused.reply);
            assert!(text.starts_with("ERASE_GUARD:"), "{case} without approval: {text}");
            assert!(gone.is_subset(&model(&app, 1)), "{case}: nothing erased without approval");
            let approved = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &delegate_erase(args(line), b, &["erase"]));
            let text = answer_text(&approved.reply);
            assert!(!text.contains("ERASE_GUARD"), "{case} with approval: {text}");
            assert!(gone.is_disjoint(&model(&app, 1)), "{case}: the approved erase took the objects away: {text}");
            assert_eq!(app.session.active, usize::from(user_on_b), "{case}: the tab in view did not change");
        }
    }
}

#[test]
fn an_approved_delete_in_a_region_erases() {
    // The real batch named a region; its ids are the region's.
    let (mut runner, mut app) = (Runner::default(), app());
    let (_, b) = two_tabs(&mut app);
    let region = json!({"name": "REGION1", "label": "Chữ 03", "origin": [0, 0], "size": [35000, 30500]});
    let wall =
        json!({"command": "arch.apply", "params": {"region": region, "ops": [{"op": "wall", "path": [[0, 1000], [6000, 1000]], "thickness": 200}]}});
    let earlier = Request { turn: Some("earlier".into()), ..request("earlier", "execute", wall, Some(b.to_string())) };
    let reply: Value = serde_json::from_str(&done(&runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &earlier).reply)).unwrap();
    let id = reply["ops"][0]["id"].as_str().unwrap().to_owned();
    runner.turn_end(&mut app, "earlier", None, false);
    let walls = model(&app, 1);
    let delete = json!({"command": "arch.apply", "params": {"region": region, "ops": [{"op": "delete", "kind": "wall", "id": id}]}});
    let refused = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &delegate_erase(delete.clone(), b, &[]));
    let text = answer_text(&refused.reply);
    assert!(text.starts_with("ERASE_GUARD:"), "{text}");
    let approved = runner.run(&mut app, &egui::Context::default(), PROTOCOL_4, &delegate_erase(delete, b, &["erase"]));
    let text = answer_text(&approved.reply);
    assert!(!text.contains("ERASE_GUARD"), "{text}");
    assert!(walls.is_disjoint(&model(&app, 1)), "{text}");
}

/// A protocol-6 request of `session` in the drawing of tab `index`, expecting `expected`.
fn req6(app: &CadApp, session: &str, tool: &str, args: Value, index: usize, expected: Option<u64>) -> Request {
    Request { drawing_key: Some(key_of(app, index)), expected_revision: expected, ..request(session, tool, args, None) }
}

fn run6(runner: &mut Runner, app: &mut CadApp, request: &Request) -> Answer {
    runner.run(app, &egui::Context::default(), PROTOCOL_6, request)
}

/// Builds the request from the app as it is, then runs it.
fn go6(runner: &mut Runner, app: &mut CadApp, request: impl FnOnce(&CadApp) -> Request) -> Answer {
    let request = request(app);
    run6(runner, app, &request)
}

#[test]
fn protocol_6_refuses_an_edit_on_a_drawing_another_worker_changed() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    let read = |app: &CadApp, expected| req6(app, "s1", "query_entities", json!({}), 1, expected);
    let edit = |app: &CadApp, session, expected| req6(app, session, "execute", line_args(), 1, expected);

    let first = go6(&mut runner, &mut app, |app| edit(app, "s1", None));
    done(&first.reply);
    let seen = first.revision.expect("a revision after the edit");
    let after_read = go6(&mut runner, &mut app, |app| read(app, None));
    assert_eq!(after_read.revision, Some(seen), "a read leaves the revision");
    let second = go6(&mut runner, &mut app, |app| edit(app, "s1", Some(seen)));
    done(&second.reply);
    let seen = second.revision.unwrap();
    assert!(seen > first.revision.unwrap());

    // Another worker draws in the same drawing.
    let other = go6(&mut runner, &mut app, |app| edit(app, "s2", None));
    let now = other.revision.unwrap();
    assert!(now > seen);
    let stale = go6(&mut runner, &mut app, |app| edit(app, "s1", Some(seen)));
    assert_eq!(refused(&stale.reply), (ErrorCode::RevisionConflict, revision_conflict_message(seen, now)));
    assert_eq!((stale.drawing, stale.edited, stale.revision), (None, Some(false), Some(now)));
    assert_eq!(entities(&app, 1), 3, "the stale edit drew nothing");

    // A read is never refused and brings the session up to date.
    let reread = go6(&mut runner, &mut app, |app| read(app, Some(seen)));
    done(&reread.reply);
    assert_eq!(reread.revision, Some(now));
    done(&go6(&mut runner, &mut app, |app| edit(app, "s1", Some(now))).reply);
    assert_eq!(entities(&app, 1), 4);
}

#[test]
fn protocol_6_revision_moves_with_the_drawing_only() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    let read = |app: &CadApp| req6(app, "s1", "query_entities", json!({}), 0, None);
    let seen = go6(&mut runner, &mut app, |app| read(app)).revision.unwrap();
    // A zoom or a setting that only redraws moves `DocState::revision`, not the drawing's.
    let redraws = app.session.docs[0].revision;
    app.session.touch();
    assert!(app.session.docs[0].revision > redraws);
    let edit = req6(&app, "s1", "execute", line_args(), 0, Some(seen));
    let answer = run6(&mut runner, &mut app, &edit);
    done(&answer.reply);
    assert!(answer.revision.unwrap() > seen, "the edit moved it");
}

#[test]
fn protocol_5_ignores_expected_revision_and_says_none() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    let stale = Request { expected_revision: Some(1), ..req5("execute", line_args(), None) };
    let answer = run5(&mut runner, &mut app, &stale);
    done(&answer.reply);
    assert_eq!(answer.revision, None);
}

#[test]
fn a_receipt_tells_an_error_that_changed_nothing_from_one_nobody_measured() {
    let done = |error: bool| Reply::Done { result: json!({"content": [], "isError": error}), file: None };
    assert_eq!(outcome_of(&done(false), Some(true)), Outcome::Applied { edited: Some(true) });
    assert_eq!(outcome_of(&done(false), None), Outcome::Applied { edited: None });
    assert_eq!(outcome_of(&done(true), Some(false)), Outcome::Refused);
    assert_eq!(outcome_of(&done(true), Some(true)), Outcome::Applied { edited: Some(true) });
    assert_eq!(outcome_of(&done(true), None), Outcome::Unknown);
    assert_eq!(outcome_of(&Reply::refused(ErrorCode::Busy, "m"), Some(false)), Outcome::Refused);
}

// ---------------- Live Draft v1 ----------------

use crate::picore::protocol::{DraftTag, draft_pending_message, stale_revision_message};
use cadcraft_engine::live_draft::{Decision, chain_holds};

/// A protocol-4 `execute` of delegate `c1` in chat `root`'s run `run` on the active tab.
fn draft_req(root: &str, run: &str, idem: &str, base: Option<u64>, args: Value) -> Request {
    let draft = DraftTag { turn: run.into(), idem: idem.into(), base: base.map(|base| base.to_string()) };
    Request { turn: Some(root.into()), draft: Some(Box::new(draft)), ..request("c1", "execute", args, None) }
}

/// pi-core's chat card decides run `run-1`'s draft, as `draft_decide` `id`.
fn decide(runner: &mut Runner, app: &mut CadApp, id: &str, model: Option<&str>, decision: Decision, hash: &str) {
    runner.draft_decide(app, Asked { id, run: "run-1", model, decision, preview_hash: hash });
}

fn go4(runner: &mut Runner, app: &mut CadApp, request: &Request) -> Answer {
    runner.run(app, &egui::Context::default(), PROTOCOL_4, request)
}

/// The frames the runner has for pi-core, emptied.
fn sent(runner: &mut Runner) -> Vec<Value> {
    runner.outbox.drain(..).map(|frame| serde_json::from_str(&frame).unwrap()).collect()
}

fn audit_kinds(runner: &Runner, app: &CadApp) -> Vec<String> {
    let key = draft::drawing_key(app, app.session.docs[app.session.active].uid);
    let lines = runner.book.lines(&key);
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    assert!(chain_holds(&refs), "the audit log chains: {lines:?}");
    lines
        .iter()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|v| format!("{}:{}", v["kind"].as_str().unwrap(), v["outcome"].as_str().unwrap_or("")))
        .collect()
}

#[test]
fn a_draft_write_says_its_revision_and_a_resend_is_answered_from_the_ledger() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let first = go4(&mut runner, &mut app, &draft_req("root", "run-1", "call_1", None, circle_at(0.0)));
    done(&first.reply);
    assert!(first.draft && first.replay.is_none());
    let revision = first.revision.expect("a draft reply says the revision at protocol 4");
    assert_eq!(first.edited, None, "protocol 4 has no `edited`");
    let again = go4(&mut runner, &mut app, &draft_req("root", "run-1", "call_1", Some(revision), circle_at(0.0)));
    assert_eq!(entities(&app, index), 1, "a resent call runs nothing");
    let recorded = again.replay.expect("the recorded reply");
    assert_eq!(recorded["revision"], revision);
    assert_eq!(recorded["drawing"], app.session.docs[index].uid.to_string());
    assert_eq!(recorded["ok"], true);
    assert_eq!(audit_kinds(&runner, &app), ["command:ok", "command:replayed"]);
    let read = go4(&mut runner, &mut app, &draft_req("root", "run-1", "call_2", Some(revision), json!({"command": "drawing.profile"})));
    done(&read.reply);
    assert_eq!(read.revision, Some(revision), "a read with a draft says the revision too");
    assert_eq!(audit_kinds(&runner, &app).len(), 2, "reads are not audited");
}

#[test]
fn turn_end_with_draft_proposes_each_drawing_and_waits() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid;
    let base = app.drawing_revision(uid).unwrap();
    for (idem, x) in [("a", 0.0), ("b", 20.0)] {
        done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", idem, None, circle_at(x))).reply);
    }
    runner.turn_end(&mut app, "root", None, true);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1);
    let report = app.ai_draft_report(0).unwrap();
    let frame = &frames[0];
    assert_eq!(frame["t"], "draft");
    assert_eq!((frame["turn"].as_str(), frame["model"].as_str()), (Some("run-1"), Some(uid.to_string().as_str())));
    assert_eq!(frame["base_revision"], base.to_string());
    assert_eq!(frame["revision"], report.revision);
    assert_eq!(frame["counts"], json!({"added": 2, "changed": 0, "removed": 0}));
    assert_eq!(frame["ids"]["added"], json!(report.added));
    assert_eq!(frame["truncated"], false);
    assert_eq!(frame["summary"], "Thêm 2 đối tượng");
    assert_eq!(frame["preview_hash"], json!(report.preview_hash()));
    assert_eq!(app.ai_turns[0].status, AiTurnStatus::Completed);
    assert_eq!(app.ai_turns[0].draft.as_ref().unwrap().proposed.as_deref(), Some(report.preview_hash().as_str()));
    assert_eq!(app.session.docs[app.session.active].undo.len(), 1, "the draft is one undo group");
    assert!(app.pending_draft(uid, true).is_some(), "the bar shows");
    assert_eq!(audit_kinds(&runner, &app), ["command:ok", "command:ok", "draft.proposed:"]);
}

#[test]
fn turn_end_without_draft_ends_an_ordinary_turn() {
    let (mut runner, mut app) = (Runner::default(), app());
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    runner.turn_end(&mut app, "root", None, false);
    assert!(sent(&mut runner).is_empty());
    assert!(app.ai_turns[0].draft.is_none(), "kept or discarded as before");
    app.ai_turn_discard(0).unwrap();
    assert_eq!(app.ai_discards.len(), 1, "and told as `discarded`");
    assert!(app.ai_draft_out.is_empty());
}

#[test]
fn a_turn_that_changed_nothing_is_an_empty_draft() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid;
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    let circle = *model(&app, app.session.active).iter().next().unwrap();
    let erase = json!({"command": "erase", "params": {"handles": [circle.hex()]}});
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "b", None, erase)).reply);
    runner.turn_end(&mut app, "root", None, true);
    assert_eq!(sent(&mut runner), [json!({"t": "draft", "turn": "run-1", "model": uid.to_string(), "empty": true})]);
    assert!(app.ai_turns.is_empty());
}

#[test]
fn an_earlier_turns_draft_refuses_every_write_but_not_reads() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    runner.turn_end(&mut app, "root", None, true);
    sent(&mut runner);
    let now = app.drawing_revision(app.session.docs[index].uid).unwrap();
    let next = go4(&mut runner, &mut app, &draft_req("root", "run-2", "b", Some(now), circle_at(20.0)));
    assert_eq!(refused(&next.reply), (ErrorCode::DraftPending, draft_pending_message(now)));
    assert_eq!((next.revision, next.draft), (Some(now), true));
    let untagged = Request { turn: Some("root".into()), ..request("c1", "execute", circle_at(40.0), None) };
    assert_eq!(refused(&go4(&mut runner, &mut app, &untagged).reply).0, ErrorCode::DraftPending, "a write without a draft too");
    assert_eq!(entities(&app, index), 1, "neither drew");
    let read = go4(&mut runner, &mut app, &draft_req("root", "run-2", "c", None, json!({"command": "drawing.profile"})));
    done(&read.reply);
    assert_eq!(read.revision, Some(now));
    // The person decides; the next run may draw.
    app.run("ui.aidraft.apply", json!({})).unwrap();
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-2", "b", Some(now), circle_at(20.0))).reply);
    assert_eq!(entities(&app, index), 2);
    assert!(audit_kinds(&runner, &app).contains(&"command:draft_pending".to_owned()));
}

#[test]
fn a_write_on_a_drawing_changed_outside_the_turn_is_stale() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let first = go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0)));
    let seen = first.revision.unwrap();
    // The person draws meanwhile.
    for text in ["line", "0,100", "100,100", ""] {
        app.cmdline(text);
    }
    let now = app.drawing_revision(app.session.docs[index].uid).unwrap();
    assert_ne!(now, seen);
    let stale = go4(&mut runner, &mut app, &draft_req("root", "run-1", "b", Some(seen), circle_at(20.0)));
    assert_eq!(refused(&stale.reply), (ErrorCode::StaleRevision, stale_revision_message(&seen.to_string(), now)));
    assert_eq!(stale.revision, Some(now), "the next base");
    assert_eq!(entities(&app, index), 2);
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "b", Some(now), circle_at(20.0))).reply);
    assert_eq!(entities(&app, index), 3, "after reading again the turn draws");
    assert!(runner.book.replay(&draft::drawing_key(&app, app.session.docs[index].uid), "b").is_some(), "only the write that ran is recorded");
}

#[test]
fn applying_in_the_window_tells_pi_core() {
    let (mut runner, mut app) = (Runner::default(), app());
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    runner.turn_end(&mut app, "root", None, true);
    let proposed = sent(&mut runner)[0]["preview_hash"].clone();
    app.run("ui.aidraft.apply", json!({})).unwrap();
    runner.decided(&mut app);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1, "pi-core already has this draft");
    let revision = frames[0]["revision"].as_str().unwrap().to_owned();
    assert_eq!(
        frames[0],
        json!({"t": "draft_decided", "turn": "run-1", "decision": "apply", "preview_hash": proposed, "revision": revision, "by": "app"})
    );
    assert_eq!(entities(&app, app.session.active), 1);
    assert!(app.ai_discards.is_empty());
    assert_eq!(audit_kinds(&runner, &app).last().map(String::as_str), Some("draft.applied:"));
}

#[test]
fn rejecting_keeps_the_persons_edits_and_proposes_the_draft_as_it_is_first() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    runner.turn_end(&mut app, "root", None, true);
    let proposed = sent(&mut runner)[0]["preview_hash"].clone();
    for text in ["line", "0,100", "100,100", ""] {
        app.cmdline(text);
    }
    app.run("ui.aidraft.reject", json!({})).unwrap();
    assert_eq!(entities(&app, index), 1, "the person's line stays, the AI's circle goes");
    runner.decided(&mut app);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0]["t"], "draft", "the draft as the person saw it");
    assert_ne!(frames[0]["preview_hash"], proposed);
    assert_eq!(frames[1]["t"], "draft_decided");
    assert_eq!((frames[1]["decision"].as_str(), frames[1]["by"].as_str()), (Some("reject"), Some("app")));
    assert_eq!(frames[1]["preview_hash"], frames[0]["preview_hash"]);
    assert!(app.ai_discards.is_empty(), "no legacy `discarded` for a draft");
}

#[test]
fn the_chat_decides_only_the_draft_it_saw() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    runner.turn_end(&mut app, "root", None, true);
    let seen = sent(&mut runner)[0]["preview_hash"].as_str().unwrap().to_owned();
    for text in ["line", "0,100", "100,100", ""] {
        app.cmdline(text);
    }
    decide(&mut runner, &mut app, "d1", None, Decision::Apply, &seen);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1);
    let stale = &frames[0];
    assert_eq!((stale["t"].as_str(), stale["decision"].as_str(), stale["by"].as_str()), (Some("draft_decided"), Some("stale"), Some("chat")));
    assert_eq!(stale["preview_hash"], seen);
    let now = stale["draft"]["preview_hash"].as_str().unwrap().to_owned();
    assert_ne!(now, seen);
    assert_eq!(app.ai_turns.len(), 1, "nothing changed");
    assert_eq!(entities(&app, index), 2);
    decide(&mut runner, &mut app, "d2", None, Decision::Reject, &now);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1, "pi-core has this draft from the stale answer");
    assert_eq!(
        (frames[0]["decision"].as_str(), frames[0]["by"].as_str(), frames[0]["preview_hash"].as_str()),
        (Some("reject"), Some("chat"), Some(now.as_str()))
    );
    assert!(app.ai_turns.is_empty());
    assert_eq!(entities(&app, index), 1, "the person's line stays");
    assert!(audit_kinds(&runner, &app).iter().any(|kind| kind == "draft.stale:"));
}

#[test]
fn another_run_of_the_chat_ends_a_turn_whose_end_was_lost() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid;
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    let next = go4(&mut runner, &mut app, &draft_req("root", "run-2", "b", None, circle_at(20.0)));
    assert_eq!(refused(&next.reply).0, ErrorCode::DraftPending);
    let frames = sent(&mut runner);
    assert_eq!((frames.len(), frames[0]["turn"].as_str()), (1, Some("run-1")), "run-1's draft is proposed");
    assert_eq!(app.ai_turns[0].status, AiTurnStatus::Completed);
    assert_eq!(app.session.docs[app.session.active].ai_group, None);
    assert!(app.pending_draft(uid, true).is_some());
}

#[test]
fn the_same_run_goes_on_after_a_dropped_link() {
    let (mut runner, mut app) = (Runner::default(), app());
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    runner.turns_cut(&mut app);
    runner.repropose(&mut app);
    assert_eq!(sent(&mut runner).len(), 1, "a reconnect proposes the draft the cut ended");
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "b", None, circle_at(20.0))).reply);
    assert_eq!(app.ai_turns.len(), 1);
    assert_eq!(app.ai_turns[0].ledger.summary().added.len(), 2, "one draft for the run");
    runner.turn_end(&mut app, "root", None, true);
    assert_eq!(sent(&mut runner)[0]["counts"]["added"], 2);
}

#[test]
fn a_check_and_protocol_3_never_draft() {
    let (mut runner, mut app) = (Runner::default(), app());
    two_tabs(&mut app);
    let check = Request { check: Some("c-1".into()), ..draft_req("root", "run-1", "a", None, json!({"command": "drawing.profile"})) };
    let answer = runner.run(&mut app, &egui::Context::default(), PROTOCOL_5, &check);
    assert!(!answer.draft);
    let old = runner.run(&mut app, &egui::Context::default(), PROTOCOL_3, &draft_req("root", "run-1", "a", None, circle_at(0.0)));
    done(&old.reply);
    assert!(!old.draft && old.revision.is_none());
    assert!(app.ai_turns.iter().all(|turn| turn.draft.is_none()));
}

// ---------------- AI Draft v2 ----------------

/// Run `run-1` draws a circle on the active tab and ends; the hash pi-core was proposed.
fn proposed_circle(runner: &mut Runner, app: &mut CadApp, x: f64) -> String {
    done(&go4(runner, app, &draft_req("root", "run-1", &format!("c{x}"), None, circle_at(x))).reply);
    runner.turn_end(app, "root", None, true);
    sent(runner)[0]["preview_hash"].as_str().unwrap().to_owned()
}

#[test]
fn a_chat_decision_echoes_its_id_and_names_the_tab() {
    let (mut runner, mut app) = (Runner::default(), app());
    let uid = app.session.docs[app.session.active].uid.to_string();
    let hash = proposed_circle(&mut runner, &mut app, 0.0);
    decide(&mut runner, &mut app, "d-9", Some(&uid), Decision::Apply, &hash);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1);
    assert_eq!((frames[0]["decision"].as_str(), frames[0]["id"].as_str()), (Some("apply"), Some("d-9")));
    assert!(frames[0].get("applied").is_none(), "a whole apply has no `applied`");
    assert!(app.ai_turns.is_empty());
}

#[test]
fn no_draft_left_or_another_tab_is_blocked_not_stale() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let uid = app.session.docs[index].uid.to_string();
    let hash = proposed_circle(&mut runner, &mut app, 0.0);
    decide(&mut runner, &mut app, "d1", Some("999999"), Decision::Reject, &hash);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1);
    let blocked = &frames[0];
    assert_eq!(
        (blocked["decision"].as_str(), blocked["reason"].as_str(), blocked["id"].as_str(), blocked["preview_hash"].as_str()),
        (Some("blocked"), Some("no_draft"), Some("d1"), Some(hash.as_str()))
    );
    assert!(blocked.get("draft").is_none());
    assert_eq!((app.ai_turns.len(), entities(&app, index)), (1, 1), "nothing changed");
    app.run("ui.aidraft.apply", json!({})).unwrap();
    runner.decided(&mut app);
    sent(&mut runner);
    // pi-core always names the draft's tab: the refusal is audited under it.
    decide(&mut runner, &mut app, "d2", Some(&uid), Decision::Reject, &hash);
    let frames = sent(&mut runner);
    assert_eq!((frames[0]["decision"].as_str(), frames[0]["reason"].as_str()), (Some("blocked"), Some("no_draft")), "decided already");
    assert_eq!(entities(&app, index), 1);
    assert!(audit_kinds(&runner, &app).contains(&"draft.blocked:no_draft".to_owned()));
}

#[test]
fn a_reject_while_a_command_runs_or_before_turn_end_is_busy() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    let hash = proposed_circle(&mut runner, &mut app, 0.0);
    app.session.start("line").unwrap();
    decide(&mut runner, &mut app, "d1", None, Decision::Reject, &hash);
    let frames = sent(&mut runner);
    assert_eq!((frames[0]["decision"].as_str(), frames[0]["reason"].as_str(), frames[0]["id"].as_str()), (Some("blocked"), Some("busy"), Some("d1")));
    assert_eq!((app.ai_turns.len(), entities(&app, index)), (1, 1), "the draft stays as it was");
    assert!(app.session.running.is_some(), "the person's command goes on");
    app.session.cancel();
    // The same run draws on into its draft: no turn_end for that yet.
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "again", None, circle_at(30.0))).reply);
    let now = app.ai_draft_report(0).unwrap().preview_hash();
    decide(&mut runner, &mut app, "d2", None, Decision::Apply, &now);
    let frames = sent(&mut runner);
    assert_eq!((frames[0]["decision"].as_str(), frames[0]["reason"].as_str()), (Some("blocked"), Some("busy")));
}

#[test]
fn a_reject_that_would_undo_the_persons_edit_of_an_ai_object_is_blocked() {
    let (mut runner, mut app) = (Runner::default(), app());
    proposed_circle(&mut runner, &mut app, 0.0);
    let circle = *model(&app, app.session.active).iter().next().unwrap();
    app.session.execute("move", &json!({"handles": [circle.hex()], "delta": [5, 5]})).unwrap();
    let now = app.ai_draft_report(0).unwrap().preview_hash();
    decide(&mut runner, &mut app, "d1", None, Decision::Reject, &now);
    let frames = sent(&mut runner);
    assert_eq!((frames[0]["decision"].as_str(), frames[0]["reason"].as_str()), (Some("blocked"), Some("person_edited")));
    assert_eq!(app.ai_turns.len(), 1);
    decide(&mut runner, &mut app, "d2", None, Decision::Apply, &now);
    let frames = sent(&mut runner);
    assert_eq!(frames.last().unwrap()["decision"], "apply", "applying keeps everything: the chat may");
}

#[test]
fn a_partial_apply_in_the_window_says_what_was_applied() {
    let (mut runner, mut app) = (Runner::default(), app());
    let index = app.session.active;
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "a", None, circle_at(0.0))).reply);
    done(&go4(&mut runner, &mut app, &draft_req("root", "run-1", "b", None, circle_at(40.0))).reply);
    runner.turn_end(&mut app, "root", None, true);
    let proposed = sent(&mut runner)[0]["preview_hash"].clone();
    let first = *model(&app, index).iter().next().unwrap();
    app.run("ui.aidraft.apply_selected", json!({"keep": [first.hex()]})).unwrap();
    assert_eq!(entities(&app, index), 1);
    runner.decided(&mut app);
    let frames = sent(&mut runner);
    assert_eq!(frames.len(), 1, "pi-core has this draft");
    assert_eq!(frames[0]["decision"], "apply");
    assert_eq!(frames[0]["preview_hash"], proposed, "the hash of the draft the person chose from");
    assert_eq!(frames[0]["applied"], json!({"added": 1, "changed": 0, "removed": 0}));
    assert!(frames[0].get("id").is_none(), "no draft_decide to answer");
    assert_eq!(audit_kinds(&runner, &app).last().map(String::as_str), Some("draft.applied:partial"));
}
