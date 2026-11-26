//! Compiled AutoLISP (FAS/VLX) runs like its source. The FAS files in `data/fas` were compiled by
//! AutoCAD 2025 (`vlisp-compile` 'st, 'lsm and 'lsa) from `docs/master-v2/oracle/fas/*.lsp`, and
//! the expected values are what AutoCAD printed running the source (`r2.scr`, `c3.scr`).

use cadcraft_engine::Session;
use cadcraft_engine::lisp::trust;
use serde_json::{Value, json};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fas").join(name)).unwrap()
}

/// Load a compiled file as APPLOAD does once it is approved.
fn load(s: &mut Session, name: &str, bytes: &[u8]) -> Result<(), String> {
    let text = cadcraft_engine::lisp::source_text(name, bytes);
    trust::approve(&trust::source_sha(&text));
    match s.lisp_load(name, &text, true) {
        Ok(Some(Ok(_))) => Ok(()),
        Ok(Some(Err(e))) => Err(e),
        Ok(None) => Err("still running".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn eval(s: &mut Session, code: &str) -> Value {
    s.execute("lisp", &json!({ "code": code })).unwrap()
}

/// What AutoCAD 2025 printed for `(t2-all)` from `t2.lsp` (and from the three compiled files).
const T2_ALL: &str = r#"((ONE TWO T MANY) (nil T T nil nil T) (T T T nil nil nil) (1 2 3) 6 (1 4 9) (2 4) 6 ((1 2 (3 . 4)) "str" 1.5 -7 100000 SYM nil T) 3 0 40 6 (1 (2 3 4) 2 (3 4) 3 4 2) (9 5 14 3 1 8 6 nil T nil T nil T 2 7) (9.0 5.0 14.0 3.5 1.0 8.0 6.0 nil T nil T nil T 2.0 7.0) "divide by zero" (T) 32 (1 2 3) "hello-5-el" (T nil (2 3) (2 . "b")) (nil T (2 3) (2 . "b")) nil 50 6 "no")"#;

#[test]
fn compiled_files_give_what_autocad_gives() {
    for mode in ["st", "lsm", "lsa"] {
        let mut s = Session::new();
        let name = format!("t2-{mode}.fas");
        load(&mut s, &name, &data(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let r = eval(&mut s, "(t2-all)");
        assert_eq!(r["value"].as_str(), Some(T2_ALL), "{name}: {r}");
    }
}

#[test]
fn compiled_functions_count_arguments_and_bind_dynamically() {
    let mut s = Session::new();
    load(&mut s, "t1.fas", &data("t1.fas")).unwrap();
    assert_eq!(eval(&mut s, "(t-rep 4)")["value"], "4");
    assert_eq!(eval(&mut s, "(list (t-if 1) (t-if nil))")["value"], "(YES NO)");
    assert!(eval(&mut s, "(t-if)")["error"].as_str().unwrap().contains("too few arguments"));
    assert!(eval(&mut s, "(t-if 1 2)")["error"].as_str().unwrap().contains("too many arguments"));
    // Arguments are bound while the function runs and restored after, as in AutoLISP.
    assert_eq!(eval(&mut s, "(setq n 'outer) (t-rep 2) n")["value"], "OUTER");
    assert_eq!(eval(&mut s, "(type t-rep)")["value"], "USUBR");
    // An error inside compiled code unwinds its bindings too.
    assert!(eval(&mut s, "(t-cmp 1 \"a\")").get("error").is_some());
    assert_eq!(eval(&mut s, "(list a b)")["value"], "(nil nil)");
}

#[test]
fn fas5_strings_are_utf8_and_command_takes_each_argument() {
    let mut s = Session::new();
    load(&mut s, "t3.fas", &data("t3.fas")).unwrap();
    let before = s.doc().unwrap().model.handles().len();
    let r = eval(&mut s, "(car (t3))");
    assert_eq!(r["value"], "\"Xin chào đồng\"", "{r}");
    assert_eq!(s.doc().unwrap().model.handles().len(), before + 1, "the LINE command drew one line");
}

#[test]
fn damaged_or_unknown_compiled_files_are_refused() {
    let mut s = Session::new();
    let mut bytes = data("t1.fas");
    bytes.truncate(bytes.len() / 2);
    assert!(load(&mut s, "half.fas", &bytes).unwrap_err().contains("damaged FAS file"));
    assert!(load(&mut s, "app.vlx", b"VRTLIB-1\0\0\0\0").unwrap_err().contains("damaged VLX"));
    let text = cadcraft_engine::lisp::source_text("tool.fas", b"(princ)");
    let err = s.execute("appload", &json!({"name": "tool.fas", "text": text})).unwrap_err().to_string();
    assert!(err.contains("LISP_UNSUPPORTED_COMPILED: tool.fas"), "{err}");
    assert!(cadcraft_engine::lisp::loaded_files(&s).is_empty());
}

/// The LPC library (private, not in the repository): `LPC_VLX=…\0LPC.VLX cargo test -- --ignored`.
#[test]
#[ignore = "needs the private 0LPC.VLX (LPC_VLX)"]
fn lpc_library_loads() {
    let Ok(path) = std::env::var("LPC_VLX") else { return };
    let bytes = std::fs::read(&path).unwrap();
    let mut s = Session::new();
    let from = s.log.len();
    load(&mut s, "0LPC.VLX", &bytes).unwrap_or_else(|e| panic!("{e}\n{:#?}", &s.log[from..]));
    let r = eval(&mut s, "(length (vl-remove-if-not '(lambda (x) (wcmatch x \"C:*\")) (mapcar 'vl-symbol-name (atoms-family 0))))");
    println!("commands: {r}");
    println!("{:#?}", &s.log[from..]);
}

/// Every LPC command runs up to its first prompt without a LISP error (`LPC_VLX`).
#[test]
#[ignore = "needs the private 0LPC.VLX (LPC_VLX)"]
fn lpc_commands_start() {
    let Ok(path) = std::env::var("LPC_VLX") else { return };
    let bytes = std::fs::read(&path).unwrap();
    let names = "C:- C:-- C:1 C:2 C:3 C:4 C:AN C:AR1 C:BD C:BF C:BTK C:C1 C:CB C:CD C:CHENCHUHECOC C:CHENKHUNGTEN C:CHENTHUOCTINHCHOBLOCK C:CHUYEN C:CT C:D1 C:D2 C:D3 C:D4 C:D5 C:D5A C:D5B C:D6 C:D6A C:D6B C:D7 C:D7A C:D7B C:D8 C:D8A C:D8B C:DANHCOT C:DANHSOCOC C:DANHTENCOT C:DANHTENDAM C:DCX C:DD C:DL C:DM C:DM1 C:DOIBLOCK C:DOIBLOCK0 C:DOIBLOCK1 C:DONTENDAM C:DONTENLANHTO C:DSH C:G C:G2 C:GC C:GCC C:GDS C:GDT C:H C:HEDAM C:HOI C:I C:I0 C:I1 C:I2 C:I3 C:I4 C:KLG C:LAMHETRUC C:LAMKHUNGTEN C:LAMTRONTOADO C:LANHTO C:M1 C:MANG C:MAY C:MONGBANG C:MONGCOC C:MONGDON C:MR1 C:NN C:PL1 C:PL10 C:PL11 C:PL12 C:PL12A C:PL2 C:PL3 C:PL6 C:PL7 C:PL7A C:PL8 C:PL9 C:QD1 C:QD2 C:QD3 C:QD4 C:QD5 C:R C:RO1 C:RS C:RT1 C:RT2 C:S1 C:S2 C:SAPTK C:SBT C:SC1 C:SG C:SUABIEN C:SUATHUOCTINH C:SV C:T1 C:TAS C:TATD C:TB C:TC C:TDS C:TG C:THONGKEDAM C:THONGKELANHTO C:TK C:TKBMA C:TKDAM C:TKK C:TKMB C:TKMC C:TKMCTUBANPHIM C:TKNHAN C:TL C:TOADOHECOC C:TSA C:TSD C:TSRD C:TSRD2 C:TT C:TTK C:V C:VC C:VCB C:VCC C:VD C:VDB C:VE0 C:VTMCD C:VTMCDAM C:VTMCN C:W0 C:W1 C:W2 C:W3 C:W4 C:W5 C:W6 C:W7 C:W8 C:W9 C:WBB C:WC C:WCC C:WD C:WQ C:WT C:WTT C:XAGO C:ZA C:ZC C:ZD C:ZE C:ZT ";
    let mut failed = Vec::new();
    for name in names.split_whitespace() {
        let mut s = Session::new();
        load(&mut s, "0LPC.VLX", &bytes).unwrap();
        let r = eval(&mut s, &format!("({name})"));
        if let Some(e) = r.get("error").and_then(Value::as_str) {
            let out: Vec<String> = r["output"].as_array().map(|a| a.iter().rev().take(4).rev().map(|l| l.as_str().unwrap_or_default().replace('\n', " ")).collect()).unwrap_or_default();
            failed.push(format!("{name}: {e}  <= {}", out.join(" | ")));
        }
    }
    println!("{} of {} commands stop on an error:\n{}", failed.len(), names.split_whitespace().count(), failed.join("\n"));
}

/// The AutoCAD commands the LPC library drives through `command`: each starts and asks for input.
#[test]
#[ignore = "survey for the LPC library"]
fn lpc_driven_commands_take_typed_input() {
    let names = "-insert _line -linetype change _pline dimaligned _mirror _layer _pedit -plot _leader _erase -dimstyle _donut mline -layer _zoom -attdef _move text ucs _rectang _hatch _undo _pasteclip _copy .pedit _change _saveas _circle _explode _block offset stretch array area .break _color _xref _group _laylck scale rotate _revcloud -style";
    for name in names.split_whitespace() {
        let mut s = Session::new();
        let r = eval(&mut s, &format!("(command \"{name}\") (getvar \"CMDNAMES\")"));
        let out: Vec<&str> = r["output"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        println!("{name:12} running={:?} {}", r["value"], out.join(" | ").replace('\n', " "));
    }
}
