//! P0 Embedded Interoperability, mode B (editable embedded spreadsheet): cells copied from Excel
//! keep the formulas CAD can calculate, show numbers as Excel showed them, and edits keep each
//! cell's look and recalculate in one undo step.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::clipboard::{self, rich};
use cadcraft_engine::doc::{Drawing, EntityKind, Table};
use serde_json::json;

fn table(s: &Session) -> (String, Table) {
    let d = s.doc().unwrap();
    d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some((e.handle.hex(), t.clone())) } else { None }).expect("a table")
}

fn plain(t: &Table, r: usize, c: usize) -> String {
    cadcraft_fonts::plain_mtext(&t.cells[r][c].text)
}

/// A selection starting at sheet cell B3 (Excel's clipboard "Link" says `R3C2:…`), in a Vietnamese
/// number format: `1.500,50`.
const HTML: &str = "<!--ubotcad-origin R3C2--><html><body><table>\
<tr><td>Hạng mục</td><td>SL</td><td>Đơn giá</td><td>Thành tiền</td></tr>\
<tr><td>Cột</td><td x:num>4</td><td x:num=\"1500.5\">1.500,50</td><td x:num=\"6002\" x:fmla=\"=C4*D4\">6.002,00</td></tr>\
<tr><td>Dầm</td><td x:num>2</td><td x:num=\"2000\">2.000,00</td><td x:num=\"4000\" x:fmla=\"=C5*D5\">4.000,00</td></tr>\
<tr><td style=\"font-weight:700;color:#FF0000\">Tổng</td><td></td><td></td><td x:num=\"10002\" x:fmla=\"=SUM(E4:E5)\">10.002,00</td></tr>\
<tr><td>Tra</td><td></td><td></td><td x:num=\"4\" x:fmla=\"=VLOOKUP(C4,C4:D5,1,0)\">4</td></tr>\
</table></body></html>";
const TEXT: &str =
    "Hạng mục\tSL\tĐơn giá\tThành tiền\r\nCột\t4\t1.500,50\t6.002,00\r\nDầm\t2\t2.000,00\t4.000,00\r\nTổng\t\t\t10.002,00\r\nTra\t\t\t4\r\n";

fn pasted() -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(HTML)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    s
}

#[test]
fn excel_formulas_paste_as_table_formulas() {
    let s = pasted();
    let (_, t) = table(&s);
    assert_eq!(t.cells[1][3].formula.as_deref(), Some("=B2*C2"));
    assert_eq!(t.cells[2][3].formula.as_deref(), Some("=B3*C3"));
    assert_eq!(t.cells[3][3].formula.as_deref(), Some("=SUM(D2:D3)"));
    assert_eq!(t.cells[4][3].formula, None, "VLOOKUP is pasted as its value");
    assert_eq!(plain(&t, 4, 3), "4");
    // Excel's display is kept as it was.
    assert_eq!(plain(&t, 1, 3), "6.002,00");
    assert_eq!(plain(&t, 3, 3), "10.002,00");
}

#[test]
fn editing_cells_recalculates_keeps_the_look_and_undoes_in_one_step() {
    let mut s = pasted();
    let (h, before) = table(&s);
    assert!(before.cells[3][0].text.starts_with('{'), "the bold red label has its own look: {}", before.cells[3][0].text);
    let r = s
        .execute(
            "table.setcells",
            &json!({"handle":h,"cells":[{"row":1,"col":1,"text":"5"},{"row":2,"col":2,"text":"1800"},{"row":3,"col":0,"text":"Tổng cộng"}]}),
        )
        .unwrap();
    assert_eq!(r["changed"], 3);
    let (_, t) = table(&s);
    assert_eq!(plain(&t, 2, 2), "1.800,00", "a typed number takes the cell's format");
    assert_eq!(plain(&t, 1, 3), "7.502,50");
    assert_eq!(plain(&t, 2, 3), "3.600,00");
    assert_eq!(plain(&t, 3, 3), "11.102,50");
    assert_eq!(plain(&t, 3, 0), "Tổng cộng");
    let codes = |x: &str| x.split("Tổng").next().unwrap_or_default().to_string();
    assert_eq!(codes(&t.cells[3][0].text), codes(&before.cells[3][0].text), "the label keeps its font and colour");
    // A formula typed in a cell.
    s.execute("table.setcells", &json!({"handle":h,"cells":[{"row":4,"col":3,"text":"=D4/2"}]})).unwrap();
    // A plain number cell (Excel's General) shows the result as it needs.
    assert_eq!(plain(&table(&s).1, 4, 3), "5551.25");
    assert!(s.execute("table.setcells", &json!({"handle":h,"cells":[{"row":0,"col":0,"text":"=SUM(A1:"}]})).is_err());
    s.cmdline("U").unwrap();
    s.cmdline("U").unwrap();
    assert_eq!(table(&s).1, before, "two undo steps restore the pasted table");
}

#[test]
fn formulas_without_the_cells_position_stay_values() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    let html = HTML.replace("<!--ubotcad-origin R3C2-->", "");
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(&html)));
    s.execute("pasteclip", &json!({ "at": [0, 0] })).unwrap();
    let (_, t) = table(&s);
    assert!(t.cells.iter().flatten().all(|c| c.formula.is_none()));
    assert_eq!(plain(&t, 3, 3), "10.002,00");
    // A wrong position (formulas that read other cells) is caught by recalculating.
    let html = HTML.replace("R3C2", "R2C2");
    assert!(clipboard::load_sheet_text(&mut s, TEXT, Some(&html)));
    s.execute("pasteclip", &json!({ "at": [0, 100] })).unwrap();
    let d = s.doc().unwrap();
    for e in d.model.iter() {
        if let EntityKind::Table(t) = &e.kind {
            assert!(t.cells.iter().flatten().all(|c| c.formula.is_none()), "{:?}", t.cells);
        }
    }
}

#[test]
fn excel_link_and_source_url_become_marks() {
    let body = "<html><body><table><tr><td>a</td></tr></table></body></html>";
    let head = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\nSourceURL:file:///C:/D%E1%BB%B1%20%C3%A1n/Ti%E1%BA%BFn%20%C4%91%E1%BB%99.xlsx\r\n";
    let raw = format!(
        "{}{body}",
        head.replacen("StartHTML:0000000000", &format!("StartHTML:{:010}", head.len()), 1).replacen(
            "EndHTML:0000000000",
            &format!("EndHTML:{:010}", head.len() + body.len()),
            1
        )
    );
    let doc = rich::cf_html_with_source(raw.as_bytes(), Some(b"Excel\0C:\\x\\[Book1.xlsx]Sheet1\0R3C2:R7C5\0\0")).unwrap();
    assert!(doc.starts_with("<!--ubotcad-origin R3C2--><!--ubotcad-source file:///"), "{doc}");
    let rt = rich::from_clipboard("a\r\n", Some(&doc));
    assert_eq!((rt.sheet_rows.clone(), rt.sheet_cols.clone()), (vec![2], vec![1]));
    assert_eq!(rt.source_file.as_deref(), Some("C:\\Dự án\\Tiến độ.xlsx"));
    // Web and network locations are not offered.
    let doc = format!("<!--ubotcad-source file://server/share/a.xlsx-->{body}");
    assert_eq!(rich::from_clipboard("a\r\n", Some(&doc)).source_file, None);
}
