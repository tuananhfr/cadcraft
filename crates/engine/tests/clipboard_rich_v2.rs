//! Master V2 §C/§F (TB-01, TB-03, TB-06, TB-08, TB-09): spreadsheet cells pasted with their
//! formatting. Fixture `fixtures/sheet/excel365_tb01.html` is the HTML Excel 365 puts on the
//! clipboard (structure as Excel writes it: style sheet with cell classes, `<col>`s, merged title
//! with fill, bold and borders, wrapped red note, formula cell, Vietnamese text).

use cadcraft_engine::Session;
use cadcraft_engine::cmd::clipboard::{self, rich};
use cadcraft_engine::doc::color::{Color, Rgb};
use cadcraft_engine::doc::{Drawing, EntityKind, Table};
use serde_json::json;

const EXCEL: &str = include_str!("fixtures/sheet/excel365_tb01.html");
const TEXT: &str = "BẢNG THỐNG KÊ THÉP\t\t\r\n\"Ghi chú dài xuống\ndòng\"\t1,235\t2,469\r\nTiêu đề tràn\t\t\r\n";

fn session() -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    s
}

fn table(s: &Session) -> Table {
    let d = s.doc().unwrap();
    d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).expect("a table")
}

#[test]
fn tb01_excel_paste_keeps_fills_fonts_borders_and_layout() {
    let mut s = session();
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
    s.execute("pasteclip", &json!({ "at": [100, 50] })).unwrap();
    let t = table(&s);
    let d = s.doc().unwrap();
    let st = d.table_styles.iter().find(|x| x.name == t.style).expect("the pasted table style is in the drawing");
    let title = st.cell_style(&t.cells[0][0].style);
    assert_eq!(title.fill, Some(Color::True(Rgb(255, 255, 0))), "yellow fill kept");
    assert!(title.borders.top.visible && title.borders.bottom.visible);
    assert_eq!(title.align, 5, "centred");
    assert!(d.text_styles.iter().any(|ts| ts.family == "Times New Roman"), "the title's font came with it");
    let note = st.cell_style(&t.cells[1][0].style);
    assert_eq!(note.text_color, Color::True(Rgb(255, 0, 0)));
    assert_eq!(t.cells[1][0].text, "Ghi chú dài xuống\\Pdòng");
    // Excel's proportions: columns 48/96/96 pt, the note's row 30 pt.
    assert!((t.col_widths[1] / t.col_widths[0] - 2.0).abs() < 1e-9);
    let k = t.col_widths[0] / 48.0;
    assert!(t.row_heights[1] >= 30.0 * k - 1e-9);
    // No text runs past its cell: every row is at least as tall as its text.
    let mut fitted = t.clone();
    assert!(!cadcraft_engine::render::fit_row_heights(d, &mut fitted), "rows already fit their text");
    assert_eq!((t.insert.x, t.insert.y), (100.0, 50.0));
    let report = s.sheet_last.clone().expect("report");
    assert_eq!(report.source, "excel-html");
    assert!(report.notes.iter().any(|n| n.contains("formula")), "{:?}", report.notes);
}

#[test]
fn tb03_block_of_primitives() {
    let mut s = session();
    s.sheet_paste = rich::PastePrefs { paste_as: rich::PasteAs::Block, ..Default::default() };
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    let d = s.doc().unwrap();
    let name = d.model.iter().find_map(|e| if let EntityKind::Insert(i) = &e.kind { Some(i.block.clone()) } else { None }).expect("an insert");
    assert!(name.starts_with("XLTABLE-"));
    let b = d.block(&name).expect("block");
    let kinds: Vec<&str> = b
        .entities
        .iter()
        .map(|e| match &e.kind {
            EntityKind::Solid(_) => "solid",
            EntityKind::Line(_) => "line",
            EntityKind::MText(_) => "mtext",
            _ => "other",
        })
        .collect();
    assert!(kinds.contains(&"solid") && kinds.contains(&"line") && kinds.contains(&"mtext"), "{kinds:?}");
    assert!(!kinds.contains(&"other"));
    // A border is drawn once: no two lines lie on each other.
    let lines: Vec<_> = b.entities.iter().filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some(l.clone()) } else { None }).collect();
    for (i, a) in lines.iter().enumerate() {
        for c in lines.iter().skip(i + 1) {
            assert!(!(a.a == c.a && a.b == c.b) && !(a.a == c.b && a.b == c.a), "duplicate border {a:?}");
        }
    }
    let fill = b.entities.iter().find(|e| matches!(e.kind, EntityKind::Solid(_))).unwrap();
    assert_eq!(fill.common.color, Color::True(Rgb(255, 255, 0)));
}

#[test]
fn text_only_uses_the_current_table_style() {
    let mut s = session();
    s.sheet_paste = rich::PastePrefs { paste_as: rich::PasteAs::Text, ..Default::default() };
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    let t = table(&s);
    assert_eq!(t.style, "Standard");
    assert!(t.cells.iter().flatten().all(|c| c.style.is_empty() && !c.text.contains("\\f")));
    assert_eq!(t.cells[0][0].text, "BẢNG THỐNG KÊ THÉP");
}

#[test]
fn tb08_paste_is_one_undo_step() {
    let mut s = session();
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    assert_eq!(s.doc().unwrap().model.iter().count(), 1);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.iter().count(), 0);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().model.iter().count(), 1);
}

#[test]
fn tb09_save_and_reopen_keeps_the_cell_styles() {
    let mut s = session();
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    let d = s.doc().unwrap().clone();
    let bytes = cadcraft_io::write(&d, "x.dxf").unwrap();
    let back = cadcraft_io::read_dxf(&bytes).unwrap();
    let t0 = table(&s);
    let t1 = back.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).unwrap();
    assert_eq!(t1.cells[0][0].style, t0.cells[0][0].style);
    assert_eq!(t1.cells[1][0].text, t0.cells[1][0].text);
    let st = back.table_styles.iter().find(|x| x.name.eq_ignore_ascii_case(&t1.style)).unwrap();
    assert_eq!(st.cell_style(&t1.cells[0][0].style).fill, Some(Color::True(Rgb(255, 255, 0))));
    assert_eq!(st.cell_style(&t1.cells[1][0].style).text_color, Color::True(Rgb(255, 0, 0)));
}

#[test]
fn pasting_the_same_cells_twice_shares_the_style() {
    let mut s = session();
    for x in [0, 200] {
        assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
        s.execute("pasteclip", &json!({ "at": [x, 0] })).unwrap();
    }
    let d = s.doc().unwrap();
    assert_eq!(d.table_styles.iter().filter(|x| x.name.starts_with("Excel ")).count(), 1);
}

#[test]
fn paper_size_in_a_metre_drawing() {
    let mut s = session();
    s.doc_mut().unwrap().header.set("INSUNITS", cadcraft_engine::doc::HVal::Int(6));
    s.sheet_paste = rich::PastePrefs { scale: rich::PasteScale::Paper { scale: 100.0 }, ..Default::default() };
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    let t = table(&s);
    // 48 pt = 16.93 mm on paper; at 1:100 in metres, 1.693 m.
    assert!((t.col_widths[0] - 48.0 * 25.4 / 72.0 * 0.001 * 100.0).abs() < 1e-9, "{}", t.col_widths[0]);
}

/// TB-10 evidence for AutoCAD/AnfaCAD: writes `table.dxf`, `block.dxf` and `table.dwg` to
/// `UBOTCAD_TB10_OUT` for opening in the reference program (accoreconsole script in
/// `docs/master-v2/oracle/tb10.scr`). Not a check by itself (run with `--ignored`).
#[test]
#[ignore]
fn tb10_export_for_the_reference_program() {
    let Ok(out) = std::env::var("UBOTCAD_TB10_OUT") else {
        eprintln!("BLOCKED: set UBOTCAD_TB10_OUT");
        return;
    };
    for (mode, files) in [(rich::PasteAs::Table, &["table.dxf", "table.dwg"][..]), (rich::PasteAs::Block, &["block.dxf"][..])] {
        let mut s = session();
        s.sheet_paste = rich::PastePrefs { paste_as: mode, ..Default::default() };
        assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(EXCEL)));
        s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
        let d = s.doc().unwrap().clone();
        for f in files {
            let bytes = cadcraft_io::write(&d, f).unwrap();
            std::fs::write(std::path::Path::new(&out).join(f), bytes).unwrap();
        }
    }
}
