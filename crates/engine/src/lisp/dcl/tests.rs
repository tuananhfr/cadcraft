#![allow(clippy::unwrap_used)]

use super::*;
use crate::cmd::file::{EntityCodec, set_entity_codec};
use crate::lisp::value::to_text;

fn session() -> Session {
    set_entity_codec(EntityCodec { groups: cadcraft_io::entity_groups, entity: cadcraft_io::entity_from_groups, records: cadcraft_io::entity_records, attrib: cadcraft_io::attrib_from_groups });
    Session::new()
}

/// A dialog written the way the LPC library writes them: comments, `@include`, a prototype of
/// its own, a radio cluster, a popup list, the standard OK/Cancel row.
const STEEL: &str = r#"
// Thép cột — test dialog
@include "base.dcl"
/* a block
   comment */
my_edit : edit_box { edit_width = 8; allow_accept = true; }
thep : dialog {
  label = "Thép cột";
  initial_focus = "dk";
  : boxed_column { label = "Kích thước";
    : my_edit { key = "dk"; label = "Đường kính (mm)"; value = "12"; }
    : popup_list { key = "mac"; label = "Mác thép"; list = "CB240\nCB300\nCB400"; value = "2"; }
    : toggle { key = "dai"; label = "Có đai"; value = "1"; }
  }
  : boxed_radio_row { key = "kieu"; label = "Kiểu";
    : radio_button { key = "vuong"; label = "Vuông"; value = "1"; }
    : radio_button { key = "tron"; label = "Tròn"; }
  }
  : list_box { key = "ds"; height = 6; width = 30; }
  : image { key = "hinh"; width = 20; aspect_ratio = 1; color = 0; }
  spacer_1;
  ok_cancel;
  errtile
}
"#;

#[test]
fn parses_prototypes_comments_and_the_base_tiles() {
    let file = parse(STEEL).unwrap();
    assert_eq!(file.dialogs, vec!["thep".to_string()]);
    let d = file.dialog("thep").unwrap();
    assert_eq!(d.label(), "Thép cột");
    let dk = d.find("dk").unwrap();
    assert_eq!(dk.kind, "edit_box");
    assert_eq!(dk.attr("edit_width"), Some("8"), "the prototype's attributes");
    assert!(dk.flag("allow_accept"));
    let ok = d.find("accept").unwrap();
    assert_eq!((ok.kind.as_str(), ok.label()), ("button", "OK"));
    assert!(ok.flag("is_default"));
    assert!(d.find("cancel").unwrap().flag("is_cancel"));
    assert!(d.find("error").unwrap().flag("is_error_tile"));
    assert!(d.find("kieu").unwrap().is_radio_cluster());
    // A reference without `;` before the closing brace.
    assert_eq!(d.children.last().unwrap().kind, "text");
    assert_eq!(d.walk().iter().filter(|t| t.kind == "spacer").count(), 2);
}

#[test]
fn says_what_is_wrong_in_a_dcl_file() {
    let e = parse("a : dialog { label = \"x\"; ").unwrap_err();
    assert!(e.contains("closing brace is missing"), "{e}");
    let e = parse("a : dialog { label = \"x; }").unwrap_err();
    assert!(e.contains("not closed"), "{e}");
    let e = parse("a : dialog {\n : butten { key = \"b\"; } }").unwrap().dialog("a").unwrap_err();
    assert!(e.contains("unknown tile \"butten\""), "{e}");
    let e = parse("loop : column { loop; } a : dialog { loop; }").unwrap().dialog("a").unwrap_err();
    assert!(e.contains("too deep"), "{e}");
    let e = parse("a : column { }").unwrap().dialog("a").unwrap_err();
    assert!(e.contains("not a dialog"), "{e}");
    assert!(parse("a : dialog { }").unwrap().dialog("b").is_err());
}

const ROUTINE: &str = r#"
(defun c:thep (/ id st)
  (setq id (load_dialog "thep.dcl"))
  (if (not (new_dialog "thep" id)) (exit))
  (start_list "ds")
  (mapcar 'add_list '("Cột C1" "Cột C2" "Cột C3"))
  (end_list)
  (start_list "ds" 1 1)
  (add_list "Cột C2a")
  (end_list)
  (setq w (dimx_tile "hinh") h (dimy_tile "hinh"))
  (start_image "hinh") (fill_image 0 0 w h 1) (vector_image 0 0 w h 7) (end_image)
  (set_tile "dk" "16")
  (mode_tile "dai" 1)
  (client_data_tile "ds" "danh sach")
  (action_tile "tron" "(setq kieu $key)")
  (action_tile "ds" "(setq chon $value why $reason data $data)")
  (action_tile "accept" "(setq dk (atof (get_tile \"dk\")) mac (get_tile \"mac\") radio (get_tile \"kieu\")) (done_dialog 1)")
  (setq st (start_dialog))
  (unload_dialog id)
  (setq ketqua st)
  (princ))
"#;

fn start(s: &mut Session) {
    s.lisp_keep_dcl_file("thep.dcl", STEEL).unwrap();
    s.cmdline(ROUTINE).unwrap();
    s.cmdline("THEP").unwrap();
}

#[test]
fn a_routine_waits_for_its_dialog_and_gets_what_the_user_chose() {
    let mut s = session();
    start(&mut s);
    assert!(s.lisp_running());
    let d = s.lisp_dialog().expect("the dialog is shown");
    assert_eq!(d.name, "thep");
    assert_eq!(d.values["dk"], "16", "set_tile");
    assert_eq!(d.values["mac"], "2");
    assert_eq!(d.values["dai"], "1");
    assert_eq!(d.values["kieu"], "vuong", "the cluster's value is the button that is on");
    assert_eq!(d.lists["ds"], vec!["Cột C1", "Cột C2a", "Cột C3"], "start_list 1 changes an item");
    assert_eq!(d.lists["mac"], vec!["CB240", "CB300", "CB400"]);
    assert!(d.disabled.contains("dai"));
    assert_eq!(d.focus.as_deref(), Some("dk"));
    assert_eq!(
        d.images["hinh"],
        vec![ImageOp::Fill { x: 0, y: 0, w: 140, h: 15, color: 1 }, ImageOp::Vector { x1: 0, y1: 0, x2: 140, y2: 15, color: 7 }]
    );

    // The user types, picks, switches the radio button, double-clicks a list item.
    s.lisp_dialog_event("dk", Some("25"), REASON_EDIT_LOST_FOCUS);
    s.lisp_dialog_event("mac", Some("0"), REASON_SELECTED);
    s.lisp_dialog_event("tron", Some("1"), REASON_SELECTED);
    s.lisp_dialog_event("ds", Some("2"), REASON_DOUBLE_CLICK);
    // A tile that is off does nothing.
    s.lisp_dialog_event("dai", Some("0"), REASON_SELECTED);
    let d = s.lisp_dialog().unwrap();
    assert_eq!((d.values["vuong"].as_str(), d.values["tron"].as_str(), d.values["kieu"].as_str()), ("0", "1", "tron"));
    assert_eq!(d.values["dai"], "0", "the value changes, the action doesn't run");
    assert_eq!(to_text(&s.lisp_var("KIEU"), true), "\"tron\"");
    assert_eq!(to_text(&s.lisp_var("CHON"), true), "\"2\"");
    assert_eq!(to_text(&s.lisp_var("WHY"), true), "4");
    assert_eq!(to_text(&s.lisp_var("DATA"), true), "\"danh sach\"");

    s.lisp_dialog_event("accept", None, REASON_SELECTED);
    assert!(s.lisp_dialog().is_none());
    assert!(!s.lisp_running());
    assert_eq!(to_text(&s.lisp_var("KETQUA"), true), "1");
    assert_eq!(to_text(&s.lisp_var("DK"), true), "25.0");
    assert_eq!(to_text(&s.lisp_var("MAC"), true), "\"0\"");
    assert_eq!(to_text(&s.lisp_var("RADIO"), true), "\"tron\"");
}

#[test]
fn cancel_escape_and_programmatic_runs_close_the_dialog() {
    let mut s = session();
    // Cancel has no action: the button's role closes the dialog with 0.
    start(&mut s);
    s.lisp_dialog_event("cancel", None, REASON_SELECTED);
    assert!(!s.lisp_running());
    assert_eq!(to_text(&s.lisp_var("KETQUA"), true), "0");
    // Esc presses Cancel.
    s.cmdline("(setq ketqua nil)").unwrap();
    s.cmdline("THEP").unwrap();
    assert!(s.lisp_dialog().is_some());
    s.cancel();
    assert!(!s.lisp_running());
    assert_eq!(to_text(&s.lisp_var("KETQUA"), true), "0");
    assert!(!s.log.iter().any(|l| l.contains("Function cancelled")), "the routine carried on: {:?}", s.log);
    // A dialog without buttons closes with 0 on Esc.
    s.lisp_keep_dcl_file("bare.dcl", "bare : dialog { : text { label = \"x\"; } }").unwrap();
    s.cmdline("(progn (new_dialog \"bare\" (load_dialog \"bare\")) (setq b (start_dialog)))").unwrap();
    assert!(s.lisp_dialog().is_some());
    s.lisp_dialog_cancel();
    assert_eq!(to_text(&s.lisp_var("B"), true), "0");
    // Nobody answers a programmatic run's dialog: it is cancelled.
    let r = s.lisp_eval("(progn (new_dialog \"bare\" (load_dialog \"bare\")) (start_dialog))", false, true, Vec::new()).unwrap();
    assert_eq!(r.unwrap().map(|v| to_text(&v, true)), Ok("0".into()));
    assert!(s.lisp_dialog().is_none());
}

#[test]
fn dialog_errors_end_the_routine_and_close_the_dialog() {
    let mut s = session();
    s.lisp_keep_dcl_file("thep.dcl", STEEL).unwrap();
    // An error inside an action.
    s.cmdline("(progn (new_dialog \"thep\" (load_dialog \"thep\")) (action_tile \"accept\" \"(/ 1 0)\") (start_dialog))").unwrap();
    s.lisp_dialog_event("accept", None, REASON_SELECTED);
    assert!(!s.lisp_running());
    assert!(s.lisp_dialog().is_none());
    assert!(s.log.iter().any(|l| l.contains("divide by zero")), "{:?}", s.log);
    // An action may not wait for input.
    s.cmdline("(progn (new_dialog \"thep\" (load_dialog \"thep\")) (action_tile \"accept\" \"(getpoint)\") (start_dialog))").unwrap();
    s.lisp_dialog_event("accept", None, REASON_SELECTED);
    assert!(!s.lisp_running());
    assert!(s.log.iter().any(|l| l.contains("can't ask for input")), "{:?}", s.log);
    // A file that isn't there, a dialog that isn't in it, tiles without a dialog.
    assert_eq!(eval(&mut s, "(load_dialog \"khong-co.dcl\")"), "-1");
    assert_eq!(eval(&mut s, "(new_dialog \"khong\" (load_dialog \"thep\"))"), "nil");
    assert_eq!(eval(&mut s, "(new_dialog \"thep\" 999)"), "nil");
    assert!(err(&mut s, "(get_tile \"dk\")").contains("no dialog is open"));
    // A routine that ends with its dialog prepared but not started leaves nothing open.
    eval(&mut s, "(new_dialog \"thep\" (load_dialog \"thep\"))");
    assert!(err(&mut s, "(get_tile \"dk\")").contains("no dialog is open"), "the next run starts without it");
}

#[test]
fn done_dialog_and_term_dialog() {
    let mut s = session();
    s.lisp_keep_dcl_file("thep.dcl", STEEL).unwrap();
    // `done_dialog` with a status of the routine's own, from the default action.
    s.cmdline("(progn (new_dialog \"thep\" (load_dialog \"thep\") \"(done_dialog 7)\") (setq r (start_dialog)))").unwrap();
    s.lisp_dialog_event("dk", Some("1"), REASON_EDIT_LOST_FOCUS);
    assert_eq!(to_text(&s.lisp_var("R"), true), "7");
    // `term_dialog` closes as cancelled (-1).
    s.cmdline("(progn (new_dialog \"thep\" (load_dialog \"thep\")) (action_tile \"tron\" \"(term_dialog)\") (setq r (start_dialog)))").unwrap();
    s.lisp_dialog_event("tron", Some("1"), REASON_SELECTED);
    assert_eq!(to_text(&s.lisp_var("R"), true), "-1");
    // get_attr reads the DCL.
    assert_eq!(eval(&mut s, "(progn (new_dialog \"thep\" (load_dialog \"thep\")) (get_attr \"dk\" \"edit_width\"))"), "\"8\"");
}

#[test]
fn appload_keeps_a_dcl_file_for_load_dialog() {
    let mut s = session();
    let r = s.execute("appload", &serde_json::json!({ "name": "Thep.DCL", "text": STEEL })).unwrap();
    assert!(r["output"][0].as_str().unwrap().contains("1 dialogs kept for load_dialog"), "{r}");
    // Kept, not run: no approval asked, nothing loaded as an application.
    assert!(crate::lisp::loaded_files(&s).is_empty());
    assert_eq!(eval(&mut s, "(new_dialog \"thep\" (load_dialog \"thep\"))"), "T");
    assert_eq!(eval(&mut s, "(new_dialog \"thep\" (load_dialog \"Thep.dcl\"))"), "T");
    // A broken one says why.
    let e = s.execute("appload", &serde_json::json!({ "name": "hong.dcl", "text": "a : dialog {" })).unwrap_err().to_string();
    assert!(e.contains("hong.dcl") && e.contains("missing"), "{e}");
    s.lisp_load_interactive("drop.dcl", "drop : dialog { ok_only; }").unwrap();
    assert_eq!(eval(&mut s, "(new_dialog \"drop\" (load_dialog \"drop\"))"), "T");
}

/// A library on disk, the way LPC ships one: a loader `.lsp` that `load`s its other files by bare
/// name, and a `.dcl` beside them that `load_dialog` names without a folder. Loading the loader
/// from its folder (APPLOAD with a path) is enough: the rest are found next to it (25/11: the
/// release build only kept the loaded file's name, so `load_dialog "x.dcl"` returned -1).
#[test]
fn a_library_finds_its_dcl_and_lsp_files_beside_the_loaded_file() {
    let dir = std::env::temp_dir().join(format!("ubotcad-dcl-lib-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let loader = "(load \"phu\") (defun c:THEPLIB () (princ))";
    let helper = "(defun lib-dialog () (new_dialog \"thep\" (load_dialog \"thep.dcl\")))";
    std::fs::write(dir.join("Loader.lsp"), loader).unwrap();
    std::fs::write(dir.join("phu.lsp"), helper).unwrap();
    std::fs::write(dir.join("thep.dcl"), STEEL).unwrap();
    for text in [loader, helper] {
        assert!(crate::lisp::trust::approve(&crate::lisp::trust::source_sha(text)));
    }
    let mut s = session();
    // Not found before anything was loaded from that folder.
    assert_eq!(eval(&mut s, "(load_dialog \"thep.dcl\")"), "-1");
    let path = dir.join("Loader.lsp").to_string_lossy().into_owned();
    let r = s.execute("appload", &serde_json::json!({ "path": path })).unwrap();
    assert!(r.get("error").is_none(), "{r}");
    assert_eq!(eval(&mut s, "(lib-dialog)"), "T");
    let found = eval(&mut s, "(findfile \"thep.dcl\")");
    assert!(found.ends_with("thep.dcl\"") && found.len() > "\"thep.dcl\"".len(), "{found}");
    assert_eq!(eval(&mut s, "(findfile \"khong-co.dcl\")"), "nil");
    s.lisp_dialog_cancel();
    let _ = std::fs::remove_dir_all(&dir);
}

fn eval(s: &mut Session, code: &str) -> String {
    match s.lisp_eval(code, false, true, Vec::new()).unwrap().unwrap() {
        Ok(v) => to_text(&v, true),
        Err(e) => panic!("{code}: {e}"),
    }
}

fn err(s: &mut Session, code: &str) -> String {
    s.lisp_eval(code, false, true, Vec::new()).unwrap().unwrap().unwrap_err()
}

/// Every dialog of a folder of real `.dcl` files parses and resolves:
/// `UBOTCAD_DCL_CORPUS=<folder> cargo test -p cadcraft-engine --lib dcl_corpus -- --ignored`.
#[test]
#[ignore]
fn dcl_corpus() {
    let Ok(dir) = std::env::var("UBOTCAD_DCL_CORPUS") else { return };
    let mut files = 0;
    let mut dialogs = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dcl")) {
            continue;
        }
        let bytes = std::fs::read(&p).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect());
        let file = parse(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        for name in &file.dialogs {
            let d = file.dialog(name).unwrap_or_else(|e| panic!("{} {name}: {e}", p.display()));
            println!(
                "{}: {name} {} tiles, {} keys",
                p.file_name().unwrap().to_string_lossy(),
                d.walk().len(),
                d.walk().iter().filter(|t| t.key().is_some()).count()
            );
            dialogs += 1;
        }
        files += 1;
    }
    println!("{files} files, {dialogs} dialogs");
    assert!(files > 0);
}
