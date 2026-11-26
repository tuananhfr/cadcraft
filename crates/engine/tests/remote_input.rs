//! The pi-core origin (`remote::with_remote_input`): nothing a request names reads or writes a file
//! on disk, whatever form it takes (JSON, typed, chained, script, LISP, xref paths in a sent
//! drawing), while drawing work, `open {data}`, `new` and `document.bytes` still run.
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};

use cadcraft_engine::cmd::file::{IoHooks, base64_decode, base64_encode, set_io};
use cadcraft_engine::cmd::registry::{RiskClass, command_registry};
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{Block, Drawing, Entity, EntityKind, Insert, XrefStatus};
use cadcraft_engine::remote::{REFUSAL, refusal, with_remote_input};
use cadcraft_engine::{EngineError, Session, command_specs};
use serde_json::{Value, json};

const MARK: &str = "SECRET-MARK";
const REFUSED: &str = "Files are not available from pi-core";

fn setup() -> Session {
    static HOOKS: Once = Once::new();
    HOOKS.call_once(|| {
        set_io(IoHooks {
            read: |bytes, name| cadcraft_io::read(bytes, name).map_err(|e| e.to_string()),
            write: |drawing, name| cadcraft_io::write(drawing, name).map_err(|e| e.to_string()),
            plot: Some(|drawing, space, options| cadcraft_io::plotter::plot(drawing, space, options).map_err(|e| e.to_string())),
        });
    });
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadcraft-remote-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A drawing whose only object is a TEXT reading [`MARK`].
fn marked() -> Drawing {
    let mut s = setup();
    s.execute("text", &json!({"at": [0, 0], "text": MARK, "height": 2.5})).unwrap();
    s.doc().unwrap().clone()
}

/// A drawing file holding [`MARK`].
fn marked_file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, cadcraft_io::write(&marked(), name).unwrap()).unwrap();
    path
}

/// The open drawing as DXF text, to look for [`MARK`].
fn dxf(s: &Session) -> String {
    cadcraft_io::write_dxf(s.doc().unwrap())
}

fn assert_refused(id: &str, r: &Result<Value, EngineError>) {
    let e = r.as_ref().err().map(ToString::to_string).unwrap_or_else(|| panic!("{id}: not refused: {r:?}"));
    assert!(e.contains(REFUSED), "{id}: {e}");
    assert!(!e.contains(MARK), "{id}: {e}");
}

#[test]
fn file_commands_are_refused_for_remote() {
    let mut s = setup();
    s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap();
    s.execute("table", &json!({"at": [0, 0], "rows": 2, "cols": 2})).ok();
    let table = s.doc().unwrap().model.iter().find(|e| matches!(e.kind, EntityKind::Table(_))).map(|e| e.handle.hex()).unwrap_or_default();
    let dir = folder("commands");
    let drawing = marked_file(&dir, "marked.dxf");
    let script = dir.join("marked.scr");
    std::fs::write(&script, format!("text 0,0 2.5 0 {MARK}\n")).unwrap();
    let lsp = dir.join("marked.lsp");
    std::fs::write(&lsp, format!("(princ \"{MARK}\")")).unwrap();
    let lin = dir.join("marked.lin");
    std::fs::write(&lin, format!("*{MARK},dashes\nA,1,-1\n")).unwrap();
    let out = |name: &str| text(&dir.join(name));
    let png = base64_encode(&cadcraft_io::write(&marked(), "x.png").unwrap());
    let calls = [
        ("open", json!({"path": text(&drawing)})),
        ("saveas", json!({"path": out("saved.dxf")})),
        ("qsave", json!({})),
        ("qsave", json!({"path": out("qsaved.dxf")})),
        ("export", json!({"path": out("export.png")})),
        ("exportpdf", json!({"path": out("export.pdf")})),
        ("wblock", json!({"path": out("wblock.dwg")})),
        ("insert", json!({"name": "M", "file": text(&drawing), "at": [0, 0]})),
        ("xattach", json!({"path": text(&drawing)})),
        ("imageattach", json!({"data": png, "name": "x.png"})),
        ("script", json!({"path": text(&script)})),
        ("appload", json!({"path": text(&lsp)})),
        ("import", json!({"path": text(&drawing)})),
        ("compare", json!({"path": text(&drawing)})),
        ("recover", json!({"path": text(&drawing)})),
        ("linetype", json!({"file": text(&lin), "load": "*"})),
        ("tableexport", json!({"handle": table, "path": out("table.csv")})),
        ("pdfbook", json!({"path": out("book.pdf")})),
        ("plot", json!({"path": out("plot.pdf")})),
        ("ubplot.folder", json!({"folder": text(&dir), "out": out("ubplot")})),
    ];
    let docs = s.docs.len();
    let objects = s.doc().unwrap().model.len();
    for (id, params) in &calls {
        let r = with_remote_input(|| s.execute(id, params));
        assert_refused(id, &r);
        assert_eq!(s.docs.len(), docs, "{id}");
        assert_eq!(s.doc().unwrap().model.len(), objects, "{id}");
        assert!(!dxf(&s).contains(MARK), "{id}");
        assert!(!s.log.iter().any(|l| l.contains(MARK)), "{id}");
    }
    let written: Vec<String> =
        std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let mut written: Vec<&str> = written.iter().map(String::as_str).filter(|n| !n.starts_with("marked")).collect();
    written.sort_unstable();
    assert!(written.is_empty(), "{written:?}");
}

#[test]
fn same_commands_still_work_without_flag() {
    let mut s = setup();
    s.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    let dir = folder("unflagged");
    let path = dir.join("saved.dxf");
    s.execute("saveas", &json!({"path": text(&path)})).unwrap();
    assert!(path.is_file());
    let marked = marked_file(&dir, "marked.dxf");
    s.execute("open", &json!({"path": text(&marked)})).unwrap();
    assert!(dxf(&s).contains(MARK));
}

/// Words of a params doc that name a file, a folder or an output.
fn names_a_path(doc: &str) -> bool {
    const WORDS: [&str; 7] = ["path", "file", "folder", "out", "dir", "template", "patternFile"];
    doc.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| WORDS.contains(&w))
}

#[test]
fn inventory_every_path_command_is_refused() {
    // Allowed by design: `open {data}`, `new` without a template, `document.bytes`, `plot` without
    // a path, and LISP, whose own file access is refused inside it.
    const ALLOWED: [&str; 5] = ["open", "new", "document.bytes", "plot", "lisp"];
    // The words match for another meaning: zoom out, a direction, an array along a path object, a field's text template,
    // a wall's path in arch.apply, a detected wall's centre line in drawing.detect, a grid axis's `dir` in drawing.basis_extract.
    const NOT_FILES: [&str; 9] =
        ["zoom", "zoom.realtime", "blocks.reference.grips", "array", "arraypath", "field", "arch.apply", "drawing.detect", "drawing.basis_extract"];
    // Allowed because their file access is refused where it happens, not by id.
    const READ_REFUSED_INSIDE: [(&str, &str); 4] = [
        ("insert", "a block already in the drawing; `file` is refused here and by path at the prompt"),
        ("linetype", "built-in linetypes; a .lin file goes through read_support_file, which refuses"),
        ("-linetype", "as LINETYPE"),
        ("ubplot.report", "reports a plan passed in memory; it reads and writes no file"),
    ];
    let registry = command_registry();
    let mut checked = 0;
    for spec in command_specs() {
        let risk = registry.iter().find(|m| m.stable_id == spec.id).map(|m| m.risk_class);
        let risky = matches!(risk, Some(RiskClass::File | RiskClass::Execute));
        let inside = READ_REFUSED_INSIDE.iter().any(|(id, _)| *id == spec.id);
        if !(risky || names_a_path(spec.params)) || ALLOWED.contains(&spec.id) || NOT_FILES.contains(&spec.id) || inside {
            continue;
        }
        checked += 1;
        assert_eq!(refusal(spec.id, &json!({})).as_deref(), Some(REFUSAL), "{} ({})", spec.id, spec.params);
    }
    assert!(checked > 40, "{checked}");
    // Every inventory exception is still a command, so a rename shows up here.
    for id in ALLOWED.iter().chain(&NOT_FILES).chain(READ_REFUSED_INSIDE.iter().map(|(id, _)| id)) {
        assert!(cadcraft_engine::find_command(id).is_some(), "{id}");
    }
    for (id, _) in READ_REFUSED_INSIDE {
        assert_eq!(refusal(id, &json!({})), None, "{id}");
    }
    assert_eq!(refusal("insert", &json!({"name": "B", "file": "x.dwg", "at": [0, 0]})).as_deref(), Some(REFUSAL));
    assert_eq!(refusal("insert", &json!({"name": "B", "at": [0, 0]})), None);
    assert_eq!(refusal("open", &json!({})).as_deref(), Some(REFUSAL));
    assert_eq!(refusal("open", &json!({"data": "", "path": "x.dxf"})).as_deref(), Some(REFUSAL));
    assert_eq!(refusal("open", &json!({"data": "", "name": "x.dxf"})), None);
    assert_eq!(refusal("new", &json!({"template": "x.dwt"})).as_deref(), Some(REFUSAL));
    assert_eq!(refusal("new", &json!({"metric": true})), None);
    assert_eq!(refusal("document.bytes", &json!({"format": "pdf"})), None);
    assert_eq!(refusal("lisp", &json!({"code": "(+ 1 2)"})), None);
    for id in [
        "close",
        "document.switch",
        "hatch.patterns",
        "save",
        "SCR",
        "_saveas",
        "ui.open",
        "ubplot.folder",
        "ubplot.publish",
        "ubplot.printers",
        "ubplot.approve",
    ] {
        assert_eq!(refusal(id, &json!({})).as_deref(), Some(REFUSAL), "{id}");
    }
    for id in ["line", "circle", "l", "erase", "layer", "text", "drawing.inspect", "entities", "hatch", "ubplot.scan", "ubplot.compare"] {
        assert_eq!(refusal(id, &json!({})), None, "{id}");
    }
}

#[test]
fn chained_input_is_refused() {
    let mut s = setup();
    let docs = s.docs.len();
    let _ = with_remote_input(|| s.cmdline("circle 0,0 5 open C:/nope.dwg"));
    assert!(s.doc().unwrap().model.iter().any(|e| matches!(e.kind, EntityKind::Circle(_))));
    assert_eq!(s.docs.len(), docs);
    let typed = with_remote_input(|| s.cmdline("open"));
    assert!(typed.unwrap_err().to_string().contains(REFUSED));
    assert_eq!(s.docs.len(), docs);

    let dir = folder("chained");
    let path = dir.join("chained.dxf");
    let before = s.log.len();
    let r = with_remote_input(|| s.script(&format!("circle 0,0 5\nsaveas {}\n", text(&path))));
    let echoed = s.log.iter().skip(before).any(|l| l.contains(REFUSED));
    assert!(echoed || r.is_err_and(|e| e.to_string().contains(REFUSED)), "{:?}", s.log);
    assert!(!path.exists());
    let r = with_remote_input(|| s.cmdline(&format!("_saveas {}", text(&path)))).map(|()| Value::Null);
    assert_refused("typed saveas", &r);
    assert!(!path.exists());
}

fn lisp(s: &mut Session, code: &str) -> String {
    let r = with_remote_input(|| s.execute("lisp", &json!({"code": code})));
    let r = match r {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    };
    assert!(!r.contains(MARK), "{code}: {r}");
    r
}

fn lisp_path(p: &Path) -> String {
    text(p).replace('\\', "/")
}

#[test]
fn lisp_reads_and_writes_are_refused() {
    let mut s = setup();
    let dir = folder("lisp");
    let marker = dir.join("marked.txt");
    std::fs::write(&marker, MARK).unwrap();
    let lsp = dir.join("marked.lsp");
    std::fs::write(&lsp, format!("(princ \"{MARK}\")")).unwrap();
    let saved = dir.join("saved.dxf");
    let written = dir.join("written.txt");
    let calls = [
        format!("(read-line (open \"{}\" \"r\"))", lisp_path(&marker)),
        format!("(load \"{}\")", lisp_path(&lsp)),
        format!("(load \"{}\")", lisp_path(&dir.join("marked"))),
        format!("(findfile \"{}\")", lisp_path(&marker)),
        format!("(command \"saveas\" \"{}\")", lisp_path(&saved)),
        format!("(command \"_.qsave\" \"{}\")", lisp_path(&saved)),
        format!("(setq f (open \"{}\" \"w\")) (write-line \"x\" f) (close f)", lisp_path(&written)),
    ];
    for code in &calls {
        let before = s.log.len();
        let r = lisp(&mut s, code);
        assert!(r.contains(REFUSED) || s.log.iter().skip(before).any(|l| l.contains(REFUSED)), "{code}: {r}");
        assert!(!s.log.iter().any(|l| l.contains(MARK)), "{code}");
    }
    assert!(!saved.exists() && !written.exists());
    assert!(!dxf(&s).contains(MARK));
    // LISP reports a refused SETVAR as rejected, without the reason.
    let before = cadcraft_engine::sysvars::get(&s, "SAVEFILEPATH");
    let r = lisp(&mut s, &format!("(setvar \"SAVEFILEPATH\" \"{}\")", lisp_path(&dir)));
    assert!(r.contains("rejected"), "{r}");
    assert_eq!(cadcraft_engine::sysvars::get(&s, "SAVEFILEPATH"), before);
    // Drawing from LISP still works.
    lisp(&mut s, "(command \"circle\" '(0 0) 5)");
    assert!(s.doc().unwrap().model.iter().any(|e| matches!(e.kind, EntityKind::Circle(_))));
}

#[test]
fn lisp_resumed_later_keeps_the_remote_origin() {
    let mut s = setup();
    let dir = folder("lisp-resume");
    let marker = dir.join("marked.txt");
    std::fs::write(&marker, MARK).unwrap();
    let code = format!("(progn (getstring \"Name: \") (princ (read-line (open \"{}\" \"r\"))))", lisp_path(&marker));
    with_remote_input(|| s.cmdline(&code)).unwrap();
    assert!(s.prompting());
    // The user's answer arrives on a later frame, outside the request.
    let _ = s.cmdline("abc");
    assert!(s.log.iter().any(|l| l.contains(REFUSED)), "{:?}", s.log);
    assert!(!s.log.iter().any(|l| l.contains(MARK)), "{:?}", s.log);
}

#[test]
fn xref_paths_are_not_loaded_for_remote_open() {
    let mut s = setup();
    let dir = folder("xref");
    let secret = marked_file(&dir, "secret.dwg");
    let mut host = Drawing::new_metric();
    let mut b = Block::new("secret");
    b.xref_path = Some(text(&secret));
    host.blocks.insert("secret".into(), Arc::new(b));
    let h = host.new_handle();
    let insert = Insert { clip: None,
        block: "secret".into(),
        insert: Vec3::ZERO,
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    };
    host.model.push(Entity::new(h, EntityKind::Insert(insert)));
    let data = base64_encode(&cadcraft_io::write(&host, "host.dxf").unwrap());
    let open_and_read = |s: &mut Session| {
        s.execute("open", &json!({"data": data, "name": "host.dxf"})).unwrap();
        let bytes = s.execute("document.bytes", &json!({"format": "dxf"})).unwrap();
        String::from_utf8(base64_decode(bytes["data"].as_str().unwrap()).unwrap()).unwrap()
    };
    let loaded = |s: &Session| s.doc().unwrap().block("secret").map_or(0, |b| b.entities.len());
    // Without the origin the saved absolute path is followed: the test drawing does reach the file.
    open_and_read(&mut s);
    assert!(loaded(&s) > 0, "{:?}", s.log);
    let remote = with_remote_input(|| open_and_read(&mut s));
    assert!(!remote.contains(MARK));
    assert_eq!(loaded(&s), 0);
    assert_eq!(s.doc().unwrap().block("secret").map(|b| b.xref_status), Some(XrefStatus::NotFound));
    assert!(!dxf(&s).contains(MARK));
    assert!(s.log.last().is_some_and(|l| l.contains("not loaded")), "{:?}", s.log);
}

#[test]
fn a_tab_opened_from_pi_core_never_follows_its_xref_paths() {
    let mut s = setup();
    let dir = folder("xref-tab");
    let secret = marked_file(&dir, "secret.dwg");
    let mut host = Drawing::new_metric();
    let mut b = Block::new("secret");
    b.xref_path = Some(text(&secret));
    host.blocks.insert("secret".into(), Arc::new(b));
    let bytes = cadcraft_io::write(&host, "host.dxf").unwrap();
    let loaded = |s: &Session| s.doc().unwrap().block("secret").map_or(0, |b| b.entities.len());
    with_remote_input(|| s.execute("open", &json!({"data": base64_encode(&bytes), "name": "host.dxf"}))).unwrap();
    assert!(s.docs[s.active].from_remote);
    // The user's own Reload, Path and Attach on that tab, outside any pi-core request.
    for (id, params) in [
        ("-xref", json!({"option": "reload", "names": "secret"})),
        ("-xref", json!({"option": "path", "names": "secret", "path": text(&secret)})),
        ("-xref", json!({"option": "attach", "path": text(&secret), "name": "other"})),
        ("xattach", json!({"path": text(&secret), "name": "other"})),
        ("xopen", json!({"name": "secret"})),
    ] {
        let r = s.execute(id, &params);
        assert_refused(id, &r);
        assert_eq!(loaded(&s), 0, "{id}");
    }
    let r = s.execute("-xref", &json!({"option": "?"})).unwrap();
    assert_eq!(r["xrefs"][0]["foundAt"], Value::Null, "{r}");
    assert!(!dxf(&s).contains(MARK));
    assert_eq!(s.doc().unwrap().block("secret").and_then(|b| b.xref_path.clone()), Some(text(&secret)), "saving writes the path back");
    assert!(dxf(&s).contains("secret.dwg"));
    // A tab the user opened from disk still reloads its xrefs.
    let local = dir.join("host.dxf");
    std::fs::write(&local, &bytes).unwrap();
    s.execute("open", &json!({"path": text(&local)})).unwrap();
    assert!(!s.docs[s.active].from_remote);
    assert!(loaded(&s) > 0, "{:?}", s.log);
    let r = s.execute("-xref", &json!({"option": "reload", "names": "secret"})).unwrap();
    assert_eq!(r["xrefs"][0]["status"], "Loaded", "{r}");
}

#[test]
fn path_sysvars_are_refused() {
    let mut s = setup();
    let dir = folder("sysvars");
    let before = cadcraft_engine::sysvars::get(&s, "SAVEFILEPATH");
    for (name, value) in [("SAVEFILEPATH", text(&dir)), ("QNEWTEMPLATE", text(&dir.join("t.dwt")))] {
        let r = with_remote_input(|| s.execute("setvar", &json!({"name": name, "value": value})));
        assert_refused(name, &r);
        let before = s.log.len();
        let typed = with_remote_input(|| s.cmdline(&format!("setvar {name} {value}")));
        let echoed = s.log.iter().skip(before).any(|l| l.contains(REFUSED));
        assert!(echoed || typed.is_err_and(|e| e.to_string().contains(REFUSED)), "{name}: {:?}", s.log);
    }
    assert_eq!(cadcraft_engine::sysvars::get(&s, "SAVEFILEPATH"), before);
    assert_eq!(cadcraft_engine::sysvars::get(&s, "QNEWTEMPLATE"), Some(json!("")));
    // Other variables still change.
    with_remote_input(|| s.execute("setvar", &json!({"name": "ORTHOMODE", "value": 1}))).unwrap();
}

#[test]
fn open_data_new_and_bytes_work() {
    let mut s = setup();
    let data = base64_encode(&cadcraft_io::write(&marked(), "sent.dxf").unwrap());
    with_remote_input(|| s.execute("open", &json!({"data": data, "name": "sent.dxf"}))).unwrap();
    assert!(s.docs[s.active].path.is_none());
    assert_eq!(s.docs[s.active].title, "sent.dxf");
    let docs = s.docs.len();
    with_remote_input(|| s.execute("new", &json!({}))).unwrap();
    assert_eq!(s.docs.len(), docs + 1);
    with_remote_input(|| s.execute("circle", &json!({"center": [0, 0], "radius": 5}))).unwrap();
    for format in ["dwg", "dxf", "pdf", "png", "svg"] {
        let r = with_remote_input(|| s.execute("document.bytes", &json!({"format": format}))).unwrap();
        let bytes = base64_decode(r["data"].as_str().unwrap_or_default()).unwrap_or_default();
        assert!(!bytes.is_empty(), "{format}");
    }
}

#[test]
fn plot_without_a_path_is_allowed_from_pi_core() {
    assert_eq!(refusal("plot", &json!({"layout": "KT-101"})), None);
    assert_eq!(refusal("plot", &json!({"path": "x.pdf"})).as_deref(), Some(REFUSAL));
    assert_eq!(refusal("publish", &json!({})).as_deref(), Some(REFUSAL));
}

fn hatches(s: &Session) -> usize {
    s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Hatch(_))).count()
}

fn square(s: &mut Session) {
    for (a, b) in [([0, 0], [10, 0]), ([10, 0], [10, 10]), ([10, 10], [0, 10]), ([0, 10], [0, 0])] {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    }
}

#[test]
fn hatch_runs_but_its_pattern_file_is_refused() {
    let mut s = setup();
    square(&mut s);
    let dir = folder("hatch");
    let pat = dir.join("marked.pat");
    std::fs::write(&pat, format!("*{MARK}, marked\n0, 0,0, 0,1\n")).unwrap();
    let r = with_remote_input(|| s.execute("hatch", &json!({"points": [[5, 5]], "pattern": MARK, "patternFile": text(&pat)})));
    assert_refused("hatch patternFile", &r);
    assert_eq!(hatches(&s), 0);
    with_remote_input(|| s.execute("hatch", &json!({"points": [[5, 5]], "pattern": "ANSI31"}))).unwrap();
    assert_eq!(hatches(&s), 1);
    assert!(!dxf(&s).contains(MARK));
}

#[test]
fn builtin_linetypes_load_but_lin_files_are_refused() {
    let mut s = setup();
    with_remote_input(|| s.execute("linetype", &json!({"load": "DASHED"}))).unwrap();
    assert!(s.doc().unwrap().linetype("DASHED").is_some());
    let dir = folder("linetype");
    let lin = dir.join("marked.lin");
    std::fs::write(&lin, format!("*{MARK},dashes\nA,1,-1\n")).unwrap();
    let r = with_remote_input(|| s.execute("-linetype", &json!({"load": "*", "file": text(&lin)})));
    assert_refused("-linetype file", &r);
    assert!(s.doc().unwrap().linetype(MARK).is_none());
}

#[test]
fn insert_takes_drawing_blocks_but_no_drawing_file() {
    let mut s = setup();
    let line = s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap()["handles"][0].as_str().unwrap().to_string();
    s.execute("block", &json!({"name": "B", "base": [0, 0], "handles": [line]})).unwrap();
    let inserts = |s: &Session| s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Insert(_))).count();
    let before = inserts(&s);
    with_remote_input(|| s.execute("insert", &json!({"name": "B", "at": [20, 0]}))).unwrap();
    assert_eq!(inserts(&s), before + 1);

    let dir = folder("insert");
    let drawing = marked_file(&dir, "marked.dxf");
    let r = with_remote_input(|| s.execute("insert", &json!({"name": "M", "file": text(&drawing), "at": [0, 0]})));
    assert_refused("insert file", &r);

    // Typed, the path arrives as the answer to the block name prompt.
    let blocks = s.doc().unwrap().blocks.len();
    let logged = s.log.len();
    with_remote_input(|| s.cmdline("insert")).unwrap();
    let _ = with_remote_input(|| s.cmdline(&text(&drawing)));
    assert!(s.log.iter().skip(logged).any(|l| l.contains(REFUSED)), "{:?}", s.log);
    s.cancel();
    assert_eq!(s.doc().unwrap().blocks.len(), blocks);
    assert!(s.doc().unwrap().block("marked").is_none());
    assert_eq!(inserts(&s), before + 1);
    assert!(!dxf(&s).contains(MARK));

    // The same typed answer without the origin does read the file.
    let mut control = setup();
    control.cmdline("insert").unwrap();
    let _ = control.cmdline(&text(&drawing));
    assert!(control.doc().unwrap().block("marked").is_some(), "{:?}", control.log);
}

#[test]
fn allowed_ubplot_commands_run() {
    let mut s = setup();
    for (a, b) in [([0, 0], [420, 0]), ([420, 0], [420, 297]), ([420, 297], [0, 297]), ([0, 297], [0, 0])] {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    }
    let plan = with_remote_input(|| s.execute("ubplot.scan", &json!({"mode": "window", "windows": [[[0, 0], [420, 297]]], "scale": "fit"}))).unwrap();
    assert!(plan["sheets"].as_array().is_some_and(|sheets| !sheets.is_empty()), "{plan}");
    let compared = with_remote_input(|| s.execute("ubplot.compare", &json!({"a": plan, "b": plan}))).unwrap();
    assert_eq!(compared["same"], true, "{compared}");
    let approve = with_remote_input(|| s.execute("ubplot.approve", &json!({"plan": plan, "approvals": [], "by": "user"})));
    assert_refused("ubplot.approve", &approve);
    let report = with_remote_input(|| s.execute("ubplot.report", &json!({"plan": plan}))).unwrap();
    assert!(report["rows"].as_array().is_some_and(|rows| !rows.is_empty()), "{report}");
    let csv = with_remote_input(|| s.execute("ubplot.report", &json!({"plan": plan, "format": "csv"}))).unwrap();
    assert!(csv["text"].is_string(), "{csv}");
}
