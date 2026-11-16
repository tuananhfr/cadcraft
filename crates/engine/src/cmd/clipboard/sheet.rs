//! Cells copied from a spreadsheet (Excel, LibreOffice Calc, Google Sheets) pasted as a TABLE.
//!
//! A spreadsheet puts its selection on the clipboard as tab-separated text: cells separated by
//! tabs, rows by line breaks, a cell holding a tab, line break or leading quote written in quotes
//! (`""` for a quote). Excel adds HTML too; when the front end can read it ([`html_layout`]), its
//! merged cells and column widths shape the table.

use cadcraft_doc::{Table, TableCell, TableStyle};
use cadcraft_geom::{Vec2, Vec3};

/// Caps, as the TABLE command's.
pub const MAX_ROWS: usize = 2000;
pub const MAX_COLS: usize = 200;
/// Longer clipboard text isn't read as a spreadsheet.
const MAX_TEXT: usize = 16 << 20;
/// A column made for its text is at most this many characters wide; longer text wraps.
const MAX_COL_CHARS: f64 = 40.0;
const MIN_COL_CHARS: f64 = 3.0;
/// Average character width, as a fraction of the text height (generous, so text fits).
const CHAR_W: f64 = 0.75;
/// An Excel data row is 20 px high (15 pt): the scale for the pixel widths of its columns.
const EXCEL_ROW_PX: f64 = 20.0;

/// The cells of a spreadsheet selection, and how it is laid out when that is known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    /// Rows of cell text, all as long as the widest row.
    pub cells: Vec<Vec<String>>,
    /// Merged ranges: (row, col, rows, cols).
    pub merges: Vec<(usize, usize, usize, usize)>,
    /// Column widths in pixels, from the HTML.
    pub col_px: Vec<f64>,
    /// Rows or columns past the caps were left out.
    pub truncated: bool,
}

/// What the HTML of an Excel copy tells about the layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HtmlLayout {
    pub rows: usize,
    pub cols: usize,
    pub merges: Vec<(usize, usize, usize, usize)>,
    pub col_px: Vec<f64>,
}

/// Whether clipboard `text` (and `html`, when the front end has it) is a spreadsheet selection:
/// HTML table cells, tab-separated cells, or several lines ending in a line break (one column,
/// which spreadsheets end with a line break).
pub fn is_sheet(text: &str, html: Option<&str>) -> bool {
    if text.trim().is_empty() || text.len() > MAX_TEXT {
        return false;
    }
    if html.is_some_and(has_cells) {
        return true;
    }
    text.contains('\t') || (text.ends_with('\n') && text.trim_end().contains('\n'))
}

/// HTML with table cells. On Windows the clipboard's HTML is only the copied fragment: Excel's
/// is its `<col>` and `<tr>` elements, without the `<table>` around them.
fn has_cells(html: &str) -> bool {
    html.len() <= MAX_TEXT && html.to_ascii_lowercase().contains("<td")
}

/// Tab-separated text as rows of cells (quoted cells unquoted, line breaks in a cell as `\n`),
/// padded to the widest row, trailing empty rows dropped.
pub fn parse_tsv(text: &str) -> Sheet {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut start = true;
    let mut truncated = false;
    let end_row = |row: &mut Vec<String>, rows: &mut Vec<Vec<String>>, truncated: &mut bool| {
        if row.len() > MAX_COLS {
            row.truncate(MAX_COLS);
            *truncated = true;
        }
        if rows.len() < MAX_ROWS {
            rows.push(std::mem::take(row));
        } else {
            row.clear();
            *truncated = true;
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if start => {
                // A quoted cell: up to the quote not doubled.
                while let Some(q) = chars.next() {
                    if q == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            field.push('"');
                        } else {
                            break;
                        }
                    } else if q == '\r' {
                        if chars.peek() != Some(&'\n') {
                            field.push('\n');
                        }
                    } else {
                        field.push(q);
                    }
                }
                start = false;
            }
            '\t' => {
                row.push(std::mem::take(&mut field));
                start = true;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                end_row(&mut row, &mut rows, &mut truncated);
                start = true;
            }
            _ => {
                field.push(c);
                start = false;
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        end_row(&mut row, &mut rows, &mut truncated);
    }
    while rows.last().is_some_and(|r| r.iter().all(|c| c.trim().is_empty())) {
        rows.pop();
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    for r in &mut rows {
        r.resize(cols, String::new());
    }
    Sheet { cells: rows, truncated, ..Sheet::default() }
}

/// The value of attribute `name` (lower case) in tag text `tag` (`<td colspan=2 …`), quoted or not.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower.get(from..).and_then(|t| t.find(name)) {
        let at = from + i;
        from = at + name.len();
        if !lower.get(..at).and_then(|t| t.chars().next_back()).is_some_and(char::is_whitespace) {
            continue;
        }
        let Some(rest) = lower.get(from..).map(str::trim_start).and_then(|t| t.strip_prefix('=')) else { continue };
        // ASCII lower-casing keeps byte offsets, so `tag` is cut where `lower` is.
        let value = tag.get(lower.len() - rest.len()..)?.trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => {
                let inner = value.get(1..)?;
                inner.get(..inner.find(q).unwrap_or(inner.len()))?
            }
            _ => value.get(..value.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(value.len()))?,
        });
    }
    None
}

fn number(v: Option<&str>) -> Option<f64> {
    let v = v?.trim().trim_end_matches("px");
    v.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0)
}

/// The grid of the first table in clipboard HTML: its size, merged cells (`colspan`, `rowspan`)
/// and the pixel widths of its `<col>`s. `None` when it has no table cells.
pub fn html_layout(html: &str) -> Option<HtmlLayout> {
    if !has_cells(html) {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    // The first table, or the whole fragment when it has no `<table>` element.
    let start = lower.find("<table").unwrap_or(0);
    let end = lower.get(start..).and_then(|t| t.find("</table")).map_or(lower.len(), |e| start + e);
    let body = html.get(start..end)?;
    let body_lower = lower.get(start..end)?;
    let mut out = HtmlLayout::default();
    // Covered[r] lists the columns of row r taken by a rowspan from above.
    let mut covered: Vec<Vec<bool>> = Vec::new();
    let mut row: Option<usize> = None;
    let mut col = 0usize;
    let mut i = 0usize;
    while let Some(lt) = body_lower.get(i..).and_then(|t| t.find('<')) {
        let at = i + lt;
        let close = body_lower.get(at..).and_then(|t| t.find('>')).map_or(body_lower.len(), |g| at + g);
        let (Some(tag), Some(tag_lower)) = (body.get(at..close), body_lower.get(at + 1..close)) else { break };
        i = (close + 1).min(body_lower.len());
        let name: String = tag_lower.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        match name.as_str() {
            "col" => {
                let span = number(attr(tag, "span")).map_or(1, |n| n as usize).clamp(1, MAX_COLS);
                let w = number(attr(tag, "width")).unwrap_or(64.0);
                for _ in 0..span {
                    if out.col_px.len() < MAX_COLS {
                        out.col_px.push(w);
                    }
                }
            }
            "tr" => {
                let r = row.map_or(0, |r| r + 1);
                if r >= MAX_ROWS {
                    break;
                }
                row = Some(r);
                col = 0;
            }
            "td" | "th" => {
                let r = *row.get_or_insert(0);
                let taken = |covered: &Vec<Vec<bool>>, c: usize| covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(false);
                while taken(&covered, col) {
                    col += 1;
                }
                let cs = number(attr(tag, "colspan")).map_or(1, |n| n as usize).clamp(1, MAX_COLS);
                let rs = number(attr(tag, "rowspan")).map_or(1, |n| n as usize).clamp(1, MAX_ROWS);
                if cs > 1 || rs > 1 {
                    out.merges.push((r, col, rs, cs));
                }
                for rr in r..(r + rs).min(MAX_ROWS) {
                    if covered.len() <= rr {
                        covered.resize(rr + 1, Vec::new());
                    }
                    let to = (col + cs).min(MAX_COLS);
                    if let Some(v) = covered.get_mut(rr) {
                        if v.len() < to {
                            v.resize(to, false);
                        }
                        v.iter_mut().take(to).skip(col).for_each(|x| *x = true);
                    }
                }
                col += cs;
                out.cols = out.cols.max(col.min(MAX_COLS));
                out.rows = out.rows.max(r + 1);
            }
            _ => {}
        }
    }
    out.rows = out.rows.max(covered.len().min(MAX_ROWS));
    (out.rows > 0 && out.cols > 0).then_some(out)
}

/// `text` written as cell (MTEXT) content: line breaks as `\P`, backslashes and braces escaped.
fn cell_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.trim_end_matches(['\n', '\r']).chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\P"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// The width of one line of `text` in characters: combining marks take none, wide (CJK) ones two.
fn line_chars(line: &str) -> f64 {
    line.chars()
        .map(|c| match c as u32 {
            0x0300..=0x036F | 0x200B..=0x200F => 0.0,
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF00..=0xFF60 => 2.0,
            _ => 1.0,
        })
        .sum()
}

/// Lines `text` takes in a column `width_chars` wide.
fn wrapped_lines(text: &str, width_chars: f64) -> usize {
    text.lines().map(|l| ((line_chars(l) / width_chars.max(1.0)).ceil() as usize).max(1)).sum::<usize>().max(1)
}

/// `layout` applies when it describes a grid of the sheet's size.
pub fn with_layout(mut sheet: Sheet, layout: Option<HtmlLayout>) -> Sheet {
    let rows = sheet.cells.len();
    let cols = sheet.cells.first().map_or(0, Vec::len);
    if let Some(l) = layout
        && l.rows >= rows
        && l.cols == cols
    {
        sheet.merges = l.merges.into_iter().filter(|&(r, c, rs, cs)| r < rows && c < cols && rs >= 1 && cs >= 1).collect();
        sheet.merges.iter_mut().for_each(|m| {
            m.2 = m.2.min(rows - m.0);
            m.3 = m.3.min(cols - m.1);
        });
        if l.col_px.len() >= cols {
            sheet.col_px = l.col_px.iter().take(cols).copied().collect();
        }
    }
    sheet
}

/// The table `sheet` becomes in table style `st`, its top left corner at `at`: no title or
/// header rows (the cells are all data), columns as wide as their text (or as Excel's, when
/// known and wider) and rows as high as their wrapped lines.
pub fn table(st: &TableStyle, sheet: &Sheet, at: Vec2) -> Table {
    let data = st.cell_style(cadcraft_doc::CellStyle::DATA);
    let th = if data.text_height > 0.0 { data.text_height } else { st.text_height };
    let (mh, mv) = (data.margin_h.max(0.0), data.margin_v.max(0.0));
    let rows = sheet.cells.len().min(MAX_ROWS);
    let cols = sheet.cells.first().map_or(0, Vec::len).clamp(1, MAX_COLS);
    let text = |r: usize, c: usize| sheet.cells.get(r).and_then(|v| v.get(c)).map_or("", String::as_str);
    // Per cell: (rows, cols) spanned by the cell anchoring a merge; `None` for a cell a merge covers.
    let mut span: Vec<Vec<Option<(usize, usize)>>> = vec![vec![Some((1, 1)); cols]; rows];
    for &(r, c, rs, cs) in &sheet.merges {
        if span.get(r).and_then(|v| v.get(c)).copied().flatten().is_none() {
            continue;
        }
        for (rr, row) in span.iter_mut().enumerate().skip(r).take(rs) {
            for (cc, x) in row.iter_mut().enumerate().skip(c).take(cs) {
                *x = (rr == r && cc == c).then_some((rs, cs));
            }
        }
    }
    let span_at = |r: usize, c: usize| span.get(r).and_then(|v| v.get(c)).copied().flatten();
    let char_w = th * CHAR_W;
    // Columns: the widest single-column cell's longest line, between the limits.
    let mut col_widths: Vec<f64> = (0..cols)
        .map(|c| {
            let chars = (0..rows)
                .filter(|&r| span_at(r, c).is_some_and(|s| s.1 == 1))
                .flat_map(|r| text(r, c).lines().map(line_chars))
                .fold(0.0f64, f64::max)
                .clamp(MIN_COL_CHARS, MAX_COL_CHARS);
            chars * char_w + 2.0 * mh
        })
        .collect();
    if sheet.col_px.len() == cols {
        let row_h = th * 5.0 / 3.0 + 2.0 * mv;
        for (w, px) in col_widths.iter_mut().zip(&sheet.col_px) {
            let excel = px / EXCEL_ROW_PX * row_h;
            if excel.is_finite() {
                *w = w.max(excel);
            }
        }
    }
    let line_h = th * 5.0 / 3.0;
    let row_heights: Vec<f64> = (0..rows)
        .map(|r| {
            (0..cols)
                .filter_map(|c| match span_at(r, c) {
                    Some((1, cs)) => {
                        let width: f64 = col_widths.iter().skip(c).take(cs).sum::<f64>() - 2.0 * mh;
                        Some(wrapped_lines(text(r, c), width / char_w) as f64 * line_h + 2.0 * mv)
                    }
                    _ => None,
                })
                .fold(line_h + 2.0 * mv, f64::max)
        })
        .collect();
    let cells = (0..rows)
        .map(|r| {
            (0..cols)
                .map(|c| match span_at(r, c) {
                    Some((rs, cs)) => TableCell {
                        text: cell_text(text(r, c)),
                        merged: (rs > 1 || cs > 1).then_some((rs as u32, cs as u32)),
                        ..TableCell::default()
                    },
                    None => TableCell::default(),
                })
                .collect()
        })
        .collect();
    Table {
        insert: Vec3::new(at.x, at.y, 0.0),
        col_widths,
        row_heights,
        cells,
        style: st.name.clone(),
        text_height: st.text_height,
        title: false,
        header: false,
        row_styles: vec![cadcraft_doc::CellStyle::DATA.to_string(); rows],
        breaks: None,
        data_link: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excel_text_with_quoted_cells() {
        let s = parse_tsv("STT\tTên\tGhi chú\r\n1\t\"Dòng 1\nDòng 2\"\t\"Nói \"\"to\"\"\"\r\n2\tCột\t\r\n");
        assert_eq!(
            s.cells,
            vec![
                vec!["STT".to_string(), "Tên".into(), "Ghi chú".into()],
                vec!["1".into(), "Dòng 1\nDòng 2".into(), "Nói \"to\"".into()],
                vec!["2".into(), "Cột".into(), "".into()],
            ]
        );
        assert!(!s.truncated);
    }

    #[test]
    fn what_counts_as_a_sheet() {
        assert!(is_sheet("a\tb", None));
        assert!(is_sheet("a\r\nb\r\n", None));
        assert!(!is_sheet("just text", None));
        assert!(!is_sheet("a\r\n", None));
        assert!(is_sheet("a\r\n", Some("<html xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><table><tr><td>a</td></tr></table>")));
    }

    #[test]
    fn excel_html_merges_and_widths() {
        let html = "<html xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><body><table border=0>\
            <col width=64 span=2 style='width:48pt'><col width=128>\
            <tr height=20><td colspan=3 height=20 class=xl65>Bảng</td></tr>\
            <tr><td rowspan=2>A</td><td>B</td><td>C</td></tr>\
            <tr><td>D</td><td>E</td></tr></table></body></html>";
        let l = html_layout(html).expect("layout");
        assert_eq!((l.rows, l.cols), (3, 3));
        assert_eq!(l.merges, vec![(0, 0, 1, 3), (1, 0, 2, 1)]);
        assert_eq!(l.col_px, vec![64.0, 64.0, 128.0]);
        let sheet = with_layout(parse_tsv("Bảng\t\t\r\nA\tB\tC\r\n\tD\tE\r\n"), Some(l));
        let t = table(&TableStyle::metric(), &sheet, Vec2::new(10.0, 20.0));
        assert_eq!(t.cells[0][0].merged, Some((1, 3)));
        assert_eq!(t.cells[1][0].merged, Some((2, 1)));
        assert_eq!(t.cells[2][1].text, "D");
        assert!(t.col_widths[2] > t.col_widths[0]);
        assert_eq!(t.insert, Vec3::new(10.0, 20.0, 0.0));
    }

    #[test]
    fn long_text_wraps_and_escapes() {
        let long = "x".repeat(100);
        let sheet = parse_tsv(&format!("{long}\ta\\b{{c}}\r\n"));
        let t = table(&TableStyle::metric(), &sheet, Vec2::ZERO);
        let st = TableStyle::metric();
        let max_w = MAX_COL_CHARS * st.text_height * CHAR_W + 2.0 * st.margin + 1e-9;
        assert!(t.col_widths[0] <= max_w);
        assert!(t.row_heights[0] > st.text_height * 5.0 / 3.0 * 2.0);
        assert_eq!(t.cells[0][1].text, "a\\\\b\\{c\\}");
    }

    #[test]
    fn caps_hold() {
        let text = "a\t".repeat(MAX_COLS + 5) + "\n";
        let s = parse_tsv(&text.repeat(3));
        assert_eq!(s.cells[0].len(), MAX_COLS);
        assert!(s.truncated);
    }
}
