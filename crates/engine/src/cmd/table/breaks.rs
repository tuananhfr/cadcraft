//! Table breaking (`table.break`) and data links (DATALINK, DATALINKUPDATE: cells filled from a
//! CSV file, or from an Excel workbook keeping its formatting — Master V2 §C2).

use cadcraft_doc::{BreakDirection, CellStyle, DataLink, EntityKind, Handle, Table, TableBreak, TableCell};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::cells::cell_of;
use super::{MAX_COLS, MAX_ROWS, anchors, edit, set_anchors, usize_param};
use crate::cmd::clipboard::{rich, xlsx};
use crate::cmd::machines::SelectRun;
use crate::cmd::{CommandSpec, bad, bool_or, str_param};
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

/// Largest linked text file read (bytes).
const MAX_LINK_BYTES: u64 = 8 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("table.break", "Table Breaks", run_break)
            .params(
                "{handle, enabled?, direction?: right|left|down, repeatTop?, repeatBottom?, height? (largest part height), heights?: [first parts], \
                 spacing?, resetPositions?: bool} → {parts}",
            )
            .interactive(|_| Ok(Box::new(BreakM::default()))),
        CommandSpec::new("datalink", "Data Link...", run_datalink).menu(&["Insert", "Data Link..."]).params(
            "{handle, path (.xlsx/.xlsm Excel workbook, .csv, .txt/.tsv tab-separated), sheet? (Excel; default: the first visible), \
                 range? (Excel, A1:F20; default: the cells in use), keepFormat? (Excel; default true: fills, fonts, borders, merges, \
                 widths and heights), startRow? (default: below the title), remove?: bool} → {rows, cols, sheet?, range?, notes}",
        ),
        CommandSpec::new("datalinkupdate", "Update Data Links", run_update)
            .params("{handles?} (default: every linked table) → {updated}")
            .interactive(|_| Ok(Box::new(SelectRun::new("datalinkupdate", "DATALINKUPDATE")))),
    ]
}

// ---------------------------------------------------------------- table breaking

fn run_break(s: &mut Session, p: &Value) -> Result<Value> {
    let id = "table.break";
    let num = |k: &str| -> Result<Option<f64>> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_f64().filter(|x| x.is_finite() && *x >= 0.0 && *x <= 1e12).map(Some).ok_or_else(|| bad(id, format!("invalid {k}: {v}"))),
        }
    };
    let height = num("height")?;
    let spacing = num("spacing")?;
    let heights: Option<Vec<f64>> = match p.get("heights") {
        None | Some(Value::Null) => None,
        Some(Value::Array(a)) => Some(
            a.iter()
                .take(cadcraft_doc::MAX_TABLE_PARTS)
                .map(|v| v.as_f64().filter(|x| x.is_finite() && *x >= 0.0 && *x <= 1e12))
                .collect::<Option<Vec<f64>>>()
                .ok_or_else(|| bad(id, "`heights` must be non-negative numbers"))?,
        ),
        Some(v) => return Err(bad(id, format!("invalid heights: {v}"))),
    };
    let direction = match str_param(p, "direction").map(|d| d.trim().to_ascii_lowercase()) {
        None => None,
        Some(d) => Some(match d.as_str() {
            "right" | "r" => BreakDirection::Right,
            "left" | "l" => BreakDirection::Left,
            "down" | "d" => BreakDirection::Down,
            _ => return Err(bad(id, format!("invalid direction {d} (right, left, down)"))),
        }),
    };
    let r = edit(s, p, id, |t| {
        let mut b = t.breaks.clone().unwrap_or_default();
        // Giving a height switches breaking on unless `enabled` says otherwise.
        b.enabled = p.get("enabled").and_then(Value::as_bool).unwrap_or(b.enabled || height.is_some_and(|h| h > 0.0));
        if let Some(d) = direction {
            b.direction = d;
        }
        if let Some(v) = p.get("repeatTop").and_then(Value::as_bool) {
            b.repeat_top = v;
        }
        if let Some(v) = p.get("repeatBottom").and_then(Value::as_bool) {
            b.repeat_bottom = v;
        }
        if let Some(h) = height {
            b.height = h;
        }
        if let Some(h) = heights {
            b.heights = h;
        }
        if let Some(sp) = spacing {
            b.spacing = sp;
        }
        if bool_or(p, "resetPositions", false) {
            b.offsets.clear();
        }
        t.breaks = if b == TableBreak::default() { None } else { Some(b) };
        Ok(())
    })?;
    let h = r.get("handle").and_then(Value::as_str).and_then(Handle::parse_hex);
    let parts = match h.and_then(|h| s.doc().ok()?.entity(h)).map(|e| &e.kind) {
        Some(EntityKind::Table(t)) => t.parts().len(),
        _ => 1,
    };
    Ok(json!({ "handle": r["handle"], "parts": parts }))
}

/// `table.break` at the command line: select a table, then the part height (or Off).
#[derive(Default)]
struct BreakM {
    table: Option<Handle>,
}

impl Interactive for BreakM {
    fn name(&self) -> &'static str {
        "TABLEBREAK"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.table {
            None => Prompt::new("Select a table", Accept::SELECT),
            Some(_) => Prompt::new("Enter maximum part height or", Accept::POINT_OR_NUMBER).kw(&["Off"]),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let table_at = |s: &Session, p| {
            let d = s.doc().ok()?;
            d.space(&s.space())?.iter().find(|e| matches!(&e.kind, EntityKind::Table(t) if cell_of(t, p).is_some())).map(|e| e.handle)
        };
        match (self.table, i) {
            (_, Input::Cancel) => Ok(Step::Cancel),
            (None, Input::Pick(hs)) => {
                let d = s.doc()?;
                self.table = hs.into_iter().find(|h| d.entity(*h).is_some_and(|e| matches!(e.kind, EntityKind::Table(_))));
                if self.table.is_none() {
                    s.echo("The object is not a table.");
                }
                Ok(Step::Continue)
            }
            (None, Input::Point(p)) => {
                self.table = table_at(s, p);
                if self.table.is_none() {
                    s.echo("No table there.");
                }
                Ok(Step::Continue)
            }
            (None, Input::Enter) => Ok(Step::Cancel),
            (None, _) => Ok(Step::Continue),
            (Some(_), Input::Enter) => Ok(Step::Done),
            (Some(h), Input::Text(t) | Input::Keyword(t)) => {
                let params = if t.trim().eq_ignore_ascii_case("off") || t.trim().eq_ignore_ascii_case("o") {
                    json!({ "handle": h.hex(), "enabled": false })
                } else {
                    match super::super::machines::number(&t).filter(|v| v.is_finite() && *v > 0.0) {
                        Some(v) => json!({ "handle": h.hex(), "height": v, "enabled": true }),
                        None => {
                            s.echo("Requires a positive number or Off.");
                            return Ok(Step::Continue);
                        }
                    }
                };
                let r = run_break(s, &params)?;
                s.echo(format!("Table in {} part(s).", r["parts"]));
                Ok(Step::Done)
            }
            (Some(_), _) => Ok(Step::Continue),
        }
    }
}

// ---------------------------------------------------------------- data links

/// Parse CSV text (quotes with doubled quotes inside, CRLF or LF), bounded to the table limits.
pub(crate) fn parse_csv(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let push_field = |row: &mut Vec<String>, field: &mut String| {
        if row.len() < MAX_COLS {
            row.push(std::mem::take(field));
        } else {
            field.clear();
        }
    };
    while let Some(c) = chars.next() {
        if rows.len() >= MAX_ROWS {
            break;
        }
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == sep {
            push_field(&mut row, &mut field);
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            push_field(&mut row, &mut field);
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(c);
        }
    }
    if (!field.is_empty() || !row.is_empty()) && rows.len() < MAX_ROWS {
        push_field(&mut row, &mut field);
        rows.push(row);
    }
    rows
}

/// The separator of a linked file: tab for .txt/.tsv, else `;` when the first line has semicolons
/// but no commas, else `,`.
fn separator(path: &str, text: &str) -> char {
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ext == "txt" || ext == "tsv" {
        return '\t';
    }
    let first = text.lines().next().unwrap_or("");
    if first.contains(';') && !first.contains(',') { ';' } else { ',' }
}

/// The file to read for a data link: a path the user just `chosen` as given, a path stored in the
/// drawing at `host` only through [`crate::doc_path::resolve`].
fn link_file(id: &str, path: &str, host: Option<&str>, chosen: bool) -> Result<std::path::PathBuf> {
    if chosen {
        return Ok(std::path::PathBuf::from(path));
    }
    crate::doc_path::resolve(path, host.map(std::path::Path::new)).map_err(|r| bad(id, format!("{path}: not opened, {r}")))
}

/// The bytes of a linked file through the host (natively the file system; not on the web).
fn read_bytes(id: &str, file: &std::path::Path, max: u64) -> Result<Vec<u8>> {
    let path = file.display();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let meta = std::fs::metadata(file).map_err(|e| bad(id, format!("{path}: {e}")))?;
        if meta.len() > max {
            return Err(bad(id, format!("{path}: larger than {} MB", max >> 20)));
        }
        std::fs::read(file).map_err(|e| bad(id, format!("{path}: {e}")))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (path, max);
        Err(bad(id, "data links can't read files in the browser"))
    }
}

/// A linked text file (UTF-8, its byte order mark dropped).
fn read_link(id: &str, file: &std::path::Path) -> Result<String> {
    let bytes = read_bytes(id, file, MAX_LINK_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// What a link's file gives: rows of text, or an Excel sheet's cells with their formatting.
enum Linked {
    Text(Vec<Vec<String>>),
    Excel(Box<xlsx::Opened>),
}

fn load(id: &str, link: &DataLink, file: &std::path::Path) -> Result<Linked> {
    if xlsx::is_workbook(&link.path) {
        let bytes = read_bytes(id, file, xlsx::MAX_FILE as u64)?;
        let o = xlsx::read(&bytes, link.sheet.as_deref(), link.range.as_deref()).map_err(|m| bad(id, format!("{}: {m}", file.display())))?;
        return Ok(Linked::Excel(Box::new(o)));
    }
    let text = read_link(id, file)?;
    Ok(Linked::Text(parse_csv(&text, separator(&link.path, &text))))
}

/// Put `data` into `t` from row `start`: the table gets exactly the rows and columns needed.
fn fill(t: &mut Table, start: usize, data: &[Vec<String>]) {
    let cols = data.iter().map(Vec::len).max().unwrap_or(1).clamp(1, MAX_COLS);
    let start = start.min(t.cells.len());
    let rows = (start + data.len().max(1)).min(MAX_ROWS);
    let row_h = t.row_heights.last().copied().unwrap_or(t.text_height * 5.0 / 3.0);
    let col_w = t.col_widths.last().copied().unwrap_or(2.5);
    // Keep merges above the data, cut at the new size.
    let a: Vec<_> = anchors(t).into_iter().filter(|(r, ..)| *r < start).collect();
    t.row_heights.resize(rows, row_h);
    t.col_widths.resize(cols, col_w);
    t.cells.resize_with(rows, Vec::new);
    t.row_styles.truncate(rows);
    for row in &mut t.cells {
        row.resize_with(cols, TableCell::default);
    }
    for (i, row) in t.cells.iter_mut().enumerate().skip(start) {
        let src = data.get(i - start);
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = TableCell {
                text: src.and_then(|r| r.get(c)).cloned().unwrap_or_default(),
                style: std::mem::take(&mut cell.style),
                ..TableCell::default()
            };
        }
    }
    set_anchors(t, &a);
    merge_title(t, start, cols);
}

/// A title merged across the table stays across.
fn merge_title(t: &mut Table, start: usize, cols: usize) {
    if t.title
        && start > 0
        && let Some(cell) = t.cells.first_mut().and_then(|r| r.first_mut())
    {
        cell.merged = (cols > 1).then_some((1, cols as u32));
    }
}

/// Put the formatted cells of `src` (made by [`rich::to_table`]) into `t` from row `start`: their
/// texts, cell styles (of table style `style`), merges, row heights, and the columns' widths.
fn fill_rich(t: &mut Table, start: usize, src: &Table, style: &str) {
    let cols = src.col_widths.len().clamp(1, MAX_COLS);
    let start = start.min(t.cells.len());
    let rows = (start + src.cells.len().max(1)).min(MAX_ROWS);
    let row_h = t.row_heights.last().copied().unwrap_or(t.text_height * 5.0 / 3.0);
    let mut a: Vec<_> = anchors(t).into_iter().filter(|(r, ..)| *r < start).collect();
    t.row_heights.resize(rows, row_h);
    for (i, h) in src.row_heights.iter().enumerate() {
        if let Some(x) = t.row_heights.get_mut(start + i) {
            *x = *h;
        }
    }
    t.col_widths = src.col_widths.iter().take(cols).copied().collect();
    t.cells.resize_with(rows, Vec::new);
    t.row_styles.truncate(rows);
    for row in &mut t.cells {
        row.resize_with(cols, TableCell::default);
    }
    for (i, row) in t.cells.iter_mut().enumerate().skip(start) {
        let from = src.cells.get(i - start);
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = from.and_then(|r| r.get(c)).cloned().map(|x| TableCell { merged: None, ..x }).unwrap_or_default();
        }
    }
    a.extend(anchors(src).into_iter().map(|(r, c, rs, cs)| (r + start, c, rs, cs)));
    set_anchors(t, &a);
    t.style = style.to_string();
    merge_title(t, start, cols);
}

/// The table style of a formatted link: the table's own style (title, header, data) with the
/// workbook's cell formats as `XL…` cell styles, named after its content so equal formatting is
/// shared.
fn linked_style(base: &cadcraft_doc::TableStyle, made: &rich::Made) -> cadcraft_doc::TableStyle {
    let mut st = base.clone();
    st.cell_styles.retain(|c| !c.name.starts_with("XL"));
    for cs in made.table_style.cell_styles.iter().filter(|c| c.name.starts_with("XL")) {
        st.set_cell_style(cs.clone());
    }
    st.name = String::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&format!("{st:?}"), &mut h);
    st.name = format!("Excel {:06X}", std::hash::Hasher::finish(&h) & 0xFF_FFFF);
    st
}

/// What re-reading a link did.
#[derive(Default)]
struct Updated {
    rows: usize,
    cols: usize,
    sheet: Option<String>,
    range: Option<String>,
    notes: Vec<String>,
}

/// Re-read the linked file of table `h`; `chosen` says its path was just given by the user. When
/// the file can't be read the table keeps the cells it has.
fn update(s: &mut Session, h: Handle, chosen: bool) -> Result<Updated> {
    let id = "datalinkupdate";
    let link = match s.doc()?.entity(h).map(|e| &e.kind) {
        Some(EntityKind::Table(t)) => t.data_link.clone().ok_or_else(|| bad(id, "the table has no data link"))?,
        _ => return Err(bad(id, "object is not a table")),
    };
    let host = s.state()?.path.clone();
    let file = link_file(id, &link.path, host.as_deref(), chosen)?;
    let mut out = Updated::default();
    let handle = json!({ "handle": h.hex() });
    let loaded = load(id, &link, &file)?;
    if !chosen
        && let Linked::Excel(o) = &loaded
        && let Some(EntityKind::Table(t))=s.doc()?.entity(h).map(|e|&e.kind)
        // Never erase a previously calculated value on an incomplete save.
        && o.missing_results.iter().any(|&(r,c)|t.cells.get(link.start_row.saturating_add(r)).and_then(|row|row.get(c)).is_some_and(|cell|!cell.text.is_empty()))
    {
        return Err(bad(id, "Save calculated formula results in Excel Office before updating."));
    }
    match loaded {
        Linked::Text(data) => {
            edit(s, &handle, id, |t| {
                fill(t, link.start_row, &data);
                Ok(())
            })?;
        }
        Linked::Excel(o) if link.plain => {
            let data: Vec<Vec<String>> = o.table.cells.iter().map(|r| r.iter().map(|c| c.display.clone()).collect()).collect();
            edit(s, &handle, id, |t| {
                fill(t, link.start_row, &data);
                Ok(())
            })?;
            (out.sheet, out.range, out.notes) = (Some(o.sheet), Some(o.range), o.notes);
        }
        Linked::Excel(mut o) => {
            o.table.spreadsheet_defaults();
            let base = {
                let d = s.doc()?;
                match d.entity(h).map(|e| &e.kind) {
                    Some(EntityKind::Table(t)) => cadcraft_render::table_style_of(d, t),
                    _ => return Err(bad(id, "object is not a table")),
                }
            };
            let data = base.cell_style(CellStyle::DATA);
            let height = if data.text_height > 0.0 { data.text_height } else { base.text_height };
            let opts = rich::Options { scale: rich::Scale::TextHeight(height), keep_format: true, ..rich::Options::default() };
            let made = rich::to_table(&o.table, &opts, &base, Vec2::ZERO);
            let style = linked_style(&base, &made);
            {
                let d = s.doc_mut()?;
                for ts in &made.text_styles {
                    if d.text_style(&ts.name).is_none() {
                        d.text_styles.push(ts.clone());
                    }
                }
                if !d.table_styles.iter().any(|x| x.name.eq_ignore_ascii_case(&style.name)) {
                    d.table_styles.push(style.clone());
                }
            }
            edit(s, &handle, id, |t| {
                fill_rich(t, link.start_row, &made.table, &style.name);
                Ok(())
            })?;
            // Rows grow to fit their wrapped text.
            let fitted = {
                let d = s.doc()?;
                match d.entity(h).map(|e| &e.kind) {
                    Some(EntityKind::Table(t)) => {
                        let mut t = t.clone();
                        cadcraft_render::fit_row_heights(d, &mut t).then_some(t)
                    }
                    _ => None,
                }
            };
            if let Some(t) = fitted {
                s.doc_mut()?.modify_entity(h, |e| e.kind = EntityKind::Table(t))?;
            }
            out.notes = o.notes;
            out.notes.extend(made.notes);
            (out.sheet, out.range) = (Some(o.sheet), Some(o.range));
        }
    }
    if let Some(EntityKind::Table(t)) = s.doc()?.entity(h).map(|e| &e.kind) {
        (out.rows, out.cols) = (t.cells.len(), t.col_widths.len());
    }
    Ok(out)
}

fn run_datalink(s: &mut Session, p: &Value) -> Result<Value> {
    let id = "datalink";
    if bool_or(p, "remove", false) {
        edit(s, p, id, |t| {
            t.data_link = None;
            Ok(())
        })?;
        return Ok(json!({ "removed": true }));
    }
    let path = str_param(p, "path")
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .ok_or_else(|| bad(id, "`path` of an Excel, CSV or text file is required"))?
        .to_string();
    let text = |k: &str| str_param(p, k).map(str::trim).filter(|x| !x.is_empty()).map(str::to_owned);
    let (sheet, range) = (text("sheet"), text("range"));
    if let Some(r) = &range
        && xlsx::range_ref(r).is_none()
    {
        return Err(bad(id, format!("\"{r}\" is not a cell range like A1:F20")));
    }
    let plain = !bool_or(p, "keepFormat", true);
    let start = usize_param(p, "startRow");
    let r = edit(s, p, id, |t| {
        let start_row = start.unwrap_or(usize::from(t.title)).min(t.cells.len());
        t.data_link = Some(DataLink { path: path.clone(), start_row, sheet: sheet.clone(), range: range.clone(), plain });
        Ok(())
    })?;
    let h = r.get("handle").and_then(Value::as_str).and_then(Handle::parse_hex).ok_or_else(|| bad(id, "no table"))?;
    let u = update(s, h, true)?;
    for n in &u.notes {
        s.echo(n.clone());
    }
    Ok(json!({ "handle": h.hex(), "rows": u.rows, "cols": u.cols, "sheet": u.sheet, "range": u.range, "notes": u.notes }))
}

fn run_update(s: &mut Session, p: &Value) -> Result<Value> {
    let given: Option<Vec<Handle>> = p
        .get("handles")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().and_then(Handle::parse_hex)).collect())
        .or_else(|| p.get("handle").and_then(Value::as_str).and_then(Handle::parse_hex).map(|h| vec![h]));
    let hs: Vec<Handle> = {
        let d = s.doc()?;
        match given {
            Some(hs) => {
                hs.into_iter().filter(|h| matches!(d.entity(*h).map(|e| &e.kind), Some(EntityKind::Table(t)) if t.data_link.is_some())).collect()
            }
            None => std::iter::once(&d.model)
                .chain(d.layouts.iter().map(|l| &l.entities))
                .flat_map(|st| st.iter())
                .filter(|e| matches!(&e.kind, EntityKind::Table(t) if t.data_link.is_some()))
                .map(|e| e.handle)
                .collect(),
        }
    };
    let mut updated = 0;
    let mut errors = Vec::new();
    let mut notes = Vec::new();
    for h in hs {
        match update(s, h, false) {
            Ok(u) => {
                updated += 1;
                notes.extend(u.notes);
            }
            Err(e) => errors.push(e.to_string()),
        }
    }
    let mut msg = format!("{updated} data link(s) updated.");
    for e in errors.iter().chain(&notes) {
        msg.push('\n');
        msg.push_str(e);
    }
    if !errors.is_empty() {
        msg.push('\n');
        msg.push_str("Tables whose file can't be read keep the cells they have.");
    }
    Ok(json!({ "updated": updated, "errors": errors, "notes": notes, "message": msg }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_formula_uses_saved_results_and_keeps_previous_on_incomplete_save() {
        use crate::cmd::clipboard::xlsx_write::zip_stored;
        let book = |n: usize, v: &str| {
            let xml =
                format!(r#"<worksheet><sheetData><row r="1"><c r="A1"><v>{n}</v></c><c r="B1"><f>A1*2</f>{v}</c></row></sheetData></worksheet>"#);
            zip_stored(&[
                (
                    "xl/workbook.xml",
                    r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Test" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
                ),
                ("xl/worksheets/sheet1.xml", &xml),
            ])
        };
        let p = std::env::temp_dir().join(format!("cc-linked-formula-{}.xlsx", std::process::id()));
        std::fs::write(&p, book(5, "<v>10</v>")).unwrap();
        let mut s = Session::new();
        let h = s.execute("table", &json!({"at":[0,0],"rows":1,"cols":2})).unwrap()["handle"].clone();
        s.execute("datalink", &json!({"handle":h,"path":p,"startRow":0,"range":"A1:B1"})).unwrap();
        let values = |s: &Session| {
            let e = s.doc().unwrap().entity(Handle::parse_hex(h.as_str().unwrap()).unwrap()).unwrap();
            let EntityKind::Table(t) = &e.kind else { return Vec::new() };
            t.cells[0].iter().map(|c| c.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(values(&s), ["5", "10"]);
        assert!(s.execute("tabledit", &json!({"handle":h,"row":0,"col":0,"text":"8"})).is_err());
        // The dialog's local edit changes the drawing's copy; a refresh brings the workbook back.
        // The workbook's formula B1 = A1*2 came with the cells and recalculates in CAD.
        s.execute("tabledit", &json!({"handle":h,"row":0,"col":0,"text":"7","local":true})).unwrap();
        assert_eq!(values(&s), ["7", "14"]);
        std::fs::write(&p, book(8, "<v>16</v>")).unwrap();
        assert_eq!(s.execute("datalinkupdate", &json!({"handle":h})).unwrap()["updated"], 1);
        assert_eq!(values(&s), ["8", "16"]);
        std::fs::write(&p, book(9, "")).unwrap();
        assert_eq!(s.execute("datalinkupdate", &json!({"handle":h})).unwrap()["updated"], 0);
        assert_eq!(values(&s), ["8", "16"]);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn csv_parsing() {
        assert_eq!(parse_csv("a,b\r\n\"c,d\",\"e\"\"f\"\n", ','), vec![vec!["a", "b"], vec!["c,d", "e\"f"]]);
        assert_eq!(parse_csv("x;y", ';'), vec![vec!["x", "y"]]);
        assert_eq!(parse_csv("", ','), Vec::<Vec<String>>::new());
        let wide = ",".repeat(10_000);
        assert_eq!(parse_csv(&wide, ',').first().map(Vec::len), Some(MAX_COLS));
        let tall = "1\n".repeat(10_000);
        assert_eq!(parse_csv(&tall, ',').len(), MAX_ROWS);
        assert_eq!(separator("a.tsv", "x,y"), '\t');
        assert_eq!(separator("a.csv", "x;y"), ';');
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn link_strips_utf8_bom() {
        let path = std::env::temp_dir().join(format!("cadcraft_bom_link_{}.csv", std::process::id()));
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"\"Item, name\",Qty\r\nBolt,4\r\n");
        std::fs::write(&path, bytes).expect("write temp csv");
        let text = read_link("datalink", &path);
        let _ = std::fs::remove_file(&path);
        let text = text.expect("read link");
        let rows = parse_csv(&text, separator("bom.csv", &text));
        assert_eq!(rows, vec![vec!["Item, name", "Qty"], vec!["Bolt", "4"]]);
    }
}
