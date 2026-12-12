//! Excel workbooks (.xlsx) written from rows of cells: one worksheet, a bold header row, numbers
//! as numbers and text as inline strings, in a ZIP of stored parts. What DATAEXTRACTION writes so
//! the extracted block data opens straight in a spreadsheet (Bảng tính ERPCons, Excel, LibreOffice)
//! without going through CSV and its separator and encoding guesses. [`super::xlsx::read`] reads it
//! back (the tests do).

/// A cell written: a number or text.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Num(f64),
    Text(String),
}

/// Characters a cell's text keeps at most (Excel's own limit is 32 767).
const MAX_TEXT: usize = 32_767;

/// The workbook: `header` as the first row (bold, frozen), then `rows`, on a sheet named `sheet`.
pub fn workbook(sheet: &str, header: &[String], rows: &[Vec<Out>]) -> Vec<u8> {
    let mut xml = String::with_capacity(256 + rows.len() * 64);
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#);
    if !header.is_empty() {
        xml.push_str(r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>"#);
    }
    xml.push_str("<sheetData>");
    let head: Vec<Out> = header.iter().map(|h| Out::Text(h.clone())).collect();
    let all = (!header.is_empty()).then_some(&head).into_iter().chain(rows.iter());
    for (r, row) in all.enumerate() {
        let bold = r == 0 && !header.is_empty();
        xml.push_str(&format!(r#"<row r="{}">"#, r + 1));
        for (c, cell) in row.iter().enumerate() {
            let at = format!("{}{}", super::xlsx::col_name(c), r + 1);
            let style = if bold { r#" s="1""# } else { "" };
            match cell {
                Out::Num(v) if v.is_finite() => xml.push_str(&format!(r#"<c r="{at}"{style}><v>{}</v></c>"#, number(*v))),
                Out::Num(_) => {}
                Out::Text(t) if t.is_empty() => {}
                Out::Text(t) => {
                    let t: String = t.chars().take(MAX_TEXT).collect();
                    xml.push_str(&format!(r#"<c r="{at}"{style} t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, escape(&t)));
                }
            }
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData></worksheet>");

    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        escape(&sheet_name(sheet))
    );
    let parts: [(&str, &str); 6] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        ("xl/workbook.xml", &workbook),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/></cellXfs></styleSheet>"#,
        ),
        ("xl/worksheets/sheet1.xml", &xml),
    ];
    zip_stored(&parts)
}

/// A sheet name Excel accepts: none of `[]:*?/\`, at most 31 characters, not empty.
fn sheet_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\')).take(31).collect();
    let clean = clean.trim().trim_matches('\'').to_string();
    if clean.is_empty() { "Sheet1".into() } else { clean }
}

/// A number as the XML value: Rust's shortest round-trip form (`2.5`, `1e-7`), never `-0`.
pub(crate) fn number(v: f64) -> String {
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// Text for XML: the five escapes, and the control characters XML 1.0 can't hold dropped.
pub(crate) fn escape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for ch in t.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(ch),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// CRC-32 (IEEE, as ZIP uses), bit by bit: the parts are small.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A ZIP of stored (uncompressed) parts with UTF-8 names, dated 1980-01-01 so the same rows give
/// the same bytes.
pub(crate) fn zip_stored(parts: &[(&str, &str)]) -> Vec<u8> {
    let parts: Vec<(&str, &[u8])> = parts.iter().map(|(name, data)| (*name, data.as_bytes())).collect();
    zip_stored_bytes(&parts)
}

/// [`zip_stored`] with parts that are not text (images).
pub(crate) fn zip_stored_bytes(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, n: u16| v.extend_from_slice(&n.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, n: u32| v.extend_from_slice(&n.to_le_bytes());
    for &(name, data) in parts {
        let crc = crc32(data);
        let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        let name_len = u16::try_from(name.len()).unwrap_or(u16::MAX);
        let offset = u32::try_from(out.len()).unwrap_or(u32::MAX);
        // Local file header.
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0x0800);
        le16(&mut out, 0);
        le16(&mut out, 0);
        le16(&mut out, 0x0021);
        le32(&mut out, crc);
        le32(&mut out, size);
        le32(&mut out, size);
        le16(&mut out, name_len);
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Its central directory entry.
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, 0x0800);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0x0021);
        le32(&mut central, crc);
        le32(&mut central, size);
        le32(&mut central, size);
        le16(&mut central, name_len);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, 0);
        le32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = u32::try_from(out.len()).unwrap_or(u32::MAX);
    let cd_size = u32::try_from(central.len()).unwrap_or(u32::MAX);
    let count = u16::try_from(parts.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, count);
    le16(&mut out, count);
    le32(&mut out, cd_size);
    le32(&mut out, cd_offset);
    le16(&mut out, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn the_workbook_reads_back_with_its_header_numbers_and_vietnamese_text() {
        let header = vec!["Count".to_string(), "Name".into(), "PART".into(), "QTY".into()];
        let rows = vec![
            vec![Out::Num(2.0), Out::Text("VALVE".into()), Out::Text("V-1 & <Ø50>".into()), Out::Num(2.5)],
            vec![Out::Num(1.0), Out::Text("CỬA ĐI".into()), Out::Text("D1 900×2100".into()), Out::Text(String::new())],
        ];
        let bytes = workbook("Data: Extraction/1", &header, &rows);
        let opened = super::super::xlsx::read(&bytes, None, None).unwrap();
        assert_eq!(opened.sheets, vec!["Data Extraction1".to_string()]);
        let shown: Vec<Vec<String>> = opened.table.cells.iter().map(|r| r.iter().map(|c| c.display.clone()).collect()).collect();
        assert_eq!(shown[0], vec!["Count", "Name", "PART", "QTY"]);
        assert_eq!(shown[1], vec!["2", "VALVE", "V-1 & <Ø50>", "2.5"]);
        assert_eq!(shown[2][..3], ["1", "CỬA ĐI", "D1 900×2100"]);
        // The same rows give the same bytes (no clock in the file).
        assert_eq!(bytes, workbook("Data: Extraction/1", &header, &rows));
    }

    #[test]
    fn sheet_names_and_text_are_made_safe() {
        assert_eq!(sheet_name("  "), "Sheet1");
        assert_eq!(sheet_name("a/b\\c[d]:e*f?g"), "abcdefg");
        assert_eq!(sheet_name(&"x".repeat(40)).len(), 31);
        assert_eq!(escape("a\u{1}b\"c'"), "ab&quot;c&apos;");
        assert_eq!(number(-0.0), "0");
    }
}
