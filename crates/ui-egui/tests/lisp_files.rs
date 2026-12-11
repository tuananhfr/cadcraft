//! AutoLISP in the app (#758): a dropped `.lsp` file loads (its `c:` functions become
//! commands), and a long routine runs a slice per frame so the window stays live.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use cadcraft_engine::Session;
use cadcraft_engine::lisp::{sandbox, trust};
use cadcraft_ui_egui::{CadApp, Services};

static PERMISSIONS: Mutex<()> = Mutex::new(());

struct Permissions {
    _lock: MutexGuard<'static, ()>,
    approved: Vec<String>,
    roots: Vec<PathBuf>,
}

impl Permissions {
    fn new() -> Self {
        let lock = PERMISSIONS.lock().unwrap_or_else(|error| error.into_inner());
        let previous = Self { _lock: lock, approved: trust::approved(), roots: sandbox::write_roots() };
        trust::set_approved(Vec::new());
        previous
    }
}

impl Drop for Permissions {
    fn drop(&mut self) {
        trust::set_approved(self.approved.clone());
        sandbox::set_write_roots(self.roots.clone());
    }
}

#[test]
fn a_dropped_lisp_file_loads_and_defines_its_commands() {
    let _permissions = Permissions::new();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.open_bytes("Hello.LSP", b"(defun c:hello () (princ \"hi from lisp\") (princ))");
    assert!(app.session.lisp_review_pending());
    app.session.cmdline("Y").unwrap();
    assert!(app.session.log.iter().any(|l| l == "Hello.LSP successfully loaded."), "{:?}", app.session.log);
    // Still the same drawing: a LISP file isn't opened as one.
    assert_eq!(app.session.docs.len(), 1);
    app.session.cmdline("HELLO").unwrap();
    assert_eq!(app.session.log.last().map(String::as_str), Some("hi from lisp"));
}

/// 0LPC.VLX's H typed in the window: AutoCAD runs the routine's C:H, not HATCH (alias H), and a
/// command's own name still comes before a routine's.
#[test]
fn a_routine_command_comes_before_an_alias_dialog() {
    let _permissions = Permissions::new();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.open_bytes("h.lsp", b"(defun c:h () (princ \"routine H\") (princ))");
    app.session.cmdline("Y").unwrap();
    assert_eq!(app.cmdline("H"), None);
    assert_eq!(app.session.log.last().map(String::as_str), Some("routine H"), "{:?}", app.session.log);
    assert!(app.session.lisp_defines_command("H"));
    assert!(!app.session.lisp_defines_command("hatch"));
}

/// RTS (SHT.dll) typed after NETLOAD opens its form, which comes back after its sample pick;
/// before NETLOAD it is unknown.
#[test]
fn rts_opens_its_form_once_sht_dll_is_loaded() {
    let mut app = CadApp::new(Session::new(), Services::default());
    assert!(app.cmdline("RTS").is_some());
    assert_eq!(app.ui.dialog, None);
    let dir = std::env::temp_dir().join(format!("ubotcad-rts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("SHT.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    assert_eq!(app.cmdline("RTS"), None);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::rtsdlg::DIALOG));
    // Thép mẫu: the form hides while the pick runs, and comes back when it ends.
    app.ui.dialog = None;
    app.rts_picking = true;
    app.start("rts");
    app.session.input(cadcraft_engine::Input::Keyword("Sample".into())).unwrap();
    cadcraft_ui_egui::rtsdlg::resume(&mut app);
    assert_eq!(app.ui.dialog, None);
    app.session.input(cadcraft_engine::Input::Enter).unwrap();
    cadcraft_ui_egui::rtsdlg::resume(&mut app);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::rtsdlg::DIALOG));
    let _ = std::fs::remove_dir_all(dir);
}

/// VC (VC.dll) typed after NETLOAD opens its form; Quét đường hides it while the STORY lines
/// are selected and brings it back with the stories.
#[test]
fn vc_opens_its_form_and_scan_fills_it() {
    let mut app = CadApp::new(Session::new(), Services::default());
    let dir = std::env::temp_dir().join(format!("ubotcad-vc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("VC.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    app.session.cmdline(r#"(command "_.-layer" "_m" "STORY" "")"#).unwrap();
    for y in [0, 3600] {
        app.session.execute("line", &serde_json::json!({"points": [[0, y], [100, y]]})).unwrap();
    }
    assert_eq!(app.cmdline("VC"), None);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::vcdlg::DIALOG));
    app.ui.dialog = None;
    app.vc_scanning = true;
    app.start("vc");
    app.session.input(cadcraft_engine::Input::Keyword("Scan".into())).unwrap();
    cadcraft_ui_egui::vcdlg::resume(&mut app);
    assert_eq!(app.ui.dialog, None);
    assert_eq!(app.cmdline("ALL"), None);
    assert_eq!(app.cmdline(""), None);
    cadcraft_ui_egui::vcdlg::resume(&mut app);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::vcdlg::DIALOG));
    assert_eq!(app.session.netlpc.vc.stories.len(), 1);
    assert_eq!(app.session.netlpc.vc.stories[0].height, "3600");
    let _ = std::fs::remove_dir_all(dir);
}

/// PRS (PRS.dll) typed after NETLOAD opens Prokon support; its windows draw with a section table,
/// an ETABS export and a force table; Quét tiết diện hides the main window until it ends.
#[test]
fn prs_windows_open_and_draw() {
    let mut app = CadApp::new(Session::new(), Services::default());
    let dir = std::env::temp_dir().join(format!("ubotcad-prs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("PRS.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    assert_eq!(app.cmdline("PRS"), None);
    assert!(app.prs.main);
    let xml = "<NewDataSet><Program_x0020_Control><a>ETABS</a><v>16.2.0</v><b/><c/><u>KN, m, C</u></Program_x0020_Control>\
        <Column_x0020_Forces><s>S1</s><c>C1</c><n>1</n><l>TH1</l><st>0</st><p>-10</p><v2>0</v2><v3>0</v3><t>0</t><m2>1</m2><m3>2</m3></Column_x0020_Forces>\
        <Frame_x0020_Assignments_x0020_-_x0020_Summary><s>S1</s><c>C1</c><n>1</n><t>Column</t><d>Concrete</d><sec>C30X30</sec></Frame_x0020_Assignments_x0020_-_x0020_Summary></NewDataSet>";
    app.session.execute("prs", &serde_json::json!({"xml": xml})).unwrap();
    app.session.execute("prs", &serde_json::json!({"forces": "general"})).unwrap();
    app.session.netlpc.prs.section.push(Default::default());
    (app.prs.import, app.prs.forces, app.prs.help) = (true, true, true);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| cadcraft_ui_egui::prsdlg::show(&mut app, ui.ctx()));
    out.textures_delta.clear();
    assert!(app.prs.main && app.prs.import && app.prs.forces && app.prs.help);
    let f = app.session.netlpc.prs.forces.as_ref().unwrap();
    assert_eq!(f.text(), "1\tC1-S1-TH1\t10\t-2\t-1\t2\t1");
    // Quét tiết diện: hidden while selecting, back when the selection ends.
    app.prs.scanning = true;
    app.start("prs");
    cadcraft_ui_egui::prsdlg::resume(&mut app);
    assert!(app.prs.scanning);
    app.session.input(cadcraft_engine::Input::Enter).unwrap();
    cadcraft_ui_egui::prsdlg::resume(&mut app);
    assert!(!app.prs.scanning && app.prs.main);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_long_routine_runs_across_frames() {
    let _permissions = Permissions::new();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.open_bytes("loop.lsp", b"(setq i 0) (while (< i 2000000) (setq i (1+ i))) (princ \"done\")");
    assert!(app.session.lisp_review_pending());
    app.session.cmdline("Y").unwrap();
    assert!(app.session.lisp_busy(), "a slice per frame");
    let ctx = egui::Context::default();
    let mut frames = 0;
    while app.session.lisp_running() && frames < 1000 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.logic(ui.ctx()));
        out.textures_delta.clear(); // no renderer here
        frames += 1;
    }
    assert!(!app.session.lisp_running());
    assert!(frames > 1, "it took more than one frame");
    // The load is reported once the routine's own output is flushed.
    let tail: Vec<_> = app.session.log.iter().rev().take(2).rev().map(String::as_str).collect();
    assert_eq!(tail, ["done", "loop.lsp successfully loaded."]);
}

/// A click on the canvas answers a routine's `getpoint`. No command runs while a routine waits,
/// and clicks used to go to object selection instead (found running the app by hand).
#[test]
fn a_canvas_click_answers_a_routine_waiting_for_a_point() {
    use cadcraft_engine::geom::Vec2;
    use egui::{Event, Modifiers, PointerButton, vec2};
    let mut app = CadApp::new(Session::new(), Services::default());
    app.canvas.zoom_pending = false;
    let mut h = egui_kittest::Harness::builder().with_size(vec2(1600.0, 1000.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(3);
    h.state_mut().session.cmdline("(setq p (getpoint \"\nPick: \"))").unwrap();
    h.run_steps(2);
    let target = Vec2::new(1.0, 2.0);
    let pos = h.state().canvas.xf.unwrap().to_screen(target);
    h.event(Event::PointerMoved(pos));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
    let app = h.state();
    assert!(!app.session.lisp_running(), "the click answered the prompt");
    let p = app.session.lisp_var("P").as_point().expect("a point");
    assert!((p[0] - target.x).abs() < 0.05 && (p[1] - target.y).abs() < 0.05, "{p:?}");
    assert!(app.session.selection().is_empty(), "the click selected nothing");
}

#[test]
fn lisp_approval_round_trips_through_host_profile() {
    use cadcraft_engine::lisp::trust::{approve, approved, is_approved, revoke, source_sha};

    let _permissions = Permissions::new();

    let text = "(setq profile_review 701)";
    let sha = source_sha(text);
    let was_approved = is_approved(&sha);
    let mut app = CadApp::new(Session::new(), Services::default());
    assert!(approve(&sha));
    let saved = app.profile_json();
    assert!(serde_json::from_str::<serde_json::Value>(&saved).unwrap()["lispApproved"].as_array().unwrap().contains(&serde_json::json!(sha)));
    assert!(revoke(&sha));
    app.load_profile(&saved);
    assert!(is_approved(&sha));
    app.open_bytes("profile-review.lsp", text.as_bytes());
    assert!(!app.session.lisp_review_pending());
    assert_eq!(app.session.lisp_var("PROFILE_REVIEW").as_number(), Some(701.0));
    let before = approved();
    app.load_profile(r#"{"lispApproved": "bad"}"#);
    app.load_profile(r#"{"fonts": {}}"#);
    assert_eq!(approved(), before);
    if !was_approved {
        revoke(&sha);
    }
}

#[test]
fn panel_shows_review_state() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    let _permissions = Permissions::new();
    let reviewed = "(defun c:panel-edit () (command \"line\" \"0,0\" \"10,0\" \"\"))";
    let unreviewed = "(setq panel_unreviewed 13)";
    let reviewed_sha = trust::source_sha(reviewed);
    let unreviewed_sha = trust::source_sha(unreviewed);
    let mut app = CadApp::new(Session::new(), Services::default());
    app.run("lisptrust", json!({"action": "approve", "sha256": reviewed_sha})).unwrap();
    app.run("appload", json!({"name": "reviewed.lsp", "text": reviewed})).unwrap();
    app.open_bytes("unreviewed.lsp", unreviewed.as_bytes());
    assert!(app.session.lisp_review_pending());
    app.session.cmdline("Y").unwrap();
    assert!(!trust::is_approved(&unreviewed_sha));
    assert!(app.session.lisp_audit().is_empty());

    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 768.0))
        .build_ui_state(|ui, app: &mut CadApp| cadcraft_ui_egui::i18n::with_language("en", || cadcraft_ui_egui::lisp_panel::body(ui, app)), app);
    harness.run_steps(3);
    for label in ["reviewed.lsp", "unreviewed.lsp", "Reviewed", "Unreviewed", &reviewed_sha[..8], &unreviewed_sha[..8]] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    assert!(harness.query_by_label("No LISP edits in this session").is_some());
    assert_eq!(harness.query_all_by_label("Created: 1").count(), 0);

    let invalid = "(defun";
    harness.state_mut().run("lisptrust", json!({"action": "approve", "sha256": trust::source_sha(invalid)})).unwrap();
    assert!(harness.state_mut().run("appload", json!({"name": "reviewed.lsp", "text": invalid})).is_err());
    harness.run_steps(3);
    assert!(harness.query_by_label(&reviewed_sha[..8]).is_some());
    assert!(harness.query_by_label(&trust::source_sha(invalid)[..8]).is_none());

    harness.state_mut().session.cmdline("PANEL-EDIT").unwrap();
    assert_eq!(harness.state().session.lisp_audit().len(), 1);
    let record = harness.state().session.lisp_audit().into_iter().next().unwrap();
    assert_eq!((record.created, record.modified, record.deleted), (1, 0, 0));
    harness.run_steps(3);
    assert!(harness.query_by_label("No LISP edits in this session").is_none());
    assert_eq!(harness.query_all_by_label("Created: 1").count(), 1);
    assert!(harness.query_by_label("Modified: 0").is_some());
    assert!(harness.query_by_label("Deleted: 0").is_some());
    assert_eq!(harness.query_all_by_label("reviewed.lsp").count(), 2);
    let time = format!("Time: {} UTC", cadcraft_ui_egui::autosave::utc(record.at_ms / 1000));
    assert!(harness.query_by_label(time.as_str()).is_some(), "{time}");
    assert!(harness.query_by_label(format!("Undo: {}", record.undo_label).as_str()).is_some());

    harness.state_mut().run("lisptrust", json!({"action": "revoke", "sha256": reviewed_sha})).unwrap();
    harness.run_steps(3);
    assert!(harness.query_by_label("Reviewed").is_none());
    assert_eq!(harness.query_all_by_label("Unreviewed").count(), 2);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn panel_folder_controls_use_sandbox_commands() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let _permissions = Permissions::new();
    sandbox::set_write_roots(Vec::new());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize().unwrap();
    let mut harness = Harness::builder().with_size(egui::vec2(720.0, 768.0)).build_ui_state(
        |ui, app: &mut CadApp| cadcraft_ui_egui::i18n::with_language("en", || cadcraft_ui_egui::lisp_panel::body(ui, app)),
        CadApp::new(Session::new(), Services::default()),
    );
    harness.run_steps(3);
    harness.get_by_label("Allowed folders…").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("No allowed folders").is_some());
    // Text events only reach a TextEdit that egui has already focused.
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Folder path").focus();
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Folder path").type_text(&root.to_string_lossy());
    harness.run_steps(3);
    harness.get_by_label("Add").click();
    harness.run_steps(3);
    assert_eq!(sandbox::write_roots(), std::slice::from_ref(&root));
    assert!(harness.query_by_label(root.to_string_lossy().as_ref()).is_some());
    harness.get_by_label("Remove").click();
    harness.run_steps(3);
    assert!(sandbox::write_roots().is_empty());
    assert!(harness.query_by_label("No allowed folders").is_some());
    assert!(harness.state().session.lisp_audit().is_empty());
}

/// SS (TK.dll) typed after NETLOAD: the rows selected wait for its dialog, filled from the row
/// when one is selected; Chèn writes it, with the lengths and weights worked out again.
#[test]
fn ss_dialog_fills_from_the_row_and_writes_it() {
    let mut app = CadApp::new(Session::new(), Services::default());
    let dir = std::env::temp_dir().join(format!("ubotcad-tk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("TK.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    let mut hs = vec![app.session.execute("line", &serde_json::json!({"points": [[0, 0], [10, 0]]})).unwrap()["handles"][0].clone()];
    for (i, tag) in ["SH", "DK", "SLKC", "SLT", "L1", "L2", "L3", "CD", "SLTB", "TCD", "TKL", "CDTONG"].iter().enumerate() {
        hs.push(
            app.session.execute("attdef", &serde_json::json!({"tag": tag, "default": "-", "at": [0, i], "height": 1})).unwrap()["handle"].clone(),
        );
    }
    app.session.execute("block", &serde_json::json!({"name": "moctrai-ntluyen", "base": [0, 0], "handles": hs, "keep": "delete"})).unwrap();
    let attribs = serde_json::json!({"SH": "1", "DK": "16", "SLKC": "2", "SLT": "4", "L1": "300", "L2": "5000", "L3": "0"});
    app.session.execute("insert", &serde_json::json!({"name": "moctrai-ntluyen", "at": [0, 0], "attribs": attribs})).unwrap();
    assert_eq!(app.cmdline("SS"), None);
    for input in ["ALL", ""] {
        app.session.cmdline(input).unwrap();
    }
    assert_eq!(app.session.netlpc.tk.ss_queue.len(), 1);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| cadcraft_ui_egui::ssdlg::show(&mut app, ui.ctx()));
    out.textures_delta.clear();
    assert_eq!((app.ss.fields.sh.as_str(), app.ss.fields.l2.as_str(), app.ss.fields.l3.as_str()), ("1", "5000", ""));
    assert_eq!(app.ss.lengths, [true, true, false]);
    assert_eq!(cadcraft_ui_egui::ssdlg::calc("5000+350").as_deref(), Some("5350"));
    app.ss.fields.l2 = "12000".into();
    cadcraft_ui_egui::ssdlg::commit(&mut app);
    assert!(app.session.netlpc.tk.ss_queue.is_empty() && app.ss.current.is_none());
    let d = app.session.doc().unwrap();
    let cadcraft_doc::EntityKind::Insert(ins) = &d.model.last().unwrap().kind else { panic!() };
    let a = |t: &str| ins.attribs.iter().find(|x| x.tag == t).unwrap().text.value.clone();
    assert_eq!([a("L2"), a("CD"), a("SLTB"), a("CDTONG")], ["12000", "13020", "8", "(12300+1*720)"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// VD (VD.dll) typed after NETLOAD opens its form (each tab and Khai báo dầm giao draw); the
/// cross beams accepted go back to the support; "Vẽ" asks for the point.
#[test]
fn vd_opens_its_form_and_draw_asks_for_the_point() {
    let mut app = CadApp::new(Session::new(), Services::default());
    let dir = std::env::temp_dir().join(format!("ubotcad-vd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("VD.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    assert_eq!(app.cmdline("VD"), None);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::vddlg::DIALOG));
    assert_eq!(app.session.netlpc.vd.bars.len(), 4);
    let ctx = egui::Context::default();
    for tab in 0..3 {
        app.vd.tab = tab;
        if tab == 0 {
            app.vd.cross = Some((1, app.session.netlpc.vd.cross_rows(1)));
        }
        let mut open = true;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| cadcraft_ui_egui::vddlg::dialog(&mut app, ui.ctx(), &mut open));
        out.textures_delta.clear();
        assert!(open);
    }
    let rows = app.vd.cross.take().unwrap().1;
    assert_eq!(rows[1], ["400", "700", "3500", "120"].map(String::from));
    app.session.netlpc.vd.set_cross(1, &rows[..1]);
    assert_eq!(app.session.netlpc.vd.geo[1].cross, ["500a800b100c120"]);
    // A support without a type: one bar row fewer.
    app.session.netlpc.vd.geo[3].kind.clear();
    app.session.netlpc.vd.sync_bars();
    assert_eq!(app.session.netlpc.vd.bars.len(), 3);
    app.ui.dialog = None;
    app.start("vd");
    assert_eq!(app.session.current_prompt().map(|p| p.message), Some("Chọn điểm vẽ dầm".to_string()));
    assert_eq!(app.cmdline(""), None);
    assert!(app.session.running.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// VMC (VD.dll) typed after NETLOAD opens Form3 (both tabs draw); "Vẽ dầm" asks for the point;
/// "Lấy thông số dầm" hides it while selecting and brings it back.
#[test]
fn vmc_opens_its_form_and_read_brings_it_back() {
    let mut app = CadApp::new(Session::new(), Services::default());
    let dir = std::env::temp_dir().join(format!("ubotcad-vmc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("VD.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    assert_eq!(app.cmdline("VMC"), None);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::vddlg::DIALOG_VMC));
    let ctx = egui::Context::default();
    for tab in 0..2 {
        app.vd.vmc_tab = tab;
        let mut open = true;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| cadcraft_ui_egui::vddlg::dialog_vmc(&mut app, ui.ctx(), &mut open));
        out.textures_delta.clear();
        assert!(open);
    }
    app.ui.dialog = None;
    app.start("vmc");
    assert_eq!(app.session.current_prompt().map(|p| p.message), Some("Chọn điểm vẽ mặt cắt ngang".to_string()));
    assert_eq!(app.cmdline(""), None);
    // Lấy thông số dầm: selecting, then the form again.
    app.vd.vmc_reading = true;
    app.start("vmc");
    app.session.input(cadcraft_engine::Input::Keyword("Read".into())).unwrap();
    cadcraft_ui_egui::vddlg::resume(&mut app);
    assert_eq!(app.ui.dialog, None);
    assert_eq!(app.cmdline(""), None);
    cadcraft_ui_egui::vddlg::resume(&mut app);
    assert_eq!(app.ui.dialog.as_deref(), Some(cadcraft_ui_egui::vddlg::DIALOG_VMC));
    let _ = std::fs::remove_dir_all(dir);
}

/// The guide's install (NETLOAD Setup_CAD13later.dll, SAYHELLO) puts LPC's StructuralApps menu on the
/// menu bar; its items run the apps' commands; it comes back with UbotCAD until SAYBYE.
#[test]
fn sayhello_puts_the_structural_apps_menu_on_the_bar_and_keeps_it() {
    use cadcraft_ui_egui::menus::{Entry, STRUCTURAL_APPS, tree};
    let mut app = CadApp::new(Session::new(), Services::default());
    let dir = std::env::temp_dir().join(format!("ubotcad-setup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("Setup_CAD13later.dll");
    std::fs::write(&dll, b"MZ ... BSJB ... Acmgd ... accoremgd").unwrap();
    app.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    assert!(!tree(&app).iter().any(|(m, _)| m == STRUCTURAL_APPS));
    assert_eq!(app.cmdline("SAYHELLO"), None);
    let menus = tree(&app);
    let (_, items) = menus.iter().find(|(m, _)| m == STRUCTURAL_APPS).expect("StructuralApps on the bar");
    let ids = |es: &[Entry]| -> Vec<String> {
        fn walk(es: &[Entry], out: &mut Vec<String>) {
            for e in es {
                match e {
                    Entry::Item { id, .. } => out.push(id.clone()),
                    Entry::Sub { children, .. } => walk(children, out),
                }
            }
        }
        let mut out = Vec::new();
        walk(es, &mut out);
        out
    };
    let ids = ids(items);
    for id in ["vdload", "netloadall", "vd", "mcn", "tkd", "vmc", "tkmc", "vc", "htc", "tktc", "rts", "sht", "shtt", "tks", "tkt", "prs", "aboutst"] {
        assert!(ids.iter().any(|i| i == id), "{id} missing from {ids:?}");
    }
    // Load dầm, then Vẽ dầm VD: VD's form, as VD typed opens it.
    cadcraft_ui_egui::menus::activate(&mut app, "vdload");
    assert!(app.session.knows("VD"));
    cadcraft_ui_egui::menus::activate(&mut app, "vd");
    assert!(app.ui.dialog.is_some(), "VD from the menu opens its form");
    // Kept with the preferences: a new UbotCAD has the menu again.
    let prefs = app.prefs_json();
    let mut again = CadApp::new(Session::new(), Services::default());
    again.load_prefs(&prefs);
    assert!(tree(&again).iter().any(|(m, _)| m == STRUCTURAL_APPS));
    // Removing it is the install the other way (I.3): NETLOAD the setup, SAYBYE.
    again.session.execute("netload", &serde_json::json!({"path": dll.to_string_lossy()})).unwrap();
    assert_eq!(again.cmdline("SAYBYE"), None);
    assert!(!tree(&again).iter().any(|(m, _)| m == STRUCTURAL_APPS));
    assert!(!again.prefs_json().contains("structuralApps"));
    let _ = std::fs::remove_dir_all(dir);
}

/// UbotCAD Master V3, APPLOAD (V3-FI-09/11): the review question is a dialog in the middle of the
/// window. An Enter typed out of habit no longer answers it with the default No; "Load Once"
/// loads; a second file waits for its own question instead of cancelling the first; Esc does not
/// load.
#[test]
fn the_review_dialog_loads_and_queues_files() {
    use egui::{Key, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let _permissions = Permissions::new();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.open_bytes("review-a.lsp", b"(setq review_a 1)");
    app.open_bytes("review-b.lsp", b"(setq review_b 2)");
    assert!(app.session.lisp_review_pending());
    let mut h = Harness::builder().with_size(vec2(1366.0, 768.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            cadcraft_ui_egui::i18n::with_language("en", || {
                app.logic(ui.ctx());
                app.ui(ui);
            })
        },
        app,
    );
    h.run_steps(3);
    assert!(h.query_by_label("Load an unreviewed LISP file?").is_some());
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().session.lisp_review_pending(), "Enter does not answer No");
    h.get_by_label("Load Once").click();
    h.run_steps(4);
    assert_eq!(h.state().session.lisp_var("REVIEW_A").as_number(), Some(1.0));
    assert!(h.state().session.lisp_review_pending(), "review-b.lsp asks next");
    h.key_press(Key::Escape);
    h.run_steps(4);
    assert!(!h.state().session.lisp_review_pending());
    assert_eq!(h.state().session.lisp_var("REVIEW_B").as_number(), None);
}
