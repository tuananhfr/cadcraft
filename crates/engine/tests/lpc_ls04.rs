//! LS-04: each command of the LPC library (0LPC.VLX) against AutoCAD 2025.
//!
//! Every command runs on the same drawing with answers chosen from what it asks (points on the
//! drawing's objects, `ALL` for a selection, OK for a dialog). The answers are written out as an
//! accoreconsole script that replays them in AutoCAD, so both programs get the same input; the
//! prompts and the objects left in the drawing are then compared (`docs/master-v2/oracle/ls04`).
//! Needs the private library (`LPC_VLX`); `LS04_OUT` is where the scripts and results go.

use std::fmt::Write as _;
use std::path::PathBuf;

use cadcraft_engine::cmd::file::{EntityCodec, IoHooks, set_entity_codec, set_io};
use cadcraft_engine::sheetplan::device::{PrintOutcome, PrinterHost, PrinterInfo, set_printer_host};
use cadcraft_engine::{Input, Session};
use serde_json::{Value, json};

/// The drawing every command starts from: lines, a closed polyline, a circle, a text, a title
/// block with its sheet number, zoomed to its extents. One expression per line: AutoCAD reads
/// the same lines from the script.
const FIXTURE: &[&str] = &[
    r#"(setvar "DIMZIN" 0)"#,
    // AutoCAD's running snaps act on a script's typed points.
    r#"(setvar "OSMODE" 0)"#,
    r#"(command "_.line" "0,0" "1000,0" "")"#,
    r#"(command "_.line" "0,0" "0,1000" "")"#,
    r#"(command "_.pline" "2000,0" "3000,0" "3000,800" "2000,800" "_c")"#,
    r#"(command "_.circle" "5000,500" "300")"#,
    r#"(entmake (list (cons 0 "TEXT") (list 10 0. 2000. 0.) (cons 40 100.) (cons 1 "A1")))"#,
    r#"(command "_.-block" "kt" "0,0" (entmakex (list (cons 0 "ATTDEF") (list 10 40000. 1000. 0.) (cons 40 250.) (cons 1 "-") (cons 3 "So hieu") (cons 2 "SH") (cons 70 0))) "")"#,
    r#"(command "_.-insert" "kt" "10000,0" 0.1 0.1 0 "A-01")"#,
    r#"(command "_.zoom" "_e")"#,
    r#"(setq ls04mark (entlast))"#,
];

/// Points the answers use, in turn: each lies on an object (an `entsel` typed point picks it).
const POINTS: &[&str] = &["500,0", "0,500", "2000,400", "5300,500", "1500,1500", "2500,2500", "3500,300", "4500,1200"];

/// What the objects are after a command, the same in both programs: every object's type, layer,
/// color, linetype, points, sizes and texts, reals to 3 decimals.
const DUMP: &str = r#"(progn (defun ls04v (v) (cond ((= (type v) 'REAL) (rtos v 2 3)) ((= (type v) 'INT) (itoa v)) ((= (type v) 'STR) v) ((and (listp v) (vl-every 'numberp v)) (apply 'strcat (mapcar '(lambda (x) (strcat (rtos x 2 3) " ")) v))) (T "?"))) (setq ls04e (entnext)) (while ls04e (setq ls04s "") (foreach g (entget ls04e) (if (member (car g) '(0 1 2 3 6 7 8 10 11 40 41 42 50 62 70 72 73)) (setq ls04s (strcat ls04s (itoa (car g)) "=" (ls04v (cdr g)) "|")))) (princ (strcat "\n#E " ls04s)) (setq ls04e (entnext ls04e))) (setq ls04t (tblnext "LAYER" T)) (while ls04t (princ (strcat "\n#L " (cdr (assoc 2 ls04t)) " " (itoa (cdr (assoc 62 ls04t))))) (setq ls04t (tblnext "LAYER"))) (setq ls04t (tblnext "BLOCK" T)) (while ls04t (princ (strcat "\n#B " (cdr (assoc 2 ls04t)))) (setq ls04t (tblnext "BLOCK"))) (princ "\n#END") (princ))"#;

const MAX_INPUTS: usize = 24;

fn session() -> Session {
    static HOOKS: std::sync::Once = std::sync::Once::new();
    HOOKS.call_once(|| {
        set_io(IoHooks {
            read: |_, _| Err("no reader in this test".into()),
            write: |drawing, _| Ok(cadcraft_io::write_dxf(drawing).into_bytes()),
            plot: Some(|drawing, space, options| cadcraft_io::plotter::plot(drawing, space, options).map_err(|error| error.to_string())),
        });
        set_entity_codec(EntityCodec {
            groups: cadcraft_io::entity_groups,
            entity: cadcraft_io::entity_from_groups,
            records: cadcraft_io::entity_records,
            attrib: cadcraft_io::attrib_from_groups,
        });
        // The printer AutoCAD's replay plots with (Windows' own), its papers in millimetres.
        set_printer_host(PrinterHost {
            list: || {
                let papers = vec![("A4".into(), 210.0, 297.0), ("A3".into(), 297.0, 420.0), ("A2".into(), 420.0, 594.0), ("A1".into(), 594.0, 841.0), ("A0".into(), 841.0, 1189.0)];
                Ok(vec![PrinterInfo { name: "Microsoft Print to PDF".into(), is_default: true, offline: false, papers }])
            },
            print_pdf: |printer, _| PrintOutcome::Spooled { printer: printer.into() },
        });
    });
    Session::new()
}

fn eval(s: &mut Session, code: &str) -> Value {
    s.execute("lisp", &json!({ "code": code })).unwrap_or_else(|e| json!({ "error": e.to_string() }))
}

fn output(r: &Value) -> String {
    r["output"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

/// The answer to what is asked now, `None` when nothing is asked. `asked` counts how often each
/// prompt came up: a prompt that keeps coming back is ended with Enter.
fn answer(s: &Session, asked: &mut std::collections::HashMap<String, usize>, points: &mut usize) -> Option<(String, String)> {
    if s.lisp_dialog().is_some() {
        return Some(("<dialog>".into(), "<OK>".into()));
    }
    let p = s.current_prompt()?;
    let shown = p.display();
    let n = asked.entry(shown.clone()).or_insert(0);
    *n += 1;
    let again = *n;
    let a = &p.accept;
    let text = if again > 3 {
        String::new()
    } else if a.select {
        if again == 1 { "ALL".into() } else { String::new() }
    } else if a.point && !a.number {
        if *points < POINTS.len() {
            *points += 1;
            POINTS[*points - 1].into()
        } else {
            String::new()
        }
    } else if a.point || a.number {
        "100".into()
    } else if a.text {
        if again > 1 {
            String::new()
        } else if let Some(k) = p.keywords.first() {
            k.split_whitespace().next().unwrap_or_default().to_string()
        } else {
            "A1".into()
        }
    } else {
        String::new()
    };
    Some((shown, text))
}

/// One command: its transcript (prompt, answer), the dump after it, the errors it printed.
struct Run {
    steps: Vec<(String, String)>,
    /// What each dialog showed when it was answered OK, after the step it is: its tiles' values.
    dialogs: Vec<(usize, String)>,
    looped: bool,
    log: String,
    dump: String,
}

fn run(bytes: &[u8], name: &str) -> Run {
    let mut s = session();
    let text = cadcraft_engine::lisp::source_text("0LPC.VLX", bytes);
    cadcraft_engine::lisp::trust::approve(&cadcraft_engine::lisp::trust::source_sha(&text));
    assert!(matches!(s.lisp_load("0LPC.VLX", &text, true), Ok(Some(Ok(_)))));
    for line in FIXTURE {
        eval(&mut s, line);
    }
    let start = s.log.len();
    let mut steps = Vec::new();
    let mut asked = std::collections::HashMap::new();
    let mut points = 0;
    let _ = s.cmdline(name);
    let mut looped = false;
    let mut dialogs = Vec::new();
    while let Some((prompt, text)) = answer(&s, &mut asked, &mut points) {
        if steps.len() >= MAX_INPUTS {
            looped = true;
            let _ = s.input(Input::Cancel);
            if s.lisp_dialog().is_some() {
                s.lisp_dialog_cancel();
            }
            break;
        }
        if prompt == "<dialog>" {
            if let Some(d) = s.lisp_dialog() {
                dialogs.push((steps.len(), shown(d)));
            }
            s.lisp_dialog_event("accept", None, cadcraft_engine::lisp::dcl::REASON_SELECTED);
        } else {
            let _ = s.cmdline(&text);
        }
        steps.push((prompt, text));
    }
    let mut log = s.log[start.min(s.log.len())..].join("\n");
    for e in s.lisp_handled_errors() {
        log.push_str("\n#HANDLED ");
        log.push_str(e);
    }
    let dump = output(&eval(&mut s, DUMP));
    Run { steps, dialogs, looped, log, dump }
}

/// A dialog as it is answered: its name and label, then each edit box, toggle, radio button,
/// popup list and list box with its value (a list's, the item chosen), in layout order.
fn shown(d: &cadcraft_engine::lisp::dcl::Active) -> String {
    let mut t = format!("{}|{}", d.name, d.root.label());
    for tile in d.root.walk() {
        let Some(key) = tile.key() else { continue };
        let kind = tile.kind.as_str();
        if !matches!(kind, "edit_box" | "toggle" | "radio_button" | "popup_list" | "list_box") {
            continue;
        }
        let v = d.values.get(key).cloned().unwrap_or_default();
        let v = match (kind, d.lists.get(key)) {
            ("popup_list" | "list_box", Some(items)) => {
                let item = v.trim().parse::<usize>().ok().and_then(|i| items.get(i)).cloned().unwrap_or_default();
                format!("{v}:{item}")
            }
            _ => v,
        };
        let _ = write!(t, "|{kind} {key}={v}");
    }
    t
}

/// The accoreconsole script that replays a run: the same drawing, the command, the answers.
fn script(vlx: &str, name: &str, r: &Run) -> String {
    let mut t = String::new();
    t.push_str("(setvar \"SECURELOAD\" 0)\n(setvar \"FILEDIA\" 0)\n");
    // A new UbotCAD drawing has the layer Defpoints (not plotted); AutoCAD's gets it with the
    // first dimension. The library moves objects to it (W0…), so both start with it.
    t.push_str("(command \"_.-layer\" \"_n\" \"Defpoints\" \"_p\" \"_n\" \"Defpoints\" \"\")\n");
    let _ = writeln!(t, "(load \"{}\")", vlx.replace('\\', "/"));
    for line in FIXTURE {
        let _ = writeln!(t, "{line}");
    }
    let _ = writeln!(t, "(princ \"\\n#CMD\")");
    let _ = writeln!(t, "{name}");
    for (prompt, text) in &r.steps {
        // A dialog cannot be answered from a script: accoreconsole shows none.
        if prompt != "<dialog>" {
            let _ = writeln!(t, "{text}");
        }
    }
    let _ = writeln!(t, "(princ \"\\n#AFTER\")");
    let _ = writeln!(t, "{DUMP}");
    t.push_str("_.QUIT\nY\n");
    t
}

/// The library's 167 commands (`tests/lisp_fas.rs`).
const COMMANDS: &str = "C:- C:-- C:1 C:2 C:3 C:4 C:AN C:AR1 C:BD C:BF C:BTK C:C1 C:CB C:CD C:CHENCHUHECOC C:CHENKHUNGTEN C:CHENTHUOCTINHCHOBLOCK C:CHUYEN C:CT C:D1 C:D2 C:D3 C:D4 C:D5 C:D5A C:D5B C:D6 C:D6A C:D6B C:D7 C:D7A C:D7B C:D8 C:D8A C:D8B C:DANHCOT C:DANHSOCOC C:DANHTENCOT C:DANHTENDAM C:DCX C:DD C:DL C:DM C:DM1 C:DOIBLOCK C:DOIBLOCK0 C:DOIBLOCK1 C:DONTENDAM C:DONTENLANHTO C:DSH C:G C:G2 C:GC C:GCC C:GDS C:GDT C:H C:HEDAM C:HOI C:I C:I0 C:I1 C:I2 C:I3 C:I4 C:KLG C:LAMHETRUC C:LAMKHUNGTEN C:LAMTRONTOADO C:LANHTO C:M1 C:MANG C:MAY C:MONGBANG C:MONGCOC C:MONGDON C:MR1 C:NN C:PL1 C:PL10 C:PL11 C:PL12 C:PL12A C:PL2 C:PL3 C:PL6 C:PL7 C:PL7A C:PL8 C:PL9 C:QD1 C:QD2 C:QD3 C:QD4 C:QD5 C:R C:RO1 C:RS C:RT1 C:RT2 C:S1 C:S2 C:SAPTK C:SBT C:SC1 C:SG C:SUABIEN C:SUATHUOCTINH C:SV C:T1 C:TAS C:TATD C:TB C:TC C:TDS C:TG C:THONGKEDAM C:THONGKELANHTO C:TK C:TKBMA C:TKDAM C:TKK C:TKMB C:TKMC C:TKMCTUBANPHIM C:TKNHAN C:TL C:TOADOHECOC C:TSA C:TSD C:TSRD C:TSRD2 C:TT C:TTK C:V C:VC C:VCB C:VCC C:VD C:VDB C:VE0 C:VTMCD C:VTMCDAM C:VTMCN C:W0 C:W1 C:W2 C:W3 C:W4 C:W5 C:W6 C:W7 C:W8 C:W9 C:WBB C:WC C:WCC C:WD C:WQ C:WT C:WTT C:XAGO C:ZA C:ZC C:ZD C:ZE C:ZT ";

fn commands() -> Vec<String> {
    COMMANDS.split_whitespace().map(|w| w.trim_start_matches("C:").to_string()).collect()
}

/// Write a script and the UbotCAD result for each command (`LS04_ONLY`: a comma list of names).
#[test]
#[ignore = "needs the private 0LPC.VLX (LPC_VLX); writes LS04_OUT"]
fn lpc_ls04_record() {
    let Ok(vlx) = std::env::var("LPC_VLX") else { return };
    let out = PathBuf::from(std::env::var("LS04_OUT").unwrap_or_else(|_| std::env::temp_dir().join("ls04").to_string_lossy().into_owned()));
    std::fs::create_dir_all(&out).unwrap();
    let bytes = std::fs::read(&vlx).unwrap();
    let only: Option<Vec<String>> = std::env::var("LS04_ONLY").ok().map(|v| v.split(',').map(|x| x.trim().to_uppercase()).collect());
    let names = commands();
    println!("{} commands", names.len());
    for name in &names {
        if only.as_ref().is_some_and(|o| !o.contains(name)) {
            continue;
        }
        let r = run(&bytes, name);
        let mut t = String::new();
        for (i, (p, a)) in r.steps.iter().enumerate() {
            let _ = writeln!(t, "P {p}\nA {a}");
            for (_, d) in r.dialogs.iter().filter(|(at, _)| *at == i) {
                let _ = writeln!(t, "D {d}");
            }
        }
        if r.looped {
            t.push_str("#LOOP\n");
        }
        let _ = writeln!(t, "#LOG\n{}\n#DUMP{}", r.log, r.dump);
        std::fs::write(out.join(format!("{name}.ub.txt")), t).unwrap();
        std::fs::write(out.join(format!("{name}.scr")), script(&vlx, name, &r)).unwrap();
    }
}

/// The dump runs in UbotCAD as in AutoCAD.
#[test]
fn dump_lists_the_fixture() {
    let mut s = session();
    for line in FIXTURE {
        eval(&mut s, line);
    }
    let r = eval(&mut s, DUMP);
    println!("{r}");
    assert!(output(&r).contains("#E 0=CIRCLE|8=0|10=5000.000 500.000 0.000 |40=300.000|"), "{r}");
}

/// The batch plots I1–I4 on a drawing made for them: two title blocks kt (an A3 frame at 1:100
/// with its name TEN and sheet number SH), two A3 rectangles above them, the model page setup on the
/// Windows printer. Each runs with the answers given; the script makes AutoCAD do the same, in a
/// folder of its own, so the sheets each writes can be compared (`LS04_PLOT_OUT`).
const PLOT_FIXTURE: &[&str] = &[
    r#"(setvar "OSMODE" 0)"#,
    r#"(command "_.-block" "kt" "0,0" (entmakex (list (cons 0 "LWPOLYLINE") (cons 100 "AcDbEntity") (cons 100 "AcDbPolyline") (cons 90 4) (cons 70 1) (list 10 0. 0.) (list 10 420. 0.) (list 10 420. 297.) (list 10 0. 297.))) (entmakex (list (cons 0 "ATTDEF") (list 10 300. 10. 0.) (cons 40 5.) (cons 1 "-") (cons 3 "Ten") (cons 2 "TEN") (cons 70 0))) (entmakex (list (cons 0 "ATTDEF") (list 10 380. 10. 0.) (cons 40 5.) (cons 1 "-") (cons 3 "So hieu") (cons 2 "SH") (cons 70 0))) "")"#,
    r#"(command "_.rectang" "0,40000" "42000,69700")"#,
    r#"(command "_.rectang" "50000,40000" "92000,69700")"#,
];

const PAGE_SETUP: &str = r#"(command "-plot" "y" "" "Microsoft Print to PDF" "A3" "M" "L" "N" "E" "F" "C" "Y" "." "Y" "A" "N" "Y" "N")"#;

/// Each batch plot, the scale its title blocks are inserted at (I1 takes the paper at 1:100 from
/// a block drawn at that size: scale 1; I3 and I4 take any scale) and its answers. The title
/// blocks are picked by a window (the rectangles above lie outside it).
const PLOTS: &[(&str, f64, &[&str])] = &[
    ("I1", 1.0, &["3", "2", "0", "W", "-100,-100", "92100,29800", ""]),
    ("I2", 100.0, &["0", "W", "-100,39900", "92100,69800", ""]),
    ("I3", 100.0, &["0,15000", "0,0", "42000,29700", "W", "-100,-100", "92100,29800", ""]),
    ("I4", 100.0, &["0,15000", "0,0", "42000,29700", "W", "-100,-100", "92100,29800", ""]),
];

/// The two title blocks at `scale`, then the view on everything.
fn inserts(scale: f64) -> [String; 3] {
    [
        format!(r#"(command "_.-insert" "kt" "0,0" {scale} {scale} 0 "MAT BANG" "A-01")"#),
        format!(r#"(command "_.-insert" "kt" "50000,0" {scale} {scale} 0 "MAT CAT" "A-02")"#),
        // AutoCAD picks only what is on screen.
        r#"(command "_.zoom" "_e")"#.to_string(),
    ]
}

#[test]
#[ignore = "needs the private 0LPC.VLX (LPC_VLX); writes LS04_PLOT_OUT"]
fn lpc_ls04_plots() {
    let Ok(vlx) = std::env::var("LPC_VLX") else { return };
    let out = PathBuf::from(std::env::var("LS04_PLOT_OUT").unwrap_or_else(|_| std::env::temp_dir().join("ls04plot").to_string_lossy().into_owned()));
    let bytes = std::fs::read(&vlx).unwrap();
    for (name, scale, answers) in PLOTS {
        let ub = out.join(name).join("ub");
        let ac = out.join(name).join("acad");
        let _ = std::fs::remove_dir_all(&ub);
        let _ = std::fs::remove_dir_all(&ac);
        std::fs::create_dir_all(&ub).unwrap();
        std::fs::create_dir_all(&ac).unwrap();
        let mut s = session();
        let text = cadcraft_engine::lisp::source_text("0LPC.VLX", &bytes);
        cadcraft_engine::lisp::trust::approve(&cadcraft_engine::lisp::trust::source_sha(&text));
        assert!(matches!(s.lisp_load("0LPC.VLX", &text, true), Ok(Some(Ok(_)))));
        for line in PLOT_FIXTURE {
            eval(&mut s, line);
        }
        for line in inserts(*scale) {
            eval(&mut s, &line);
        }
        let drawing = ub.join("ban-ve.dxf");
        s.execute("saveas", &json!({ "path": drawing.to_string_lossy() })).unwrap();
        eval(&mut s, PAGE_SETUP);
        let start = s.log.len();
        let mut steps = Vec::new();
        let _ = s.cmdline(name);
        for a in answers.iter() {
            let shown = s.current_prompt().map(|p| p.display()).unwrap_or_else(|| "<none>".into());
            steps.push((shown, a.to_string()));
            let _ = s.cmdline(a);
        }
        let mut extra = 0;
        while let Some(p) = s.current_prompt() {
            if extra >= 6 {
                let _ = s.input(Input::Cancel);
                break;
            }
            steps.push((p.display(), String::new()));
            let _ = s.cmdline("");
            extra += 1;
        }
        let mut log = s.log[start.min(s.log.len())..].join("\n");
        for e in s.lisp_handled_errors() {
            log.push_str("\n#HANDLED ");
            log.push_str(e);
        }
        let mut files: Vec<String> = std::fs::read_dir(&ub).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        let mut tr = String::new();
        for (p, a) in &steps {
            let _ = writeln!(tr, "P {p}\nA {a}");
        }
        let _ = writeln!(tr, "#LOG\n{log}\n#FILES {}", files.join(" | "));
        std::fs::write(out.join(name).join("ub.txt"), tr).unwrap();
        // AutoCAD: the same drawing saved as a DWG in its folder, the same page setup and answers.
        let mut scr = String::from("(setvar \"SECURELOAD\" 0)\n(setvar \"FILEDIA\" 0)\n");
        let _ = writeln!(scr, "(load \"{}\")", vlx.replace('\\', "/"));
        for line in PLOT_FIXTURE {
            let _ = writeln!(scr, "{line}");
        }
        for line in inserts(*scale) {
            let _ = writeln!(scr, "{line}");
        }
        let _ = writeln!(scr, "(command \"_.saveas\" \"2018\" \"{}\")", ac.join("ban-ve.dwg").to_string_lossy().replace('\\', "/"));
        let _ = writeln!(scr, "{PAGE_SETUP}");
        let _ = writeln!(scr, "(princ \"\n#CMD\")\n{name}");
        for a in answers.iter() {
            let _ = writeln!(scr, "{a}");
        }
        for _ in 0..extra {
            scr.push('\n');
        }
        scr.push_str("(princ \"\n#AFTER\")\n_.QUIT\nY\n");
        std::fs::write(out.join(format!("{name}.scr")), scr).unwrap();
        println!("{name}: {}", files.join(" | "));
    }
}
