//! Master V2 §C2 / §F (TB-04 link, TB-05 update, TB-09 save): a table linked to an Excel
//! workbook (DATALINK) shows the sheet's cells with their fills, fonts, borders, merges, widths
//! and heights; DATALINKUPDATE re-reads it; a missing workbook leaves the table as it was.
//! Fixture `fixtures/sheet/link01.xlsx` is synthetic (`make_link01.py`, openpyxl).

use cadcraft_engine::Session;
use cadcraft_engine::doc::color::{Color, Rgb};
use cadcraft_engine::doc::{EntityKind, Handle, Table};
use serde_json::json;

const LINK01: &[u8] = include_bytes!("fixtures/sheet/link01.xlsx");

fn table(s: &Session, h: &str) -> Table {
    match &s.doc().unwrap().entity(Handle::parse_hex(h).unwrap()).unwrap().kind {
        EntityKind::Table(t) => t.clone(),
        _ => panic!("not a table"),
    }
}

/// A fresh directory with the fixture workbook in it.
fn workbook(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("cadcraft-xlsx-link-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Thép.xlsx");
    std::fs::write(&path, LINK01).unwrap();
    (dir, path)
}

#[test]
fn excel_link_keeps_the_sheet_formatting() {
    let (dir, path) = workbook("format");
    let mut s = Session::new();
    let r = s.execute("table", &json!({ "at": [0, 0], "title": "Bảng thép", "cols": 2, "rows": 1 })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    let r = s.execute("datalink", &json!({ "handle": h, "path": path.to_str().unwrap() })).unwrap();
    // Title row + 4 sheet rows; columns A, B, D (C is hidden).
    assert_eq!((r["rows"].as_u64(), r["cols"].as_u64()), (Some(5), Some(3)), "{r}");
    assert_eq!((r["sheet"].as_str(), r["range"].as_str()), (Some("Thep"), Some("A1:D4")));
    assert!(r["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("hidden")), "{r}");
    let t = table(&s, &h);
    // The drawing's title stays above, merged across.
    assert_eq!(t.cells[0][0].text, "Bảng thép");
    assert_eq!(t.cells[0][0].merged, Some((1, 3)));
    // The sheet's merged, yellow, bold Times title.
    assert_eq!(t.cells[1][0].merged, Some((1, 3)));
    assert!(t.cells[1][0].text.contains("BẢNG THỐNG KÊ THÉP"));
    let d = s.doc().unwrap();
    let st = d.table_styles.iter().find(|x| x.name == t.style).expect("the link's table style is in the drawing");
    assert!(st.name.starts_with("Excel "));
    let title = st.cell_style(&t.cells[1][0].style);
    assert_eq!(title.fill, Some(Color::True(Rgb(255, 255, 0))));
    assert!(title.borders.top.visible);
    assert!(d.text_styles.iter().any(|x| x.family == "Times New Roman"));
    assert_eq!(st.cell_style(&t.cells[2][0].style).text_color, Color::True(Rgb(255, 0, 0)));
    // Shown values: number formats applied, rich runs as MTEXT codes.
    assert_eq!(t.cells[2][1].text, "1,235");
    assert_eq!(t.cells[2][2].text, "12.5%");
    assert_eq!(t.cells[3][1].text, "25/11/2026");
    assert!(t.cells[3][0].text.contains("CB400") && t.cells[3][0].text.contains("\\c"), "{}", t.cells[3][0].text);
    // Excel's proportions: column A is 140 px (105 pt), B 84 px (63 pt).
    assert!((t.col_widths[0] / t.col_widths[1] - 140.0 / 84.0).abs() < 1e-9, "{:?}", t.col_widths);
    // The wrapped two-line note's row is at least as tall as Excel's 30 pt.
    let k = t.col_widths[0] / 105.0;
    assert!(t.row_heights[2] >= 30.0 * k - 1e-9, "{:?}", t.row_heights);
    // One undo step.
    s.execute("undo", &json!({})).unwrap();
    assert!(table(&s, &h).data_link.is_none());
    s.execute("redo", &json!({})).unwrap();
    assert!(table(&s, &h).data_link.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn excel_link_update_sheet_range_and_text_only() {
    let (dir, path) = workbook("update");
    let p = path.to_str().unwrap();
    let mut s = Session::new();
    let r = s.execute("table", &json!({ "at": [0, 0], "cols": 2, "rows": 2 })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    // Text only, a range of the second sheet named in the range.
    let r = s.execute("datalink", &json!({ "handle": h, "path": p, "range": "Khac!A1:B2", "keepFormat": false })).unwrap();
    assert_eq!((r["sheet"].as_str(), r["range"].as_str()), (Some("Khac"), Some("A1:B2")));
    let t = table(&s, &h);
    assert_eq!(t.cells[1][1].text, "Sheet 2");
    assert!(!t.style.starts_with("Excel "));
    // A bad range is refused before anything changes.
    assert!(s.execute("datalink", &json!({ "handle": h, "path": p, "range": "A1:" })).is_err());
    // A missing sheet names the ones there are.
    let e = s.execute("datalink", &json!({ "handle": h, "path": p, "sheet": "Nope" })).unwrap_err().to_string();
    assert!(e.contains("Thep, Khac"), "{e}");
    // Formatted, whole first sheet; then the workbook goes missing: the table keeps its cells.
    s.execute("datalink", &json!({ "handle": h, "path": p })).unwrap();
    let before = table(&s, &h);
    std::fs::remove_file(&path).unwrap();
    let r = s.execute("datalinkupdate", &json!({})).unwrap();
    assert_eq!(r["updated"], 0);
    assert!(r["message"].as_str().unwrap().contains("keep the cells"), "{r}");
    assert_eq!(table(&s, &h), before);
    // Back again: the update reads it.
    std::fs::write(&path, LINK01).unwrap();
    let r = s.execute("datalinkupdate", &json!({})).unwrap();
    assert_eq!(r["updated"], 1, "{r}");
    // Updating twice doesn't pile up table styles.
    s.execute("datalinkupdate", &json!({})).unwrap();
    let n = s.doc().unwrap().table_styles.iter().filter(|x| x.name.starts_with("Excel ")).count();
    assert_eq!(n, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn excel_link_saves_and_reopens() {
    let (dir, path) = workbook("save");
    let mut s = Session::new();
    let r = s.execute("table", &json!({ "at": [0, 0], "cols": 2, "rows": 1 })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    s.execute("datalink", &json!({ "handle": h, "path": path.to_str().unwrap(), "sheet": "Thep", "range": "A1:B3" })).unwrap();
    let t0 = table(&s, &h);
    let d = s.doc().unwrap().clone();
    let bytes = cadcraft_io::write(&d, "x.dxf").unwrap();
    let back = cadcraft_io::read_dxf(&bytes).unwrap();
    let t1 = back.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).unwrap();
    let link = t1.data_link.clone().unwrap();
    assert_eq!((link.sheet.as_deref(), link.range.as_deref(), link.plain), (Some("Thep"), Some("A1:B3"), false));
    assert_eq!(t1.cells[0][0].style, t0.cells[0][0].style);
    let st = back.table_styles.iter().find(|x| x.name.eq_ignore_ascii_case(&t1.style)).unwrap();
    assert_eq!(st.cell_style(&t1.cells[0][0].style).fill, Some(Color::True(Rgb(255, 255, 0))));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Real workbooks (not committed: they hold project data): every .xlsx in
/// `UBOTCAD_XLSX_CORPUS` is read without a panic and its first sheet summarised.
#[test]
#[ignore]
fn xlsx_corpus() {
    let Ok(dir) = std::env::var("UBOTCAD_XLSX_CORPUS") else {
        eprintln!("BLOCKED: set UBOTCAD_XLSX_CORPUS");
        return;
    };
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xlsx")) {
            continue;
        }
        n += 1;
        let bytes = std::fs::read(&p).unwrap();
        let t0 = std::time::Instant::now();
        match cadcraft_engine::cmd::clipboard::xlsx::read(&bytes, None, None) {
            Ok(o) => eprintln!(
                "OK   {} | {} {} {}×{} styles {} merges {} | {:?} | {} ms",
                p.file_name().unwrap().to_string_lossy(),
                o.sheet,
                o.range,
                o.table.rows(),
                o.table.cols(),
                o.table.styles.len(),
                o.table.merges.len(),
                o.notes,
                t0.elapsed().as_millis()
            ),
            Err(e) => eprintln!("FAIL {} | {e}", p.file_name().unwrap().to_string_lossy()),
        }
    }
    eprintln!("{n} workbooks");
}
