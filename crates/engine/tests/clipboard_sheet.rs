//! Cells copied from Excel paste as a TABLE: tab-separated text (with Excel's HTML on the desktop
//! for merged cells and column widths) becomes the clipboard, and PASTECLIP places it.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::clipboard;
use cadcraft_engine::doc::{Drawing, EntityKind, Table};
use serde_json::json;

fn pasted_table(s: &Session) -> Table {
    let d = s.doc().unwrap();
    d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).expect("a table")
}

#[test]
fn excel_cells_paste_as_a_table() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    let text = "STT\tHạng mục\tKhối lượng\r\n1\tBê tông móng\t12,5\r\n2\t\"Cốt thép\nD10\"\t1.250\r\n";
    assert!(clipboard::load_sheet_text(&mut s, text, None));
    let r = s.execute("pasteclip", &json!({ "at": [100, 50] })).unwrap();
    assert_eq!(r["handles"].as_array().map(Vec::len), Some(1));
    let t = pasted_table(&s);
    assert_eq!((t.cells.len(), t.col_widths.len()), (3, 3));
    assert_eq!(t.cells[1][1].text, "Bê tông móng");
    assert_eq!(t.cells[2][1].text, "Cốt thép\\PD10");
    assert!(!t.title && !t.header);
    // Placed by its top left corner, at drawing scale (metric text height).
    assert_eq!((t.insert.x, t.insert.y), (100.0, 50.0));
    assert!(t.row_heights[2] > t.row_heights[1], "two lines make a taller row");
    assert!(t.col_widths[1] > t.col_widths[0], "the longer text gets the wider column");
}

#[test]
fn excel_html_brings_merged_cells() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    // Windows hands over only Excel's fragment: <col> and <tr> elements, no <table>.
    let html = "<col width=64 span=2><col width=200><tr height=20><td colspan=3>BẢNG KHỐI LƯỢNG</td></tr>\
                <tr><td>1</td><td>2</td><td>3</td></tr>";
    assert!(clipboard::load_sheet_text(&mut s, "BẢNG KHỐI LƯỢNG\t\t\r\n1\t2\t3\r\n", Some(html)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    let t = pasted_table(&s);
    assert_eq!(t.cells[0][0].merged, Some((1, 3)));
    assert!(t.col_widths[2] > t.col_widths[0] * 2.0, "Excel's wider column stays wider");
}

#[test]
fn plain_text_and_dxf_are_not_sheets() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    assert!(!clipboard::load_sheet_text(&mut s, "just a line", None));
    assert!(!clipboard::load_sheet_text(&mut s, "", None));
    assert!(s.clipboard.is_empty());
}

#[test]
fn hostile_sheet_text_never_panics() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    for text in ["\"", "\t\"\"\"\t\r", "\r\r\r\t", "\"a\nb", &"\t".repeat(10_000), &"x\n".repeat(5_000)] {
        let _ = clipboard::load_sheet_text(&mut s, text, Some("<td colspan=99999999 rowspan=-3><tr><td rowspan=\"9e99\"><col span=1e400>"));
    }
}
