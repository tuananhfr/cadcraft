//! -PLOT at the command line answers AutoCAD 2025's questions in AutoCAD's order
//! (`docs/master-v2/oracle/cmd`, script `p`): the sequences AutoLISP routines such as the LPC
//! library's batch plots send with `(command "-plot" …)`.

use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{EntityCodec, IoHooks, set_entity_codec, set_io};
use cadcraft_engine::sheetplan::device::{PrintOutcome, PrinterHost, PrinterInfo, set_printer_host};
use serde_json::{Value, json};

/// Plots the test printer was sent.
static SPOOLED: AtomicUsize = AtomicUsize::new(0);

fn session() -> Session {
    static HOOKS: Once = Once::new();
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
        set_printer_host(PrinterHost {
            list: || {
                let papers = vec![("A4".into(), 210.0, 297.0), ("A3".into(), 297.0, 420.0)];
                Ok(vec![PrinterInfo { name: "LPC Printer".into(), is_default: true, offline: false, papers }])
            },
            print_pdf: |printer, path| {
                assert!(std::fs::read(path).unwrap().starts_with(b"%PDF"));
                SPOOLED.fetch_add(1, Ordering::Relaxed);
                PrintOutcome::Spooled { printer: printer.into() }
            },
        });
    });
    let mut s = Session::new();
    eval(&mut s, r#"(command "_.rectang" "0,0" "4200,2970") (command "_.line" "100,100" "4100,2870" "")"#);
    s
}

fn eval(s: &mut Session, code: &str) -> Value {
    s.execute("lisp", &json!({ "code": code })).unwrap()
}

fn output(r: &Value) -> String {
    r["output"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

/// A fresh folder for one test's plots.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ubotcad-dash-plot-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn lisp_path(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn is_pdf(p: &std::path::Path) -> bool {
    std::fs::read(p).is_ok_and(|b| b.starts_with(b"%PDF"))
}

/// The first page's `/MediaBox` in points.
fn media_box(p: &std::path::Path) -> String {
    let b = std::fs::read(p).unwrap_or_default();
    let t = String::from_utf8_lossy(&b);
    t.split_once("/MediaBox ").map(|(_, r)| r.split(']').next().unwrap_or_default().to_string() + "]").unwrap_or_default()
}

fn idle(s: &Session) -> bool {
    s.current_prompt().is_none()
}

/// Type -PLOT's answers, each after the prompt AutoCAD shows for it.
fn walk(s: &mut Session, steps: &[(&str, &str)]) {
    s.cmdline("-plot").unwrap();
    for (prompt, answer) in steps {
        let shown = s.current_prompt().map(|p| p.display());
        assert_eq!(shown.as_deref(), Some(*prompt), "log: {:?}", &s.log[s.log.len().saturating_sub(6)..]);
        s.cmdline(answer).unwrap();
    }
}

#[test]
fn detailed_model_plot_asks_what_autocad_asks() {
    let mut s = session();
    let dir = folder("model");
    let file = dir.join("p1.pdf");
    let path = file.to_string_lossy().into_owned();
    walk(
        &mut s,
        &[
            ("Detailed plot configuration? [Yes/No] <No>:", "y"),
            ("Enter a layout name or [?] <Model>:", ""),
            ("Enter an output device name or [?] <None>:", "DWG To PDF.pc3"),
            ("Enter paper size or [?] <ANSI A (8.50 x 11.00 Inches)>:", "ISO full bleed A3 (420.00 x 297.00 MM)"),
            ("Enter paper units or [Inches/Millimeters] <Inches>:", "M"),
            ("Enter drawing orientation or [Portrait/Landscape] <Landscape>:", "L"),
            ("Plot upside down? [Yes/No] <No>:", "N"),
            ("Enter plot area or [Display/Extents/Limits/View/Window] <Display>:", "W"),
            ("Enter lower left corner of window <0.000000,0.000000>:", "0,0"),
            ("Enter upper right corner of window <0.000000,0.000000>:", "4200,2970"),
            ("Enter plot scale (Plotted Millimeters=Drawing Units) or [Fit] <Fit>:", "F"),
            ("Enter plot offset (x,y) or [Center] <0.00,0.00>:", "C"),
            ("Plot with plot styles? [Yes/No] <Yes>:", "Y"),
            ("Enter plot style table name (enter . for none) or [?] <>:", "monochrome.ctb"),
            ("Plot with lineweights? [Yes/No] <Yes>:", "Y"),
            ("Enter shade plot setting or [As displayed/legacy Wireframe/legacy Hidden/Visual styles/Rendered] <As displayed>:", "A"),
            ("Enter file name <Drawing1-Model.pdf>:", &path),
            ("Save changes to page setup? [Yes/No] <N>:", "N"),
            ("Proceed with plot? [Yes/No] <Y>:", "Y"),
        ],
    );
    assert!(idle(&s));
    assert!(is_pdf(&file));
    // A3 landscape: 420 x 297 mm.
    assert!(media_box(&file).starts_with("[0 0 1190.551 841.89"), "{}", media_box(&file));
}

#[test]
fn lpc_batch_plot_sequence_with_a_saved_page_setup() {
    let mut s = session();
    let dir = folder("batch");
    // First plot saves the model page setup (device, paper, window, fit, centred).
    let first = dir.join("first.pdf");
    eval(
        &mut s,
        &format!(r#"(command "-plot" "y" "" "CADCraft PDF" "A4" "M" "P" "N" "E" "1:10" "" "Y" "." "Y" "A" "{}" "Y" "N")"#, lisp_path(&first)),
    );
    assert!(!first.exists(), "Proceed No plots nothing");
    assert!(idle(&s));
    // The LPC batch plot: every answer the default but the orientation, the window and the
    // file name (`.ps`, which becomes the plot's `.pdf`).
    let named = dir.join("A-01.ps");
    let r = eval(
        &mut s,
        &format!(r#"(command "-plot" "y" "" "" "" "" "Landscape" "" "w" '(0 0) '(4200 2970) "" "" "" "" "" "" "{}" "y" "y")"#, lisp_path(&named)),
    );
    let out = output(&r);
    assert!(is_pdf(&dir.join("A-01.pdf")), "{out}");
    assert!(idle(&s));
    // The short form plots with the saved page setup.
    let short = dir.join("short");
    let r = eval(&mut s, &format!(r#"(command "-plot" "n" "" "" "" "{}" "n" "y")"#, lisp_path(&short)));
    assert!(is_pdf(&dir.join("short.pdf")), "{}", output(&r));
    assert!(idle(&s));
    // What the saved model page setup offers.
    s.cmdline("-plot").unwrap();
    for (prompt, answer) in [
        ("Detailed plot configuration? [Yes/No] <No>:", "y"),
        ("Enter a layout name or [?] <Model>:", ""),
        ("Enter an output device name or [?] <CADCraft PDF>:", ""),
        ("Enter paper size or [?] <ISO A4 (210.00 x 297.00 MM)>:", ""),
        ("Enter paper units or [Inches/Millimeters] <Millimeters>:", ""),
        ("Enter drawing orientation or [Portrait/Landscape] <Landscape>:", ""),
        ("Plot upside down? [Yes/No] <No>:", ""),
        ("Enter plot area or [Display/Extents/Limits/View/Window] <Window>:", ""),
        ("Enter lower left corner of window <0.000000,0.000000>:", ""),
        ("Enter upper right corner of window <4200.000000,2970.000000>:", ""),
        ("Enter plot scale (Plotted Millimeters=Drawing Units) or [Fit] <1:10>:", ""),
    ] {
        assert_eq!(s.current_prompt().map(|p| p.display()).as_deref(), Some(prompt));
        s.cmdline(answer).unwrap();
    }
    s.cancel();
    // The saved page setup, window included, is kept in the file.
    let back = cadcraft_io::read_dxf(cadcraft_io::write_dxf(s.doc().unwrap()).as_bytes()).unwrap();
    let page = back.model_page.expect("model page setup");
    assert_eq!(page.device, "CADCraft PDF");
    assert_eq!(page.plot_area, "window");
    assert_eq!(page.window, Some([0.0, 0.0, 4200.0, 2970.0]));
    assert!(page.landscape && page.paper_mm && !page.scale_to_fit);
    assert!((page.scale - 0.1).abs() < 1e-9, "{}", page.scale);
}

#[test]
fn devices_none_or_unknown() {
    let mut s = session();
    // The None device ends -PLOT.
    let r = eval(&mut s, r#"(command "-plot" "y" "" "")"#);
    assert!(output(&r).contains("Can not use None device for plotting."), "{r}");
    assert!(idle(&s));
    // An unknown device is asked for again.
    let dir = folder("devices");
    let file = dir.join("p.pdf");
    let r = eval(
        &mut s,
        &format!(r#"(command "-plot" "y" "" "HP LaserJet" "CADCraft PDF" "" "" "" "" "E" "" "" "" "" "" "" "{}" "" "")"#, lisp_path(&file)),
    );
    assert!(output(&r).contains("<HP LaserJet> not found."), "{r}");
    assert!(is_pdf(&file), "{r}");
    // A paper the device does not have ends it.
    let r = eval(&mut s, r#"(command "-plot" "y" "" "CADCraft PDF" "A4 210 x 297 mm")"#);
    assert!(output(&r).contains("Unknown paper size."), "{r}");
    assert!(idle(&s));
}

#[test]
fn layout_plot_asks_the_paper_space_questions() {
    let mut s = session();
    let dir = folder("layout");
    let file = dir.join("p4");
    let path = file.to_string_lossy().into_owned();
    eval(&mut s, r#"(command "_.layout" "s" "Layout1") (command "_.rectang" "10,10" "50,50")"#);
    walk(
        &mut s,
        &[
            ("Detailed plot configuration? [Yes/No] <No>:", "y"),
            ("Enter a layout name or [?] <Layout1>:", ""),
            ("Enter an output device name or [?] <None>:", "CADCraft PDF"),
            ("Enter paper size or [?] <ANSI A (8.50 x 11.00 Inches)>:", "ISO A3 (297.00 x 420.00 MM)"),
            ("Enter paper units or [Inches/Millimeters] <Inches>:", "M"),
            ("Enter drawing orientation or [Portrait/Landscape] <Landscape>:", "L"),
            ("Plot upside down? [Yes/No] <No>:", "N"),
            ("Enter plot area or [Display/Extents/Layout/View/Window] <Layout>:", "L"),
            ("Enter plot scale (Plotted Millimeters=Drawing Units) or [Fit] <1:1>:", "1:1"),
            ("Enter plot offset (x,y) <0.00,0.00>:", ""),
            ("Plot with plot styles? [Yes/No] <Yes>:", "Y"),
            ("Enter plot style table name (enter . for none) or [?] <>:", "monochrome.ctb"),
            ("Plot with lineweights? [Yes/No] <Yes>:", "Y"),
            ("Scale lineweights with plot scale? [Yes/No] <No>:", "Y"),
            ("Plot paper space first? [Yes/No] <No>:", "Y"),
            ("Hide paperspace objects? [Yes/No] <No>:", "Y"),
            ("Enter file name <Drawing1-Layout1.pdf>:", &path),
            ("Save changes to page setup? [Yes/No] <N>:", "Y"),
            ("Proceed with plot? [Yes/No] <Y>:", "Y"),
        ],
    );
    assert!(idle(&s));
    assert!(is_pdf(&dir.join("p4.pdf")));
    let page = s.doc().unwrap().layout("Layout1").unwrap().page.clone();
    assert_eq!(page.device, "CADCraft PDF");
    assert_eq!(page.plot_style_table, "monochrome.ctb");
    assert!(page.landscape && page.paper_mm);
}

#[test]
fn a_printer_asks_whether_to_plot_to_a_file() {
    let mut s = session();
    let dir = folder("printer");
    let before = SPOOLED.load(Ordering::Relaxed);
    // To the printer.
    let r = eval(&mut s, r#"(command "-plot" "y" "" "LPC Printer" "A3" "M" "L" "N" "E" "F" "C" "Y" "." "Y" "A" "N" "Y" "Y")"#);
    assert!(output(&r).contains("Sent to printer \"LPC Printer\"."), "{r}");
    assert_eq!(SPOOLED.load(Ordering::Relaxed), before + 1);
    assert!(idle(&s));
    // To a file, as the LPC batch plots do: "y", then the name.
    let file = dir.join("A-02.ps");
    let r = eval(&mut s, &format!(r#"(command "-plot" "y" "" "" "" "" "" "" "" "" "" "" "" "" "" "y" "{}" "n" "y")"#, lisp_path(&file)));
    assert!(is_pdf(&dir.join("A-02.pdf")), "{r}");
    assert_eq!(SPOOLED.load(Ordering::Relaxed), before + 1);
    assert!(idle(&s));
}

/// The LPC library's G7 batch plot (`I1`): one sheet per title block, named by the block's
/// first attribute, through the printer to files. Needs the private 0LPC.VLX (`LPC_VLX`).
#[test]
#[ignore = "needs the private 0LPC.VLX (LPC_VLX)"]
fn lpc_g7_batch_plot() {
    let Ok(vlx) = std::env::var("LPC_VLX") else { return };
    let bytes = std::fs::read(&vlx).unwrap();
    let mut s = session();
    let dir = folder("lpc");
    let text = cadcraft_engine::lisp::source_text("0LPC.VLX", &bytes);
    cadcraft_engine::lisp::trust::approve(&cadcraft_engine::lisp::trust::source_sha(&text));
    assert!(matches!(s.lisp_load("0LPC.VLX", &text, true), Ok(Some(Ok(_)))));
    // Two A3 title blocks at 1:100 with their sheet numbers.
    eval(
        &mut s,
        r#"(command "_.-block" "kt" "0,0" (entmakex (list (cons 0 "ATTDEF") (list 10 40000. 1000. 0.) (cons 40 250.) (cons 1 "-") (cons 3 "So hieu") (cons 2 "SH") (cons 70 0))) "")
           (command "_.-insert" "kt" "0,0" 1 1 0 "A-01")
           (command "_.-insert" "kt" "50000,0" 1 1 0 "A-02")
           (command "_.rectang" "0,0" "42000,29700")"#,
    );
    let path = dir.join("ban-ve.dxf");
    s.execute("saveas", &json!({ "path": path.to_string_lossy() })).unwrap();
    // The model page setup: the printer, A3 landscape.
    eval(&mut s, r#"(command "-plot" "y" "" "LPC Printer" "A3" "M" "L" "N" "E" "F" "C" "Y" "." "Y" "A" "N" "Y" "N")"#);
    assert!(idle(&s));
    s.cmdline("i1").unwrap();
    for answer in ["3", "1", "0"] {
        s.cmdline(answer).unwrap();
    }
    let blocks: Vec<_> = s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, cadcraft_doc::EntityKind::Insert(_))).map(|e| e.handle).collect();
    s.input(cadcraft_engine::Input::Pick(blocks)).unwrap();
    s.cmdline("").unwrap();
    let log = s.log[s.log.len().saturating_sub(12)..].join("\n");
    for sheet in ["A-01", "A-02"] {
        let f = dir.join(format!("{sheet}-ban-ve.dxf.pdf"));
        assert!(is_pdf(&f), "{} missing:\n{log}", f.display());
        assert!(media_box(&f).starts_with("[0 0 1190.55"), "{}", media_box(&f));
    }
    assert!(idle(&s), "{:?} {log}", s.current_prompt().map(|p| p.display()));
    // "In ra may in" 1: each sheet to the printer.
    let before = SPOOLED.load(Ordering::Relaxed);
    s.cmdline("i1").unwrap();
    for answer in ["3", "1", "1"] {
        s.cmdline(answer).unwrap();
    }
    let blocks: Vec<_> = s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, cadcraft_doc::EntityKind::Insert(_))).map(|e| e.handle).collect();
    s.input(cadcraft_engine::Input::Pick(blocks)).unwrap();
    s.cmdline("").unwrap();
    assert_eq!(SPOOLED.load(Ordering::Relaxed), before + 2);
    assert!(idle(&s), "{:?}", s.current_prompt().map(|p| p.display()));
}

