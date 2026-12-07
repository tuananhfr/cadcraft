//! Word documents (.docx) written from a title, paragraphs and one table: what Pi Agent hands the
//! user when asked for a Word report of the drawing (counts, schedules, takeoff rows). Times New
//! Roman as Vietnamese documents use, A4 with 2 cm margins (landscape when the table is wide), a
//! bold header row repeated on every page, numbers right-aligned; stored ZIP parts like
//! [`super::xlsx_write`], so the same content gives the same bytes.

use super::xlsx_write::{Out, escape, number, zip_stored};

/// Characters a paragraph or cell keeps at most.
const MAX_TEXT: usize = 32_767;
/// Columns from which the page turns landscape.
const LANDSCAPE_FROM: usize = 7;

/// The document: `title` (a heading, left out when empty), `paragraphs` (one per item; a line
/// break inside an item starts a new line), then the table of `header` and `rows` when either is
/// not empty.
pub fn document(title: &str, paragraphs: &[String], header: &[String], rows: &[Vec<Out>]) -> Vec<u8> {
    let columns = rows.iter().map(Vec::len).chain(std::iter::once(header.len())).max().unwrap_or(0);
    let mut body = String::with_capacity(512 + rows.len() * columns * 96);
    if !title.trim().is_empty() {
        body.push_str(r#"<w:p><w:pPr><w:spacing w:after="240"/><w:jc w:val="center"/></w:pPr>"#);
        run(&mut body, title.trim(), r#"<w:b/><w:sz w:val="32"/>"#);
        body.push_str("</w:p>");
    }
    for text in paragraphs {
        body.push_str(r#"<w:p><w:pPr><w:spacing w:after="120"/></w:pPr>"#);
        run(&mut body, text, "");
        body.push_str("</w:p>");
    }
    if columns > 0 {
        table(&mut body, header, rows, columns);
        // Word needs a paragraph after a table that ends the body.
        body.push_str("<w:p/>");
    }
    let (w, h, orient) = if columns >= LANDSCAPE_FROM { (16838, 11906, r#" w:orient="landscape""#) } else { (11906, 16838, "") };
    body.push_str(&format!(
        r#"<w:sectPr><w:pgSz w:w="{w}" w:h="{h}"{orient}/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/></w:sectPr>"#
    ));
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    let parts: [(&str, &str); 5] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        ("word/document.xml", &document),
        (
            "word/_rels/document.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
        ),
        (
            "word/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="Times New Roman" w:cs="Times New Roman"/><w:sz w:val="26"/><w:szCs w:val="26"/><w:lang w:val="vi-VN"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style></w:styles>"#,
        ),
    ];
    zip_stored(&parts)
}

/// A run of `text` with the run properties `props`; line breaks become `<w:br/>`.
fn run(out: &mut String, text: &str, props: &str) {
    let text: String = text.chars().take(MAX_TEXT).collect();
    out.push_str("<w:r>");
    if !props.is_empty() {
        out.push_str(&format!("<w:rPr>{props}</w:rPr>"));
    }
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<w:br/>");
        }
        out.push_str(&format!(r#"<w:t xml:space="preserve">{}</w:t>"#, escape(line.trim_end_matches('\r'))));
    }
    out.push_str("</w:r>");
}

/// The table: full page width, single borders, the header row bold, shaded and repeated.
fn table(out: &mut String, header: &[String], rows: &[Vec<Out>], columns: usize) {
    let border = r#"w:val="single" w:sz="4" w:space="0" w:color="808080""#;
    out.push_str(&format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders><w:top {border}/><w:left {border}/><w:bottom {border}/><w:right {border}/><w:insideH {border}/><w:insideV {border}/></w:tblBorders><w:tblLayout w:type="autofit"/></w:tblPr><w:tblGrid>"#
    ));
    for _ in 0..columns {
        out.push_str("<w:gridCol/>");
    }
    out.push_str("</w:tblGrid>");
    if !header.is_empty() {
        out.push_str(r#"<w:tr><w:trPr><w:tblHeader/></w:trPr>"#);
        for c in 0..columns {
            out.push_str(r#"<w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="E7E6E6"/></w:tcPr><w:p><w:pPr><w:jc w:val="center"/></w:pPr>"#);
            run(out, header.get(c).map_or("", String::as_str), r#"<w:b/><w:sz w:val="24"/>"#);
            out.push_str("</w:p></w:tc>");
        }
        out.push_str("</w:tr>");
    }
    for row in rows {
        out.push_str("<w:tr>");
        for c in 0..columns {
            out.push_str("<w:tc><w:p>");
            match row.get(c) {
                Some(Out::Num(v)) if v.is_finite() => {
                    out.push_str(r#"<w:pPr><w:jc w:val="right"/></w:pPr>"#);
                    run(out, &number(*v), r#"<w:sz w:val="24"/>"#);
                }
                Some(Out::Text(t)) if !t.is_empty() => run(out, t, r#"<w:sz w:val="24"/>"#),
                _ => {}
            }
            // Every cell holds a paragraph, empty or not.
            out.push_str("</w:p></w:tc>");
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(bytes: &[u8], name: &str) -> String {
        super::super::xlsx::part_text(bytes, name).unwrap()
    }

    #[test]
    fn the_document_holds_its_title_paragraphs_and_table_with_vietnamese_text() {
        let header = vec!["STT".to_string(), "Tên khối".into(), "Số lượng".into()];
        let rows = vec![
            vec![Out::Num(1.0), Out::Text("CỬA ĐI D1 <900×2100> & kính".into()), Out::Num(12.0)],
            vec![Out::Num(2.0), Out::Text("Cửa sổ".into())],
        ];
        let paragraphs = vec!["Bản vẽ: Mặt bằng tầng 1".to_string(), "Dòng một\nDòng hai".into()];
        let bytes = document("Thống kê cửa", &paragraphs, &header, &rows);
        let doc = part(&bytes, "word/document.xml");
        assert!(doc.contains("Thống kê cửa"), "{doc}");
        assert!(doc.contains("CỬA ĐI D1 &lt;900×2100&gt; &amp; kính"), "{doc}");
        assert!(doc.contains(r#"<w:t xml:space="preserve">Dòng một</w:t><w:br/><w:t xml:space="preserve">Dòng hai</w:t>"#), "{doc}");
        assert!(doc.contains("<w:tblHeader/>"), "{doc}");
        // The short row still has its three cells, each with a paragraph.
        assert_eq!(doc.matches("<w:tc>").count(), 9);
        assert_eq!(doc.matches("<w:tc>").count(), doc.matches("</w:p></w:tc>").count());
        assert!(!doc.contains("landscape"));
        assert!(part(&bytes, "[Content_Types].xml").contains("wordprocessingml.document.main+xml"));
        assert!(part(&bytes, "word/_rels/document.xml.rels").contains("styles.xml"));
        // The same content gives the same bytes.
        assert_eq!(bytes, document("Thống kê cửa", &paragraphs, &header, &rows));
    }

    #[test]
    fn a_wide_table_turns_the_page_and_a_document_without_a_table_has_none() {
        let header: Vec<String> = (1..=8).map(|c| format!("C{c}")).collect();
        let wide = part(&document("", &[], &header, &[]), "word/document.xml");
        assert!(wide.contains(r#"w:orient="landscape""#), "{wide}");
        let text = part(&document("Ghi chú", &["Chỉ có chữ".into()], &[], &[]), "word/document.xml");
        assert!(!text.contains("<w:tbl>"), "{text}");
        assert!(text.contains("Chỉ có chữ"));
    }
}
