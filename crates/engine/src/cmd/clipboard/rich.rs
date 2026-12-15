//! Spreadsheet cells with their formatting (UbotCAD Master V2 §C3 "RichTable"): what Excel,
//! Google Sheets and LibreOffice Calc put on the clipboard as HTML, or what an .xlsx file holds,
//! read into one model and turned into a TABLE whose cells keep their fill, text colour, font,
//! bold/italic/underline, alignment, wrapping, borders, merges, column widths and row heights.
//!
//! Why this exists: pasting from Excel used the tab-separated text and only the merges and column
//! widths of the HTML, so every pasted table lost its background, fonts, borders and layout (the
//! 25/11 feedback screenshots). On Windows the HTML read was also only the copied fragment, which
//! leaves out the `<style>` sheet where Excel defines the classes (`.xl65 {background:#FFFF00}`)
//! its cells name — see [`cf_html_document`].
//!
//! Sizes are kept in points as the source states them and scaled to drawing units only when the
//! table is made ([`to_table`]): 1 pt = 25.4/72 mm; a pixel is ¾ pt (CSS 96 dpi).

use std::collections::HashMap;

use cadcraft_color::{Color, Rgb};
use cadcraft_doc::{CellBorder, CellBorders, CellFormat, CellStyle, Lineweight, Table, TableCell, TableStyle, TextStyle};
use cadcraft_geom::{Vec2, Vec3};

use super::sheet::{MAX_COLS, MAX_ROWS};

/// Version of [`RichTable`]'s layout, kept with a table's provenance.
pub const SCHEMA_VERSION: u32 = 1;
/// Largest HTML read.
const MAX_HTML: usize = 32 << 20;
/// Distinct cell styles one pasted table may use; past this the rest share the closest style
/// (reported). AutoCAD itself lists a few dozen per table style.
pub const MAX_STYLES: usize = cadcraft_doc::MAX_CELL_STYLES;
/// The cap height of a TrueType face as a fraction of its point size (Arial 0.716, Times 0.662,
/// Calibri 0.644): a CAD text height is the height of capitals, a point size is the em.
pub const CAP: f64 = 0.7;
/// Excel's defaults: an 8.43-character column is 64 px (48 pt), a row 20 px (15 pt).
pub const DEFAULT_COL_PT: f64 = 48.0;
pub const DEFAULT_ROW_PT: f64 = 15.0;
pub const DEFAULT_FONT_PT: f64 = 11.0;
const PT_PER_PX: f64 = 0.75;
/// Millimetres per point.
pub const MM_PER_PT: f64 = 25.4 / 72.0;

/// Horizontal alignment. `General` is Excel's: numbers right, text left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HAlign {
    #[default]
    General,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VAlign {
    Top,
    Middle,
    #[default]
    Bottom,
}

/// One border edge: width in points (hundredths, so it hashes) and colour (`None`: automatic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Edge {
    pub width_cpt: u32,
    pub color: Option<Rgb>,
    pub double: bool,
}

impl Edge {
    pub fn width_pt(&self) -> f64 {
        f64::from(self.width_cpt) / 100.0
    }
}

/// A cell's formatting (C3 `Style`). Font size in hundredths of a point so styles hash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RichStyle {
    pub font_family: Option<String>,
    pub font_cpt: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// `None`: automatic (black on paper).
    pub color: Option<Rgb>,
    pub fill: Option<Rgb>,
    /// Top, right, bottom, left.
    pub borders: [Option<Edge>; 4],
    pub h_align: HAlign,
    pub v_align: VAlign,
    pub wrap: bool,
    /// Degrees, as Excel's `mso-rotate`.
    pub rotation: i32,
    pub number_format: Option<String>,
}

impl RichStyle {
    pub fn font_pt(&self) -> f64 {
        self.font_cpt.map_or(DEFAULT_FONT_PT, |c| f64::from(c) / 100.0)
    }
}

/// A run of text inside a cell with formatting of its own (`<b>`, `<font color>` in a cell).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub color: Option<Rgb>,
    pub font_family: Option<String>,
    pub font_pt: Option<f64>,
}

/// A cell (C3 `Cell`): the text shown, the value and formula the source gave, its style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichCell {
    /// The text as the spreadsheet shows it (formatted numbers, dates).
    pub display: String,
    /// Formatting runs of `display` when parts differ from the cell's style; empty: none.
    pub runs: Vec<Run>,
    /// The raw value when it differs from the display (Excel's `x:num`, an .xlsx value).
    pub raw: Option<String>,
    /// The source formula (`=SUM(A1:A3)`), kept as provenance: the table shows `display`.
    pub formula: Option<String>,
    pub numeric: bool,
    pub style: usize,
}

/// A merged range: first row, first column, rows, columns.
pub type Merge = (usize, usize, usize, usize);

/// Where the cells came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Text,
    ExcelHtml,
    SheetsHtml,
    CalcHtml,
    Html,
    Xlsx,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Text => "text",
            Source::ExcelHtml => "excel-html",
            Source::SheetsHtml => "google-sheets-html",
            Source::CalcHtml => "libreoffice-html",
            Source::Html => "html",
            Source::Xlsx => "xlsx",
        }
    }
}

/// The C3 RichTable: dense cells (at most [`MAX_ROWS`] × [`MAX_COLS`]), deduplicated styles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichTable {
    pub source: Source,
    pub cells: Vec<Vec<RichCell>>,
    pub merges: Vec<Merge>,
    /// Column widths and row heights in points; `None` where the source doesn't say.
    pub col_pt: Vec<Option<f64>>,
    pub row_pt: Vec<Option<f64>>,
    pub styles: Vec<RichStyle>,
    /// Rows or columns past the caps were left out.
    pub truncated: bool,
    /// Text overflowing into empty cells (`mso-ignore:colspan`) drawn as a merge.
    pub overflow_merges: usize,
    /// The spreadsheet row and column (0-based) of each row and column, when the source says
    /// (a workbook range, Excel's clipboard "Link"): source formulas are moved into the table by
    /// them. Empty: unknown, formulas are pasted as their values.
    pub sheet_rows: Vec<usize>,
    pub sheet_cols: Vec<usize>,
    /// The saved workbook the cells were copied from (Excel's `SourceURL`), offered as the link
    /// to make; never linked without the person's choice.
    pub source_file: Option<String>,
}

impl RichTable {
    pub fn rows(&self) -> usize {
        self.cells.len()
    }
    pub fn cols(&self) -> usize {
        self.cells.first().map_or(0, Vec::len)
    }
    pub fn cell(&self, r: usize, c: usize) -> Option<&RichCell> {
        self.cells.get(r).and_then(|row| row.get(c))
    }
    /// Excel omits its default white sheet and screen grid from clipboard HTML.
    /// Apply only to editable clipboard tables, before resolving shared borders.
    pub fn spreadsheet_defaults(&mut self) {
        if self.styles.is_empty() {
            self.styles.push(RichStyle::default());
        }
        for style in &mut self.styles {
            if style.fill.is_none() {
                style.fill = Some(Rgb(255, 255, 255));
                if style.color == Some(Rgb(255, 255, 255)) {
                    style.color = Some(Rgb(0, 0, 0));
                }
            }
            for edge in &mut style.borders {
                let border = edge.get_or_insert(Edge { width_cpt: 1, color: Some(Rgb(160, 165, 172)), double: false });
                border.color.get_or_insert(Rgb(0, 0, 0));
            }
        }
    }

    pub fn style(&self, i: usize) -> RichStyle {
        self.styles.get(i).cloned().unwrap_or_default()
    }
    /// Cells holding a formula.
    pub fn formulas(&self) -> usize {
        self.cells.iter().flatten().filter(|c| c.formula.is_some()).count()
    }
    /// Whether any cell has formatting beyond the default (a fill, a border, a colour…).
    pub fn has_formatting(&self) -> bool {
        self.styles.iter().any(|s| s.fill.is_some() || s.borders.iter().any(Option::is_some) || s.color.is_some() || s.bold || s.italic)
    }

    /// Dedup `st`, returning its index.
    pub fn intern(&mut self, st: RichStyle, index: &mut HashMap<RichStyle, usize>) -> usize {
        if let Some(i) = index.get(&st) {
            return *i;
        }
        self.styles.push(st.clone());
        let i = self.styles.len() - 1;
        index.insert(st, i);
        i
    }

    /// Plain cells from tab-separated text (no formatting).
    pub fn from_grid(cells: &[Vec<String>], truncated: bool) -> RichTable {
        let mut t = RichTable { source: Source::Text, truncated, styles: vec![RichStyle::default()], ..Default::default() };
        t.cells = cells
            .iter()
            .map(|row| row.iter().map(|s| RichCell { numeric: looks_numeric(s), display: s.clone(), ..Default::default() }).collect())
            .collect();
        let cols = t.cols();
        t.col_pt = vec![None; cols];
        t.row_pt = vec![None; t.rows()];
        t
    }
}

/// Whether `s` reads as a number (for `General` alignment).
pub fn looks_numeric(s: &str) -> bool {
    let t = s.trim().trim_end_matches('%').replace([',', ' ', '\u{a0}'], "");
    !t.is_empty() && t.parse::<f64>().is_ok_and(f64::is_finite)
}

// ---------------------------------------------------------------------------------------------
// CF_HTML

/// The whole HTML document of a Windows "HTML Format" clipboard entry (header `Version:0.9
/// StartHTML:… EndHTML:… StartFragment:…`). Readers that return only the fragment drop the
/// `<style>` sheet with Excel's cell classes. Text that has no such header is returned as is.
pub fn cf_html_document(raw: &[u8]) -> Option<String> {
    let raw = raw.split(|b| *b == 0).next().unwrap_or(raw);
    let head_len = raw.len().min(512);
    let head = String::from_utf8_lossy(raw.get(..head_len)?);
    let field = |key: &str| -> Option<usize> {
        let at = head.find(key)? + key.len();
        let digits: String = head.get(at..)?.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let (start, end) = match (field("StartHTML:"), field("EndHTML:")) {
        (Some(s), Some(e)) if s < e && e <= raw.len() => (s, e),
        (Some(s), _) if s < raw.len() => (s, raw.len()),
        _ => match (field("StartFragment:"), field("EndFragment:")) {
            (Some(s), Some(e)) if s < e && e <= raw.len() => (s, e),
            _ if head.starts_with("Version:") => return None,
            _ => (0, raw.len()),
        },
    };
    Some(String::from_utf8_lossy(raw.get(start..end)?).into_owned())
}

// ---------------------------------------------------------------------------------------------
// CSS

/// CSS declarations of a `style` attribute or rule body, property names lower-cased.
pub fn declarations(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for decl in split_outside_quotes(text, ';') {
        let Some((k, v)) = decl.split_once(':') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim().trim_end_matches("!important").trim().to_string();
        if !k.is_empty() && k.len() < 64 && v.len() < 512 {
            out.push((k, v));
        }
    }
    out
}

/// `text` split at `sep` outside single and double quotes.
fn split_outside_quotes(text: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == sep => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            None => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// A style sheet: rules by lower-cased simple selector (`td`, `.xl65`, `td.xl65`, `tr`).
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    rules: HashMap<String, Vec<(String, String)>>,
}

impl Sheet {
    /// Every `<style>` element of `html`.
    pub fn from_html(html: &str) -> Sheet {
        let mut s = Sheet::default();
        let lower = html.to_ascii_lowercase();
        let mut from = 0;
        while let Some(i) = lower.get(from..).and_then(|t| t.find("<style")) {
            let open = from + i;
            let Some(gt) = lower.get(open..).and_then(|t| t.find('>')) else { break };
            let body_at = open + gt + 1;
            let end = lower.get(body_at..).and_then(|t| t.find("</style")).map_or(lower.len(), |e| body_at + e);
            if let Some(css) = html.get(body_at..end) {
                s.add(css);
            }
            from = end;
        }
        s
    }

    /// Add rules from CSS text (comments and at-rules skipped).
    pub fn add(&mut self, css: &str) {
        let mut text = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(i) = rest.find("/*") {
            text.push_str(rest.get(..i).unwrap_or(""));
            rest = rest.get(i + 2..).and_then(|r| r.find("*/").and_then(|e| r.get(e + 2..))).unwrap_or("");
        }
        text.push_str(rest);
        let text = text.replace("<!--", " ").replace("-->", " ");
        let mut rest = text.as_str();
        while let Some(open) = rest.find('{') {
            let selectors = rest.get(..open).unwrap_or("").trim();
            let after = rest.get(open + 1..).unwrap_or("");
            let close = after.find('}').unwrap_or(after.len());
            let body = after.get(..close).unwrap_or("");
            rest = after.get(close + 1..).unwrap_or("");
            if selectors.starts_with('@') {
                // `@page { … }`: nothing for cells (nested blocks don't occur in clipboard CSS).
                continue;
            }
            let decls = declarations(body);
            for sel in selectors.split(',') {
                let sel = sel.trim().to_ascii_lowercase();
                if !sel.is_empty() && sel.len() < 128 && self.rules.len() < 100_000 {
                    self.rules.entry(sel).or_default().extend(decls.iter().cloned());
                }
            }
        }
    }

    fn rule(&self, sel: &str) -> &[(String, String)] {
        self.rules.get(sel).map_or(&[], Vec::as_slice)
    }
}

/// A CSS colour (`#FF0`, `#FFFF00`, `rgb(…)`, a name); `None` for `auto`/`windowtext`, which mean
/// automatic, or what isn't a colour.
pub fn css_color(v: &str) -> Option<Rgb> {
    let v = v.trim().trim_matches('"').to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let hex: String = hex.chars().take_while(char::is_ascii_hexdigit).collect();
        let n = u32::from_str_radix(&hex, 16).ok()?;
        return match hex.len() {
            3 => Some(Rgb(((n >> 8) & 0xF) as u8 * 17, ((n >> 4) & 0xF) as u8 * 17, (n & 0xF) as u8 * 17)),
            6 => Some(Rgb::from_u32(n)),
            8 => Some(Rgb::from_u32(n >> 8)),
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")) {
        let nums: Vec<f64> =
            args.trim_end_matches(')').split([',', ' ', '/']).filter(|s| !s.is_empty()).filter_map(|s| s.trim().parse().ok()).collect();
        if let [r, g, b, ..] = nums.as_slice() {
            if nums.get(3).is_some_and(|a| *a <= 0.0) {
                return None;
            }
            let c = |x: f64| x.clamp(0.0, 255.0).round() as u8;
            return Some(Rgb(c(*r), c(*g), c(*b)));
        }
        return None;
    }
    let named = match v.as_str() {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "lime" => 0x00FF00,
        "green" => 0x008000,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "gray" | "grey" => 0x808080,
        "silver" => 0xC0C0C0,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "orange" => 0xFFA500,
        _ => return None,
    };
    Some(Rgb::from_u32(named))
}

/// A CSS length in points (`11.0pt`, `15px`, `.5pt`, `1in`, `2mm`); a bare number is pixels, as
/// HTML attributes give them.
pub fn css_length_pt(v: &str) -> Option<f64> {
    let v = v.trim().trim_matches('"').to_ascii_lowercase();
    let num_end = v.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(v.len());
    let n: f64 = v.get(..num_end)?.parse().ok()?;
    let unit = v.get(num_end..)?.trim();
    let pt = match unit {
        "pt" => n,
        "px" | "" => n * PT_PER_PX,
        "in" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "em" => n * DEFAULT_FONT_PT,
        _ => return None,
    };
    (0.0..1e6).contains(&pt).then_some(pt)
}

/// A border declaration (`.5pt solid windowtext`, `1px solid #000000`, `thin`, `none`).
/// `Some(None)`: explicitly no border.
fn css_border(v: &str) -> Option<Option<Edge>> {
    let lower = v.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower == "none" || lower == "0" || lower.contains("hidden") || lower.starts_with("none ") {
        return Some(None);
    }
    let mut width: Option<f64> = None;
    let mut color: Option<Rgb> = None;
    let mut style_seen = false;
    let mut double = false;
    for part in split_outside_quotes(&lower, ' ') {
        let p = part.trim();
        match p {
            "" => {}
            "solid" | "dashed" | "dotted" | "hairline" | "dot-dash" | "dot-dot-dash" | "groove" | "ridge" | "inset" | "outset" => style_seen = true,
            "double" => {
                style_seen = true;
                double = true;
            }
            "none" => return Some(None),
            "thin" => width = Some(0.5),
            "medium" => width = Some(1.0),
            "thick" => width = Some(1.5),
            "windowtext" | "auto" => {}
            _ => {
                if let Some(w) = css_length_pt(p).filter(|_| p.starts_with(|c: char| c.is_ascii_digit() || c == '.')) {
                    width = Some(w);
                } else if let Some(c) = css_color(p) {
                    color = Some(c);
                }
            }
        }
    }
    if width == Some(0.0) {
        return Some(None);
    }
    if width.is_none() && !style_seen && color.is_none() {
        return None;
    }
    let w = width.unwrap_or(0.5).clamp(0.05, 20.0);
    Some(Some(Edge { width_cpt: (w * 100.0).round() as u32, color: color.filter(|c| c.to_u32() != 0), double }))
}

/// Apply declarations to `st`. `numeric` doesn't change here (it is the cell's).
fn apply(st: &mut RichStyle, decls: &[(String, String)]) {
    for (k, v) in decls {
        let lv = v.to_ascii_lowercase();
        match k.as_str() {
            "font-family" => {
                let first = split_outside_quotes(v, ',').into_iter().next().unwrap_or_default();
                let fam = first.trim().trim_matches(['"', '\'']).trim().to_string();
                if !fam.is_empty() && fam.len() < 128 && !is_generic_family(&fam) {
                    st.font_family = Some(fam);
                }
            }
            "font-size" => {
                if let Some(pt) = css_length_pt(v).filter(|p| *p > 0.5 && *p < 1000.0) {
                    st.font_cpt = Some((pt * 100.0).round() as u32);
                }
            }
            "font-weight" => st.bold = lv == "bold" || lv == "bolder" || lv.parse::<u32>().is_ok_and(|w| w >= 600),
            "font-style" => st.italic = lv.contains("italic") || lv.contains("oblique"),
            "text-decoration" | "text-decoration-line" => {
                st.underline = lv.contains("underline");
                st.strike = lv.contains("line-through");
            }
            "text-underline-style" => st.underline = lv != "none",
            "color" => st.color = css_color(v).filter(|c| c.to_u32() != 0),
            "background" | "background-color" => {
                if lv == "none" || lv == "transparent" {
                    st.fill = None;
                } else if let Some(c) = lv.split_whitespace().find_map(css_color) {
                    st.fill = Some(c);
                }
            }
            "mso-pattern" => {
                // `mso-pattern:auto none` / `black none`: a solid fill (the background colour). Other
                // patterns keep the background colour as an approximation.
            }
            "text-align" => {
                st.h_align = match lv.as_str() {
                    "left" | "start" | "justify" | "fill" => HAlign::Left,
                    "center" | "centre" | "center-across" | "centre-across" => HAlign::Center,
                    "right" | "end" => HAlign::Right,
                    _ => HAlign::General,
                }
            }
            "vertical-align" => {
                st.v_align = match lv.as_str() {
                    "top" | "text-top" => VAlign::Top,
                    "middle" | "center" | "centre" => VAlign::Middle,
                    "bottom" | "baseline" | "text-bottom" => VAlign::Bottom,
                    _ => st.v_align,
                }
            }
            "white-space" => st.wrap = !(lv.contains("nowrap") || lv == "pre"),
            "word-wrap" | "overflow-wrap" => {
                if lv == "break-word" || lv == "anywhere" {
                    st.wrap = true;
                }
            }
            "mso-rotate" => st.rotation = lv.parse::<i32>().unwrap_or(0).clamp(-90, 255),
            "mso-number-format" => {
                let f = v.trim().trim_matches(['"', '\'']).replace('\\', "");
                st.number_format = (!f.is_empty() && f.len() < 128 && f != "General").then_some(f);
            }
            "border" => {
                if let Some(e) = css_border(v) {
                    st.borders = [e; 4];
                }
            }
            "border-top" | "border-right" | "border-bottom" | "border-left" => {
                if let Some(e) = css_border(v) {
                    let i = match k.as_str() {
                        "border-top" => 0,
                        "border-right" => 1,
                        "border-bottom" => 2,
                        _ => 3,
                    };
                    if let Some(b) = st.borders.get_mut(i) {
                        *b = e;
                    }
                }
            }
            // Rare in clipboard HTML; a style "none" clears the borders.
            "border-style" if lv.trim() == "none" => st.borders = [None; 4],
            _ => {}
        }
    }
}

fn is_generic_family(f: &str) -> bool {
    matches!(f.to_ascii_lowercase().as_str(), "sans-serif" | "serif" | "monospace" | "cursive" | "fantasy" | "system-ui" | "inherit" | "initial")
}

// ---------------------------------------------------------------------------------------------
// HTML

/// The value of attribute `name` (lower case) in tag text `tag`, quoted or not; `Some("")` for an
/// attribute without a value (`x:num`).
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower.get(from..).and_then(|t| t.find(name)) {
        let at = from + i;
        from = at + name.len();
        if !lower.get(..at).and_then(|t| t.chars().next_back()).is_some_and(char::is_whitespace) {
            continue;
        }
        let after = lower.get(from..).unwrap_or("");
        let next = after.chars().next();
        if next.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':' || c == '_') {
            continue;
        }
        let trimmed = after.trim_start();
        let Some(rest) = trimmed.strip_prefix('=') else { return Some("") };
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

/// HTML character references decoded.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(rest.get(..i).unwrap_or(""));
        let tail = rest.get(i..).unwrap_or("");
        let end = tail.find(';').filter(|e| *e <= 12);
        let decoded = end.and_then(|e| {
            let name = tail.get(1..e)?;
            let c = if let Some(num) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(num, 16).ok().and_then(char::from_u32)
            } else if let Some(num) = name.strip_prefix('#') {
                num.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    "ndash" => Some('–'),
                    "mdash" => Some('—'),
                    "deg" => Some('°'),
                    "plusmn" => Some('±'),
                    "times" => Some('×'),
                    "divide" => Some('÷'),
                    "copy" => Some('©'),
                    "reg" => Some('®'),
                    "euro" => Some('€'),
                    "middot" => Some('·'),
                    "sup2" => Some('²'),
                    "sup3" => Some('³'),
                    "frac12" => Some('½'),
                    "hellip" => Some('…'),
                    "laquo" => Some('«'),
                    "raquo" => Some('»'),
                    _ => None,
                }
            };
            c.map(|c| (c, e + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(if c == '\u{a0}' { ' ' } else { c });
                rest = tail.get(len..).unwrap_or("");
            }
            None => {
                out.push('&');
                rest = tail.get(1..).unwrap_or("");
            }
        }
    }
    out.push_str(rest);
    out
}

/// Inline formatting open inside a cell.
#[derive(Clone, Debug, Default)]
struct Inline {
    tag: String,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<Rgb>,
    font_family: Option<String>,
    font_pt: Option<f64>,
}

/// A cell being read.
struct Open {
    row: usize,
    col: usize,
    style: RichStyle,
    raw: Option<String>,
    formula: Option<String>,
    numeric: bool,
    runs: Vec<Run>,
    stack: Vec<Inline>,
    /// Whitespace seen and not yet written (HTML collapses it).
    space: bool,
}

impl Open {
    fn current(&self) -> Run {
        let mut r = Run::default();
        for i in &self.stack {
            r.bold = i.bold.or(r.bold);
            r.italic = i.italic.or(r.italic);
            r.underline = i.underline.or(r.underline);
            r.strike = i.strike.or(r.strike);
            r.color = i.color.or(r.color);
            r.font_family = i.font_family.clone().or(r.font_family);
            r.font_pt = i.font_pt.or(r.font_pt);
        }
        r
    }
    fn push_text(&mut self, text: &str) {
        let mut add = String::new();
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                self.space = true;
                continue;
            }
            let at_start = self.runs.iter().all(|r| r.text.is_empty()) && add.is_empty();
            let after_break = add.ends_with('\n') || (add.is_empty() && self.runs.last().is_some_and(|r| r.text.ends_with('\n')));
            if self.space && !at_start && !after_break {
                add.push(' ');
            }
            self.space = false;
            add.push(if c == '\u{a0}' { ' ' } else { c });
        }
        self.append(&add);
    }
    fn push_break(&mut self) {
        self.space = false;
        self.append("\n");
    }
    fn append(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let cur = self.current();
        match self.runs.last_mut() {
            Some(last) if Run { text: String::new(), ..last.clone() } == cur => last.text.push_str(s),
            _ => self.runs.push(Run { text: s.to_string(), ..cur }),
        }
    }
}

/// Which spreadsheet wrote `html`.
fn source_of(lower: &str) -> Source {
    // Google Sheets also writes an `mso-` rule (for `<br>`), so it is recognised first.
    if lower.contains("google-sheets-html-origin") || lower.contains("data-sheets-") {
        Source::SheetsHtml
    } else if lower.contains("urn:schemas-microsoft-com:office:excel") || lower.contains("x:str") || lower.contains("mso-") {
        Source::ExcelHtml
    } else if lower.contains("libreoffice") || lower.contains("openoffice") || lower.contains("sdval=") || lower.contains("sdnum=") {
        Source::CalcHtml
    } else {
        Source::Html
    }
}

/// The first table in clipboard `html` (a whole document or only its fragment), with formatting.
/// `None` when it has no table cells.
pub fn from_html(html: &str) -> Option<RichTable> {
    if html.len() > MAX_HTML {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    if !lower.contains("<td") && !lower.contains("<th") {
        return None;
    }
    let source = source_of(&lower);
    let sheet = Sheet::from_html(html);
    // The table: from its `<table>` (or the fragment) to its end; nested tables are skipped.
    let start = lower.find("<table").unwrap_or(0);
    let mut out = RichTable { source, ..Default::default() };
    let mut index: HashMap<RichStyle, usize> = HashMap::new();
    let base = {
        let mut b = RichStyle::default();
        apply(&mut b, sheet.rule("td"));
        b
    };
    let mut table_style = base.clone();
    let mut row_style = base.clone();
    let mut covered: Vec<Vec<bool>> = Vec::new();
    let mut row: Option<usize> = None;
    let mut col = 0usize;
    let mut col_pt: Vec<Option<f64>> = Vec::new();
    let mut row_pt: Vec<Option<f64>> = Vec::new();
    let mut open: Option<Open> = None;
    let mut grid: Vec<Vec<Option<RichCell>>> = Vec::new();
    let mut overflow: Vec<Merge> = Vec::new();
    // A fragment without its `<table>` (what some readers return) is the table's inside.
    let mut depth = usize::from(!lower.contains("<table"));
    let mut in_style = false;
    let mut i = start;
    let finish = |open: Option<Open>, grid: &mut Vec<Vec<Option<RichCell>>>, out: &mut RichTable, index: &mut HashMap<RichStyle, usize>| {
        let Some(o) = open else { return };
        let mut runs = o.runs;
        // Trailing line breaks and spaces are layout, not content.
        while let Some(last) = runs.last_mut() {
            let t = last.text.trim_end().to_string();
            if t.is_empty() {
                runs.pop();
            } else {
                last.text = t;
                break;
            }
        }
        let display: String = runs.iter().map(|r| r.text.as_str()).collect();
        let numeric = o.numeric || (o.raw.is_none() && looks_numeric(&display));
        let plain = runs.iter().all(|r| Run { text: String::new(), ..r.clone() } == Run::default());
        let style = out.intern(o.style, index);
        let cell = RichCell { display, runs: if plain { Vec::new() } else { runs }, raw: o.raw, formula: o.formula, numeric, style };
        if grid.len() <= o.row {
            grid.resize_with(o.row + 1, Vec::new);
        }
        if let Some(r) = grid.get_mut(o.row) {
            if r.len() <= o.col {
                r.resize_with(o.col + 1, || None);
            }
            if let Some(slot) = r.get_mut(o.col) {
                *slot = Some(cell);
            }
        }
    };
    while i < lower.len() {
        let Some(lt) = lower.get(i..).and_then(|t| t.find('<')) else {
            if let (Some(o), Some(text)) = (open.as_mut(), html.get(i..)) {
                o.push_text(&decode_entities(text));
            }
            break;
        };
        let at = i + lt;
        if let (Some(o), Some(text)) = (open.as_mut(), html.get(i..at))
            && depth == 1
            && !in_style
        {
            o.push_text(&decode_entities(text));
        }
        // Comments (`<!--StartFragment-->`) are skipped whole.
        if lower.get(at..).is_some_and(|t| t.starts_with("<!--")) {
            i = lower.get(at..).and_then(|t| t.find("-->")).map_or(lower.len(), |e| at + e + 3);
            continue;
        }
        let close = lower.get(at..).and_then(|t| t.find('>')).map_or(lower.len(), |g| at + g);
        let (Some(tag), Some(tag_lower)) = (html.get(at..close), lower.get(at + 1..close)) else { break };
        i = (close + 1).min(lower.len());
        let closing = tag_lower.starts_with('/');
        let name: String = tag_lower.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':').collect();
        // Style sheets were read above; scripts are never run and their text isn't cell text.
        if name == "style" || name == "script" || name == "title" {
            in_style = !closing;
            continue;
        }
        if in_style {
            continue;
        }
        match (name.as_str(), closing) {
            ("table", false) => {
                depth += 1;
                if depth == 1 {
                    apply(&mut table_style, sheet.rule("table"));
                    if let Some(st) = attr(tag, "style") {
                        // Only the font of a table's own style reaches its cells.
                        let decls: Vec<_> = declarations(st).into_iter().filter(|(k, _)| k.starts_with("font") || k == "color").collect();
                        apply(&mut table_style, &decls);
                    }
                }
            }
            ("table", true) => {
                if depth == 1 {
                    finish(open.take(), &mut grid, &mut out, &mut index);
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            _ if depth > 1 => {}
            ("col", false) => {
                let span = attr(tag, "span").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_COLS);
                let w = attr(tag, "style")
                    .and_then(|s| declarations(s).into_iter().rev().find(|(k, _)| k == "width").and_then(|(_, v)| css_length_pt(&v)))
                    .or_else(|| attr(tag, "width").and_then(css_length_pt));
                for _ in 0..span {
                    if col_pt.len() < MAX_COLS {
                        col_pt.push(w);
                    }
                }
            }
            ("tr", false) => {
                finish(open.take(), &mut grid, &mut out, &mut index);
                let r = row.map_or(0, |r| r + 1);
                if r >= MAX_ROWS {
                    out.truncated = true;
                    break;
                }
                row = Some(r);
                col = 0;
                row_style = table_style.clone();
                let decls = attr(tag, "style").map(declarations).unwrap_or_default();
                let h = decls
                    .iter()
                    .rev()
                    .find(|(k, _)| k == "height")
                    .and_then(|(_, v)| css_length_pt(v))
                    .or_else(|| attr(tag, "height").and_then(css_length_pt));
                if row_pt.len() <= r {
                    row_pt.resize(r + 1, None);
                }
                if let Some(slot) = row_pt.get_mut(r) {
                    *slot = h.filter(|h| *h > 0.0);
                }
                apply(&mut row_style, sheet.rule("tr"));
                if let Some(cls) = attr(tag, "class") {
                    for c in cls.split_whitespace() {
                        apply(&mut row_style, sheet.rule(&format!(".{}", c.to_ascii_lowercase())));
                    }
                }
                let font_only: Vec<_> = decls.into_iter().filter(|(k, _)| k != "height").collect();
                apply(&mut row_style, &font_only);
            }
            ("td" | "th", false) => {
                finish(open.take(), &mut grid, &mut out, &mut index);
                let r = *row.get_or_insert(0);
                if row_pt.len() <= r {
                    row_pt.resize(r + 1, None);
                }
                let taken = |covered: &Vec<Vec<bool>>, c: usize| covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(false);
                while taken(&covered, col) {
                    col += 1;
                }
                if col >= MAX_COLS {
                    out.truncated = true;
                    continue;
                }
                let inline = attr(tag, "style").map(declarations).unwrap_or_default();
                let ignore_colspan = inline.iter().any(|(k, v)| k == "mso-ignore" && v.to_ascii_lowercase().contains("colspan"));
                let cs = attr(tag, "colspan").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_COLS);
                let rs = attr(tag, "rowspan").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_ROWS);
                // Style: inherited, presentational attributes, the sheet's rules, the element's own.
                let mut st = row_style.clone();
                if name == "th" {
                    st.bold = true;
                    st.h_align = HAlign::Center;
                }
                if let Some(bg) = attr(tag, "bgcolor").and_then(css_color) {
                    st.fill = Some(bg);
                }
                if let Some(a) = attr(tag, "valign") {
                    apply(&mut st, &[("vertical-align".to_string(), a.to_string())]);
                }
                apply(&mut st, sheet.rule(&name));
                if let Some(cls) = attr(tag, "class") {
                    for c in cls.split_whitespace() {
                        let c = c.to_ascii_lowercase();
                        apply(&mut st, sheet.rule(&format!(".{c}")));
                        apply(&mut st, sheet.rule(&format!("{name}.{c}")));
                    }
                }
                apply(&mut st, &inline);
                // `align=` is a presentational hint: Excel writes it where its class says
                // `general` (a number shown right-aligned), LibreOffice for every alignment.
                if st.h_align == HAlign::General
                    && let Some(a) = attr(tag, "align")
                {
                    apply(&mut st, &[("text-align".to_string(), a.to_string())]);
                }
                // Some spreadsheet apps specify widths on cells instead of a colgroup.
                if cs == 1
                    && col < MAX_COLS
                    && col_pt.get(col).copied().flatten().is_none()
                    && let Some(w) = inline
                        .iter()
                        .rev()
                        .find(|(k, _)| k == "width")
                        .and_then(|(_, v)| css_length_pt(v))
                        .or_else(|| attr(tag, "width").and_then(css_length_pt))
                    && w.is_finite()
                    && w > 0.0
                {
                    if col_pt.len() <= col {
                        col_pt.resize(col + 1, None);
                    }
                    col_pt[col] = Some(w);
                }
                if row_pt.get(r).copied().flatten().is_none()
                    && let Some(h) = inline
                        .iter()
                        .rev()
                        .find(|(k, _)| k == "height")
                        .and_then(|(_, v)| css_length_pt(v))
                        .or_else(|| attr(tag, "height").and_then(css_length_pt))
                    && rs == 1
                    && let Some(slot) = row_pt.get_mut(r)
                {
                    *slot = Some(h);
                }
                let raw = attr(tag, "x:num")
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
                    .or_else(|| attr(tag, "data-sheets-value").and_then(sheets_value))
                    .or_else(|| attr(tag, "sdval").map(str::to_string));
                let numeric = attr(tag, "x:num").is_some() || attr(tag, "sdval").is_some();
                let formula = attr(tag, "x:fmla").or_else(|| attr(tag, "data-sheets-formula")).map(decode_entities).filter(|f| !f.is_empty());
                let (span_r, span_c) = if ignore_colspan { (1, 1) } else { (rs, cs) };
                if span_r > 1 || span_c > 1 {
                    out.merges.push((r, col, span_r, span_c));
                } else if ignore_colspan && cs > 1 {
                    overflow.push((r, col, 1, cs));
                }
                for rr in r..(r + span_r).min(MAX_ROWS) {
                    if covered.len() <= rr {
                        covered.resize(rr + 1, Vec::new());
                    }
                    let to = (col + span_c).min(MAX_COLS);
                    if let Some(v) = covered.get_mut(rr) {
                        if v.len() < to {
                            v.resize(to, false);
                        }
                        v.iter_mut().take(to).skip(col).for_each(|x| *x = true);
                    }
                }
                open = Some(Open { row: r, col, style: st, raw, formula, numeric, runs: Vec::new(), stack: Vec::new(), space: false });
                // Overflowing text: the cells it runs over are empty cells of the grid.
                col += if ignore_colspan { 1 } else { span_c };
                if ignore_colspan && cs > 1 {
                    // Excel writes one <td> for the overflowing cell and its empty neighbours.
                    for k in 1..cs {
                        let mut empty_style = row_style.clone();
                        apply(&mut empty_style, sheet.rule(&name));
                        let si = out.intern(empty_style, &mut index);
                        if grid.len() <= r {
                            grid.resize_with(r + 1, Vec::new);
                        }
                        if let Some(gr) = grid.get_mut(r) {
                            let c = col - 1 + k;
                            if c < MAX_COLS {
                                if gr.len() <= c {
                                    gr.resize_with(c + 1, || None);
                                }
                                if let Some(slot) = gr.get_mut(c) {
                                    *slot = Some(RichCell { style: si, ..Default::default() });
                                }
                            }
                        }
                    }
                    col += cs - 1;
                }
            }
            ("td" | "th", true) => finish(open.take(), &mut grid, &mut out, &mut index),
            ("br", _) => {
                if let Some(o) = open.as_mut() {
                    o.push_break();
                }
            }
            ("p" | "div", true) => {
                if let Some(o) = open.as_mut()
                    && o.runs.iter().any(|r| !r.text.is_empty())
                {
                    o.push_break();
                }
            }
            (inline_tag @ ("b" | "strong" | "i" | "em" | "u" | "s" | "strike" | "del" | "font" | "span" | "sup" | "sub"), false) => {
                if let Some(o) = open.as_mut() {
                    let mut f = Inline { tag: inline_tag.to_string(), ..Default::default() };
                    match inline_tag {
                        "b" | "strong" => f.bold = Some(true),
                        "i" | "em" => f.italic = Some(true),
                        "u" => f.underline = Some(true),
                        "s" | "strike" | "del" => f.strike = Some(true),
                        _ => {}
                    }
                    if inline_tag == "font" {
                        f.color = attr(tag, "color").and_then(css_color);
                        f.font_family = attr(tag, "face").map(|s| s.split(',').next().unwrap_or("").trim().to_string()).filter(|s| !s.is_empty());
                    }
                    if let Some(st) = attr(tag, "style") {
                        let mut tmp = RichStyle { color: None, ..Default::default() };
                        let decls = declarations(st);
                        apply(&mut tmp, &decls);
                        for (k, _) in &decls {
                            match k.as_str() {
                                "font-weight" => f.bold = Some(tmp.bold),
                                "font-style" => f.italic = Some(tmp.italic),
                                "text-decoration" | "text-decoration-line" => {
                                    f.underline = Some(tmp.underline);
                                    f.strike = Some(tmp.strike);
                                }
                                "color" => f.color = tmp.color.or(Some(Rgb(0, 0, 0))),
                                "font-family" => f.font_family = tmp.font_family.clone(),
                                "font-size" => f.font_pt = tmp.font_cpt.map(|c| f64::from(c) / 100.0),
                                _ => {}
                            }
                        }
                    }
                    if o.stack.len() < 64 {
                        o.stack.push(f);
                    }
                }
            }
            (inline_tag @ ("b" | "strong" | "i" | "em" | "u" | "s" | "strike" | "del" | "font" | "span" | "sup" | "sub"), true) => {
                if let Some(o) = open.as_mut()
                    && let Some(pos) = o.stack.iter().rposition(|f| f.tag == inline_tag)
                {
                    o.stack.truncate(pos);
                }
            }
            _ => {}
        }
    }
    finish(open.take(), &mut grid, &mut out, &mut index);
    // The grid: rows padded to the widest, cells a merge covers empty with their anchor's style
    // (Excel writes nothing for them).
    let rows = grid.len().max(covered.len()).min(MAX_ROWS);
    let cols = grid.iter().map(Vec::len).chain(covered.iter().map(Vec::len)).max().unwrap_or(0).min(MAX_COLS);
    if rows == 0 || cols == 0 {
        return None;
    }
    let default_style = out.intern(base, &mut index);
    let mut cells: Vec<Vec<RichCell>> = (0..rows)
        .map(|r| {
            (0..cols)
                .map(|c| grid.get(r).and_then(|g| g.get(c)).cloned().flatten().unwrap_or(RichCell { style: default_style, ..Default::default() }))
                .collect()
        })
        .collect();
    for &(r, c, rs, cs) in &out.merges {
        let anchor_style = cells.get(r).and_then(|row| row.get(c)).map_or(default_style, |x| x.style);
        for (rr, row) in cells.iter_mut().enumerate().skip(r).take(rs) {
            for (cc, cell) in row.iter_mut().enumerate().skip(c).take(cs) {
                if (rr, cc) != (r, c) {
                    cell.style = anchor_style;
                }
            }
        }
    }
    // Overflowing text with no border between it and the empty cells it covers reads best as a
    // merge (a title over several columns); with borders between them it stays in its cell.
    for (r, c, _, cs) in overflow {
        let cs = cs.min(cols.saturating_sub(c));
        let inner_borders = (c..c + cs).any(|cc| {
            let st = cells.get(r).and_then(|row| row.get(cc)).map(|x| out.style(x.style)).unwrap_or_default();
            (cc > c && st.borders[3].is_some()) || (cc + 1 < c + cs && st.borders[1].is_some())
        });
        let others_empty = (c + 1..c + cs).all(|cc| cells.get(r).and_then(|row| row.get(cc)).is_none_or(|x| x.display.is_empty()));
        if cs > 1 && !inner_borders && others_empty && !out.merges.iter().any(|m| m.0 <= r && r < m.0 + m.2 && m.1 < c + cs && c < m.1 + m.3) {
            out.merges.push((r, c, 1, cs));
            out.overflow_merges += 1;
        }
    }
    out.merges.retain(|&(r, c, rs, cs)| r < rows && c < cols && rs >= 1 && cs >= 1);
    for m in &mut out.merges {
        m.2 = m.2.min(rows - m.0);
        m.3 = m.3.min(cols - m.1);
    }
    col_pt.resize(cols, None);
    row_pt.resize(rows, None);
    out.cells = cells;
    out.col_pt = col_pt;
    out.row_pt = row_pt;
    Some(out)
}

/// Google Sheets' `data-sheets-value` JSON (`{"1":3,"3":12.5}`): its number, as text.
fn sheets_value(v: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(&decode_entities(v)).ok()?;
    json.get("3").and_then(serde_json::Value::as_f64).map(|n| n.to_string())
}

/// `html` when its grid matches the tab-separated text's size (the same selection), else the
/// text with no formatting: a page's HTML may describe something else.
pub fn from_clipboard(text: &str, html: Option<&str>) -> RichTable {
    let tsv = super::sheet::parse_tsv(text);
    let rows = tsv.cells.len();
    let cols = tsv.cells.first().map_or(0, Vec::len);
    if let Some(mut rt) = html.and_then(from_html) {
        // Excel's text ends rows the HTML has at the end; empty text cells may be trimmed.
        // Otherwise the grid may differ only in trailing empty rows or columns of the text.
        if (rt.rows() >= rows && rt.cols() == cols)
            || rows == 0
            || text.trim().is_empty()
            || (rt.rows() >= rows && rt.cols() >= cols && rt.cols() <= cols + 1)
        {
            if let Some(html) = html {
                let (origin, file) = source_marks(html);
                if let Some((r, c)) = origin {
                    rt.sheet_rows = (r..r.saturating_add(rt.rows())).collect();
                    rt.sheet_cols = (c..c.saturating_add(rt.cols())).collect();
                }
                rt.source_file = file;
            }
            return rt;
        }
    }
    RichTable::from_grid(&tsv.cells, tsv.truncated)
}

/// Marks a host puts before the clipboard's HTML document: where the copied cells start on their
/// sheet (from Excel's "Link" clipboard entry) and the saved workbook (the HTML's `SourceURL`).
const ORIGIN_MARK: &str = "<!--ubotcad-origin ";
const SOURCE_MARK: &str = "<!--ubotcad-source ";

/// The clipboard's whole "HTML Format" entry as a document ([`cf_html_document`]) with Excel's
/// "Link" entry (`Excel<NUL><book><NUL>R3C2:R10C6<NUL>`) and the header's `SourceURL` kept as marks, so a
/// paste can move the source formulas into the table and offer the workbook as its link.
pub fn cf_html_with_source(raw: &[u8], link: Option<&[u8]>) -> Option<String> {
    let doc = cf_html_document(raw)?;
    let mut out = String::new();
    let item = link.and_then(|l| l.split(|b| *b == 0).nth(2)).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or("");
    if let Some((r, c)) = r1c1(item.split(':').next().unwrap_or("")) {
        out.push_str(&format!("{ORIGIN_MARK}R{}C{}-->", r + 1, c + 1));
    }
    let head = String::from_utf8_lossy(raw.get(..raw.len().min(1024)).unwrap_or(raw)).into_owned();
    if let Some(url) = head.lines().find_map(|l| l.strip_prefix("SourceURL:")).map(str::trim)
        && url.len() < 2048
        && !url.contains("--")
        && !url.contains('>')
    {
        out.push_str(&format!("{SOURCE_MARK}{url}-->"));
    }
    out.push_str(&doc);
    Some(out)
}

/// `R3C2` → (2, 1), 0-based.
fn r1c1(s: &str) -> Option<(usize, usize)> {
    let rest = s.trim().strip_prefix(['R', 'r'])?;
    let (r, c) = rest.split_once(['C', 'c'])?;
    let (r, c): (usize, usize) = (r.parse().ok()?, c.parse().ok()?);
    (r >= 1 && c >= 1 && r <= 1_048_576 && c <= 16_384).then(|| (r - 1, c - 1))
}

/// The marks at the start of `html`: the copied cells' first sheet row and column, and the local
/// workbook file they came from.
fn source_marks(html: &str) -> (Option<(usize, usize)>, Option<String>) {
    let (mut origin, mut file) = (None, None);
    let mut rest = html;
    loop {
        if let Some(r) = rest.strip_prefix(ORIGIN_MARK) {
            let Some((v, after)) = r.split_once("-->") else { break };
            origin = r1c1(v);
            rest = after;
        } else if let Some(r) = rest.strip_prefix(SOURCE_MARK) {
            let Some((v, after)) = r.split_once("-->") else { break };
            file = local_file_of_url(v.trim());
            rest = after;
        } else {
            break;
        }
    }
    (origin, file)
}

/// A `file:///C:/…` URL's local path (percent-decoded); `None` for any other kind (web, network
/// share).
fn local_file_of_url(url: &str) -> Option<String> {
    let path = url.strip_prefix("file:///").or_else(|| url.strip_prefix("FILE:///"))?;
    let b = path.as_bytes();
    let mut bytes = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&ch) = b.get(i) {
        if ch == b'%'
            && let Some(v) = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            bytes.push(v);
            i += 3;
        } else {
            bytes.push(ch);
            i += 1;
        }
    }
    let p = String::from_utf8(bytes).ok()?;
    let drive = p.as_bytes();
    let local = drive.len() > 3
        && drive.first().is_some_and(u8::is_ascii_alphabetic)
        && drive.get(1) == Some(&b':')
        && matches!(drive.get(2), Some(b'/' | b'\\'));
    (local && !p.contains("..") && super::xlsx::is_workbook(&p)).then(|| p.replace('/', "\\"))
}

// ---------------------------------------------------------------------------------------------
// To a TABLE

/// How a pasted table is sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// The most used font size becomes this text height; everything scales with it.
    TextHeight(f64),
    /// Real size: drawing units per millimetre (1 for a drawing in mm, 0.001 in m), times a
    /// drawing scale (100 for 1:100).
    Paper { units_per_mm: f64, scale: f64 },
}

/// Options of [`to_table`].
#[derive(Clone, Debug)]
pub struct Options {
    pub scale: Scale,
    /// Keep fills, colours, fonts, borders and alignment; `false`: text only, in the table
    /// style's look.
    pub keep_format: bool,
    /// Margin inside each cell, in points (Excel draws ~2 px).
    pub margin_h_pt: f64,
    pub margin_v_pt: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options { scale: Scale::TextHeight(2.5), keep_format: true, margin_h_pt: 2.0, margin_v_pt: 1.0 }
    }
}

/// What [`to_table`] made, and what it couldn't keep.
#[derive(Clone, Debug, Default)]
pub struct Made {
    pub table: Table,
    pub table_style: TableStyle,
    /// Text styles the cell styles name (one per font family).
    pub text_styles: Vec<TextStyle>,
    /// Drawing units per point.
    pub k: f64,
    pub notes: Vec<String>,
}

/// The most common font size of non-empty cells, in points.
fn dominant_font_pt(rt: &RichTable) -> f64 {
    let mut count: HashMap<u32, usize> = HashMap::new();
    for c in rt.cells.iter().flatten().filter(|c| !c.display.trim().is_empty()) {
        let pt = rt.style(c.style).font_cpt.unwrap_or((DEFAULT_FONT_PT * 100.0) as u32);
        *count.entry(pt).or_default() += 1;
    }
    count.into_iter().max_by_key(|(pt, n)| (*n, *pt)).map_or(DEFAULT_FONT_PT, |(pt, _)| f64::from(pt) / 100.0)
}

/// The standard lineweight nearest a border width in points.
pub fn lineweight_of(width_pt: f64) -> Lineweight {
    let mm100 = width_pt * MM_PER_PT * 100.0;
    let best = Lineweight::STANDARD
        .iter()
        .copied()
        .filter(|v| *v > 0)
        .min_by(|a, b| (f64::from(*a) - mm100).abs().total_cmp(&(f64::from(*b) - mm100).abs()))
        .unwrap_or(18);
    Lineweight::Mm100(best)
}

/// A text style name for a font family (`Times New Roman` → `XL Times New Roman`).
fn family_style_name(family: &str) -> String {
    let clean: String =
        family.chars().filter(|c| !matches!(c, '<' | '>' | '/' | '\\' | '"' | ':' | ';' | '?' | '*' | '|' | ',' | '=' | '`')).take(200).collect();
    format!("XL {}", clean.trim())
}

/// The TrueType file of a common family (AutoCAD's STYLE records name the file).
fn family_file(family: &str) -> String {
    let f = family.to_ascii_lowercase();
    let file = match f.as_str() {
        "arial" => "arial.ttf",
        "arial narrow" => "arialn.ttf",
        "times new roman" => "times.ttf",
        "calibri" => "calibri.ttf",
        "calibri light" => "calibril.ttf",
        "cambria" => "cambria.ttc",
        "tahoma" => "tahoma.ttf",
        "verdana" => "verdana.ttf",
        "segoe ui" => "segoeui.ttf",
        "courier new" => "cour.ttf",
        "consolas" => "consola.ttf",
        "georgia" => "georgia.ttf",
        "trebuchet ms" => "trebuc.ttf",
        _ => return family.to_string(),
    };
    file.to_string()
}

/// MTEXT attachment for an alignment (1 top left … 9 bottom right).
fn attach(st: &RichStyle, numeric: bool) -> u8 {
    let h = match st.h_align {
        HAlign::Left => 0,
        HAlign::Center => 1,
        HAlign::Right => 2,
        HAlign::General => {
            if numeric {
                2
            } else {
                0
            }
        }
    };
    let v = match st.v_align {
        VAlign::Top => 0,
        VAlign::Middle => 1,
        VAlign::Bottom => 2,
    };
    v * 3 + h + 1
}

/// `text` escaped for MTEXT (line breaks as `\P`).
fn mtext_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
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

/// The cell's content as MTEXT: its runs with the inline codes for what differs from the cell's
/// style (font, bold, italic, underline, strike-through, colour, size).
fn cell_mtext(cell: &RichCell, st: &RichStyle, keep_format: bool, k: f64) -> String {
    let font = |fam: &str, b: bool, i: bool| format!("\\f{}|b{}|i{}|c0|p0;", fam.replace([';', '|', '\\'], ""), u8::from(b), u8::from(i));
    let family = st.font_family.clone().unwrap_or_else(|| "Calibri".into());
    if !keep_format {
        return mtext_escape(&cell.display);
    }
    let mut body = String::new();
    let runs: Vec<Run> = if cell.runs.is_empty() { vec![Run { text: cell.display.clone(), ..Default::default() }] } else { cell.runs.clone() };
    for r in &runs {
        if r.text.is_empty() {
            continue;
        }
        let bold = r.bold.unwrap_or(st.bold);
        let italic = r.italic.unwrap_or(st.italic);
        let fam = r.font_family.clone().unwrap_or_else(|| family.clone());
        let under = r.underline.unwrap_or(st.underline);
        let strike = r.strike.unwrap_or(st.strike);
        let mut codes = String::new();
        if bold || italic || fam != family {
            codes.push_str(&font(&fam, bold, italic));
        }
        if let Some(c) = r.color.filter(|c| Some(*c) != st.color) {
            codes.push_str(&format!("\\c{};", cadcraft_fonts::bgr_swap(c.to_u32())));
        }
        // `\H…x` scales the cell's own text height (its cell style's), not the table's.
        if let Some(pt) = r.font_pt.filter(|p| (*p - st.font_pt()).abs() > 0.05) {
            let ratio = pt / st.font_pt();
            if ratio.is_finite() && ratio > 0.0 && k > 0.0 {
                codes.push_str(&format!("\\H{ratio:.4}x;"));
            }
        }
        if under {
            codes.push_str("\\L");
        }
        if strike {
            codes.push_str("\\K");
        }
        let text = mtext_escape(&r.text);
        if codes.is_empty() {
            body.push_str(&text);
        } else {
            body.push('{');
            body.push_str(&codes);
            body.push_str(&text);
            body.push('}');
        }
    }
    body
}

/// Border edges as one rule: an edge two cells share is drawn when either side has it, the
/// heavier (then the coloured) one winning, so both cells carry the same edge.
fn resolved_edges(rt: &RichTable) -> Vec<Vec<[Option<Edge>; 4]>> {
    let rows = rt.rows();
    let cols = rt.cols();
    // The cell whose style decides each grid cell's edges: a merge's anchor for the cells it covers.
    let mut anchor: Vec<Vec<(usize, usize)>> = (0..rows).map(|r| (0..cols).map(|c| (r, c)).collect()).collect();
    for &(r, c, rs, cs) in &rt.merges {
        for row in anchor.iter_mut().skip(r).take(rs) {
            for x in row.iter_mut().skip(c).take(cs) {
                *x = (r, c);
            }
        }
    }
    let edges_of = |r: usize, c: usize| -> [Option<Edge>; 4] {
        let (ar, ac) = anchor.get(r).and_then(|v| v.get(c)).copied().unwrap_or((r, c));
        rt.cell(ar, ac).map(|x| rt.style(x.style).borders).unwrap_or_default()
    };
    let pick = |a: Option<Edge>, b: Option<Edge>| -> Option<Edge> {
        match (a, b) {
            (Some(x), Some(y)) => Some(if (y.width_cpt, y.color.is_some()) > (x.width_cpt, x.color.is_some()) { y } else { x }),
            (x, None) => x,
            (None, y) => y,
        }
    };
    let mut out = vec![vec![[None; 4]; cols]; rows];
    for r in 0..rows {
        for c in 0..cols {
            let own = edges_of(r, c);
            let same = |rr: usize, cc: usize| anchor.get(rr).and_then(|v| v.get(cc)) == anchor.get(r).and_then(|v| v.get(c));
            let top = if r > 0 && !same(r - 1, c) {
                pick(own[0], edges_of(r - 1, c)[2])
            } else if r == 0 {
                own[0]
            } else {
                None
            };
            let bottom = if r + 1 < rows && !same(r + 1, c) {
                pick(own[2], edges_of(r + 1, c)[0])
            } else if r + 1 == rows {
                own[2]
            } else {
                None
            };
            let left = if c > 0 && !same(r, c - 1) {
                pick(own[3], edges_of(r, c - 1)[1])
            } else if c == 0 {
                own[3]
            } else {
                None
            };
            let right = if c + 1 < cols && !same(r, c + 1) {
                pick(own[1], edges_of(r, c + 1)[3])
            } else if c + 1 == cols {
                own[1]
            } else {
                None
            };
            if let Some(x) = out.get_mut(r).and_then(|v| v.get_mut(c)) {
                *x = [top, right, bottom, left];
            }
        }
    }
    out
}

/// A cell border from an edge.
fn cell_border(e: Option<Edge>) -> CellBorder {
    match e {
        Some(e) => CellBorder {
            visible: true,
            color: e.color.map_or(Color::ByBlock, Color::True),
            lineweight: if e.width_pt() <= 0.75 { Lineweight::ByBlock } else { lineweight_of(e.width_pt() * if e.double { 1.5 } else { 1.0 }) },
        },
        None => CellBorder { visible: false, color: Color::ByBlock, lineweight: Lineweight::ByBlock },
    }
}

/// The table `rt` becomes with `opts`, its top left corner at `at`. Each distinct cell format
/// becomes one cell style (`XL1`, `XL2`…) of a table style named after the formats' content, so
/// pasting the same formatting again reuses it; fonts become text styles (`XL Times New Roman`).
/// Row heights grow where the text needs more (never less than the source's).
pub fn to_table(rt: &RichTable, opts: &Options, base: &TableStyle, at: Vec2) -> Made {
    let rows = rt.rows().min(MAX_ROWS);
    let cols = rt.cols().clamp(1, MAX_COLS);
    let mut notes = Vec::new();
    let dom_pt = dominant_font_pt(rt);
    let k = match opts.scale {
        Scale::TextHeight(h) => {
            let h = if h.is_finite() && h > 0.0 { h } else { 2.5 };
            h / (dom_pt * CAP)
        }
        Scale::Paper { units_per_mm, scale } => {
            let u = if units_per_mm.is_finite() && units_per_mm > 0.0 { units_per_mm } else { 1.0 };
            let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
            MM_PER_PT * u * s
        }
    };
    let base_h = dom_pt * CAP * k;
    let margin_h = (opts.margin_h_pt * k).max(0.0);
    let margin_v = (opts.margin_v_pt * k).max(0.0);
    let edges = resolved_edges(rt);
    // Cell styles: one per distinct (format, resolved borders, alignment).
    #[derive(Clone, PartialEq, Eq, Hash)]
    struct Key {
        fill: Option<Rgb>,
        color: Option<Rgb>,
        font_cpt: u32,
        family: Option<String>,
        attach: u8,
        borders: [Option<Edge>; 4],
    }
    let mut keys: HashMap<Key, usize> = HashMap::new();
    let mut cell_styles: Vec<CellStyle> = Vec::new();
    let mut usage: Vec<usize> = Vec::new();
    let mut families: Vec<String> = Vec::new();
    let mut cell_key: Vec<Vec<usize>> = vec![vec![0; cols]; rows];
    let mut dropped = 0usize;
    for r in 0..rows {
        for c in 0..cols {
            let Some(cell) = rt.cell(r, c) else { continue };
            let st = rt.style(cell.style);
            let e = edges.get(r).and_then(|v| v.get(c)).copied().unwrap_or_default();
            let key = if opts.keep_format {
                Key {
                    fill: st.fill,
                    color: st.color,
                    font_cpt: st.font_cpt.unwrap_or((DEFAULT_FONT_PT * 100.0) as u32),
                    family: st.font_family.clone(),
                    attach: attach(&st, cell.numeric),
                    borders: e,
                }
            } else {
                let thin = Some(Edge { width_cpt: 50, color: None, double: false });
                Key {
                    fill: None,
                    color: None,
                    font_cpt: (dom_pt * 100.0) as u32,
                    family: None,
                    attach: attach(&RichStyle::default(), cell.numeric),
                    borders: [thin; 4],
                }
            };
            let idx = match keys.get(&key) {
                Some(i) => *i,
                None if cell_styles.len() >= MAX_STYLES => {
                    dropped += 1;
                    // The closest existing style: same fill and alignment first.
                    keys.iter()
                        .max_by_key(|(k2, _)| (k2.fill == key.fill, k2.attach == key.attach, k2.borders == key.borders, k2.color == key.color))
                        .map_or(0, |(_, i)| *i)
                }
                None => {
                    let name = format!("XL{}", cell_styles.len() + 1);
                    let text_style = if opts.keep_format {
                        match &key.family {
                            Some(f) => {
                                if !families.iter().any(|x| x.eq_ignore_ascii_case(f)) {
                                    families.push(f.clone());
                                }
                                family_style_name(f)
                            }
                            None => base.cell_style(CellStyle::DATA).text_style,
                        }
                    } else {
                        base.cell_style(CellStyle::DATA).text_style
                    };
                    // Automatic text on a fill is black, so it shows on the fill in dark mode too;
                    // automatic text without a fill follows the table (white on a dark screen,
                    // black on paper).
                    let text_color = match (key.color, key.fill) {
                        (Some(c), _) => Color::True(c),
                        (None, Some(_)) => Color::True(Rgb(0, 0, 0)),
                        (None, None) => Color::ByBlock,
                    };
                    let [t, rgt, b, l] = key.borders;
                    let cs = CellStyle {
                        name,
                        text_style,
                        text_height: f64::from(key.font_cpt) / 100.0 * CAP * k,
                        text_color,
                        fill: key.fill.map(Color::True),
                        align: key.attach,
                        margin_h,
                        margin_v,
                        borders: CellBorders {
                            top: cell_border(t),
                            inside_h: cell_border(b.or(t)),
                            bottom: cell_border(b),
                            left: cell_border(l),
                            inside_v: cell_border(rgt.or(l)),
                            right: cell_border(rgt),
                        },
                        // Numbers keep the spreadsheet's look (`TableCell::value_format`); a
                        // formula typed into a pasted cell shows its result.
                        format: CellFormat::General,
                        precision: 2,
                        merge: false,
                    };
                    cell_styles.push(cs);
                    usage.push(0);
                    let i = cell_styles.len() - 1;
                    keys.insert(key, i);
                    i
                }
            };
            if let Some(u) = usage.get_mut(idx) {
                *u += 1;
            }
            if let Some(x) = cell_key.get_mut(r).and_then(|v| v.get_mut(c)) {
                *x = idx;
            }
        }
    }
    if dropped > 0 {
        notes.push(format!("{dropped} cells share the closest of {MAX_STYLES} cell styles (the table has more distinct formats)."));
    }
    // The table style: named after its content, so equal formatting is shared, not duplicated.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&format!("{cell_styles:?}"), &mut hasher);
    let digest = std::hash::Hasher::finish(&hasher);
    let mut table_style = TableStyle {
        name: if opts.keep_format { format!("Excel {:06X}", digest & 0xFF_FFFF) } else { base.name.clone() },
        text_height: base_h,
        margin: margin_h,
        title: false,
        header: false,
        cell_styles: if opts.keep_format { Vec::new() } else { base.cell_styles.clone() },
    };
    if opts.keep_format {
        // The Data style is the most used one, so cells without a style of their own read right.
        let most = usage.iter().enumerate().max_by_key(|(_, n)| **n).map_or(0, |(i, _)| i);
        if let Some(data) = cell_styles.get(most) {
            table_style.set_cell_style(CellStyle { name: CellStyle::DATA.into(), ..data.clone() });
        }
        for cs in &cell_styles {
            table_style.set_cell_style(cs.clone());
        }
    }
    let text_styles: Vec<TextStyle> = families
        .iter()
        .map(|f| TextStyle { name: family_style_name(f), font: family_file(f), family: f.clone(), height: 0.0, ..TextStyle::default() })
        .collect();
    for f in &families {
        let info = cadcraft_fonts::font_info(&family_file(f), f);
        if info.state != cadcraft_fonts::FontState::Found {
            notes.push(match info.with {
                Some(with) => format!("Font \"{f}\" is not installed: drawn with {with}."),
                None => format!("Font \"{f}\" is not installed: drawn with the built-in font."),
            });
        }
    }
    // Sizes: the source's, else from the text (as before).
    let char_w = base_h * 0.75 / CAP * 0.5;
    let col_widths: Vec<f64> = (0..cols)
        .map(|c| match rt.col_pt.get(c).copied().flatten() {
            Some(pt) if pt > 0.0 => pt * k,
            _ => {
                let chars = (0..rows)
                    .filter(|r| !rt.merges.iter().any(|m| m.0 <= *r && *r < m.0 + m.2 && m.1 <= c && c < m.1 + m.3 && m.3 > 1))
                    .filter_map(|r| rt.cell(r, c))
                    .flat_map(|x| x.display.lines().map(|l| l.chars().count()).collect::<Vec<_>>())
                    .max()
                    .unwrap_or(0)
                    .clamp(3, 17) as f64;
                (chars * char_w * 2.0 + 2.0 * margin_h).max(DEFAULT_COL_PT * k * 0.5)
            }
        })
        .collect();
    let row_heights: Vec<f64> = (0..rows).map(|r| rt.row_pt.get(r).copied().flatten().filter(|h| *h > 0.0).unwrap_or(DEFAULT_ROW_PT) * k).collect();
    // Cells.
    let mut covered = vec![vec![false; cols]; rows];
    let mut span: HashMap<(usize, usize), (u32, u32)> = HashMap::new();
    for &(r, c, rs, cs) in &rt.merges {
        if covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(true) {
            continue;
        }
        span.insert((r, c), (rs as u32, cs as u32));
        for row in covered.iter_mut().skip(r).take(rs) {
            for x in row.iter_mut().skip(c).take(cs) {
                *x = true;
            }
        }
        if let Some(x) = covered.get_mut(r).and_then(|v| v.get_mut(c)) {
            *x = false;
        }
    }
    let mut cells: Vec<Vec<TableCell>> = (0..rows)
        .map(|r| {
            (0..cols)
                .map(|c| {
                    let style = cell_key.get(r).and_then(|v| v.get(c)).and_then(|i| cell_styles.get(*i)).map(|s| s.name.clone()).unwrap_or_default();
                    if covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(false) {
                        return TableCell { style: if opts.keep_format { style } else { String::new() }, ..TableCell::default() };
                    }
                    let Some(cell) = rt.cell(r, c) else { return TableCell::default() };
                    let st = rt.style(cell.style);
                    let raw = cell.raw.as_deref().and_then(|v| v.trim().parse::<f64>().ok());
                    let value_format = (cell.numeric || cell.formula.is_some() || raw.is_some())
                        .then(|| cadcraft_doc::ValueFormat::infer(&cell.display, raw))
                        .flatten()
                        .map(|(f, _)| f)
                        .filter(|f| !f.is_plain());
                    TableCell {
                        text: cell_mtext(cell, &st, opts.keep_format, k),
                        merged: span.get(&(r, c)).copied().filter(|s| *s != (1, 1)),
                        style: if opts.keep_format { style } else { String::new() },
                        formula: cell.formula.as_deref().and_then(|f| relocated(rt, f)),
                        text_height: None,
                        value_format,
                    }
                })
                .collect()
        })
        .collect();
    let (kept, as_values) = keep_formulas_that_agree(&mut cells, &col_widths, &row_heights, &table_style, rt.formulas());
    if kept > 0 {
        notes.push(format!("{kept} formula cells recalculate in CAD when their cells change."));
    }
    if as_values > 0 {
        notes.push(format!(
            "{as_values} formula cells are pasted as their values (functions, other sheets or cells outside the copy that CAD does not calculate)."
        ));
    }
    if rt.overflow_merges > 0 {
        notes.push(format!("{} cells whose text ran over empty cells are merged across them.", rt.overflow_merges));
    }
    let rotated = rt.styles.iter().filter(|s| s.rotation != 0).count();
    if rotated > 0 && opts.keep_format {
        notes.push("Rotated cell text is pasted horizontal.".into());
    }
    let table = Table {
        insert: Vec3::new(at.x, at.y, 0.0),
        col_widths,
        row_heights,
        cells,
        style: table_style.name.clone(),
        text_height: base_h,
        title: false,
        header: false,
        row_styles: vec![CellStyle::DATA.to_string(); rows],
        breaks: None,
        data_link: None,
    };
    Made { table, table_style, text_styles, k, notes }
}

/// A source formula moved into the table: `None` when the source didn't say where its cells are
/// on the sheet, or a reference falls outside them.
fn relocated(rt: &RichTable, f: &str) -> Option<String> {
    if rt.sheet_rows.len() != rt.rows() || rt.sheet_cols.len() != rt.cols() {
        return None;
    }
    let at = |v: &[usize], x: usize| v.binary_search(&x).ok();
    crate::cmd::table::formula::relocate(f, |r, c| Some((at(&rt.sheet_rows, r)?, at(&rt.sheet_cols, c)?)))
}

/// Source formulas moved into the table stay only where CAD calculates what the spreadsheet
/// showed; the others are pasted as their values (P0 R08: never a made-up result). Returns the
/// formulas kept and the source formulas pasted as values.
fn keep_formulas_that_agree(cells: &mut [Vec<TableCell>], cols: &[f64], rows: &[f64], style: &TableStyle, source: usize) -> (usize, usize) {
    let plain = |s: &str| cadcraft_fonts::plain_mtext(s).trim().to_string();
    let shown: Vec<Vec<String>> = cells.iter().map(|r| r.iter().map(|c| plain(&c.text)).collect()).collect();
    let mut settled = false;
    for _ in 0..4 {
        if !cells.iter().flatten().any(|c| c.formula.is_some()) {
            settled = true;
            break;
        }
        let mut t = Table { col_widths: cols.to_vec(), row_heights: rows.to_vec(), cells: cells.to_vec(), ..Table::default() };
        crate::cmd::table::formula::recalc(&mut t, style);
        let mut dropped = false;
        for (r, row) in cells.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                let got = t.cells.get(r).and_then(|x| x.get(c)).map(|x| plain(&x.text));
                if cell.formula.is_some() && got.as_ref() != shown.get(r).and_then(|x| x.get(c)) {
                    cell.formula = None;
                    dropped = true;
                }
            }
        }
        if !dropped {
            settled = true;
            break;
        }
    }
    if !settled {
        cells.iter_mut().flatten().for_each(|c| c.formula = None);
    }
    let kept = cells.iter().flatten().filter(|c| c.formula.is_some()).count();
    (kept, source.saturating_sub(kept))
}

// ---------------------------------------------------------------------------------------------
// Paste choices (Master V2 §C1)

/// What pasted spreadsheet cells become.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteAs {
    /// A TABLE: cells stay editable (double-click), formatting kept as cell styles.
    #[default]
    Table,
    /// A block of lines, solid fills and MTEXT: drawn the same by every CAD program.
    Block,
    /// A TABLE of the text only, in the current table style.
    Text,
}

/// How the pasted table is sized.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum PasteScale {
    /// The most used font becomes the current table style's text height.
    #[default]
    TableStyle,
    /// The most used font becomes this text height.
    TextHeight { height: f64 },
    /// The spreadsheet's printed size (points to millimetres, then to the drawing's INSUNITS),
    /// times a drawing scale (100 for 1:100).
    Paper { scale: f64 },
}

/// The user's choices for pasting spreadsheet cells, remembered per user and device by the front
/// end. `asked`: the choice was confirmed once (else the front end asks before the first paste).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PastePrefs {
    pub paste_as: PasteAs,
    pub scale: PasteScale,
    pub asked: bool,
}

impl Default for PastePrefs {
    fn default() -> Self {
        PastePrefs { paste_as: PasteAs::Table, scale: PasteScale::TableStyle, asked: false }
    }
}

/// Drawing units per millimetre for an INSUNITS value (unitless and unknown: millimetres).
pub fn units_per_mm(insunits: i64) -> f64 {
    match insunits {
        1 => 1.0 / 25.4,
        2 => 1.0 / 304.8,
        5 => 0.1,
        6 => 0.001,
        7 => 1e-6,
        8 => 1.0 / 0.0254,
        9 => 1000.0 / 25.4,
        10 => 1.0 / 914.4,
        14 => 0.01,
        15 => 0.0001,
        _ => 1.0,
    }
}

impl PastePrefs {
    /// [`to_table`]'s options in drawing `d` whose current table style is `base`.
    pub fn options(&self, d: &cadcraft_doc::Drawing, base: &TableStyle) -> Options {
        let style_h = {
            let data = base.cell_style(CellStyle::DATA);
            if data.text_height > 0.0 { data.text_height } else { base.text_height }
        };
        let scale = match self.scale {
            PasteScale::TableStyle => Scale::TextHeight(style_h),
            PasteScale::TextHeight { height } if height.is_finite() && height > 0.0 => Scale::TextHeight(height),
            PasteScale::TextHeight { .. } => Scale::TextHeight(style_h),
            PasteScale::Paper { scale } => {
                let ins = d.header.get("INSUNITS").and_then(|v| v.as_i64()).unwrap_or(4);
                Scale::Paper { units_per_mm: units_per_mm(ins), scale: if scale.is_finite() && scale > 0.0 { scale } else { 1.0 } }
            }
        };
        let mut options = Options { scale, keep_format: self.paste_as != PasteAs::Text, ..Options::default() };
        if self.paste_as == PasteAs::Table {
            options.margin_h_pt = 3.0;
            options.margin_v_pt = 2.8;
        }
        options
    }
}

/// What the last spreadsheet paste did (for the paste dialog and the assistant).
#[derive(Clone, Debug, PartialEq)]
pub struct PasteReport {
    pub source: String,
    pub rows: usize,
    pub cols: usize,
    pub notes: Vec<String>,
    pub mode: PasteAs,
}

/// The description of a block made from spreadsheet cells.
pub const BLOCK_DESCRIPTION: &str = "Spreadsheet cells";

/// The objects a table draws, in its own axes (its top left corner at the origin): a SOLID per
/// cell fill, a LINE per border run, an MTEXT per cell text, in `layer` with the cells' colours.
/// The same geometry as the table's own DXF block, so it looks the same in every program.
pub fn primitives(d: &cadcraft_doc::Drawing, t: &Table, layer: &str) -> Vec<cadcraft_doc::Entity> {
    use cadcraft_doc::{Common, Entity, EntityKind, Handle, Line, MText, Solid};
    let g = cadcraft_render::table_geometry(d, t);
    let c = Common { layer: layer.into(), color: Color::ByBlock, ..Common::default() };
    let o = t.insert.xy();
    let at = |p: Vec2| (p - o).to3(0.0);
    let mut out = Vec::with_capacity(g.fills.len() + g.lines.len() + g.texts.len());
    for f in &g.fills {
        let [a, b, cc, dd] = f.corners.map(at);
        // SOLID corners go 1, 2, 4, 3.
        out.push(Entity {
            handle: Handle(0),
            common: Common { color: f.color, ..c.clone() },
            kind: EntityKind::Solid(Solid { corners: [a, b, dd, cc] }),
        });
    }
    for l in &g.lines {
        out.push(Entity {
            handle: Handle(0),
            common: Common { color: l.color, lineweight: l.lineweight, ..c.clone() },
            kind: EntityKind::Line(Line { a: at(l.a), b: at(l.b) }),
        });
    }
    for tx in g.texts.iter().filter(|tx| !tx.text.is_empty()) {
        let style = if d.text_style(&tx.style).is_some() { tx.style.clone() } else { "Standard".into() };
        out.push(Entity {
            handle: Handle(0),
            common: Common { color: tx.color, ..c.clone() },
            kind: EntityKind::MText(MText {
                insert: at(tx.at),
                height: tx.height,
                width: tx.width,
                attach: tx.attach,
                rotation: 0.0,
                style,
                contents: tx.text.clone(),
                line_spacing: 1.0,
                line_spacing_exact: false,
                columns: None,
            }),
        });
    }
    out
}

/// A block name for primitives: the same cells pasted again share one definition.
pub fn block_name(parts: &[cadcraft_doc::Entity]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in parts {
        std::hash::Hash::hash(&format!("{:?}{:?}", p.common.color, p.kind), &mut h);
    }
    format!("XLTABLE-{:08X}", std::hash::Hasher::finish(&h) & 0xFFFF_FFFF)
}

#[cfg(test)]
mod tests;
