use super::*;

const LINK01: &[u8] = include_bytes!("../../../../tests/fixtures/sheet/link01.xlsx");

/// A ZIP of `parts` (name, bytes, deflated?) as Excel writes one.
fn zip(parts: &[(&str, &str, bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for (name, body, deflate) in parts {
        let data = if *deflate { miniz_oxide::deflate::compress_to_vec(body.as_bytes(), 6) } else { body.as_bytes().to_vec() };
        let offset = out.len() as u32;
        let method: u16 = if *deflate { 8 } else { 0 };
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&[20, 0, 0, 0]);
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&data);
        dir.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
        dir.extend_from_slice(&method.to_le_bytes());
        dir.extend_from_slice(&[0; 8]);
        dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(body.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
        dir.extend_from_slice(&[0; 12]);
        dir.extend_from_slice(&offset.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
    }
    let cd = out.len() as u32;
    out.extend_from_slice(&dir);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

const WORKBOOK: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Hidden" sheetId="2" state="hidden" r:id="rId2"/><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
const WB_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
const SHARED: &str = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2">
<si><t>Tên &amp; mã</t></si>
<si><r><t xml:space="preserve">a </t></r><r><rPr><i/><sz val="16"/><color indexed="10"/><rFont val="Arial"/></rPr><t>b</t></r><rPh><t>ignored</t></rPh></si></sst>"#;
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font><font><b/><sz val="12"/><color rgb="FF0000FF"/><name val="Arial"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor indexed="13"/><bgColor indexed="64"/></patternFill></fill></fills>
<borders count="2"><border><left/><right/><top/><bottom/></border><border><left style="thin"><color auto="1"/></left><right style="medium"/><top style="dashed"/><bottom style="double"><color rgb="FFFF0000"/></bottom></border></borders>
<cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="4" fontId="1" fillId="2" borderId="1" applyAlignment="1"><alignment horizontal="right" vertical="top" wrapText="1" textRotation="135"/></xf><xf numFmtId="164" fontId="0" fillId="0" borderId="0"/></cellXfs>
<numFmts count="1"><numFmt numFmtId="164" formatCode="&quot;KL: &quot;0.0"/></numFmts>
</styleSheet>"#;
const SHEET: &str = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
<row r="2"><c r="B2" t="s"><v>0</v></c><c r="C2" t="s"><v>1</v></c><c r="D2" t="b"><v>1</v></c></row>
<row r="3"><c r="B3" s="1"><v>1234.5</v></c><c r="C3" s="2"><v>2.25</v></c><c r="D3" t="e"><f>1/0</f><v>#DIV/0!</v></c><c r="E3" t="str"><f>"x"&amp;"y"</f><v>xy</v></c></row>
</sheetData></worksheet>"#;

fn book(deflate: bool) -> Vec<u8> {
    zip(&[
        ("xl/workbook.xml", WORKBOOK, deflate),
        ("xl/_rels/workbook.xml.rels", WB_RELS, deflate),
        ("xl/sharedStrings.xml", SHARED, deflate),
        ("xl/styles.xml", STYLES, deflate),
        ("xl/worksheets/sheet1.xml", SHEET, deflate),
        (
            "xl/worksheets/sheet2.xml",
            r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>secret</t></is></c></row></sheetData></worksheet>"#,
            false,
        ),
    ])
}

#[test]
fn excel_number_formats() {
    assert_eq!(general(1234.5), "1234.5");
    assert_eq!(general(1.0 / 3.0), "0.333333333");
    assert_eq!(general(-2.0), "-2");
    assert_eq!(general(1e12), "1E+12");
    assert_eq!(general(123_456_789_012.0), "1.23457E+11");
    assert_eq!(format_number(1234.5, "#,##0", false), "1,235");
    assert_eq!(format_number(1234.5, "#,##0.00", false), "1,234.50");
    assert_eq!(format_number(1.005, "0.00", false), "1.01");
    assert_eq!(format_number(2.5, "0", false), "3");
    assert_eq!(format_number(0.125, "0.0%", false), "12.5%");
    assert_eq!(format_number(-42.0, "#,##0.00;(#,##0.00)", false), "(42.00)");
    assert_eq!(format_number(-42.0, "0.0", false), "-42.0");
    assert_eq!(format_number(0.0, "0;-0;\"-\"", false), "-");
    assert_eq!(format_number(1_234_567.0, "#,##0,", false), "1,235");
    assert_eq!(format_number(3.45678, "0.00E+00", false), "3.46E+00");
    assert_eq!(format_number(2.25, "\"KL: \"0.0", false), "KL: 2.3");
    assert_eq!(format_number(5.0, "[$₫-42A] #,##0", false), "₫ 5");
    assert_eq!(format_number(7.0, "0_);[Red](0)", false), "7 ");
    // Dates and times (1900 system; 46351 is 25 November 2026, a Wednesday).
    assert_eq!(format_number(46_351.0, "dd/mm/yyyy", false), "25/11/2026");
    assert_eq!(format_number(46_351.0, "d-mmm-yy", false), "25-Nov-26");
    assert_eq!(format_number(46_351.0, "dddd, mmmm d", false), "Wednesday, November 25");
    assert_eq!(format_number(46_351.75, "h:mm AM/PM", false), "6:00 PM");
    assert_eq!(format_number(0.5 + 1.0 / 1440.0, "hh:mm:ss", false), "12:01:00");
    assert_eq!(format_number(1.5, "[h]:mm", false), "36:00");
    assert_eq!(format_number(60.0, "dd/mm/yyyy", false), "29/02/1900");
    assert_eq!(format_number(61.0, "dd/mm/yyyy", false), "01/03/1900");
    assert_eq!(format_number(0.0, "dd/mm/yyyy", true), "01/01/1904");
}

#[test]
fn references() {
    assert_eq!(cell_ref("A1"), Some((0, 0)));
    assert_eq!(cell_ref("$AB$12"), Some((11, 27)));
    assert_eq!(cell_ref("XFD1048576"), Some((1_048_575, 16_383)));
    assert_eq!(cell_ref("1A"), None);
    assert_eq!(col_name(0), "A");
    assert_eq!(col_name(27), "AB");
    assert_eq!(col_name(16_383), "XFD");
    assert_eq!(range_ref("'Bảng 1'!B2:A1"), Some((Some("Bảng 1".into()), (0, 0), (1, 1))));
    assert_eq!(range_ref("C3"), Some((None, (2, 2), (2, 2))));
    assert_eq!(range_ref("A1:"), None);
}

#[test]
fn theme_tints_as_excel_shows_them() {
    // "Blue, Accent 1, Lighter 80%" and "Darker 25%".
    let light = tinted(Rgb::from_u32(0x4472C4), 0.799_981_688_894_314_4);
    assert!((i32::from(light.0) - 0xDA).abs() <= 2 && (i32::from(light.1) - 0xE3).abs() <= 2 && (i32::from(light.2) - 0xF3).abs() <= 2, "{light:?}");
    let dark = tinted(Rgb::from_u32(0x4472C4), -0.249_977_111_117_893);
    assert!((i32::from(dark.0) - 0x2F).abs() <= 2 && (i32::from(dark.1) - 0x54).abs() <= 2 && (i32::from(dark.2) - 0x96).abs() <= 2, "{dark:?}");
}

#[test]
fn reads_shared_strings_styles_and_value_types() {
    for deflate in [false, true] {
        let o = read(&book(deflate), None, None).unwrap();
        // The hidden first sheet is passed over; the used range starts at B2.
        assert_eq!(o.sheet, "Data");
        assert_eq!(o.sheets, vec!["Hidden", "Data"]);
        assert_eq!(o.range, "B2:E3");
        let t = &o.table;
        assert_eq!((t.rows(), t.cols()), (2, 4));
        let text = |r: usize, c: usize| t.cell(r, c).unwrap().display.clone();
        assert_eq!(text(0, 0), "Tên & mã");
        assert_eq!(text(0, 1), "a b");
        assert_eq!(text(0, 2), "TRUE");
        assert_eq!(text(1, 0), "1,234.50");
        assert_eq!(text(1, 1), "KL: 2.3");
        assert_eq!(text(1, 2), "#DIV/0!");
        assert_eq!(text(1, 3), "xy");
        assert_eq!(t.cell(1, 3).unwrap().formula.as_deref(), Some("=\"x\"&\"y\""));
        // Rich text runs: the second is italic Arial 16 in indexed red.
        let runs = &t.cell(0, 1).unwrap().runs;
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[1].italic, runs[1].font_pt, runs[1].color), (Some(true), Some(16.0), Some(Rgb(255, 0, 0))));
        assert_eq!(runs[1].font_family.as_deref(), Some("Arial"));
        // The number's format: bold blue Arial 12, indexed-yellow fill, borders, top right, wrapped.
        let st = t.style(t.cell(1, 0).unwrap().style);
        assert!(st.bold);
        assert_eq!(st.color, Some(Rgb(0, 0, 255)));
        assert_eq!(st.fill, Some(Rgb(255, 255, 0)));
        assert_eq!(st.font_cpt, Some(1200));
        assert_eq!((st.h_align, st.v_align, st.wrap, st.rotation), (HAlign::Right, VAlign::Top, true, -45));
        let [top, right, bottom, left] = st.borders;
        assert_eq!(left, Some(Edge { width_cpt: 50, color: None, double: false }));
        assert_eq!(right.map(|e| e.width_cpt), Some(100));
        assert_eq!(top.map(|e| e.width_cpt), Some(50));
        assert_eq!(bottom, Some(Edge { width_cpt: 200, color: Some(Rgb(255, 0, 0)), double: true }));
        // Theme text colour reads as automatic.
        assert_eq!(t.style(t.cell(0, 0).unwrap().style).color, None);
        assert!(o.notes.iter().any(|n| n.contains("Dashed")), "{:?}", o.notes);
    }
}

#[test]
fn sheet_and_range_choices() {
    let b = book(false);
    let o = read(&b, Some("hidden"), None).unwrap();
    assert_eq!(o.table.cell(0, 0).unwrap().display, "secret");
    let o = read(&b, None, Some("Data!C2:C3")).unwrap();
    assert_eq!((o.table.rows(), o.table.cols(), o.range.as_str()), (2, 1, "C2:C3"));
    assert_eq!(o.table.cell(1, 0).unwrap().display, "KL: 2.3");
    let e = read(&b, Some("Nope"), None).unwrap_err();
    assert!(e.contains("Hidden, Data"), "{e}");
    assert!(read(&b, None, Some("ZZZ")).unwrap_err().contains("not a cell range"));
}

#[test]
fn refuses_what_it_cannot_read() {
    assert!(read(b"hello", None, None).unwrap_err().contains("not an Excel"));
    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.resize(600, 0);
    assert!(read(&ole, None, None).unwrap_err().contains("password"));
    // A truncated workbook.
    let b = book(true);
    assert!(read(&b[..b.len() - 30], None, None).is_err());
    // A part claiming a huge size is refused before inflating.
    let mut bomb = book(true);
    let dirs: Vec<usize> = bomb.windows(4).enumerate().filter(|(_, w)| *w == [0x50, 0x4B, 0x01, 0x02]).map(|(i, _)| i).collect();
    for at in dirs {
        bomb[at + 24..at + 28].copy_from_slice(&u32::MAX.to_le_bytes());
    }
    assert!(read(&bomb, None, None).is_err());
    // An empty sheet.
    let empty = zip(&[
        ("xl/workbook.xml", WORKBOOK, false),
        ("xl/_rels/workbook.xml.rels", WB_RELS, false),
        ("xl/worksheets/sheet1.xml", "<worksheet><sheetData/></worksheet>", false),
    ]);
    assert!(read(&empty, None, None).unwrap_err().contains("empty"));
}

#[test]
fn openpyxl_workbook_fixture() {
    let o = read(LINK01, None, None).unwrap();
    assert_eq!(o.sheet, "Thep");
    assert_eq!(o.range, "A1:D4");
    let t = &o.table;
    // Column C is hidden: A, B, D.
    assert_eq!((t.rows(), t.cols()), (4, 3));
    assert_eq!(t.merges, vec![(0, 0, 1, 3)]);
    let title = t.style(t.cell(0, 0).unwrap().style);
    assert_eq!(t.cell(0, 0).unwrap().display, "BẢNG THỐNG KÊ THÉP");
    assert_eq!((title.fill, title.bold, title.font_cpt, title.h_align), (Some(Rgb(255, 255, 0)), true, Some(1400), HAlign::Center));
    assert_eq!(title.font_family.as_deref(), Some("Times New Roman"));
    let note = t.style(t.cell(1, 0).unwrap().style);
    assert_eq!((note.color, note.wrap), (Some(Rgb(255, 0, 0)), true));
    assert_eq!(t.cell(1, 0).unwrap().display, "Ghi chú dài\nxuống dòng");
    assert_eq!(t.cell(1, 1).unwrap().display, "1,235");
    assert_eq!(t.cell(1, 2).unwrap().display, "12.5%");
    assert_eq!(t.cell(2, 1).unwrap().display, "25/11/2026");
    assert_eq!(t.cell(2, 2).unwrap().display, "(42.00)");
    let runs = &t.cell(2, 0).unwrap().runs;
    assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "Thép CB400 Φ12");
    assert_eq!((runs[1].bold, runs[1].color), (Some(true), Some(Rgb(255, 0, 0))));
    let theme = t.style(t.cell(3, 0).unwrap().style).fill.unwrap();
    assert!((i32::from(theme.0) - 0xDA).abs() <= 2 && (i32::from(theme.2) - 0xF3).abs() <= 2, "{theme:?}");
    // Widths: a stored width of 20 → 140 px → 105 pt; row 2 is 30 pt.
    assert_eq!(t.col_pt[0], Some(105.0));
    assert_eq!(t.row_pt[1], Some(30.0));
    assert_eq!(t.row_pt[0], Some(15.0));
    assert_eq!(t.cell(3, 2).unwrap().formula.as_deref(), Some("=B2*2"));
    assert!(o.notes.iter().any(|n| n.contains("1 formula cells")), "{:?}", o.notes);
    assert!(o.notes.iter().any(|n| n.contains("1 hidden")), "{:?}", o.notes);
    assert_eq!(read(LINK01, Some("Khac"), None).unwrap().range, "B2:B2");
}
