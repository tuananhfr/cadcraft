//! TB-01/02/05/06/07/13 (Master V2 §F) at the model level: clipboard HTML as Excel, Google Sheets
//! and LibreOffice write it, read with its formatting, and the table it becomes.

use super::*;

/// What Excel 365 puts on the clipboard for a 3×3 selection (abridged, same structure): a style
/// sheet with the cell classes, `<col>`s, a merged title with fill, bold and borders, a wrapped
/// cell, a formula cell and a Vietnamese text.
pub(crate) const EXCEL: &str = include_str!("../../../../tests/fixtures/sheet/excel365_tb01.html");

#[test]
fn cf_html_keeps_the_whole_document() {
    // Offsets as Excel writes them: StartHTML at the `<html`, the fragment between the markers.
    let body = "<html><head><style>.xl65{background:#FFFF00}</style></head><body><table><!--StartFragment--><tr><td class=xl65>a</td></tr><!--EndFragment--></table></body></html>";
    let head_len = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n".len();
    let frag_s = head_len + body.find("<tr>").unwrap();
    let frag_e = head_len + body.find("<!--EndFragment").unwrap();
    let raw = format!(
        "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n{body}\0\0",
        head_len,
        head_len + body.len(),
        frag_s,
        frag_e
    );
    let doc = cf_html_document(raw.as_bytes()).expect("document");
    assert!(doc.starts_with("<html>") && doc.contains("<style>") && doc.ends_with("</html>"), "{doc}");
    let rt = from_html(&doc).expect("table");
    assert_eq!(rt.style(rt.cell(0, 0).unwrap().style).fill, Some(Rgb(255, 255, 0)));
    // Plain HTML (macOS, Linux, the web) is returned as it is.
    assert_eq!(cf_html_document(b"<table><tr><td>x</td></tr></table>").as_deref(), Some("<table><tr><td>x</td></tr></table>"));
}

#[test]
fn excel_formats_are_read() {
    let rt = from_html(EXCEL).expect("table");
    assert_eq!(rt.source, Source::ExcelHtml);
    assert_eq!((rt.rows(), rt.cols()), (3, 3));
    assert_eq!(rt.merges, vec![(0, 0, 1, 3)]);
    assert_eq!(rt.col_pt, vec![Some(48.0), Some(96.0), Some(96.0)]);
    assert_eq!(rt.row_pt, vec![Some(18.75), Some(30.0), Some(15.0)]);
    let title = rt.cell(0, 0).unwrap();
    assert_eq!(title.display, "BẢNG THỐNG KÊ THÉP");
    let st = rt.style(title.style);
    assert_eq!(st.fill, Some(Rgb(255, 255, 0)));
    assert!(st.bold);
    assert_eq!(st.font_family.as_deref(), Some("Times New Roman"));
    assert_eq!(st.font_cpt, Some(1400));
    assert_eq!((st.h_align, st.v_align), (HAlign::Center, VAlign::Middle));
    assert!(st.borders.iter().all(|b| b.is_some_and(|e| e.width_cpt == 50)));
    // The cells the merge covers carry its style (Excel writes nothing for them).
    assert_eq!(rt.cell(0, 2).unwrap().style, title.style);
    let note = rt.cell(1, 0).unwrap();
    // `<br>` is a line break; the source's own line breaks and indentation are not.
    assert_eq!(note.display, "Ghi chú dài xuống\ndòng");
    let st = rt.style(note.style);
    assert!(st.wrap);
    assert_eq!(st.color, Some(Rgb(255, 0, 0)));
    assert_eq!(st.borders[0], None);
    assert_eq!(st.borders[2].map(|e| e.width_cpt), Some(150));
    assert_eq!(st.font_family.as_deref(), Some("Calibri"));
    let num = rt.cell(1, 1).unwrap();
    assert_eq!((num.display.as_str(), num.raw.as_deref(), num.numeric), ("1,235", Some("1234.5"), true));
    assert_eq!(rt.style(num.style).h_align, HAlign::Right);
    assert_eq!(rt.style(num.style).number_format.as_deref(), Some("#,##0"));
    let f = rt.cell(1, 2).unwrap();
    assert_eq!((f.formula.as_deref(), f.numeric), (Some("=B2*2"), true));
    assert_eq!(rt.formulas(), 1);
}

#[test]
fn overflowing_text_is_not_a_merge_unless_it_reads_as_one() {
    let html = "<table><tr><td colspan=3 style='mso-ignore:colspan'>Tiêu đề tràn qua ô trống</td></tr>\
        <tr><td>a</td><td>b</td><td>c</td></tr></table>";
    let rt = from_html(html).unwrap();
    assert_eq!((rt.rows(), rt.cols()), (2, 3));
    assert_eq!(rt.cell(0, 0).unwrap().display, "Tiêu đề tràn qua ô trống");
    assert_eq!(rt.merges, vec![(0, 0, 1, 3)]);
    assert_eq!(rt.overflow_merges, 1);
    // With borders between the cells it stays in its own cell.
    let html = "<style>td{border:.5pt solid windowtext}</style><table><tr><td colspan=2 style='mso-ignore:colspan'>Dài</td></tr><tr><td>a</td><td>b</td></tr></table>";
    let rt = from_html(html).unwrap();
    assert!(rt.merges.is_empty());
    assert_eq!(rt.cell(0, 1).unwrap().display, "");
}

#[test]
fn google_sheets_and_libreoffice() {
    let sheets = "<google-sheets-html-origin><style type=\"text/css\"><!--td {border: 1px solid #cccccc;}br {mso-data-placement:same-cell;}--></style>\
        <table xmlns=\"http://www.w3.org/1999/xhtml\" cellspacing=\"0\" cellpadding=\"0\" dir=\"ltr\" border=\"1\" style=\"table-layout:fixed;font-size:10pt;font-family:Arial;width:0px;border-collapse:collapse;border:none\">\
        <colgroup><col width=\"100\"/><col width=\"200\"/></colgroup><tbody><tr style=\"height:21px;\">\
        <td style=\"overflow:hidden;padding:2px 3px 2px 3px;vertical-align:bottom;background-color:#ff0000;font-weight:bold;color:#ffffff;\">Đỏ</td>\
        <td style=\"overflow:hidden;padding:2px 3px 2px 3px;vertical-align:bottom;text-align:right;\" data-sheets-value=\"{&quot;1&quot;:3,&quot;3&quot;:12.5}\">12.50</td></tr></tbody></table>";
    let rt = from_html(sheets).unwrap();
    assert_eq!(rt.source, Source::SheetsHtml);
    assert_eq!(rt.col_pt, vec![Some(75.0), Some(150.0)]);
    assert_eq!(rt.row_pt, vec![Some(15.75)]);
    let a = rt.style(rt.cell(0, 0).unwrap().style);
    assert_eq!((a.fill, a.color, a.bold), (Some(Rgb(255, 0, 0)), Some(Rgb(255, 255, 255)), true));
    assert_eq!(a.font_family.as_deref(), Some("Arial"));
    assert_eq!(a.font_cpt, Some(1000));
    assert_eq!(rt.cell(0, 1).unwrap().raw.as_deref(), Some("12.5"));

    let calc = "<html><head><meta name=\"generator\" content=\"LibreOffice\"/></head><body><table cellspacing=\"0\" border=\"0\">\
        <colgroup width=\"86\"></colgroup><tr><td height=\"17\" align=\"left\" bgcolor=\"#FFFF00\" sdval=\"5\" sdnum=\"1033;\">\
        <b><font face=\"Times New Roman\" color=\"#0000FF\">Xanh</font></b> thường</td></tr></table></body></html>";
    let rt = from_html(calc).unwrap();
    assert_eq!(rt.source, Source::CalcHtml);
    let c = rt.cell(0, 0).unwrap();
    assert_eq!(c.display, "Xanh thường");
    assert_eq!(rt.style(c.style).fill, Some(Rgb(255, 255, 0)));
    assert_eq!(c.runs.len(), 2);
    assert_eq!((c.runs[0].bold, c.runs[0].color, c.runs[0].font_family.as_deref()), (Some(true), Some(Rgb(0, 0, 255)), Some("Times New Roman")));
    assert_eq!(c.runs[1].text, " thường");
}

#[test]
fn hostile_html_is_text_only() {
    // TB-13: scripts, event handlers and links are not run or followed; their text is not cell text.
    let html = "<table><tr><td onclick=\"alert(1)\"><script>alert(2)</script><a href=\"https://x.invalid\">link</a><img src=x onerror=alert(3)>ok</td></tr></table>";
    let rt = from_html(html).unwrap();
    let text = &rt.cell(0, 0).unwrap().display;
    assert_eq!(text, "linkok");
    assert!(!text.contains('<'));
    // Enormous spans are capped.
    let rt = from_html("<table><tr><td colspan=999999 rowspan=999999>x</td></tr></table>").unwrap();
    assert!(rt.cols() <= MAX_COLS && rt.rows() <= MAX_ROWS);
}

#[test]
fn colours_lengths_and_borders() {
    assert_eq!(css_color("#ff0"), Some(Rgb(255, 255, 0)));
    assert_eq!(css_color("rgb(1, 2, 3)"), Some(Rgb(1, 2, 3)));
    assert_eq!(css_color("windowtext"), None);
    assert_eq!(css_length_pt("15px"), Some(11.25));
    assert_eq!(css_length_pt(".5pt"), Some(0.5));
    assert_eq!(css_border(".5pt solid windowtext"), Some(Some(Edge { width_cpt: 50, color: None, double: false })));
    assert_eq!(css_border("2.0pt double #FF0000"), Some(Some(Edge { width_cpt: 200, color: Some(Rgb(255, 0, 0)), double: true })));
    assert_eq!(css_border("none"), Some(None));
    assert_eq!(lineweight_of(1.5), Lineweight::Mm100(53));
    assert_eq!(lineweight_of(1.0), Lineweight::Mm100(35));
    assert_eq!(decode_entities("a&amp;b&nbsp;&#7843;&#x1EA1;&bogus;"), "a&b ảạ&bogus;");
}

#[test]
fn excel_becomes_a_formatted_table() {
    let rt = from_html(EXCEL).unwrap();
    let made = to_table(&rt, &Options::default(), &TableStyle::metric(), Vec2::new(5.0, 7.0));
    let t = &made.table;
    assert_eq!(t.insert, Vec3::new(5.0, 7.0, 0.0));
    assert_eq!((t.row_heights.len(), t.col_widths.len()), (3, 3));
    // 11 pt Calibri is the most used size: it becomes the table style's 2.5 text height.
    assert!((made.k - 2.5 / (11.0 * CAP)).abs() < 1e-12);
    assert!((t.col_widths[1] / t.col_widths[0] - 2.0).abs() < 1e-9, "Excel's proportions");
    assert!((t.row_heights[1] - 30.0 * made.k).abs() < 1e-9);
    assert_eq!(t.cells[0][0].merged, Some((1, 3)));
    let st = &made.table_style;
    assert!(st.name.starts_with("Excel "));
    let title = st.cell_style(&t.cells[0][0].style);
    assert_eq!(title.fill, Some(Color::True(Rgb(255, 255, 0))));
    // Automatic text on a fill is black, so it shows on the fill on a dark screen.
    assert_eq!(title.text_color, Color::True(Rgb(0, 0, 0)));
    assert_eq!(title.align, 5);
    assert_eq!(title.text_style, "XL Times New Roman");
    assert!((title.text_height - 14.0 * CAP * made.k).abs() < 1e-9);
    assert!(title.borders.top.visible && title.borders.left.visible);
    assert!(t.cells[0][0].text.contains("|b1|"), "{}", t.cells[0][0].text);
    let note = st.cell_style(&t.cells[1][0].style);
    assert_eq!(note.text_color, Color::True(Rgb(255, 0, 0)));
    // The title's bottom border is the note's top: one rule, both sides agree.
    assert!(note.borders.top.visible);
    assert_eq!(note.borders.bottom.lineweight, Lineweight::Mm100(53));
    assert_eq!(t.cells[1][0].text, "Ghi chú dài xuống\\Pdòng");
    let num = st.cell_style(&t.cells[1][1].style);
    assert_eq!(num.align, 9, "General numbers align right (here: explicit right, bottom)");
    assert_eq!(t.cells[1][1].text, "1,235");
    assert!(t.cells[1][2].formula.is_none(), "values, not live formulas");
    assert!(made.notes.iter().any(|n| n.contains("formula")));
    assert!(made.text_styles.iter().any(|s| s.family == "Times New Roman" && s.font == "times.ttf"));
    // Text only: the base style's look, no Excel styles.
    let plain = to_table(&rt, &Options { keep_format: false, ..Options::default() }, &TableStyle::metric(), Vec2::ZERO);
    assert_eq!(plain.table.style, "Standard");
    assert!(plain.table.cells.iter().flatten().all(|c| c.style.is_empty() && !c.text.contains("\\f")));
}

#[test]
fn paper_scale_is_real_size() {
    let rt = from_html(EXCEL).unwrap();
    let made =
        to_table(&rt, &Options { scale: Scale::Paper { units_per_mm: 1.0, scale: 100.0 }, ..Options::default() }, &TableStyle::metric(), Vec2::ZERO);
    // 48 pt = 16.93 mm on paper, ×100 at 1:100.
    assert!((made.table.col_widths[0] - 48.0 * MM_PER_PT * 100.0).abs() < 1e-6);
}

#[test]
fn same_formatting_shares_its_table_style() {
    let rt = from_html(EXCEL).unwrap();
    let a = to_table(&rt, &Options::default(), &TableStyle::metric(), Vec2::ZERO);
    let b = to_table(&rt, &Options::default(), &TableStyle::metric(), Vec2::new(100.0, 0.0));
    assert_eq!(a.table_style, b.table_style);
}

#[test]
fn text_without_html_keeps_the_old_paste() {
    let rt = from_clipboard("STT\tTên\r\n1\tCột\r\n", None);
    assert_eq!(rt.source, Source::Text);
    assert_eq!(rt.cell(1, 1).unwrap().display, "Cột");
    // HTML of another size (a web page) is ignored.
    let rt = from_clipboard("a\tb\r\n", Some("<table><tr><td>x</td></tr><tr><td>y</td></tr></table>"));
    assert_eq!(rt.source, Source::Text);
    let rt = from_clipboard("BẢNG THỐNG KÊ THÉP\t\t\r\nGhi chú\t1,235\t2,469\r\nTiêu đề tràn\t\t\r\n", Some(EXCEL));
    assert_eq!(rt.source, Source::ExcelHtml);
}

/// PASTECLIP's Scale option sizes a pasted spreadsheet table when it is placed (P0 W03).
#[test]
fn paste_scale_option_sizes_the_table() {
    use crate::Session;
    use cadcraft_doc::EntityKind;
    let table =
        |s: &Session| s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).unwrap();
    let mut plain = Session::new();
    assert!(crate::cmd::clipboard::load_sheet_text(&mut plain, "A\tB\r\n1\t2\r\n", None));
    plain.execute("pasteclip", &serde_json::json!({"at": [0, 0]})).unwrap();
    let one = table(&plain);
    let mut s = Session::new();
    assert!(crate::cmd::clipboard::load_sheet_text(&mut s, "A\tB\r\n1\t2\r\n", None));
    s.start("pasteclip").unwrap();
    assert!(s.prompt_text().contains("[Scale]"), "{}", s.prompt_text());
    s.cmdline("S").unwrap();
    s.cmdline("0.5").unwrap();
    s.cmdline("5,5").unwrap();
    let half = table(&s);
    assert!(half.insert.xy().near(cadcraft_geom::Vec2::new(5.0, 5.0), 1e-9));
    assert!((half.text_height - one.text_height * 0.5).abs() < 1e-9);
    assert!((half.col_widths[0] - one.col_widths[0] * 0.5).abs() < 1e-9);
    // A bad factor asks again; the paste is not made.
    let mut bad = Session::new();
    assert!(crate::cmd::clipboard::load_sheet_text(&mut bad, "A\tB\r\n1\t2\r\n", None));
    bad.start("pasteclip").unwrap();
    bad.cmdline("S").unwrap();
    assert!(bad.cmdline("-2").is_err() || bad.doc().unwrap().model.iter().count() == 0);
    assert_eq!(bad.doc().unwrap().model.iter().count(), 0);
}

/// A pasted table plots as vector paths and text, never as a picture, at any scale (P0 W07).
#[test]
fn pasted_table_plots_as_vector() {
    use crate::Session;
    let mut s = Session::new();
    let html = r#"<table><tr><td style="background:#9bc2e6;font-size:11pt">Tiến độ</td><td>Tuần 1</td></tr><tr><td>Móng</td><td style="background:#00b050">x</td></tr></table>"#;
    assert!(crate::cmd::clipboard::load_sheet_text(&mut s, "Tiến độ\tTuần 1\r\nMóng\tx\r\n", Some(html)));
    s.execute("pasteclip", &serde_json::json!({"at": [0, 0]})).unwrap();
    s.execute(
        "scale",
        &serde_json::json!({"handles": s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect::<Vec<_>>(), "base": [0, 0], "factor": 0.5}),
    )
    .unwrap();
    let plot = |s: &Session| {
        let o = cadcraft_io::pdf::PdfOptions { compress: false, ..Default::default() };
        String::from_utf8_lossy(&cadcraft_io::pdf::pdf(s.doc().unwrap(), &cadcraft_doc::Space::Model, &o).unwrap()).into_owned()
    };
    let ops = |t: &str| t.matches(" l\n").count() + t.matches(" l S\n").count() + t.matches(" c\n").count() + t.matches("Tj").count();
    let with_text = plot(&s);
    assert!(!with_text.contains("/Subtype /Image"), "no raster image in the plot");
    assert!(ops(&with_text) > 0, "grid lines are paths");
    // The cell text is drawn as glyphs or stroked outlines: clearing it removes drawing operators.
    let h = s.doc().unwrap().model.iter().next().unwrap().handle.hex();
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        s.execute("tabledit", &serde_json::json!({"handle": h, "row": row, "col": col, "text": ""})).unwrap();
    }
    let empty = plot(&s);
    assert!(!empty.contains("/Subtype /Image"));
    assert!(ops(&with_text) > ops(&empty), "{} vs {}", ops(&with_text), ops(&empty));
}
