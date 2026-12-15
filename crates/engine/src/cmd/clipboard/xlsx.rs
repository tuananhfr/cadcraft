//! Excel workbooks (.xlsx / .xlsm) read into a [`RichTable`] (UbotCAD Master V2 §C2, DATALINK):
//! a sheet's cells with the text Excel shows (number formats applied to the saved values), their
//! fonts, fills, borders, alignment and wrapping, merged cells, column widths and row heights.
//!
//! Only reading, with limits on every size: the ZIP container (stored or deflated parts, no
//! ZIP64), the workbook, its relationships, shared strings (rich text runs), styles (theme,
//! indexed and RGB colours with tints) and one worksheet. Formulas are not recalculated: a
//! formula cell shows the value Excel saved with it. Encrypted (password-protected) workbooks and
//! the old binary .xls are refused with a message saying how to save them.

use std::collections::HashMap;

use cadcraft_color::Rgb;
use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};

use super::rich::{DEFAULT_COL_PT, DEFAULT_ROW_PT, Edge, HAlign, RichCell, RichStyle, RichTable, Run, Source, VAlign};
use super::sheet::{MAX_COLS, MAX_ROWS};

/// Largest workbook file read.
pub const MAX_FILE: usize = 32 << 20;
/// Largest part of it, uncompressed.
const MAX_PART: usize = 96 << 20;
const MAX_ENTRIES: usize = 20_000;
/// Elements one part may hold.
const MAX_NODES: usize = 4_000_000;
/// Distinct cell formats kept (Excel's own cap is 64 000).
const MAX_XFS: usize = 65_000;

/// What [`read`] found.
#[derive(Clone, Debug)]
pub struct Opened {
    pub table: RichTable,
    /// The sheet read and the cells taken from it (`A1:F20`).
    pub sheet: String,
    pub range: String,
    /// Original worksheet coordinates before hiding rows and columns.
    pub visible_rows: Vec<usize>,
    pub visible_cols: Vec<usize>,
    pub missing_results: Vec<(usize, usize)>,
    /// The workbook's sheets, in order.
    pub sheets: Vec<String>,
    /// What couldn't be kept as it is in Excel.
    pub notes: Vec<String>,
}

/// Whether `path` names an Excel workbook this module reads.
pub fn is_workbook(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "xlsx" | "xlsm" | "xltx" | "xltm")
}

// ---------------------------------------------------------------------------------------------
// ZIP

fn u16le(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?)))
}

fn u32le(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?)).ok()
}

struct ZipEntry {
    name: String,
    method: usize,
    comp: usize,
    size: usize,
    offset: usize,
}

pub(crate) struct Zip<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntry>,
}

fn damaged() -> String {
    "the workbook is damaged (its ZIP directory can't be read)".into()
}

/// The text of part `name` of a ZIP package: the writers' tests read their parts back with it.
#[cfg(test)]
pub(crate) fn part_text(data: &[u8], name: &str) -> Option<String> {
    Zip::open(data).ok()?.text(name).ok()?
}

impl<'a> Zip<'a> {
    pub(crate) fn open(data: &'a [u8]) -> Result<Zip<'a>, String> {
        if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err("an Excel 97-2003 (.xls) or password-protected workbook: save it in Excel as .xlsx without a password".into());
        }
        if !data.starts_with(b"PK") || data.len() < 22 {
            return Err("not an Excel .xlsx workbook".into());
        }
        let lo = data.len().saturating_sub(22 + 0xFFFF);
        let eocd = (lo..=data.len() - 22).rev().find(|&i| data.get(i..i + 4) == Some(&[0x50, 0x4B, 0x05, 0x06][..])).ok_or_else(damaged)?;
        let count = u16le(data, eocd + 10).ok_or_else(damaged)?;
        let cd = u32le(data, eocd + 16).ok_or_else(damaged)?;
        if count == 0xFFFF || cd == 0xFFFF_FFFF {
            return Err("ZIP64 workbooks (larger than 4 GB or with 65 535 parts) are not read".into());
        }
        if count > MAX_ENTRIES {
            return Err(format!("the workbook has more than {MAX_ENTRIES} parts"));
        }
        let mut entries = Vec::with_capacity(count);
        let mut at = cd;
        for _ in 0..count {
            if u32le(data, at) != Some(0x0201_4B50) {
                return Err(damaged());
            }
            let field = |o: usize| u16le(data, at + o).ok_or_else(damaged);
            let (nlen, xlen, clen) = (field(28)?, field(30)?, field(32)?);
            let name = data.get(at + 46..at + 46 + nlen).ok_or_else(damaged)?;
            entries.push(ZipEntry {
                name: String::from_utf8_lossy(name).replace('\\', "/"),
                method: field(10)?,
                comp: u32le(data, at + 20).ok_or_else(damaged)?,
                size: u32le(data, at + 24).ok_or_else(damaged)?,
                offset: u32le(data, at + 42).ok_or_else(damaged)?,
            });
            at += 46 + nlen + xlen + clen;
        }
        Ok(Zip { data, entries })
    }

    /// The part `name` uncompressed; `None` when the workbook has no such part.
    pub(crate) fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.read_at_most(name, MAX_PART)
    }

    /// The names of the package's parts.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// The part `name` uncompressed, refused past `limit` bytes whatever its header says (a ZIP
    /// bomb stops at the limit).
    pub(crate) fn read_at_most(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        let limit = limit.min(MAX_PART);
        let name = name.trim_start_matches('/');
        let Some(e) = self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(name)) else { return Ok(None) };
        if e.size > limit {
            return Err(format!("{name}: larger than {} MB uncompressed", (limit >> 20).max(1)));
        }
        let d = self.data;
        if u32le(d, e.offset) != Some(0x0403_4B50) {
            return Err(damaged());
        }
        let flags = u16le(d, e.offset + 6).ok_or_else(damaged)?;
        if flags & 1 != 0 {
            return Err("the workbook is encrypted: save it in Excel without a password".into());
        }
        let start = e.offset + 30 + u16le(d, e.offset + 26).ok_or_else(damaged)? + u16le(d, e.offset + 28).ok_or_else(damaged)?;
        let raw = d.get(start..start.checked_add(e.comp).ok_or_else(damaged)?).ok_or_else(damaged)?;
        match e.method {
            0 if raw.len() <= limit => Ok(Some(raw.to_vec())),
            0 => Err(format!("{name}: larger than {} MB uncompressed", (limit >> 20).max(1))),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, limit).map(Some).map_err(|_| format!("{name}: damaged or too large")),
            m => Err(format!("{name}: compression method {m} is not read")),
        }
    }

    pub(crate) fn text(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.read(name)?.map(|b| {
            let s = String::from_utf8_lossy(&b).into_owned();
            s.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(s)
        }))
    }
}

// ---------------------------------------------------------------------------------------------
// XML (a small tree: workbook parts are read whole)

#[derive(Debug, Default)]
pub(crate) struct Node {
    /// Local name (no namespace prefix).
    pub(crate) name: String,
    pub(crate) attrs: Vec<(String, String)>,
    pub(crate) kids: Vec<Node>,
    pub(crate) text: String,
}

impl Node {
    pub(crate) fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    pub(crate) fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|n| n.name == name)
    }
    pub(crate) fn children<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Node> + 'b {
        self.kids.iter().filter(move |n| n.name == name)
    }
    /// The first descendant named `name`, depth first.
    fn find(&self, name: &str) -> Option<&Node> {
        for k in &self.kids {
            if k.name == name {
                return Some(k);
            }
            if let Some(n) = k.find(name) {
                return Some(n);
            }
        }
        None
    }
    fn num(&self, k: &str) -> Option<f64> {
        self.attr(k).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
    }
    fn index(&self, k: &str) -> Option<usize> {
        self.attr(k).and_then(|v| v.trim().parse::<usize>().ok())
    }
    pub(crate) fn on(&self, k: &str) -> bool {
        self.attr(k).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    }
}

fn local(name: &[u8]) -> String {
    let s = String::from_utf8_lossy(name);
    s.rsplit(':').next().unwrap_or_default().to_string()
}

fn node_of(e: &BytesStart) -> Node {
    let attrs = e
        .attributes()
        .flatten()
        .map(|a| {
            let k = local(a.key.as_ref());
            let v = a.normalized_value(XmlVersion::Explicit1_0).map(|v| v.into_owned()).unwrap_or_default();
            (k, v)
        })
        .collect();
    Node { name: local(e.name().as_ref()), attrs, ..Node::default() }
}

pub(crate) fn parse_xml(xml: &str, part: &str) -> Result<Node, String> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut nodes = 0usize;
    let bad = |e: &dyn std::fmt::Display| format!("{part}: damaged XML ({e})");
    loop {
        let ev = reader.read_event().map_err(|e| bad(&e))?;
        match ev {
            Event::Start(e) => {
                nodes += 1;
                if nodes > MAX_NODES {
                    return Err(format!("{part}: more than {MAX_NODES} elements"));
                }
                stack.push(node_of(&e));
            }
            Event::Empty(e) => {
                nodes += 1;
                if nodes > MAX_NODES {
                    return Err(format!("{part}: more than {MAX_NODES} elements"));
                }
                let n = node_of(&e);
                if let Some(top) = stack.last_mut() {
                    top.kids.push(n);
                }
            }
            Event::End(_) => {
                if stack.len() > 1
                    && let Some(n) = stack.pop()
                    && let Some(top) = stack.last_mut()
                {
                    top.kids.push(n);
                }
            }
            Event::Text(t) => {
                let s = t.xml10_content().map_err(|e| bad(&e))?;
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&s);
                }
            }
            Event::CData(c) => {
                let s = c.decode().map_err(|e| bad(&e))?;
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&s);
                }
            }
            Event::GeneralRef(r) => {
                let ch = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match r.decode().map_err(|e| bad(&e))?.as_ref() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    },
                };
                if let (Some(c), Some(top)) = (ch, stack.last_mut()) {
                    top.text.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    while stack.len() > 1 {
        if let Some(n) = stack.pop()
            && let Some(top) = stack.last_mut()
        {
            top.kids.push(n);
        }
    }
    stack.pop().ok_or_else(|| format!("{part}: empty"))
}

// ---------------------------------------------------------------------------------------------
// Colours

/// Excel's default indexed palette (`indexed="n"`, 0–63).
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00,
    0xFF00FF, 0x00FFFF, 0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC, 0xCCFFFF,
    0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF,
    0xCCFFCC, 0xFFFF99, 0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600, 0x666699, 0x969696,
    0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
];

/// The Office theme's colours in Excel's `theme="n"` order: lt1, dk1, lt2, dk2, accent1–6,
/// hlink, folHlink.
const OFFICE_THEME: [u32; 12] =
    [0xFFFFFF, 0x000000, 0xE7E6E6, 0x44546A, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72];

/// An Excel colour: automatic (the window text / background), or a colour.
#[derive(Clone, Copy, Debug, PartialEq)]
enum XColor {
    Auto,
    /// `text1`: the theme's dark 1 untinted, Excel's default text colour.
    Text,
    Rgb(Rgb),
}

fn hex_rgb(v: &str) -> Option<Rgb> {
    let v = v.trim();
    let v = if v.len() == 8 { v.get(2..)? } else { v };
    (v.len() == 6).then(|| u32::from_str_radix(v, 16).ok()).flatten().map(Rgb::from_u32)
}

/// `c` with Excel's tint: towards white (> 0) or black (< 0) in HLS lightness.
fn tinted(c: Rgb, tint: f64) -> Rgb {
    if tint == 0.0 || !tint.is_finite() {
        return c;
    }
    let (r, g, b) = (f64::from(c.0) / 255.0, f64::from(c.1) / 255.0, f64::from(c.2) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    let (h, s) = if d == 0.0 {
        (0.0, 0.0)
    } else {
        let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        let h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h / 6.0, s)
    };
    let l = if tint < 0.0 { l * (1.0 + tint) } else { l * (1.0 - tint) + tint };
    let l = l.clamp(0.0, 1.0);
    let hue = |p: f64, q: f64, t: f64| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        (hue(p, q, h + 1.0 / 3.0), hue(p, q, h), hue(p, q, h - 1.0 / 3.0))
    };
    let to = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgb(to(r), to(g), to(b))
}

struct Palette {
    theme: Vec<Rgb>,
    indexed: Vec<Rgb>,
}

impl Palette {
    fn color(&self, n: &Node) -> Option<XColor> {
        if n.on("auto") {
            return Some(XColor::Auto);
        }
        let tint = n.num("tint").unwrap_or(0.0);
        if let Some(v) = n.attr("rgb") {
            return hex_rgb(v).map(|c| XColor::Rgb(tinted(c, tint)));
        }
        if let Some(i) = n.index("theme") {
            if i == 1 && tint == 0.0 {
                return Some(XColor::Text);
            }
            return self.theme.get(i).map(|c| XColor::Rgb(tinted(*c, tint)));
        }
        if let Some(i) = n.index("indexed") {
            return match i {
                64 | 65 => Some(XColor::Auto),
                _ => self.indexed.get(i).map(|c| XColor::Rgb(tinted(*c, tint))),
            };
        }
        None
    }
}

fn theme_colors(n: Option<&Node>) -> Vec<Rgb> {
    let mut out: Vec<Rgb> = OFFICE_THEME.iter().map(|v| Rgb::from_u32(*v)).collect();
    let Some(scheme) = n.and_then(|n| n.find("clrScheme")) else { return out };
    for (i, name) in
        ["lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"].iter().enumerate()
    {
        let c = scheme.child(name).and_then(|x| x.kids.first()).and_then(|k| match k.name.as_str() {
            "srgbClr" => k.attr("val").and_then(hex_rgb),
            "sysClr" => k.attr("lastClr").and_then(hex_rgb),
            _ => None,
        });
        if let (Some(c), Some(slot)) = (c, out.get_mut(i)) {
            *slot = c;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Styles

#[derive(Clone, Debug, Default)]
struct Font {
    family: Option<String>,
    size: Option<f64>,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<XColor>,
}

fn flag(n: &Node, name: &str) -> bool {
    n.child(name).is_some_and(|c| c.attr("val").is_none_or(|v| !matches!(v, "0" | "false" | "none")))
}

fn font_of(n: &Node, pal: &Palette) -> Font {
    Font {
        family: n.child("name").or_else(|| n.child("rFont")).and_then(|x| x.attr("val")).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned),
        size: n.child("sz").and_then(|x| x.num("val")).filter(|v| *v > 0.0 && *v < 1000.0),
        bold: flag(n, "b"),
        italic: flag(n, "i"),
        underline: flag(n, "u"),
        strike: flag(n, "strike"),
        color: n.child("color").and_then(|c| pal.color(c)),
    }
}

fn rgb_of(c: Option<XColor>) -> Option<Rgb> {
    match c {
        Some(XColor::Rgb(c)) => Some(c),
        _ => None,
    }
}

fn fill_of(n: &Node, pal: &Palette) -> Option<Rgb> {
    if let Some(p) = n.child("patternFill") {
        let kind = p.attr("patternType").unwrap_or("none");
        if matches!(kind, "none" | "gray125") {
            return None;
        }
        let fg = p.child("fgColor").and_then(|c| pal.color(c));
        return match fg {
            Some(XColor::Rgb(c)) => Some(c),
            Some(XColor::Text) => pal.theme.get(1).copied(),
            // A solid automatic fill is the window text colour (black).
            Some(XColor::Auto) | None if kind == "solid" => Some(Rgb(0, 0, 0)),
            _ => None,
        };
    }
    // A gradient: its first stop.
    n.child("gradientFill").and_then(|g| g.child("stop")).and_then(|s| s.child("color")).and_then(|c| rgb_of(pal.color(c)))
}

/// A border side: width, colour, double; `None`: no line.
fn edge_of(n: Option<&Node>, pal: &Palette) -> (Option<Edge>, bool) {
    let Some(n) = n else { return (None, false) };
    let style = n.attr("style").unwrap_or("none");
    let (w, double, dashed) = match style {
        "none" | "" => return (None, false),
        "hair" => (25, false, true),
        "thin" => (50, false, false),
        "dotted" | "dashed" | "dashDot" | "dashDotDot" => (50, false, true),
        "medium" => (100, false, false),
        "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot" => (100, false, true),
        "thick" => (150, false, false),
        "double" => (200, true, false),
        _ => (50, false, false),
    };
    let color = n.child("color").and_then(|c| pal.color(c));
    (Some(Edge { width_cpt: w, color: rgb_of(color), double }), dashed)
}

#[derive(Clone, Debug, Default)]
struct Styles {
    fonts: Vec<Font>,
    fills: Vec<Option<Rgb>>,
    borders: Vec<([Option<Edge>; 4], bool)>,
    num_fmts: HashMap<usize, String>,
    /// Cell formats: the style and the number format code.
    xfs: Vec<(RichStyle, String)>,
}

fn builtin_format(id: usize) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 37 => "#,##0 ;(#,##0)",
        6 | 38 => "#,##0 ;[Red](#,##0)",
        7 | 39 => "#,##0.00;(#,##0.00)",
        8 | 40 => "#,##0.00;[Red](#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        // The locale's short date: Vietnamese Windows shows day/month/year.
        14 => "dd/mm/yyyy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "dd/mm/yyyy h:mm",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}

fn styles_of(n: Option<&Node>, pal: &Palette, notes: &mut Notes) -> Styles {
    let mut st = Styles::default();
    let Some(n) = n else {
        st.xfs.push((RichStyle::default(), "General".into()));
        return st;
    };
    if let Some(f) = n.child("numFmts") {
        for x in f.children("numFmt") {
            if let (Some(id), Some(code)) = (x.index("numFmtId"), x.attr("formatCode")) {
                st.num_fmts.insert(id, code.to_string());
            }
        }
    }
    st.fonts = n.child("fonts").map(|f| f.children("font").map(|x| font_of(x, pal)).collect()).unwrap_or_default();
    st.fills = n.child("fills").map(|f| f.children("fill").map(|x| fill_of(x, pal)).collect()).unwrap_or_default();
    st.borders = n
        .child("borders")
        .map(|f| {
            f.children("border")
                .map(|b| {
                    let mut dashed = false;
                    let mut sides = [None; 4];
                    for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                        let mut e = edge_of(b.child(side), pal);
                        if *side == "left" && e.0.is_none() {
                            e = edge_of(b.child("start"), pal);
                        }
                        if *side == "right" && e.0.is_none() {
                            e = edge_of(b.child("end"), pal);
                        }
                        dashed |= e.1;
                        sides[i] = e.0;
                    }
                    (sides, dashed)
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(xfs) = n.child("cellXfs") {
        for x in xfs.children("xf").take(MAX_XFS) {
            let font = x.index("fontId").and_then(|i| st.fonts.get(i)).cloned().unwrap_or_default();
            let fill = x.index("fillId").and_then(|i| st.fills.get(i)).copied().flatten();
            let (borders, dashed) = x.index("borderId").and_then(|i| st.borders.get(i)).copied().unwrap_or_default();
            if dashed {
                notes.dashed = true;
            }
            let fmt_id = x.index("numFmtId").unwrap_or(0);
            let code = st.num_fmts.get(&fmt_id).cloned().unwrap_or_else(|| builtin_format(fmt_id).to_string());
            let mut s = RichStyle {
                font_family: font.family.clone(),
                font_cpt: font.size.map(|v| (v * 100.0).round() as u32),
                bold: font.bold,
                italic: font.italic,
                underline: font.underline,
                strike: font.strike,
                color: rgb_of(font.color),
                fill,
                borders,
                number_format: (code != "General").then(|| code.clone()),
                ..RichStyle::default()
            };
            if let Some(a) = x.child("alignment") {
                s.h_align = match a.attr("horizontal").unwrap_or("general") {
                    "left" | "fill" | "justify" | "distributed" => HAlign::Left,
                    "center" | "centerContinuous" => HAlign::Center,
                    "right" => HAlign::Right,
                    _ => HAlign::General,
                };
                s.v_align = match a.attr("vertical").unwrap_or("bottom") {
                    "top" => VAlign::Top,
                    "center" | "justify" | "distributed" => VAlign::Middle,
                    _ => VAlign::Bottom,
                };
                s.wrap = a.on("wrapText");
                s.rotation = match a.index("textRotation").unwrap_or(0) {
                    r @ 0..=90 => r as i32,
                    r @ 91..=180 => -((r - 90) as i32),
                    255 => 90,
                    _ => 0,
                };
            }
            st.xfs.push((s, code));
        }
    }
    if st.xfs.is_empty() {
        st.xfs.push((RichStyle::default(), "General".into()));
    }
    st
}

// ---------------------------------------------------------------------------------------------
// Number formats

/// The sections of a format code split at `;` outside quotes and brackets.
fn sections(code: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quote = false;
    let mut bracket = false;
    let mut esc = false;
    for c in code.chars() {
        if esc {
            esc = false;
        } else if quote {
            quote = c != '"';
        } else if bracket {
            bracket = c != ']';
        } else {
            match c {
                '"' => quote = true,
                '[' => bracket = true,
                '\\' => esc = true,
                ';' => {
                    out.push(String::new());
                    continue;
                }
                _ => {}
            }
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Lit(String),
    /// A run of number placeholders and separators (`#,##0.00`).
    Num(String),
    /// A date/time code (`yyyy`, `mm`, `AM/PM`, `[h]`).
    Date(String),
    At,
}

fn tokens(section: &str) -> Vec<Tok> {
    let chars: Vec<char> = section.chars().collect();
    let mut out: Vec<Tok> = Vec::new();
    let push_lit = |out: &mut Vec<Tok>, s: &str| {
        if let Some(Tok::Lit(l)) = out.last_mut() {
            l.push_str(s);
        } else {
            out.push(Tok::Lit(s.to_string()));
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                let end = chars.iter().skip(i + 1).position(|x| *x == '"').map_or(chars.len(), |p| i + 1 + p);
                let s: String = chars.get(i + 1..end).unwrap_or_default().iter().collect();
                push_lit(&mut out, &s);
                i = end + 1;
            }
            '\\' => {
                if let Some(n) = chars.get(i + 1) {
                    push_lit(&mut out, &n.to_string());
                }
                i += 2;
            }
            '_' => {
                push_lit(&mut out, " ");
                i += 2;
            }
            '*' => i += 2,
            '[' => {
                let end = chars.iter().skip(i + 1).position(|x| *x == ']').map_or(chars.len(), |p| i + 1 + p);
                let inner: String = chars.get(i + 1..end).unwrap_or_default().iter().collect();
                let lower = inner.to_ascii_lowercase();
                if let Some(cur) = inner.strip_prefix('$') {
                    // [$₫-42A]: a currency symbol and locale.
                    push_lit(&mut out, cur.split('-').next().unwrap_or(""));
                } else if matches!(lower.as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                    out.push(Tok::Date(format!("[{lower}]")));
                }
                i = end + 1;
            }
            '@' => {
                out.push(Tok::At);
                i += 1;
            }
            '0' | '#' | '?' | '.' | ',' | '%' | 'E' | 'e'
                if matches!(c, '0' | '#' | '?')
                    || (c == '.' && chars.get(i + 1).is_some_and(|n| matches!(n, '0' | '#' | '?')))
                    || matches!(out.last(), Some(Tok::Num(_))) && matches!(c, '.' | ',' | '%')
                    || matches!(out.last(), Some(Tok::Num(_)))
                        && matches!(c, 'E' | 'e')
                        && chars.get(i + 1).is_some_and(|n| *n == '+' || *n == '-') =>
            {
                let mut s = String::new();
                if let Some(Tok::Num(prev)) = out.last_mut() {
                    std::mem::swap(prev, &mut s);
                    out.pop();
                }
                s.push(c);
                if matches!(c, 'E' | 'e') {
                    if let Some(sign) = chars.get(i + 1) {
                        s.push(*sign);
                    }
                    i += 1;
                }
                out.push(Tok::Num(s));
                i += 1;
            }
            _ => {
                let lower: String = chars[i..].iter().take(5).collect::<String>().to_ascii_lowercase();
                if lower.starts_with("am/pm") {
                    out.push(Tok::Date("AM/PM".into()));
                    i += 5;
                } else if lower.starts_with("a/p") {
                    out.push(Tok::Date("A/P".into()));
                    i += 3;
                } else if matches!(c.to_ascii_lowercase(), 'y' | 'm' | 'd' | 'h' | 's') {
                    let lc = c.to_ascii_lowercase();
                    let n = chars[i..].iter().take_while(|x| x.to_ascii_lowercase() == lc).count();
                    out.push(Tok::Date(std::iter::repeat_n(lc, n).collect()));
                    i += n;
                } else if c == '.' && matches!(out.last(), Some(Tok::Date(d)) if d.starts_with('s')) {
                    // Fractions of a second: dropped with their placeholders.
                    i += 1 + chars[i + 1..].iter().take_while(|x| **x == '0').count();
                } else {
                    push_lit(&mut out, &c.to_string());
                    i += 1;
                }
            }
        }
    }
    out
}

/// Excel's General: up to 11 characters, scientific past that.
pub fn general(v: f64) -> String {
    if !v.is_finite() {
        return "#NUM!".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if (1e-9..1e11).contains(&a) {
        if v.fract() == 0.0 {
            return format!("{}", v as i64);
        }
        let int_digits = if a >= 1.0 { a.log10().floor() as i32 + 1 } else { 1 };
        let decimals = (10 - int_digits).clamp(0, 9) as usize;
        let s = format!("{:.decimals$}", round_excel(v, decimals));
        let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
        if s != "0" && s != "-0" {
            return s;
        }
    }
    let s = format!("{v:.5E}");
    let (m, e) = s.split_once('E').unwrap_or((&s, "0"));
    let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
    let e: i32 = e.parse().unwrap_or(0);
    format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// `v` rounded to `d` decimals as Excel rounds: halves away from zero, after snapping to the
/// 15 significant digits Excel keeps (so 1.005 is 1.01, not 1.00 from its binary 1.00499…).
fn round_excel(v: f64, d: usize) -> f64 {
    let m = 10f64.powi(d.min(15) as i32);
    let x = v * m;
    let snapped: f64 = format!("{x:.14e}").parse().unwrap_or(x);
    let r = snapped.round() / m;
    if r.is_finite() { r } else { v }
}

/// Digits of `v` (≥ 0) grouped by thousands.
fn group(int: &str) -> String {
    let mut out = String::with_capacity(int.len() + int.len() / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `v` (≥ 0) through a number pattern such as `#,##0.00`, `0%`, `0.00E+00`.
fn number(v: f64, pat: &str) -> String {
    let pct = pat.matches('%').count();
    let percent = "%".repeat(pct);
    let pat = pat.replace('%', "");
    let mut v = v * 100f64.powi(pct as i32);
    if let Some(at) = pat.find(['E', 'e']) {
        let (mant, exp) = pat.split_at(at);
        let decimals = mant.split_once('.').map_or(0, |(_, d)| d.chars().filter(|c| matches!(c, '0' | '#' | '?')).count());
        let exp_digits = exp.chars().filter(|c| *c == '0').count().max(1);
        let s = format!("{v:.decimals$E}");
        let (m, e) = s.split_once('E').unwrap_or((&s, "0"));
        let e: i32 = e.parse().unwrap_or(0);
        let sign = if e < 0 {
            "-"
        } else if exp.contains('+') {
            "+"
        } else {
            ""
        };
        return format!("{m}E{sign}{:0exp_digits$}{percent}", e.abs());
    }
    // Commas after the last placeholder divide by a thousand each.
    let scale = pat.len() - pat.trim_end_matches(',').len();
    v /= 1000f64.powi(scale as i32);
    let pat = pat.trim_end_matches(',');
    let (int_pat, dec_pat) = pat.split_once('.').unwrap_or((pat, ""));
    let int_pat = int_pat.trim_end_matches(',');
    let grouping = int_pat.contains(',');
    let min_int = int_pat.chars().filter(|c| *c == '0').count();
    let decimals = dec_pat.chars().filter(|c| matches!(c, '0' | '#' | '?')).count();
    let min_dec = dec_pat.chars().filter(|c| *c == '0').count();
    let s = format!("{:.decimals$}", round_excel(v, decimals));
    let (int, dec) = s.split_once('.').unwrap_or((&s, ""));
    let int = int.trim_start_matches('0');
    let int = if int.len() < min_int { format!("{}{int}", "0".repeat(min_int - int.len())) } else { int.to_string() };
    let mut out = if grouping { group(&int) } else { int };
    let mut dec = dec.to_string();
    while dec.len() > min_dec && dec.ends_with('0') {
        dec.pop();
    }
    if pat.contains('.') {
        out.push('.');
        out.push_str(&dec);
    }
    out.push_str(&percent);
    out
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Year, month, day of a count of days from 1970-01-01.
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A serial date-time as Excel shows it through date tokens.
fn date(serial: f64, toks: &[Tok], date1904: bool) -> String {
    if !(0.0..2_958_466.0).contains(&serial) {
        return "#".repeat(8);
    }
    let mut days = serial.floor() as i64;
    let mut secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    if secs >= 86_400 {
        days += 1;
        secs -= 86_400;
    }
    let total_hours = (serial * 24.0).floor() as i64;
    let (y, m, d, wd) = if date1904 {
        let unix = days - 24_107;
        let (y, m, d) = civil(unix);
        (y, m, d, (unix + 4).rem_euclid(7))
    } else if days == 60 {
        // Excel's 29 February 1900 (Lotus 1-2-3's leap year).
        (1900, 2, 29, 3)
    } else {
        let unix = if days < 60 { days - 25_568 } else { days - 25_569 };
        let (y, m, d) = civil(unix);
        (y, m, d, (unix + 4).rem_euclid(7))
    };
    let (hh, mi, ss) = (secs / 3600, secs / 60 % 60, secs % 60);
    let ampm = toks.iter().any(|t| matches!(t, Tok::Date(d) if d == "AM/PM" || d == "A/P"));
    let h12 = if ampm { (hh + 11) % 12 + 1 } else { hh };
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Lit(l) => out.push_str(l),
            // Fractions of a second are not shown.
            Tok::Num(_) | Tok::At => {}
            Tok::Date(code) => {
                // `m` is minutes right after hours or right before seconds.
                let minute = code.starts_with('m')
                    && code.len() <= 2
                    && (toks[..i]
                        .iter()
                        .rev()
                        .find(|x| matches!(x, Tok::Date(_)))
                        .is_some_and(|x| matches!(x, Tok::Date(p) if p.starts_with('h') || p.starts_with("[h"))))
                    || code.starts_with('m')
                        && code.len() <= 2
                        && toks[i + 1..].iter().find(|x| matches!(x, Tok::Date(_))).is_some_and(|x| matches!(x, Tok::Date(n) if n.starts_with('s')));
                let s = match code.as_str() {
                    "AM/PM" => (if hh < 12 { "AM" } else { "PM" }).to_string(),
                    "A/P" => (if hh < 12 { "A" } else { "P" }).to_string(),
                    "[h]" | "[hh]" => format!("{total_hours}"),
                    "[m]" | "[mm]" => format!("{}", (serial * 1440.0).floor() as i64),
                    "[s]" | "[ss]" => format!("{}", (serial * 86_400.0).round() as i64),
                    c if c.starts_with('y') => {
                        if c.len() <= 2 {
                            format!("{:02}", y.rem_euclid(100))
                        } else {
                            format!("{y}")
                        }
                    }
                    c if minute => {
                        if c.len() == 2 {
                            format!("{mi:02}")
                        } else {
                            format!("{mi}")
                        }
                    }
                    "m" => format!("{m}"),
                    "mm" => format!("{m:02}"),
                    "mmm" => MONTHS[(m as usize).saturating_sub(1) % 12][..3].to_string(),
                    "mmmmm" => MONTHS[(m as usize).saturating_sub(1) % 12][..1].to_string(),
                    c if c.starts_with('m') => MONTHS[(m as usize).saturating_sub(1) % 12].to_string(),
                    "d" => format!("{d}"),
                    "dd" => format!("{d:02}"),
                    "ddd" => DAYS[wd as usize % 7][..3].to_string(),
                    c if c.starts_with('d') => DAYS[wd as usize % 7].to_string(),
                    "h" => format!("{h12}"),
                    c if c.starts_with('h') => format!("{h12:02}"),
                    "s" => format!("{ss}"),
                    c if c.starts_with('s') => format!("{ss:02}"),
                    _ => String::new(),
                };
                out.push_str(&s);
            }
        }
    }
    out
}

/// `v` as Excel shows it through format `code`.
pub fn format_number(v: f64, code: &str, date1904: bool) -> String {
    if !v.is_finite() {
        return "#NUM!".into();
    }
    let secs = sections(code);
    let (sec, signed) = match secs.len() {
        0 | 1 => (secs.first().cloned().unwrap_or_default(), v < 0.0),
        2 => (if v < 0.0 { secs[1].clone() } else { secs[0].clone() }, false),
        _ => (
            if v < 0.0 {
                secs[1].clone()
            } else if v == 0.0 {
                secs[2].clone()
            } else {
                secs[0].clone()
            },
            false,
        ),
    };
    let toks = tokens(&sec);
    if sec.trim().eq_ignore_ascii_case("general") || toks.is_empty() {
        return general(v);
    }
    if toks.iter().any(|t| matches!(t, Tok::Date(_))) {
        return date(v, &toks, date1904);
    }
    let a = v.abs();
    let mut out = String::new();
    let mut placed = false;
    for t in &toks {
        match t {
            Tok::Lit(l) => match l.to_ascii_lowercase().find("general") {
                Some(at) => {
                    out.push_str(l.get(..at).unwrap_or(""));
                    out.push_str(&general(a));
                    out.push_str(l.get(at + 7..).unwrap_or(""));
                }
                None => out.push_str(l),
            },
            Tok::Num(p) if !placed => {
                placed = true;
                if p.contains('?') && p.contains('/') {
                    out.push_str(&general(a));
                } else {
                    out.push_str(&number(a, p));
                }
            }
            Tok::Num(_) | Tok::Date(_) => {}
            Tok::At => out.push_str(&general(a)),
        }
    }
    if !placed
        && !toks.iter().any(|t| matches!(t, Tok::Lit(l) if l.to_ascii_lowercase().contains("general")))
        && toks.iter().all(|t| matches!(t, Tok::Lit(_)))
    {
        // A section with only text ("-" for zero): shown as is.
        return out;
    }
    if signed && out.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.insert(0, '-');
    }
    out
}

// ---------------------------------------------------------------------------------------------
// References

/// `A1` → (row, col), zero-based.
pub fn cell_ref(s: &str) -> Option<(usize, usize)> {
    let s = s.trim().replace('$', "");
    let letters: String = s.chars().take_while(char::is_ascii_alphabetic).collect();
    let digits = s.get(letters.len()..)?;
    if letters.is_empty() || letters.len() > 3 || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut col = 0usize;
    for c in letters.chars() {
        col = col * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    let row: usize = digits.parse().ok()?;
    (row >= 1 && col >= 1).then_some((row - 1, col - 1))
}

/// Column letters for a zero-based column.
pub fn col_name(mut c: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push((b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    out.iter().rev().collect()
}

/// `A1:F20` (or one cell, `Sheet1!A1:B2`, `$A$1`) → first and last (row, col), and the sheet
/// name if it says one.
pub fn range_ref(s: &str) -> Option<(Option<String>, (usize, usize), (usize, usize))> {
    let (sheet, cells) = match s.rsplit_once('!') {
        Some((sh, c)) => (Some(sh.trim().trim_matches('\'').replace("''", "'")), c),
        None => (None, s),
    };
    let (a, b) = cells.split_once(':').unwrap_or((cells, cells));
    let (a, b) = (cell_ref(a)?, cell_ref(b)?);
    Some((sheet, (a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))))
}

// ---------------------------------------------------------------------------------------------
// Workbook

#[derive(Default)]
struct Notes {
    dashed: bool,
    no_value: usize,
    hidden: usize,
}

/// A part path from a relationship target relative to `base` (`xl/`).
fn part_path(base: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for p in target.split('/') {
        match p {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn rels(zip: &Zip, path: &str, base: &str) -> Result<Vec<(String, String, String)>, String> {
    let Some(text) = zip.text(path)? else { return Ok(Vec::new()) };
    let root = parse_xml(&text, path)?;
    let Some(r) = root.child("Relationships") else { return Ok(Vec::new()) };
    Ok(r.children("Relationship")
        .filter_map(|x| {
            let id = x.attr("Id")?.to_string();
            let target = x.attr("Target")?;
            let kind = x.attr("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            (x.attr("TargetMode") != Some("External")).then(|| (id, kind, part_path(base, target)))
        })
        .collect())
}

/// A shared or inline string: its text and its runs (empty when it has none of its own).
fn string_of(si: &Node, pal: &Palette) -> (String, Vec<Run>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut formatted = false;
    for k in &si.kids {
        match k.name.as_str() {
            "t" => {
                text.push_str(&k.text);
                runs.push(Run { text: k.text.clone(), ..Run::default() });
            }
            "r" => {
                let t: String = k.children("t").map(|x| x.text.as_str()).collect();
                text.push_str(&t);
                let mut run = Run { text: t, ..Run::default() };
                if let Some(p) = k.child("rPr") {
                    formatted = true;
                    let f = font_of(p, pal);
                    run.bold = Some(f.bold);
                    run.italic = Some(f.italic);
                    run.underline = Some(f.underline);
                    run.strike = Some(f.strike);
                    run.color = rgb_of(f.color);
                    run.font_family = f.family;
                    run.font_pt = f.size;
                }
                runs.push(run);
            }
            _ => {}
        }
    }
    let text = text.replace("\r\n", "\n");
    for r in &mut runs {
        r.text = r.text.replace("\r\n", "\n");
    }
    (text, if formatted { runs } else { Vec::new() })
}

/// The sheets of workbook `bytes` in order, each with whether Excel hides it.
pub fn sheet_names(bytes: &[u8]) -> Result<Vec<(String, bool)>, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("the workbook is larger than {} MB", MAX_FILE >> 20));
    }
    let zip = Zip::open(bytes)?;
    let wb_path = rels(&zip, "_rels/.rels", "")?.into_iter().find(|(_, k, _)| k == "officeDocument").map_or("xl/workbook.xml".to_string(), |r| r.2);
    let wb_text = zip.text(&wb_path)?.ok_or("not an Excel workbook (no xl/workbook.xml)")?;
    let wb = parse_xml(&wb_text, &wb_path)?;
    let wb = wb.child("workbook").ok_or("not an Excel workbook")?;
    Ok(wb
        .child("sheets")
        .map(|s| s.children("sheet").map(|x| (x.attr("name").unwrap_or("").to_string(), x.attr("state").is_some_and(|v| v != "visible"))).collect())
        .unwrap_or_default())
}

/// A raw cell as the sheet stores it.
struct RawCell {
    row: usize,
    col: usize,
    xf: usize,
    kind: String,
    value: Option<String>,
    formula: Option<String>,
    inline: Option<(String, Vec<Run>)>,
}

/// Read sheet `sheet` (default: the first visible) of workbook `bytes`, cells `range` (default:
/// the cells in use).
pub fn read(bytes: &[u8], sheet: Option<&str>, range: Option<&str>) -> Result<Opened, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("the workbook is larger than {} MB", MAX_FILE >> 20));
    }
    let zip = Zip::open(bytes)?;
    if zip.entries.iter().any(|e| e.name.eq_ignore_ascii_case("EncryptedPackage")) {
        return Err("the workbook is encrypted: save it in Excel without a password".into());
    }
    let wb_path = rels(&zip, "_rels/.rels", "")?.into_iter().find(|(_, k, _)| k == "officeDocument").map_or("xl/workbook.xml".to_string(), |r| r.2);
    let base = wb_path.rsplit_once('/').map_or(String::new(), |(b, _)| b.to_string());
    let wb_text = zip.text(&wb_path)?.ok_or("not an Excel workbook (no xl/workbook.xml)")?;
    let wb = parse_xml(&wb_text, &wb_path)?;
    let wb = wb.child("workbook").ok_or("not an Excel workbook")?;
    let date1904 = wb.child("workbookPr").is_some_and(|p| p.on("date1904"));
    let wb_rels = rels(&zip, &format!("{base}/_rels/{}.rels", wb_path.rsplit('/').next().unwrap_or("workbook.xml")), &base)?;
    let target = |id: &str| wb_rels.iter().find(|r| r.0 == id).map(|r| r.2.clone());
    let sheets: Vec<(String, Option<String>, bool)> = wb
        .child("sheets")
        .map(|s| {
            s.children("sheet")
                .map(|x| (x.attr("name").unwrap_or("").to_string(), x.attr("id").and_then(target), x.attr("state").is_some_and(|v| v != "visible")))
                .collect()
        })
        .unwrap_or_default();
    let names: Vec<String> = sheets.iter().map(|s| s.0.clone()).collect();
    let (range_sheet, cells_range) = match range.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => {
            let (sh, a, b) = range_ref(r).ok_or_else(|| format!("\"{r}\" is not a cell range like A1:F20"))?;
            (sh, Some((a, b)))
        }
        None => (None, None),
    };
    let want = sheet.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).or(range_sheet);
    let chosen = match &want {
        Some(w) => sheets
            .iter()
            .find(|s| s.0.eq_ignore_ascii_case(w))
            .ok_or_else(|| format!("the workbook has no sheet \"{w}\" (sheets: {})", names.join(", ")))?,
        None => sheets.iter().find(|s| !s.2 && s.1.is_some()).or_else(|| sheets.first()).ok_or("the workbook has no sheets")?,
    };
    let sheet_path = chosen.1.clone().ok_or_else(|| format!("sheet \"{}\" can't be found in the workbook", chosen.0))?;
    // Colours and styles.
    let theme_path = wb_rels.iter().find(|r| r.1 == "theme").map(|r| r.2.clone());
    let theme = match theme_path {
        Some(p) => zip.text(&p)?.map(|t| parse_xml(&t, &p)).transpose()?,
        None => None,
    };
    let styles_path = wb_rels.iter().find(|r| r.1 == "styles").map_or(format!("{base}/styles.xml"), |r| r.2.clone());
    let styles_root = zip.text(&styles_path)?.map(|t| parse_xml(&t, &styles_path)).transpose()?;
    let styles_node = styles_root.as_ref().and_then(|r| r.child("styleSheet"));
    let mut indexed: Vec<Rgb> = INDEXED.iter().map(|v| Rgb::from_u32(*v)).collect();
    if let Some(custom) = styles_node.and_then(|s| s.child("colors")).and_then(|c| c.child("indexedColors")) {
        for (i, c) in custom.children("rgbColor").enumerate() {
            if let (Some(rgb), Some(slot)) = (c.attr("rgb").and_then(hex_rgb), indexed.get_mut(i)) {
                *slot = rgb;
            }
        }
    }
    let pal = Palette { theme: theme_colors(theme.as_ref()), indexed };
    let mut notes = Notes::default();
    let styles = styles_of(styles_node, &pal, &mut notes);
    // Shared strings.
    let ss_path = wb_rels.iter().find(|r| r.1 == "sharedStrings").map_or(format!("{base}/sharedStrings.xml"), |r| r.2.clone());
    let shared: Vec<(String, Vec<Run>)> = match zip.text(&ss_path)? {
        Some(t) => {
            let root = parse_xml(&t, &ss_path)?;
            root.child("sst").map(|s| s.children("si").map(|si| string_of(si, &pal)).collect()).unwrap_or_default()
        }
        None => Vec::new(),
    };
    // The sheet.
    let sheet_text = zip.text(&sheet_path)?.ok_or_else(|| format!("sheet \"{}\" is missing from the workbook", chosen.0))?;
    let root = parse_xml(&sheet_text, &sheet_path)?;
    let ws = root.child("worksheet").ok_or_else(|| format!("sheet \"{}\" is a chart or macro sheet, not cells", chosen.0))?;
    let fmt_pr = ws.child("sheetFormatPr");
    let default_row = fmt_pr.and_then(|f| f.num("defaultRowHeight")).filter(|h| *h > 0.0).unwrap_or(DEFAULT_ROW_PT);
    let width_pt = |w: f64| {
        // Excel stores widths in characters of the default font's widest digit (7 px for
        // Calibri 11) plus 5 px of padding; a pixel is ¾ pt.
        let px = ((256.0 * w + (128.0f64 / 7.0).trunc()) / 256.0 * 7.0).trunc();
        px * 0.75
    };
    let default_col = fmt_pr.and_then(|f| f.num("defaultColWidth")).map_or(DEFAULT_COL_PT, width_pt);
    let mut col_w: HashMap<usize, f64> = HashMap::new();
    let mut col_hidden: Vec<usize> = Vec::new();
    for c in ws.child("cols").into_iter().flat_map(|c| c.children("col")) {
        let (Some(min), Some(max)) = (c.index("min"), c.index("max")) else { continue };
        for i in min.max(1)..=max.min(16_384) {
            if c.on("hidden") {
                col_hidden.push(i - 1);
            }
            if let Some(w) = c.num("width") {
                col_w.insert(i - 1, width_pt(w));
            }
            if i - min > MAX_COLS * 4 {
                break;
            }
        }
    }
    let mut row_h: HashMap<usize, f64> = HashMap::new();
    let mut row_hidden: Vec<usize> = Vec::new();
    let mut raw: Vec<RawCell> = Vec::new();
    let mut next_row = 0usize;
    for row in ws.child("sheetData").into_iter().flat_map(|d| d.children("row")) {
        let r = row.index("r").map_or(next_row, |r| r.saturating_sub(1));
        next_row = r + 1;
        if let Some(h) = row.num("ht").filter(|h| *h >= 0.0) {
            row_h.insert(r, h);
        }
        if row.on("hidden") {
            row_hidden.push(r);
        }
        let mut next_col = 0usize;
        for c in row.children("c") {
            let col = c.attr("r").and_then(cell_ref).map_or(next_col, |(_, c)| c);
            next_col = col + 1;
            raw.push(RawCell {
                row: r,
                col,
                xf: c.index("s").unwrap_or(0),
                kind: c.attr("t").unwrap_or("n").to_string(),
                value: c.child("v").map(|v| v.text.clone()),
                formula: c.child("f").map(|f| f.text.trim().to_string()).filter(|f| !f.is_empty()),
                inline: c.child("is").map(|is| string_of(is, &pal)),
            });
        }
    }
    let merges: Vec<(usize, usize, usize, usize)> = ws
        .child("mergeCells")
        .into_iter()
        .flat_map(|m| m.children("mergeCell"))
        .filter_map(|m| range_ref(m.attr("ref")?).map(|(_, a, b)| (a.0, a.1, b.0, b.1)))
        .collect();
    // The cells read: the range asked for, else every cell with a value or a fill or border.
    let shows = |x: &RawCell| {
        let has_value = x.value.as_deref().is_some_and(|v| !v.is_empty()) || x.inline.as_ref().is_some_and(|i| !i.0.is_empty());
        has_value || styles.xfs.get(x.xf).is_some_and(|(s, _)| s.fill.is_some() || s.borders.iter().any(Option::is_some))
    };
    let ((r0, c0), (r1, c1)) = match cells_range {
        Some(r) => r,
        None => {
            type Bb = Option<((usize, usize), (usize, usize))>;
            let grow = |bb: Bb, r: usize, c: usize| -> Bb {
                Some(match bb {
                    None => ((r, c), (r, c)),
                    Some(((a, b), (cc, d))) => ((a.min(r), b.min(c)), (cc.max(r), d.max(c))),
                })
            };
            let mut bb: Bb = raw.iter().filter(|x| shows(x)).fold(None, |bb, x| grow(bb, x.row, x.col));
            // Merges reaching into the used cells come whole.
            if let Some(((ar, ac), (br, bc))) = bb {
                for &(mr0, mc0, mr1, mc1) in &merges {
                    if mr0 <= br && mr1 >= ar && mc0 <= bc && mc1 >= ac {
                        bb = grow(grow(bb, mr0, mc0), mr1, mc1);
                    }
                }
            }
            bb.ok_or_else(|| format!("sheet \"{}\" is empty", chosen.0))?
        }
    };
    // Visible rows and columns of the range, capped.
    let rows_all: Vec<usize> = (r0..=r1).filter(|r| !row_hidden.contains(r)).collect();
    let cols_all: Vec<usize> = (c0..=c1).filter(|c| !col_hidden.contains(c)).collect();
    notes.hidden = (r1 + 1 - r0 - rows_all.len()) + (c1 + 1 - c0 - cols_all.len());
    let truncated = rows_all.len() > MAX_ROWS || cols_all.len() > MAX_COLS;
    let rows: Vec<usize> = rows_all.into_iter().take(MAX_ROWS).collect();
    let cols: Vec<usize> = cols_all.into_iter().take(MAX_COLS).collect();
    if rows.is_empty() || cols.is_empty() {
        return Err(format!("the range of sheet \"{}\" has no visible cells", chosen.0));
    }
    let row_at: HashMap<usize, usize> = rows.iter().enumerate().map(|(i, r)| (*r, i)).collect();
    let col_at: HashMap<usize, usize> = cols.iter().enumerate().map(|(i, c)| (*c, i)).collect();
    let mut missing_results = Vec::new();
    let mut t = RichTable { source: Source::Xlsx, truncated, sheet_rows: rows.clone(), sheet_cols: cols.clone(), ..RichTable::default() };
    let mut index: HashMap<RichStyle, usize> = HashMap::new();
    let default_style = t.intern(styles.xfs.first().map(|x| x.0.clone()).unwrap_or_default(), &mut index);
    t.cells = vec![vec![RichCell { style: default_style, ..RichCell::default() }; cols.len()]; rows.len()];
    // Column defaults: a column's style applies to its empty cells.
    let mut xf_ids: HashMap<usize, usize> = HashMap::new();
    for x in &raw {
        let (Some(&r), Some(&c)) = (row_at.get(&x.row), col_at.get(&x.col)) else { continue };
        let (st, code) = styles.xfs.get(x.xf).or_else(|| styles.xfs.first()).cloned().unwrap_or_default();
        let si = *xf_ids.entry(x.xf).or_insert_with(|| t.intern(st, &mut index));
        let mut cell = RichCell { style: si, formula: x.formula.as_ref().map(|f| format!("={f}")), ..RichCell::default() };
        match x.kind.as_str() {
            "s" => {
                if let Some((text, runs)) = x.value.as_deref().and_then(|v| v.trim().parse::<usize>().ok()).and_then(|i| shared.get(i)) {
                    cell.display = text.clone();
                    cell.runs = runs.clone();
                }
            }
            "inlineStr" => {
                if let Some((text, runs)) = &x.inline {
                    cell.display = text.clone();
                    cell.runs = runs.clone();
                }
            }
            "b" => cell.display = if x.value.as_deref().map(str::trim) == Some("1") { "TRUE" } else { "FALSE" }.into(),
            "str" | "e" | "d" => cell.display = x.value.clone().unwrap_or_default(),
            _ => match x.value.as_deref().map(str::trim).and_then(|v| v.parse::<f64>().ok()) {
                Some(v) => {
                    cell.display = if code == "@" { x.value.clone().unwrap_or_default() } else { format_number(v, &code, date1904) };
                    cell.numeric = true;
                    cell.raw = x.value.clone();
                }
                None => cell.display = x.value.clone().unwrap_or_default(),
            },
        }
        if x.formula.is_some() && x.value.as_deref().is_none_or(|v| x.kind != "str" && v.trim().is_empty()) {
            notes.no_value += 1;
            missing_results.push((r, c));
        }
        if let Some(slot) = t.cells.get_mut(r).and_then(|row| row.get_mut(c)) {
            *slot = cell;
        }
    }
    // Merges, clipped to the range and moved past hidden rows and columns.
    for &(mr0, mc0, mr1, mc1) in &merges {
        let rs: Vec<usize> = (mr0.max(r0)..=mr1.min(r1)).filter_map(|r| row_at.get(&r).copied()).collect();
        let cs: Vec<usize> = (mc0.max(c0)..=mc1.min(c1)).filter_map(|c| col_at.get(&c).copied()).collect();
        if let (Some(&fr), Some(&fc)) = (rs.first(), cs.first())
            && (rs.len() > 1 || cs.len() > 1)
        {
            // The merged cell's content and format are the top left cell's (also when that cell
            // is outside the range).
            if (mr0 < r0 || mc0 < c0)
                && let Some(anchor) = raw.iter().find(|x| x.row == mr0 && x.col == mc0)
                && let Some(slot) = t.cells.get_mut(fr).and_then(|row| row.get_mut(fc))
            {
                let s = styles.xfs.get(anchor.xf).map(|x| x.0.clone()).unwrap_or_default();
                slot.style = t.styles.iter().position(|x| *x == s).unwrap_or(slot.style);
            }
            t.merges.push((fr, fc, rs.len(), cs.len()));
        }
    }
    t.col_pt = cols.iter().map(|c| Some(col_w.get(c).copied().unwrap_or(default_col))).collect();
    t.row_pt = rows.iter().map(|r| Some(row_h.get(r).copied().unwrap_or(default_row))).collect();
    let mut out_notes = Vec::new();
    if notes.no_value > 0 {
        out_notes
            .push(format!("{} formula cells have no value saved in the workbook (open and save it in Excel to calculate them).", notes.no_value));
    }
    if notes.hidden > 0 {
        out_notes.push(format!("{} hidden rows or columns are left out.", notes.hidden));
    }
    if notes.dashed {
        out_notes.push("Dashed and dotted cell borders are drawn solid.".into());
    }
    if truncated {
        out_notes.push(format!("Only the first {MAX_ROWS} rows and {MAX_COLS} columns are read."));
    }
    let range = format!("{}{}:{}{}", col_name(c0), r0 + 1, col_name(c1), r1 + 1);
    Ok(Opened { table: t, visible_rows: rows, visible_cols: cols, missing_results, sheet: chosen.0.clone(), range, sheets: names, notes: out_notes })
}

#[cfg(test)]
mod tests;
