//! PRS.dll ("Prokon support", Etabs → Prokon): two tools that each end in a table copied for
//! Prokon. Nothing is drawn or changed in the drawing.
//!
//! - Quét tiết diện: closed outlines and circles on layers Plus, Minus and Rebar become a Prokon
//!   General Column section table (Code, X/Radius or bar diameter, Y), relative to the first Plus
//!   object.
//! - Lấy nội lực từ Etabs: an ETABS results export (XML, as ETABS 2016 writes it) gives the column
//!   and pier forces per element, story and combination, top and bottom, signs as Prokon takes
//!   them (P, MXtop, MYtop, MXbot, MYbot), in the Rec/Cir Column or the General Column layout,
//!   filtered by section, element, story and combination.
//!
//! The fields are read by their place in each table, as PRS.dll reads them (ETABS 9 or 2016, by
//! the version in Program Control). An Access .mdb (ETABS 9.7.4) is not read: export XML.
//!
//! Fixed from PRS.dll: layer names match whatever their case; an outline on Rebar is left out with
//! a message (PRS.dll wrote its start over the previous row); each scan or force table starts
//! afresh, without spare rows; an `.XML` file name in capitals is read as XML; tables of piers
//! that are not in the export are not needed; an element without a section gets an empty one
//! instead of stopping.

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::number_text;
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const MAX_OBJECTS: usize = 100_000;
const MAX_ROWS: usize = 5_000_000;
const MAX_XML: usize = 512 * 1024 * 1024;
pub const ALL: &str = "---";
pub const READY: &str = "Dữ liệu sẵn sàng, chọn Rec/Cir Column hoặc General Column để xuất dữ liệu dạng tương ứng";

/// One row of the section table (Form3): code, X, Y as shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SecRow {
    pub code: String,
    pub x: String,
    pub y: String,
}

/// A table of the ETABS export: its fields in order and its rows (texts, one per field).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub fields: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    fn cell(&self, row: usize, field: usize) -> &str {
        self.rows.get(row).and_then(|r| r.get(field)).map_or("", String::as_str)
    }
}

/// An ETABS export as read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Etabs {
    pub file: String,
    pub version: String,
    pub units: String,
    pub tables: Vec<Table>,
}

/// One force row (Form2).
#[derive(Clone, Debug, PartialEq)]
pub struct ForceRow {
    /// `element-story-combination`.
    pub key: String,
    /// The section (a pier's `bXh`).
    pub section: String,
    /// P, MXtop, MYtop, MXbot, MYbot with Prokon's signs.
    pub values: [f64; 5],
    pub element: String,
    pub story: String,
    pub combo: String,
}

/// The force table and its filters (section, element, story, combination; `---` is all).
#[derive(Clone, Debug, PartialEq)]
pub struct Forces {
    pub general: bool,
    pub rows: Vec<ForceRow>,
    pub filters: [String; 4],
}

impl Forces {
    /// The filters' choices, in the rows' order.
    pub fn choices(&self) -> [Vec<String>; 4] {
        let mut out: [Vec<String>; 4] = Default::default();
        for r in &self.rows {
            for (i, v) in [&r.section, &r.element, &r.story, &r.combo].into_iter().enumerate() {
                if !v.is_empty() && !out[i].contains(v) {
                    out[i].push(v.clone());
                }
            }
        }
        out
    }
    /// The rows "Lọc" leaves: a filter that is not `---` hides a row whose value differs (a
    /// Rec/Cir row without section is never hidden, as in PRS.dll).
    pub fn visible(&self) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i];
                let col1 = if self.general { &r.key } else { &r.section };
                let vals = [&r.section, &r.element, &r.story, &r.combo];
                !self.filters.iter().zip(vals).any(|(f, v)| f != ALL && f != v && !col1.is_empty())
            })
            .collect()
    }
    /// The first two columns of shown row `n` (from 0): (Trường hợp, Mô tả), and its row header.
    pub fn columns(&self, row: usize, n: usize) -> (String, String, String) {
        let r = &self.rows[row];
        if self.general { ((n + 1).to_string(), r.key.clone(), r.section.clone()) } else { (r.key.clone(), r.section.clone(), (n + 1).to_string()) }
    }
    /// "Sao chép": the shown rows, tab-separated, one line each (no header).
    pub fn text(&self) -> String {
        self.visible()
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                let (a, b, _) = self.columns(i, n);
                let v: Vec<String> = self.rows[i].values.iter().map(|v| number_text(*v)).collect();
                format!("{a}\t{b}\t{}", v.join("\t"))
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }
}

/// What PRS keeps in a session (its three windows' tables).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub section: Vec<SecRow>,
    pub etabs: Option<Etabs>,
    pub forces: Option<Forces>,
}

/// "Sao chép" of the section table: `Code \t X \t Y` per row.
pub fn section_text(rows: &[SecRow]) -> String {
    rows.iter().map(|r| format!("{}\t{}\t{}", r.code, r.x, r.y)).collect::<Vec<_>>().join("\r\n")
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("prs", "PRS: Prokon support (sections, ETABS forces)", run)
            .params(
                "{scan: [handle, ...]} → {rows, text} | {load: path} or {xml: text} → {version, units, tables} | {forces: \"rec\"|\"general\"} → {rows} | {filter: [section, element, story, combination]} → {text}",
            )
            .interactive(|_| Ok(Box::new(PrsM::default()))),
    ]
}

// ---------------- Quét tiết diện ----------------

enum Shape {
    Outline { layer: String, pts: Vec<Vec2> },
    Circle { layer: String, c: Vec2, r: i64 },
}

fn is(layer: &str, name: &str) -> bool {
    layer.eq_ignore_ascii_case(name)
}

fn shapes(s: &Session, handles: &[Handle]) -> Result<Vec<Shape>> {
    let d = s.doc()?;
    let mut out = Vec::new();
    for &h in handles {
        let Some(e) = d.entity(h) else { continue };
        let layer = e.common.layer.clone();
        if !["Plus", "Minus", "Rebar"].iter().any(|l| is(&layer, l)) {
            continue;
        }
        match &e.kind {
            EntityKind::LwPolyline(p) if !p.vertices.is_empty() => out.push(Shape::Outline { layer, pts: p.vertices.iter().map(|v| v.p).collect() }),
            EntityKind::Polyline3d(p) if !p.points.is_empty() => out.push(Shape::Outline { layer, pts: p.points.iter().map(|v| v.xy()).collect() }),
            EntityKind::Circle(c) => out.push(Shape::Circle { layer, c: c.center.xy(), r: c.radius.round_ties_even() as i64 }),
            _ => {}
        }
    }
    Ok(out)
}

fn row(code: &str, x: Option<f64>, y: Option<f64>) -> SecRow {
    SecRow { code: code.into(), x: x.map(number_text).unwrap_or_default(), y: y.map(number_text).unwrap_or_default() }
}

/// The section table (PRS.dll's four passes: the first Plus circle, the first Plus outline, the
/// other outlines, the other circles), and the messages for what is left out.
fn section(shapes: &[Shape]) -> (Vec<SecRow>, Vec<&'static str>) {
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    let mut origin = Vec2::ZERO;
    let outline = |rows: &mut Vec<SecRow>, notes: &mut Vec<&'static str>, layer: &str, pts: &[Vec2], o: Vec2| {
        let sign = if is(layer, "Plus") {
            "+"
        } else if is(layer, "Minus") {
            "-"
        } else {
            if !notes.contains(&REBAR_OUTLINE) {
                notes.push(REBAR_OUTLINE);
            }
            return;
        };
        rows.push(row(sign, Some(pts[0].x - o.x), Some(pts[0].y - o.y)));
        rows.push(row("A", None, None));
        for w in pts.windows(2) {
            rows.push(row("", Some(w[1].x - w[0].x), Some(w[1].y - w[0].y)));
        }
    };
    let circle = |rows: &mut Vec<SecRow>, layer: &str, c: Vec2, r: i64, o: Vec2| {
        let (sign, code, x) = if is(layer, "Plus") {
            ("+", "C", r)
        } else if is(layer, "Minus") {
            ("-", "C", r)
        } else {
            ("+", "B", 2 * r)
        };
        rows.push(row(sign, Some(c.x - o.x), Some(c.y - o.y)));
        rows.push(row(code, Some(x as f64), None));
    };
    let plus = shapes
        .iter()
        .filter(|sh| match sh {
            Shape::Outline { layer, .. } | Shape::Circle { layer, .. } => is(layer, "Plus"),
        })
        .count();
    let first_circle = shapes.iter().position(|sh| matches!(sh, Shape::Circle { layer, .. } if is(layer, "Plus")));
    let first_outline = shapes.iter().position(|sh| matches!(sh, Shape::Outline { layer, .. } if is(layer, "Plus")));
    if plus > usize::from(first_circle.is_some()) + usize::from(first_outline.is_some()) {
        notes.push(MORE_PLUS);
    }
    if let Some(Shape::Circle { layer, c, r }) = first_circle.map(|i| &shapes[i]) {
        origin = *c;
        circle(&mut rows, layer, *c, *r, origin);
    }
    if let Some(Shape::Outline { layer, pts }) = first_outline.map(|i| &shapes[i]) {
        origin = pts[0];
        outline(&mut rows, &mut notes, layer, pts, origin);
    }
    for sh in shapes {
        if let Shape::Outline { layer, pts } = sh
            && !is(layer, "Plus")
        {
            outline(&mut rows, &mut notes, layer, pts, origin);
        }
    }
    for sh in shapes {
        if let Shape::Circle { layer, c, r } = sh
            && !is(layer, "Plus")
        {
            circle(&mut rows, layer, *c, *r, origin);
        }
    }
    (rows, notes)
}

const REBAR_OUTLINE: &str = "PRS: an outline on layer Rebar is left out (bars are circles)";
const MORE_PLUS: &str = "PRS: only the first Plus circle and the first Plus outline are used; the other Plus objects are left out";

fn scan(s: &mut Session, handles: &[Handle]) -> Result<usize> {
    if handles.len() > MAX_OBJECTS {
        return Err(bad("prs", "too many objects selected"));
    }
    let shapes = shapes(s, handles)?;
    if shapes.is_empty() {
        return Ok(0);
    }
    let (rows, notes) = section(&shapes);
    for n in notes {
        s.echo(n);
    }
    let n = rows.len();
    s.netlpc.prs.section = rows;
    Ok(n)
}

// ---------------- the ETABS export ----------------

/// A name as .NET's DataSet writes it in XML: `_x0020_` is a space.
fn decode_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let code = tail.get(2..6).filter(|h| h.len() == 4 && h.chars().all(|c| c.is_ascii_hexdigit()));
        match code.and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
            Some(c) if tail.as_bytes().get(6) == Some(&b'_') => {
                out.push(c);
                rest = &tail[7..];
            }
            _ => {
                out.push_str("_x");
                rest = &tail[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn local(name: &[u8]) -> String {
    let s = String::from_utf8_lossy(name);
    s.rsplit(':').next().unwrap_or_default().to_string()
}

fn name_attr(e: &quick_xml::events::BytesStart) -> Option<String> {
    e.attributes().flatten().find(|a| local(a.key.as_ref()) == "name").and_then(|a| a.normalized_value(quick_xml::XmlVersion::Explicit1_0).ok().map(|v| v.into_owned()))
}

/// The tables of a DataSet XML (ETABS 2016's export): rows are the root's children, named after
/// their table, with a child per field. Field order is the inline schema's, else the order the
/// fields first appear in.
pub fn read_xml(text: &str) -> Result<Vec<Table>> {
    use quick_xml::events::Event;
    let fail = |e: &dyn std::fmt::Display| EngineError::Other(format!("PRS: the file is not XML ({e})"));
    let mut reader = quick_xml::Reader::from_str(text);
    let mut tables: Vec<Table> = Vec::new();
    let find = |tables: &mut Vec<Table>, name: &str| -> usize {
        match tables.iter().position(|t| t.name == name) {
            Some(i) => i,
            None => {
                tables.push(Table { name: name.to_string(), ..Default::default() });
                tables.len() - 1
            }
        }
    };
    let mut depth = 0usize;
    // The schema: its open tags (tag, name attribute).
    let mut schema: Option<Vec<(String, Option<String>)>> = None;
    let mut row: Option<(usize, Vec<(String, String)>)> = None;
    let mut field: Option<(String, String)> = None;
    let mut count = 0usize;
    let schema_field = |tables: &mut Vec<Table>, stack: &[(String, Option<String>)], name: Option<String>| {
        let owners: Vec<&String> = stack.iter().filter(|(t, _)| t == "element").filter_map(|(_, n)| n.as_ref()).collect();
        if let (Some(name), 2) = (name, owners.len()) {
            let table = decode_name(owners[1]);
            let i = find(tables, &table);
            let f = decode_name(&name);
            if !tables[i].fields.contains(&f) {
                tables[i].fields.push(f);
            }
        }
    };
    loop {
        let ev = reader.read_event().map_err(|e| fail(&e))?;
        match ev {
            Event::Start(e) => {
                let tag = local(e.name().as_ref());
                if let Some(stack) = &mut schema {
                    if tag == "element" {
                        let name = name_attr(&e);
                        schema_field(&mut tables, stack, name.clone());
                        stack.push((tag, name));
                    } else {
                        stack.push((tag, None));
                    }
                    continue;
                }
                depth += 1;
                match depth {
                    2 if tag == "schema" => {
                        schema = Some(Vec::new());
                        depth -= 1;
                    }
                    2 => row = Some((find(&mut tables, &decode_name(&tag)), Vec::new())),
                    3 => field = Some((decode_name(&tag), String::new())),
                    _ => {}
                }
            }
            Event::Empty(e) => {
                let tag = local(e.name().as_ref());
                if let Some(stack) = &schema {
                    if tag == "element" {
                        schema_field(&mut tables, stack, name_attr(&e));
                    }
                    continue;
                }
                if depth == 2
                    && let Some((_, cells)) = &mut row
                {
                    cells.push((decode_name(&tag), String::new()));
                }
            }
            Event::End(e) => {
                if let Some(stack) = &mut schema {
                    if stack.pop().is_none() && local(e.name().as_ref()) == "schema" {
                        schema = None;
                    }
                    continue;
                }
                match depth {
                    3 => {
                        if let (Some(f), Some((_, cells))) = (field.take(), &mut row) {
                            cells.push(f);
                        }
                    }
                    2 => {
                        if let Some((i, cells)) = row.take() {
                            count += 1;
                            if count > MAX_ROWS {
                                return Err(EngineError::Other("PRS: the file has too many rows".into()));
                            }
                            let t = &mut tables[i];
                            for (f, _) in &cells {
                                if !t.fields.contains(f) {
                                    t.fields.push(f.clone());
                                }
                            }
                            let mut r = vec![String::new(); t.fields.len()];
                            for (f, v) in cells {
                                if let Some(k) = t.fields.iter().position(|x| *x == f) {
                                    r[k] = v;
                                }
                            }
                            t.rows.push(r);
                        }
                    }
                    _ => {}
                }
                depth = depth.saturating_sub(1);
            }
            Event::Text(t) => {
                if let Some((_, v)) = &mut field {
                    v.push_str(&t.xml10_content().map_err(|e| fail(&e))?);
                }
            }
            Event::CData(c) => {
                if let Some((_, v)) = &mut field {
                    v.push_str(&c.decode().map_err(|e| fail(&e))?);
                }
            }
            Event::GeneralRef(r) => {
                let ch = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match r.decode().map_err(|e| fail(&e))?.as_ref() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    },
                };
                if let (Some(c), Some((_, v))) = (ch, &mut field) {
                    v.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // Rows read before a field the schema did not list are padded to every field.
    for t in &mut tables {
        let n = t.fields.len();
        for r in &mut t.rows {
            r.resize(n, String::new());
        }
    }
    Ok(tables)
}

/// The tables PRS.dll reads, under ETABS 2016's names then ETABS 9's.
const FORCES: &[&str] = &["Column Forces"];
const ASSIGN: &[&str] = &["Frame Assignments - Summary", "Frame Section Assignments"];
const SECTIONS: &[&str] = &["Frame Sections", "Frame Section Properties"];
const PIER_FORCES: &[&str] = &["Pier Forces"];
const PIER_SECTIONS: &[&str] = &["Pier Section Properties"];

fn table<'a>(e: &'a Etabs, names: &[&str]) -> Option<&'a Table> {
    names.iter().find_map(|n| e.tables.iter().find(|t| t.name == *n))
}

/// The six tables, as Form1's tabs show them (`None`: not in the export).
pub fn tabs(e: &Etabs) -> [(&'static str, Option<&Table>); 6] {
    [
        ("Column Forces", table(e, FORCES)),
        ("Frame Section Assignments", table(e, ASSIGN)),
        ("Frame Section Properties", table(e, SECTIONS)),
        ("Control Parameters", table(e, &["Program Control", "Control Parameters"])),
        ("Pier Forces", table(e, PIER_FORCES)),
        ("Pier Section Properties", table(e, PIER_SECTIONS)),
    ]
}

/// Read an export: its tables, the ETABS version and units (Program Control).
pub fn load_xml(text: &str, file: &str) -> Result<Etabs> {
    let tables = read_xml(text)?;
    let mut e = Etabs { file: file.to_string(), tables, ..Default::default() };
    let (version, units) = if let Some(t) = table(&e, &["Program Control"]) {
        (t.cell(0, 1).to_string(), t.cell(0, 4).to_string())
    } else if let Some(t) = table(&e, &["Control Parameters"]) {
        (t.cell(0, 1).to_string(), t.cell(0, 2).to_string())
    } else {
        return Err(EngineError::Other("PRS: the file has no table Program Control; export it from ETABS with the tables in Hướng dẫn".into()));
    };
    (e.version, e.units) = (version, units);
    Ok(e)
}

#[cfg(not(target_arch = "wasm32"))]
fn read_file(path: &str) -> Result<String> {
    if crate::remote::remote_input() {
        return Err(bad("prs", "a remote request cannot read files"));
    }
    let p = std::path::Path::new(path.trim().trim_matches('"'));
    let ext = p.extension().and_then(|x| x.to_str()).unwrap_or_default().to_ascii_lowercase();
    if ext == "mdb" || ext == "accdb" {
        return Err(EngineError::Other("PRS: UbotCAD reads ETABS results exported as XML; export them from ETABS as XML (see Hướng dẫn)".into()));
    }
    let meta = std::fs::metadata(p).map_err(|_| EngineError::Other(format!("PRS: cannot find {path}")))?;
    if meta.len() > MAX_XML as u64 {
        return Err(EngineError::Other("PRS: the file is too big".into()));
    }
    let bytes = std::fs::read(p).map_err(|e| EngineError::Other(format!("PRS: {path}: {e}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(target_arch = "wasm32")]
fn read_file(_path: &str) -> Result<String> {
    Err(bad("prs", "pass the file's text as `xml`"))
}

/// .NET's `Math.Round(x, 2)`: half to even.
fn r2(x: f64) -> f64 {
    if x.abs() < 1e16 { (x * 100.0).round_ties_even() / 100.0 } else { x }
}

/// Rows of one element, story and combination in a row of the sorted table: (element, story,
/// combination, key, stations (P, M2, M3)).
struct Group {
    element: String,
    story: String,
    combo: String,
    key: String,
    stations: Vec<[f64; 3]>,
}

fn num(t: &Table, row: usize, field: usize) -> Result<f64> {
    let v = t.cell(row, field);
    v.trim().parse::<f64>().ok().filter(|x| x.is_finite()).ok_or_else(|| {
        let table = &t.name;
        EngineError::Other(format!("PRS: \"{v}\" in {table} is not a number"))
    })
}

/// PRS.dll's grouping: the table sorted by element (stable, ignoring case), each run of rows with
/// the same element, story and combination one group.
fn groups(t: &Table, story: usize, element: usize, load: usize, p: usize, m2: usize, m3: usize) -> Result<Vec<Group>> {
    let mut order: Vec<usize> = (0..t.rows.len()).collect();
    order.sort_by_cached_key(|&i| t.cell(i, element).to_lowercase());
    let mut out: Vec<Group> = Vec::new();
    let mut prev: Option<String> = None;
    for i in order {
        let (name, st, ld) = (t.cell(i, element), t.cell(i, story), t.cell(i, load));
        let key = format!("{name}-{st}-{ld}");
        let same = prev.as_deref() == Some(key.as_str());
        prev = Some(key.clone());
        if name.is_empty() {
            continue;
        }
        let station = [num(t, i, p)?, num(t, i, m2)?, num(t, i, m3)?];
        match out.last_mut() {
            Some(g) if same => g.stations.push(station),
            _ => out.push(Group { element: name.into(), story: st.into(), combo: ld.into(), key, stations: vec![station] }),
        }
    }
    Ok(out)
}

fn loaded(t: Option<&Table>) -> Option<&Table> {
    t.filter(|t| !t.cell(0, 0).is_empty())
}

/// "Rec/Cir Column" or "General Column": the force rows, columns then piers.
pub fn forces(e: &Etabs, general: bool) -> Result<Forces> {
    let mut rows = Vec::new();
    let mut push = |g: &Group, section: String, v: [f64; 5]| {
        let values = [0.0 - v[0], 0.0 - v[1], 0.0 - v[2], v[3], v[4]];
        rows.push(ForceRow { key: g.key.clone(), section, values, element: g.element.clone(), story: g.story.clone(), combo: g.combo.clone() });
    };
    if let (Some(f), Some(a)) = (loaded(table(e, FORCES)), loaded(table(e, ASSIGN))) {
        let v9 = match e.version.find('.') {
            Some(i) => &e.version[..i] == "9",
            None => {
                let v = &e.version;
                return Err(EngineError::Other(format!("PRS: the ETABS version \"{v}\" is not like 16.2.0")));
            }
        };
        let (load, p, m2, m3, sec) = if v9 { (2, 4, 8, 9, 7) } else { (3, 5, 9, 10, 5) };
        for g in groups(f, 0, 1, load, p, m2, m3)? {
            let section = (0..a.rows.len()).find(|&i| a.cell(i, 1) == g.element && a.cell(i, 0) == g.story).map(|i| a.cell(i, sec).to_string()).unwrap_or_default();
            let (first, last) = (g.stations[0], g.stations[g.stations.len() - 1]);
            push(&g, section, [r2(first[0]), r2(last[2]), r2(last[1]), r2(first[2]), r2(first[1])]);
        }
    }
    if let (Some(f), Some(ps)) = (loaded(table(e, PIER_FORCES)), loaded(table(e, PIER_SECTIONS))) {
        for g in groups(f, 0, 1, 2, 4, 8, 9)? {
            let section = match (0..ps.rows.len()).find(|&i| ps.cell(i, 1) == g.element && ps.cell(i, 0) == g.story) {
                Some(i) => {
                    let h = (num(ps, i, 5)? * 100.0).round_ties_even();
                    let b = (num(ps, i, 6)? * 100.0).round_ties_even();
                    format!("{}X{}", number_text(b), number_text(h))
                }
                None => String::new(),
            };
            let (first, last) = (g.stations[0], g.stations[g.stations.len() - 1]);
            push(&g, section, [r2(last[0]), r2(first[1]), r2(first[2]), r2(last[1]), r2(last[2])]);
        }
    }
    Ok(Forces { general, rows, filters: std::array::from_fn(|_| ALL.to_string()) })
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    if let Some(h) = p.get("scan") {
        let handles = targets(s, &json!({"handles": h}))?;
        let n = scan(s, &handles)?;
        return Ok(json!({"rows": n, "text": section_text(&s.netlpc.prs.section)}));
    }
    if p.get("load").is_some() || p.get("xml").is_some() {
        let (text, file) = match (p.get("xml").and_then(Value::as_str), p.get("load").and_then(Value::as_str)) {
            (Some(x), f) => (x.to_string(), f.unwrap_or_default().to_string()),
            (None, Some(path)) => (read_file(path)?, path.to_string()),
            _ => return Err(bad("prs", "`load` is a file path and `xml` the file's text")),
        };
        if text.len() > MAX_XML {
            return Err(EngineError::Other("PRS: the file is too big".into()));
        }
        let e = load_xml(&text, &file)?;
        let tables: Vec<Value> = tabs(&e).iter().map(|(n, t)| json!({"name": n, "rows": t.map_or(0, |t| t.rows.len())})).collect();
        let out = json!({"version": e.version, "units": e.units, "tables": tables});
        s.netlpc.prs.etabs = Some(e);
        s.netlpc.prs.forces = None;
        return Ok(out);
    }
    if let Some(kind) = p.get("forces") {
        let general = match kind.as_str() {
            Some("general") => true,
            Some("rec") => false,
            _ => return Err(bad("prs", "`forces` is \"rec\" (Rec/Cir Column) or \"general\" (General Column)")),
        };
        let f = match &s.netlpc.prs.etabs {
            Some(e) => forces(e, general)?,
            None => Forces { general, rows: Vec::new(), filters: std::array::from_fn(|_| ALL.to_string()) },
        };
        let n = f.rows.len();
        s.netlpc.prs.forces = Some(f);
        return Ok(json!({"rows": n}));
    }
    if let Some(a) = p.get("filter") {
        let a = a.as_array().filter(|a| a.len() == 4).ok_or_else(|| bad("prs", "`filter` is [section, element, story, combination] (\"---\": all)"))?;
        let f = s.netlpc.prs.forces.as_mut().ok_or_else(|| bad("prs", "no force table yet: run `forces` first"))?;
        for (i, v) in a.iter().enumerate() {
            f.filters[i] = v.as_str().unwrap_or(ALL).to_string();
        }
        return Ok(json!({"rows": f.visible().len(), "text": f.text()}));
    }
    Err(bad("prs", "one of `scan`, `load`, `xml`, `forces`, `filter` is required"))
}

// ---------------- the command line: Quét tiết diện ----------------

#[derive(Default)]
struct PrsM {
    selection: SelectPhase,
}

impl Interactive for PrsM {
    fn name(&self) -> &'static str {
        "PRS"
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::default();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.selection.removing { self.selection.prompt() } else { Prompt::new("Select objects", Accept::SELECT) }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Input::Pick(hs) = &input
            && self.selection.picked.len().saturating_add(hs.len()) > MAX_OBJECTS
        {
            return Err(bad("prs", "too many objects selected"));
        }
        match self.selection.feed(s, &input)? {
            SelOutcome::Empty => Ok(Step::Done),
            SelOutcome::More => Ok(Step::Continue),
            SelOutcome::Done(hs) => {
                if let Err(e) = scan(s, &hs) {
                    s.echo(e.to_string());
                }
                Ok(Step::Done)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod for_tests {
    pub fn decode(raw: &str) -> String {
        super::decode_name(raw)
    }
}
