//! VD.dll's VD (vẽ dầm): a multi-span beam's elevation from LPC's Beam template blocks —
//! supports, spans, main, extra and side bars, cross beams, a dimension chain, the title — and a
//! temporary section MC under each span (MCN turns them into the numbered sections).
//!
//! The form (MainFrm) is [`Form`]: "Kích thước hình học" (a row per support: axis, spacing,
//! support type and size, the beam to the right, its cross beams), "Bố trí thép" (a row per
//! span: main and extra bars top and bottom, where bars stop, the stirrup type), "Thiết lập
//! chung" (stirrup types, paper, lap, slab, level), and the beam's name and quantity. It is kept
//! for the session, as MainFrm is kept once opened.
//!
//! Every vertical size is drawn 2.5 times (dimension style 1-50 for the elevation, 1-20 for
//! sections), as VD.dll draws it. The blocks come from "Beam template.dwg": a missing block or
//! layer stops before anything is drawn (VD.dll skipped the object and went on); a failure takes
//! back what was drawn. Fixed from VD.dll: span marks of stirrups grouped as VD.dll meant (it
//! could give a later group another group's mark); a row break on the first support does not
//! fail; the value a support row leaves empty (height, drop) still carries on, as in VD.dll.
//! A value a block refuses (a negative length) is reported once and the rest is drawn.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use cadcraft_doc::{DimKind, EntityKind, Handle, dynblock};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::number_text;
use super::sht::vb_val;
use super::tk::{instr, left, mid, right, ri};
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, point_param};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// Vertical sizes and sections are drawn this many times.
pub const SCALE: f64 = 2.5;
pub const SUPPORT_KINDS: [&str; 4] = ["COT", "DAM", "COTMAI", "CONSON"];
pub const CUTS: [&str; 2] = ["NGAT", "UON"];
pub const PAPERS: [(&str, &str); 4] = [("A1", "40205"), ("A2", "27478"), ("A3", "18865"), ("Không trình bày", "")];
const LAYERS: [&str; 7] = ["BEAM", "REBAR", "SECTION", "COLUMN", "DIM", "HIDDEN_LINE", "ketcau-8"];
const DIM_STYLE: &str = "1-50";
const DIM_LAYER: &str = "ketcau-8";

/// A row of "Kích thước hình học": one support (axis) and the beam to its right. The cells are
/// kept as typed (an empty height or drop carries the row above on).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GeoRow {
    pub axis: String,
    pub spacing: String,
    pub kind: String,
    pub width: String,
    pub height: String,
    pub drop: String,
    pub offset: String,
    pub beam_width: String,
    pub beam_height: String,
    pub beam_drop: String,
    /// Cross beams, `"<width>a<height>b<distance>c<slab>"` each (Khai báo dầm giao).
    pub cross: Vec<String>,
}

/// A row of "Bố trí thép": span k's main and extra bars (`"4d25"`), where bars stop at support
/// k (`NGAT`, `UON` or continuous), and the stirrup type (1-based).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarRow {
    pub top: String,
    pub top_extra: String,
    pub bottom: String,
    pub bottom_extra: String,
    pub cut: String,
    pub stirrup: String,
}

/// A row of "Kiểu thép đai".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StirrupType {
    pub dia: String,
    pub support: String,
    pub span: String,
    pub branches: String,
}

/// MainFrm's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub name: String,
    pub qty: String,
    pub axis_label: String,
    pub offset: String,
    pub paper: String,
    pub row_len: String,
    pub anchor: String,
    pub symmetric: bool,
    pub slab: String,
    pub level: String,
    pub geo: Vec<GeoRow>,
    pub bars: Vec<BarRow>,
    pub stirrups: Vec<StirrupType>,
    /// The name of the beam drawn last (a warning when it is drawn again under the same name).
    pub last_name: String,
}

impl Default for Form {
    fn default() -> Self {
        let geo = |axis: &str, spacing: &str, kind: &str, width: &str, drop: &str, offset: &str, beam_drop: &str, cross: &[&str]| GeoRow {
            axis: axis.into(),
            spacing: spacing.into(),
            kind: kind.into(),
            width: width.into(),
            height: String::new(),
            drop: drop.into(),
            offset: offset.into(),
            beam_width: "600".into(),
            beam_height: "800".into(),
            beam_drop: beam_drop.into(),
            cross: cross.iter().map(|c| c.to_string()).collect(),
        };
        let bars = BarRow { top: "4d25".into(), bottom: "4d25".into(), ..Default::default() };
        Form {
            name: "D2-1".into(),
            qty: "2".into(),
            axis_label: String::new(),
            offset: String::new(),
            paper: "A1".into(),
            row_len: "40205".into(),
            anchor: "45".into(),
            symmetric: false,
            slab: "140".into(),
            level: "%%p0.000".into(),
            geo: vec![
                geo("A", "5000", "COTMAI", "600", "80", "0", "80", &["600a800b0c120"]),
                geo("B", "7000", "COT", "500", "", "100", "30", &["500a800b100c120", "400a700b3500c120"]),
                geo("C", "9000", "COT", "600", "", "-100", "230", &["600a800b-100c120", "400a700b3500c120"]),
                geo("D", "6000", "COTMAI", "600", "30", "-100", "230", &["600a800b-100c120"]),
            ],
            bars: vec![bars; 4],
            stirrups: vec![StirrupType { dia: "10".into(), support: "100".into(), span: "200".into(), branches: "4".into() }],
            last_name: String::new(),
        }
    }
}

impl Form {
    /// "Bố trí thép" has a row per support with a type, as MainFrm keeps it (RowsAdded).
    pub fn sync_bars(&mut self) {
        let n = supports(self).max(1);
        self.bars.resize(n, BarRow::default());
    }

    /// The cross beams of support `row` as SubFrm opens them: (width, height, distance, slab) as
    /// typed; none yet gives one row for the support itself.
    pub fn cross_rows(&self, row: usize) -> Vec<[String; 4]> {
        let Some(g) = self.geo.get(row) else { return Vec::new() };
        let mut out: Vec<[String; 4]> = g
            .cross
            .iter()
            .map(|c| match cross(c) {
                Ok((w, h, d, sl)) => [number_text(w), if h == 0.0 { g.beam_height.clone() } else { number_text(h) }, number_text(d), if sl == 0.0 { self.slab.clone() } else { number_text(sl) }],
                Err(_) => [c.clone(), String::new(), String::new(), String::new()],
            })
            .collect();
        if out.is_empty() {
            out.push([g.width.clone(), g.beam_height.clone(), "0".into(), self.slab.clone()]);
        }
        out
    }

    /// SubFrm's "Chấp thuận": rows with a width become support `row`'s cross beams.
    pub fn set_cross(&mut self, row: usize, rows: &[[String; 4]]) {
        if let Some(g) = self.geo.get_mut(row) {
            g.cross = rows.iter().filter(|r| !r[0].trim().is_empty()).take(10).map(|r| format!("{}a{}b{}c{}", r[0].trim(), r[1].trim(), r[2].trim(), r[3].trim())).collect();
        }
    }
}

// ---------------- reading the form ----------------

/// VD.dll's bar mark letter: 1 → a … 15 → o, else none.
pub fn letter(n: i64) -> &'static str {
    const L: [&str; 15] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o"];
    usize::try_from(n).ok().and_then(|n| n.checked_sub(1)).and_then(|i| L.get(i).copied()).unwrap_or("")
}

/// `"4d25"`: (count, diameter), as the form reads it.
pub fn nd(s: &str) -> (i64, i64) {
    let len = s.chars().count();
    let p = instr(s, "d");
    let n = ri(vb_val(&left(s, p.saturating_sub(1).max(1))));
    let d = ri(vb_val(&mid(s, p + 1, len.saturating_sub(p).max(1))));
    (n.clamp(0, 255), d.clamp(0, 255))
}

/// The area of `n` bars Ø`d` in cm² (single precision, as the form works it out).
fn area(n: i64, d: i64) -> f32 {
    (n as f64 * (d as f64 / 2.0).powi(2) * PI * 0.01) as f32
}

/// One decimal, half to even, of a single.
fn round1(v: f32) -> f32 {
    ((v as f64 * 10.0).round_ties_even() / 10.0) as f32
}

/// A single as VB writes it (7 significant digits).
pub fn g7(v: f32) -> String {
    let v = v as f64;
    if v == 0.0 || !v.is_finite() {
        return if v.is_finite() { "0".into() } else { v.to_string() };
    }
    let digits = 6 - v.abs().log10().floor() as i32;
    let s = if digits > 0 { format!("{:.*}", digits as usize, v) } else { format!("{}", (v / 10f64.powi(-digits)).round() * 10f64.powi(-digits)) };
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// The rows the beam has: as many as rows with a support type, from the top.
pub fn supports(f: &Form) -> usize {
    f.geo.iter().filter(|r| !r.kind.trim().is_empty()).count()
}

/// Each span's bars as drawn: top and bottom main bars come from the span before while its
/// "Ngắt thép" is empty (bars go on through the support). Counts and diameters: top main, top
/// extra, bottom main, bottom extra.
pub fn bars(f: &Form) -> Vec<[(i64, i64); 4]> {
    let mut out: Vec<[(i64, i64); 4]> = Vec::new();
    let mut texts: Vec<(String, String)> = Vec::new();
    for (i, b) in f.bars.iter().enumerate() {
        let inherit = i > 0 && b.cut.trim().is_empty() && f.geo.get(i).is_some_and(|g| !g.kind.trim().is_empty());
        let (top, bottom) = match (inherit, texts.last()) {
            (true, Some(prev)) => prev.clone(),
            _ => (b.top.clone(), b.bottom.clone()),
        };
        out.push([nd(&top), nd(&b.top_extra), nd(&bottom), nd(&b.bottom_extra)]);
        texts.push((top, bottom));
    }
    out
}

/// Whether span `i`'s main bars come from the span before (the form greys them out).
pub fn inherits(f: &Form, i: usize) -> bool {
    i > 0 && f.bars.get(i).is_some_and(|b| b.cut.trim().is_empty()) && f.geo.get(i).is_some_and(|g| !g.kind.trim().is_empty())
}

/// The main bars span `i` shows: (top, bottom) as typed, or the span's they come from.
pub fn main_bars(f: &Form, i: usize) -> (String, String) {
    let mut cur = (String::new(), String::new());
    for (j, b) in f.bars.iter().enumerate().take(i + 1) {
        if !inherits(f, j) {
            cur = (b.top.clone(), b.bottom.clone());
        }
    }
    cur
}

/// A- gối and A+ nhịp of each span (cm², one decimal): top main + extra, bottom main + extra.
pub fn areas(f: &Form) -> Vec<(f32, f32)> {
    bars(f).iter().map(|b| (round1(area(b[1].0, b[1].1) + area(b[0].0, b[0].1)), round1(area(b[3].0, b[3].1) + area(b[2].0, b[2].1)))).collect()
}

/// "<W>a<H>b<D>c<S>": a cross beam's width, height, distance from the one before, slab.
pub fn cross(s: &str) -> Result<(f64, f64, f64, f64)> {
    let (pa, pb, pc) = (instr(s, "a"), instr(s, "b"), instr(s, "c"));
    if pa == 0 || pb <= pa || pc <= pb {
        return Err(EngineError::Other(format!("VD: the cross beam \"{s}\" is not like 600a800b0c120")));
    }
    let n = s.chars().count();
    Ok((vb_val(&left(s, pa - 1)), vb_val(&mid(s, pa + 1, pb - pa - 1)), vb_val(&mid(s, pb + 1, pc - pb - 1)), vb_val(&right(s, n - pc))))
}

/// What "Vẽ" checks: an error stops it; the warnings are VD.dll's message boxes.
pub fn check(f: &Form) -> Result<Vec<String>> {
    let a = areas(f);
    if supports(f) < 2 {
        return Err(EngineError::Other("VD: give the beam two supports or more (Loại gối)".into()));
    }
    if a.is_empty() || a[0].0 == 0.0 {
        return Err(EngineError::Other("VD: no bars are set".into()));
    }
    let mut out = Vec::new();
    for (j, b) in bars(f).iter().enumerate() {
        let ar = |(n, d): (i64, i64)| (n as f64 * (d as f64 / 2.0).powi(2) * PI) as f32;
        let (tm, te, bm, be) = (ar(b[0]), ar(b[1]), ar(b[2]), ar(b[3]));
        let n = j + 1;
        if te > tm {
            out.push(format!("Gia cường gối {n} vượt quá 50% thép chạy dọc ({pct}%)", pct = g7(te / (te + tm) * 100.0)));
        }
        if be > bm {
            out.push(format!("Gia cường nhịp {n} vượt quá 50% thép chạy dọc ({pct}%)", pct = g7(be / (be + bm) * 100.0)));
        }
        if bm < (tm + te) / 2.0 {
            out.push(format!("Vùng tới hạn gối {n} thép lớp dưới nhỏ hơn 50% thép lớp trên ({pct}%)", pct = g7(bm / (tm + te) * 100.0)));
        }
    }
    if f.name.is_empty() {
        out.push("Bạn chưa đặt tên dầm".into());
    } else if f.name == f.last_name {
        out.push("Bạn chưa thay đổi tên dầm so với lần vẽ trước".into());
    }
    Ok(out)
}

// ---------------- drawing ----------------

/// A stirrup type and its mark, per span.
#[derive(Clone, Debug, Default)]
struct Stir {
    mark: String,
    dia: f64,
    support: f64,
    span: f64,
    branches: f64,
}

/// Span marks of the stirrups: "3", then "3a", "3b"… for each different (legs, Ø, beam size).
fn stirrup_marks(f: &Form, n: usize) -> Result<Vec<Stir>> {
    let mut types = Vec::new();
    for t in &f.stirrups {
        let nh = ri(vb_val(&t.branches));
        if nh == 0 {
            break;
        }
        types.push((ri(vb_val(&t.dia)).clamp(0, 255), ri(vb_val(&t.support)), ri(vb_val(&t.span)), nh));
    }
    let mut out = Vec::new();
    let mut keys = Vec::new();
    for k in 0..n {
        let b = f.bars.get(k).cloned().unwrap_or_default();
        let t = match ri(vb_val(&b.stirrup)).clamp(0, 255) {
            0 => 1,
            t => t,
        };
        let Some(&(dia, sg, sn, nh)) = usize::try_from(t - 1).ok().and_then(|i| types.get(i)) else {
            return Err(EngineError::Other(format!("VD: span {span} uses stirrup type {t}; Kiểu thép đai has {count}", span = k + 1, count = types.len())));
        };
        let g = f.geo.get(k).cloned().unwrap_or_default();
        keys.push(Some(format!("{nh}{dia}{}{}", g.beam_width, g.beam_height)));
        out.push(Stir { mark: String::new(), dia: dia as f64, support: sg as f64, span: sn as f64, branches: nh as f64 });
    }
    let mut next = 0;
    for j in 0..out.len() {
        let Some(key) = keys[j].clone() else { continue };
        let mark = format!("3{}", letter(next));
        next += 1;
        out[j].mark = mark.clone();
        for q in j + 1..out.len() {
            if keys[q].as_deref() == Some(key.as_str()) {
                out[q].mark = mark.clone();
                keys[q] = None;
            }
        }
    }
    Ok(out)
}

/// VD.dll's ceiling and floor (on rounded values).
fn ceil(v: f64) -> f64 {
    v.ceil()
}

/// One support row's numbers.
#[derive(Clone, Debug, Default)]
struct Row {
    axis: String,
    spacing: f64,
    kind: String,
    width: f64,
    height: Option<f64>,
    drop: Option<f64>,
    offset: f64,
    beam_width: f64,
    beam_height: f64,
    beam_drop: f64,
    cross: Vec<String>,
}

fn rows(f: &Form, n: usize) -> Vec<Row> {
    let opt = |t: &str| (!t.trim().is_empty()).then(|| vb_val(t));
    f.geo
        .iter()
        .take(n)
        .map(|g| Row {
            axis: g.axis.clone(),
            spacing: vb_val(&g.spacing),
            kind: g.kind.clone(),
            width: vb_val(&g.width),
            height: opt(&g.height),
            drop: opt(&g.drop),
            offset: vb_val(&g.offset),
            beam_width: vb_val(&g.beam_width),
            beam_height: vb_val(&g.beam_height),
            beam_drop: vb_val(&g.beam_drop),
            cross: g.cross.clone(),
        })
        .collect()
}

/// The height (beam + drop, drawn) of the deepest span in each drawing row.
fn row_heights(rows: &[Row], row_len: f64) -> Vec<f64> {
    let n = rows.len();
    let mut bx = vec![0.0; n];
    let mut al = rows.first().map_or(0.0, |r| r.width);
    let (mut ah, mut start) = (0.0f64, 0);
    for j in 0..n {
        let last = j == n - 1;
        let ae = if last { 0.0 } else { rows[j].spacing };
        let (v, ad) = (rows[j].width, rows[j].offset);
        let (af, ag) = if last { (0.0, 0.0) } else { (rows[j + 1].width, rows[j + 1].offset) };
        if !last {
            al = ae + (af - v) / 2.0 + ad - ag + al;
        }
        let hj = rows[j].beam_height * SCALE + rows[j].beam_drop * SCALE;
        if hj > ah {
            ah = hj;
        }
        if row_len != 0.0 {
            if al > row_len - 1500.0 || last {
                bx[start..=j].iter_mut().for_each(|b| *b = ah);
                start = j + 1;
                ah = rows[j.saturating_sub(1)].beam_height * SCALE + rows[j].beam_drop * SCALE;
                al = 500.0 + v;
            }
        } else if last {
            bx[start..=j].iter_mut().for_each(|b| *b = ah);
        }
    }
    bx
}

/// The title block's record.
#[derive(Clone, Copy, Debug, Default)]
struct Title {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

/// A main bar's shape: block, which end is anchored (1: the right), its extensions into the
/// left and right supports.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub block: &'static str,
    pub c: i64,
    pub f: f64,
    pub g: f64,
}

/// VD.dll's main bar classifier: `cut` and `cut_next` the "Ngắt thép" of this support and the
/// next (already "UON" at the beam's ends), `l` the anchor length, `vl`/`vr` the support widths,
/// `lp`/`lc`/`ln` the bar's levels over the previous, this and the next span.
#[allow(clippy::too_many_arguments)]
pub fn classify(cut: &str, cut_next: &str, l: f64, vl: f64, vr: f64, lp: f64, lc: f64, ln: f64) -> Shape {
    let mut text = cut.to_string();
    let mut text2 = cut_next.to_string();
    if text != "UON" && ((lc - lp) / SCALE).abs() > (vl - 100.0) / 6.0 {
        text = "NGAT".into();
    }
    if text2 != "UON" && ((lc - ln) / SCALE).abs() > (vr - 100.0) / 6.0 {
        text2 = "NGAT".into();
    }
    let (h3, h4) = (l > vl - 30.0, l > vr - 30.0);
    let four = match (h3, h4) {
        (true, true) => ("Neo2", 0),
        (false, false) => ("Thang0", 0),
        (true, false) => ("Neo1", 0),
        (false, true) => ("Neo1", 1),
    };
    let pick = |c: bool, a: &'static str, b: &'static str| if c { a } else { b };
    let (block, c) = match (text.as_str(), text2.as_str()) {
        ("", "") => ("Giua", 0),
        ("", "NGAT") => (if lc < ln { pick(h3, "Cuoi1", "Cuoi") } else { "Cuoi" }, 0),
        ("", _) => (pick(h4, "Cuoi1", "Cuoi"), 0),
        ("NGAT", "") => (if lc < lp { pick(h3, "Dau1", "Dau0") } else { "Dau0" }, 0),
        ("NGAT", "NGAT") => {
            if lc < lp && lc < ln {
                four
            } else if lc >= lp && lc < ln {
                if h4 { ("Neo1", 1) } else { ("Thang0", 0) }
            } else if lc >= lp && lc >= ln {
                ("Thang0", 0)
            } else {
                (pick(h3, "Neo1", "Thang0"), 0)
            }
        }
        ("NGAT", _) => {
            if lc < lp {
                four
            } else if h4 {
                ("Neo1", 1)
            } else {
                ("Thang0", 0)
            }
        }
        (_, "") => (pick(h3, "Dau1", "Dau0"), 0),
        (_, "NGAT") => {
            if lc < ln {
                four
            } else {
                (pick(h3, "Neo1", "Thang0"), 0)
            }
        }
        _ => four,
    };
    let (mut f, mut g) = (vl, vr);
    match block {
        "Thang0" => (f, g) = (l, l),
        "Neo1" if c == 1 => f = l,
        "Neo1" => g = l,
        "Dau0" => f = l,
        "Cuoi" => g = l,
        _ => {}
    }
    Shape { block, c, f, g }
}

/// Inserts as VD.dll makes them, for VD, MCN and VMC: the flip states (F, Fs, F1, Fs1) the next
/// block takes, kept between blocks as VD.dll keeps them; the blocks missing; the values refused.
#[derive(Default)]
pub(super) struct Put {
    pub bp: [i64; 4],
    pub missing: BTreeSet<String>,
    pub issues: BTreeSet<String>,
}

impl Put {
    /// Insert block `name` with its properties, visibility state `vis` and the flip states
    /// `self.bp`; a value it refuses is noted, not fatal. A missing block is noted and skipped.
    #[allow(clippy::too_many_arguments)]
    pub fn put(&mut self, s: &mut Session, name: &str, at: Vec2, layer: &str, props: &[(&str, f64)], attrs: &[(&str, String)], vis: &str) -> Result<Option<Handle>> {
        if s.doc()?.block(name).is_none() {
            self.missing.insert(name.to_string());
            return Ok(None);
        }
        let mut m = Map::new();
        for (k, v) in attrs {
            m.insert((*k).into(), Value::String(v.clone()));
        }
        let h = crate::cmd::blocks::insert(s, name, at, 1.0, 0.0, &m)?;
        let d = s.doc_mut()?;
        d.modify_entity(h, |e| e.common.layer = layer.into())?;
        let Some((_, have)) = dynblock::all_properties(d, h) else { return Ok(Some(h)) };
        let mut flips = Vec::new();
        let mut sets = Vec::new();
        for p in have {
            let flip = ["F", "Fs", "F1", "Fs1"].iter().position(|f| *f == p.name);
            if let Some(i) = flip {
                flips.push((p.name.clone(), self.bp[i].to_string()));
            } else if p.name == "V" || p.name == "NhanhDai" {
                if !vis.is_empty() {
                    sets.push((p.name.clone(), vis.to_string()));
                }
            } else if let Some((_, v)) = props.iter().rev().find(|(k, _)| *k == p.name) {
                sets.push((p.name.clone(), format!("{v}")));
            }
        }
        // Flips last: they turn the stretched block over.
        for (prop, value) in sets.into_iter().chain(flips) {
            if let Err(e) = dynblock::set_property(d, h, &prop, &value) {
                self.issues.insert(format!("{name} {prop} = {value}: {e}"));
            }
        }
        Ok(Some(h))
    }
}

/// An aligned dimension from `x1` to `x2` at height `y`, its line `offset` below, in dimension
/// style `style` on layer ketcau-8, as VD.dll draws them.
pub(super) fn aligned(s: &mut Session, x1: f64, x2: f64, y: f64, offset: f64, style: &str) -> Result<Handle> {
    let k = crate::cmd::annotate::dim(s, DimKind::Aligned, Vec2::new((x1 + x2) / 2.0, y - offset), Vec2::new(x1, y), Vec2::new(x2, y), Vec2::ZERO, Vec2::ZERO, "");
    let k = match k {
        EntityKind::Dimension(mut dm) => {
            dm.style = style.into();
            dm.overrides = Default::default();
            EntityKind::Dimension(dm)
        }
        other => other,
    };
    let h = crate::cmd::annotate::add_dim(s, k)?;
    s.doc_mut()?.modify_entity(h, |e| e.common.layer = DIM_LAYER.into())?;
    Ok(h)
}

/// The drawing of one beam: VD.dll's module variables, kept as it keeps them while the spans
/// are drawn.
#[derive(Default)]
struct Gen {
    n: usize,
    rows: Vec<Row>,
    cuts: Vec<String>,
    bars: Vec<[(i64, i64); 4]>,
    stir: Vec<Stir>,
    bx: Vec<f64>,
    p: Vec2,
    bo: Vec2,
    symmetric: bool,
    level: String,
    name: String,
    qty: i64,
    axis_label: String,
    a8: f64,
    slab: f64,
    // Row k.
    be: String,
    ae: f64,
    bf: String,
    v: f64,
    u: f64,
    ac: f64,
    ad: f64,
    s: f64,
    r: f64,
    t: f64,
    f: usize,
    bi: String,
    g: f64,
    bc: f64,
    bd: f64,
    h: f64,
    ao: f64,
    ap: f64,
    aq: f64,
    ar: f64,
    as_: f64,
    at: f64,
    au: f64,
    av: f64,
    aw: f64,
    af: f64,
    ag: f64,
    am: f64,
    w: f64,
    x: f64,
    z: f64,
    aa: f64,
    ab: f64,
    y: f64,
    bg: String,
    // Running.
    ah: f64,
    ai: f64,
    aj: f64,
    an: f64,
    a2: f64,
    a4: f64,
    a6: f64,
    a7: f64,
    title: Title,
    dims: Vec<f64>,
    /// Inserts: flip states kept between blocks, blocks missing, values refused.
    ins: Put,
    // Bar mark counters.
    mi: i64,
    mj: i64,
    mk: i64,
    ml: i64,
}

impl Gen {
    fn load(&mut self, k: usize) {
        let n = self.n;
        let last = k == n - 1;
        let row = self.rows[k].clone();
        self.be = row.axis.clone();
        self.ae = if last { 0.0 } else { row.spacing };
        self.bf = row.kind.clone();
        self.v = row.width;
        if let Some(h) = row.height {
            self.u = h * SCALE;
        }
        if let Some(d) = row.drop {
            self.ac = d * SCALE;
        }
        self.ad = row.offset;
        self.s = row.beam_width;
        self.r = row.beam_height * SCALE;
        self.t = row.beam_drop * SCALE;
        self.f = row.cross.len();
        let st = self.stir.get(k).cloned().unwrap_or_default();
        (self.bi, self.g, self.bc, self.bd, self.h) = (st.mark, st.dia, st.support, st.span, st.branches);
        let b = self.bars.get(k).copied().unwrap_or_default();
        let fl = |x: i64| x as f64;
        (self.ao, self.ap, self.aq, self.ar) = (fl(b[0].0), fl(b[0].1), fl(b[1].0), fl(b[1].1));
        (self.as_, self.at, self.au, self.av) = (fl(b[2].0), fl(b[2].1), fl(b[3].0), fl(b[3].1));
        (self.af, self.ag) = if last { (0.0, 0.0) } else { (self.rows[k + 1].width, self.rows[k + 1].offset) };
        self.am = self.ae - (self.v + self.af) / 2.0 - self.ad + self.ag;
        let prev = |g: &Gen| g.rows[k - 1].clone();
        (self.w, self.x, self.z, self.aa) = if k == 0 {
            (0.0, self.r, 0.0, self.t)
        } else if last {
            let p = prev(self);
            (p.beam_height * SCALE, 0.0, p.beam_drop * SCALE, 0.0)
        } else {
            let p = prev(self);
            (p.beam_height * SCALE, self.r, p.beam_drop * SCALE, self.t)
        };
        (self.ab, self.y) = if k + 1 < n { (self.rows[k + 1].beam_drop * SCALE, self.rows[k + 1].beam_height * SCALE) } else { (0.0, 0.0) };
        match self.bf.as_str() {
            "COT" => self.bg = "Goicot".into(),
            "DAM" => self.bg = "Goidam".into(),
            "COTMAI" => self.bg = "Goicm".into(),
            "CONSON" => self.bg = String::new(),
            _ => {}
        }
    }

    fn sym(&self) -> &'static str {
        if self.g < 10.0 { "%%c" } else { "/g" }
    }

    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, s: &mut Session, name: &str, at: Vec2, layer: &str, props: &[(&str, f64)], attrs: &[(&str, String)], vis: &str) -> Result<Option<Handle>> {
        self.ins.put(s, name, at, layer, props, attrs, vis)
    }

    /// The support (column, beam, roof column; a cantilever's free end is a line).
    fn support(&mut self, s: &mut Session, k: usize, a: Vec2) -> Result<()> {
        let n = self.n;
        if self.bg.is_empty() {
            let pts = json!({"points": [[a.x, a.y - self.z], [a.x, a.y - self.w - self.z]]});
            let h = s.execute("line", &pts)?["handles"][0].as_str().and_then(Handle::parse_hex);
            if let Some(h) = h {
                s.doc_mut()?.modify_entity(h, |e| e.common.layer = "SECTION".into())?;
            }
            return Ok(());
        }
        let vis = if k == n - 1 && self.r == 0.0 && self.symmetric { "doixung" } else { "0" };
        let off = self.v / 2.0 + self.ad;
        let props = [
            ("h", self.ah + if self.bg == "Goidam" { 850.0 } else { 325.0 }),
            ("GoiCao", self.u),
            ("GoiRong", self.v),
            ("DamTraiCao", self.w),
            ("DamPhaiCao", self.x),
            ("HaCotTrai", if k == 0 { self.ac } else { self.z }),
            ("HaCotPhai", if k == n - 1 { self.ac } else { self.aa }),
            ("GoiHaCot", self.ac),
            ("Angle1", if off > 0.0 { 0.0 } else { PI }),
            ("LechTruc", if off == 0.0 { 0.001 } else { off.abs() }),
            ("KCTruc", self.ae),
        ];
        let axis = if self.be.is_empty() { "-".to_string() } else { self.be.clone() };
        let bg = self.bg.clone();
        self.put(s, &bg, a, "COLUMN", &props, &[("TENTRUC", axis)], vis)?;
        Ok(())
    }

    /// Span k's block (stirrups, spans of the support zones).
    fn span(&mut self, s: &mut Session, k: usize, a: Vec2) -> Result<()> {
        let n = self.n;
        let bn = if k == n - 1 && self.r > 0.0 && self.symmetric { "doixung" } else { "0" };
        let ln = self.ae - (self.v + self.af) / 2.0 - self.ad + self.ag;
        let l1 = (ln / 300.0).round_ties_even() * 100.0;
        let props = [
            ("NhipThongThuy", ln),
            ("L1", l1),
            ("L2", ln - 2.0 * l1),
            ("L3", l1),
            ("NetHaCot1", ln / 2.0),
            ("Ld", ln / 2.0),
            ("HaCot", self.t),
            ("HaTrongNhip", 0.0),
            ("DamCao", self.r),
        ];
        let (sym, g) = (self.sym(), number_text(self.g));
        let gối = format!("{sym}{g}a{}", number_text(self.bc));
        let nhịp = format!("{sym}{g}a{}", number_text(self.bd));
        let attrs = [("DAIGOI", gối.clone()), ("DAIGOI2", gối), ("DAINHIP", nhịp.clone()), ("MC", (k + 1).to_string()), ("SH", self.bi.clone()), ("FI", nhịp)];
        self.ins.bp = [0; 4];
        let block = if ln >= 3500.0 { if bn == "0" { "Nhipdam" } else { "Nhipdx" } } else { "Nhipngan" };
        self.put(s, block, Vec2::new(a.x + self.v / 2.0 + self.ad, a.y), "BEAM", &props, &attrs, bn)?;
        Ok(())
    }

    /// The temporary section under span k (MCN replaces it).
    fn section(&mut self, s: &mut Session, k: usize, a: Vec2) -> Result<()> {
        let width = self.s * SCALE;
        let off = self.a8 + self.s / 2.0;
        let mut thep_dai = ((width - 150.0) * 31.0 / 450.0).round_ties_even() * 10.0;
        if self.h == 5.0 {
            thep_dai = ((width - 250.0) * 3.0 / 40.0).round_ties_even() * 10.0 + 100.0;
        }
        let props = [
            ("DamCao", self.r),
            ("DamRong", width),
            ("HaCot", self.aa),
            ("HaThep", 75.0),
            ("SanCao", self.slab * SCALE),
            ("HaSanTrai", 0.0),
            ("HaSanPhai", 0.0),
            ("hmc", self.r + self.t + 2400.0),
            ("LechTruc", if off == 0.0 { 0.001 } else { off.abs() * SCALE }),
            ("Angle1", if off > 0.0 { 0.0 } else { PI }),
            ("ThepDai", thep_dai),
            ("TrinhBay", 550.0),
        ];
        self.ins.bp = [if self.aa != 0.0 { 0 } else { 1 }, 0, 0, 0];
        let fi = format!("{}{}a{}", self.sym(), number_text(self.g), number_text(self.bd));
        let truc = if self.axis_label.is_empty() { "-".to_string() } else { self.axis_label.clone() };
        let attrs = [("SH", self.bi.clone()), ("FI", fi.clone()), ("SH1", "4".into()), ("FI1", fi), ("TRUC", truc), ("MC", format!("%%u{0}-{0}", k + 1))];
        let vis = number_text(self.h);
        self.put(s, "MC", a, "SECTION", &props, &attrs, &vis)?;
        Ok(())
    }

    /// A main bar of span k (`top` 0: top, 1: bottom) at depth `a1` (drawn), anchor `l`, levels.
    #[allow(clippy::too_many_arguments)]
    fn bar(&mut self, s: &mut Session, k: usize, a1: f64, l: f64, top: i64, a4: f64, a5: f64, a6: f64) -> Result<()> {
        let n = self.n;
        let mut cut = self.cuts.get(k).cloned().unwrap_or_default();
        if k == n - 1 || k == 0 {
            cut = "UON".into();
        }
        let cut_next = if k + 2 < n { self.cuts.get(k + 1).cloned().unwrap_or_default() } else { "UON".into() };
        // A new mark where the bars stop at an inner support (or step more than the support takes).
        let stepped = ((a4 - a5) / SCALE).abs() > (self.v - 100.0) / 6.0;
        if (!cut.is_empty() || stepped) && k != 0 && k != n - 1 {
            if top == 0 {
                self.mj += 1;
                self.mi = self.mj;
            } else {
                self.ml += 1;
                self.mk = self.ml;
            }
        }
        let c = classify(&cut, &cut_next, l, self.v, self.af, -a4, -a5, -a6);
        let mut l1 = (((l - self.v + 30.0) / 10.0).round_ties_even() * 10.0 * SCALE).max(0.0);
        let l2 = (((l - self.af + 30.0) / 10.0).round_ties_even() * 10.0 * SCALE).max(0.0);
        let at = if c.c == 1 {
            l1 = l2;
            Vec2::new(self.bo.x + self.v / 2.0 + self.ad + self.am + c.g, self.p.y - a1)
        } else {
            Vec2::new(self.bo.x + self.v / 2.0 + self.ad - c.f, self.p.y - a1)
        };
        let props = [
            ("L", self.am + c.f + c.g),
            ("L1", l1),
            ("L2", l2),
            ("Ls", if c.c == 1 { c.g + 3.0 * self.am / 4.0 } else { c.f + self.am / 4.0 }),
            ("hs", 375.0),
            ("bp", self.af),
            ("bt", self.v),
            ("D", 500.0 - a5 + a4),
        ];
        self.ins.bp = [top, top, c.c, c.c];
        let (sh, fi) = if top == 0 {
            (format!("2{}", letter(self.mi)), format!("{}/g{}", number_text(self.ao), number_text(self.ap)))
        } else {
            (format!("1{}", letter(self.mk)), format!("{}/g{}", number_text(self.as_), number_text(self.at)))
        };
        self.put(s, c.block, at, "REBAR", &props, &[("SH", sh), ("FI", fi)], "1")?;
        Ok(())
    }

    /// Top extra bars over support k: a piece into the span before and one into this span.
    #[allow(clippy::too_many_arguments)]
    fn top_extra(&mut self, s: &mut Session, k: usize, a1: Vec2, a2: Vec2, l: f64) -> Result<()> {
        let n = self.n;
        if self.aq != 0.0 {
            let (v, z, aa, w, x) = (self.v, self.z, self.aa, self.w, self.x);
            let (mut g, mut h, mut c, mut d) = (v, v, 0.0, 0);
            let (mut a, mut b) = ("", "");
            let mut text = self.cuts.get(k).cloned().unwrap_or_default();
            if k == n - 1 || k == 0 {
                text = "UON".into();
            }
            if text != "UON" && ((aa - z) / SCALE).abs() > (v - 100.0) / 6.0 {
                text = "NGAT".into();
            }
            let long = l > v - 30.0;
            match text.as_str() {
                "" => (a, b) = ("Dau0", "Cuoi"),
                "UON" => {
                    if w > 0.0 {
                        if long {
                            (a, d) = ("Neo1", 1);
                        } else {
                            (a, g) = ("Thang0", l);
                        }
                    }
                    if x > 0.0 {
                        if long {
                            b = "Neo1";
                        } else {
                            (b, h) = ("Thang0", l);
                        }
                    }
                }
                _ => {
                    if w > 0.0 {
                        if (aa > z || x == 0.0) && long {
                            (a, d) = ("Neo1", 1);
                        } else {
                            (a, g) = ("Thang0", l);
                        }
                    }
                    if x > 0.0 {
                        if (aa < z || w == 0.0) && long {
                            b = "Neo1";
                        } else {
                            (b, h) = ("Thang0", l);
                        }
                    }
                }
            }
            let clear = (self.s - 50.0 - (self.g * self.h) - self.ap * self.ao) / (self.ao - 1.0);
            let nb = ceil(self.aq / (self.ao - 1.0)) + 1.0;
            if (clear - (nb - 1.0) * self.ar) / nb < 40.0 {
                c = 75.0;
            }
            let e = (self.an / 300.0).round_ties_even() * 100.0;
            let f = (self.am / 300.0).round_ties_even() * 100.0;
            self.mj += 1;
            let sh = format!("2{}", letter(self.mj));
            let fi = format!("{}/g{}", number_text(self.aq), number_text(self.ar));
            let l1 = ((l - v + 30.0) / 10.0).round_ties_even() * 10.0 * SCALE;
            let attrs = [("SH", sh), ("FI", fi)];
            if !a.is_empty() {
                let (mut ls, mut hs) = (g + self.am / 4.0, 675.0 + c);
                let x0 = a1.x - v / 2.0 + self.ad;
                let (at, vis) = match a {
                    "Dau0" => (Vec2::new(x0 - e, a1.y - z - c), "0"),
                    "Neo1" => {
                        (ls, hs) = (g + 3.0 * e / 4.0, 375.0);
                        (Vec2::new(x0 + g, a1.y - z - c), "1")
                    }
                    _ => {
                        (ls, hs) = (100.0, 375.0);
                        (Vec2::new(x0 - e, a1.y - z - c), "1")
                    }
                };
                self.ins.bp = [0, 0, d, d];
                let props = [("L", e + g), ("L1", l1), ("Ls", ls), ("hs", hs), ("bp", g)];
                self.put(s, a, at, "REBAR", &props, &attrs, vis)?;
            }
            if !b.is_empty() {
                let at = if b == "Thang0" { Vec2::new(a1.x + v / 2.0 + self.ad - h, a1.y - aa - c) } else { Vec2::new(a2.x - v / 2.0 + self.ad, a2.y - aa - c) };
                self.ins.bp = [0; 4];
                let props = [("L", f + h), ("L1", l1), ("Ls", h + self.am / 4.0), ("hs", 675.0 + c), ("bt", h), ("D", 500.0 + aa - z)];
                self.put(s, b, at, "REBAR", &props, &attrs, "1")?;
            }
        }
        self.an = self.am;
        Ok(())
    }

    /// The bottom extra bar of the span.
    fn bottom_extra(&mut self, s: &mut Session, a: Vec2) -> Result<()> {
        let clear = (self.s - 50.0 - self.g * self.h - self.at * self.as_) / (self.as_ - 1.0);
        let nb = ceil(self.au / (self.as_ - 1.0)) + 1.0;
        let lift = if (clear - (nb - 1.0) * self.av) / nb < 30.0 { 75.0 } else { 0.0 };
        let ls = (self.am / 80.0).round_ties_even() * 10.0;
        self.ins.bp = [1; 4];
        self.ml += 1;
        let attrs = [("SH", format!("1{}", letter(self.ml))), ("FI", format!("{}/g{}", number_text(self.au), number_text(self.av)))];
        let props = [("Ls", ls), ("L", self.am - 2.0 * ls), ("hs", 675.0 + lift)];
        let at = Vec2::new(a.x + self.v / 2.0 + self.ad + ls, a.y - self.r - self.aa + lift);
        self.put(s, "Thang0", at, "REBAR", &props, &attrs, "1")?;
        self.dims.push(self.v + ls);
        self.dims.push(self.v + self.am - ls);
        Ok(())
    }

    /// The beam's title, from the title record to `x_end`.
    fn finish(&mut self, s: &mut Session, x_end: f64) -> Result<()> {
        let t = self.title;
        let len = self.level.chars().count() as f64;
        let d1 = if instr(&self.level, "%%p") > 0 { (len - 2.0) * 75.0 - 25.0 } else { len * 75.0 - 25.0 };
        let props = [("h", t.c), ("DamCao", t.d), ("HaCot", t.e), ("b", t.f), ("D1", d1), ("DamDai", x_end - t.a)];
        let name = format!("{} (SL:{}{})", self.name, if self.qty < 10 { "0" } else { "" }, self.qty);
        let attrs = [("CAODO", self.level.clone()), ("TENDAM", name)];
        let vis = if t.e > 0.0 { "1" } else { "0" };
        self.put(s, "Finish", Vec2::new(t.a, t.b), "DIM", &props, &attrs, vis)?;
        Ok(())
    }

    /// The first `count` cross beams of support k.
    fn cross_beams(&mut self, s: &mut Session, k: usize, a: Vec2, count: usize) -> Result<()> {
        let n = self.n;
        let mut cum = 0.0;
        let list = self.rows[k].cross.clone();
        for (i, c) in list.iter().take(count).enumerate() {
            let (w, hh, dist, slab) = cross(c)?;
            cum += dist;
            let first = k == 0 && i == 0;
            let lastb = k == n - 1 && i == count - 1;
            let (aa, z, v) = (self.aa, self.z, self.v);
            let mut ha = aa.min(z);
            if first {
                ha = aa;
            }
            if lastb {
                ha = z;
            }
            if dist > v {
                ha = aa;
            }
            if self.bf == "COTMAI" {
                ha = self.ac;
            }
            let props = [
                ("DamCao", hh * SCALE),
                ("DamRong", w),
                ("HaCotTrai", if dist > v || first { aa } else { z }),
                ("NhipThongThuy", if first { 0.0 } else { a.x + cum - self.a7 - w / 2.0 }),
                ("SanPhai", if lastb { 0.0 } else { slab * SCALE }),
                ("SanTrai", self.a6 * SCALE),
                ("DaiHaCot", 0.0),
                ("DaiCao", self.r),
                ("HaCot", ha),
                ("HaCotPhai", if lastb { z } else { aa }),
            ];
            let attrs = [("SH", self.bi.clone()), ("FI", format!("10{}{}a50", self.sym(), number_text(self.g)))];
            let vis = if dist < v { "0" } else { "1" };
            self.put(s, "Damgiao", Vec2::new(a.x - w / 2.0 + cum, a.y), "HIDDEN_LINE", &props, &attrs, vis)?;
            if dist > v / 2.0 + w / 2.0 + self.ad {
                let at = v / 2.0 - self.ad + cum - w / 2.0;
                self.dims.push(at);
                self.dims.push(at + w);
            }
            self.a6 = slab;
            self.a7 = a.x + cum + w / 2.0;
        }
        Ok(())
    }

    /// The dimension chain under support k and its span, from `o` (the support's left face).
    fn dimension(&mut self, s: &mut Session, o: Vec2) -> Result<()> {
        let mut d = std::mem::take(&mut self.dims);
        d.sort_by(f64::total_cmp);
        let y0 = self.bo.y - self.ah - 550.0;
        for pair in d.windows(2) {
            if pair[0] == pair[1] {
                continue;
            }
            aligned(s, o.x + pair[0], o.x + pair[1], y0, 300.0, DIM_STYLE)?;
        }
        Ok(())
    }

    /// Side bars in a deep span, stopping where the next beam's side bars come in.
    fn side_bars(&mut self, s: &mut Session, k: usize, x0: f64, y0: f64) -> Result<()> {
        let n = self.n;
        let r = self.r;
        let o = if r > 700.0 * SCALE { (ceil(r / 400.0 / SCALE) - 1.0) as usize } else { 0 };
        if o == 0 {
            return Ok(());
        }
        let az = r / (o as f64 + 1.0);
        let depth: Vec<f64> = (0..o).map(|i| self.aa + az * (i as f64 + 1.0)).collect();
        let mut dd = vec![0.0; o];
        if k > 0 {
            self.a2 = self.rows[k - 1].beam_height * SCALE;
        }
        let ml = if self.a2 > 1750.0 { (ceil(self.a2 / 1000.0) - 1.0) as usize } else { 0 };
        let mut left = vec![true; o];
        if ml != 0 {
            let a0 = self.a2 / (ml as f64 + 1.0);
            let ax = (self.v - 100.0) * SCALE / 6.0;
            let mut pl: Vec<f64> = (0..ml).map(|m| self.z + a0 * (m as f64 + 1.0)).collect();
            for i in 0..o {
                for p in pl.iter_mut() {
                    if depth[i] + ax >= *p && depth[i] - ax <= *p && *p > self.z {
                        left[i] = false;
                        dd[i] = *p - depth[i];
                        *p = 0.0;
                    }
                }
            }
        }
        if k + 1 < n {
            self.a4 = self.rows[k + 1].beam_height * SCALE;
        }
        let nr = if self.a4 > 1750.0 { (ceil(self.a4 / 1000.0) - 1.0) as usize } else { 0 };
        let mut right = vec![true; o];
        if !(nr == 0 || k + 2 == n) {
            let a1 = self.a4 / (nr as f64 + 1.0);
            let ay = (self.af - 100.0) * SCALE / 6.0;
            let mut pr: Vec<f64> = (0..nr).map(|m| self.ab + a1 * (m as f64 + 1.0)).collect();
            for i in 0..o {
                for p in pr.iter_mut() {
                    if depth[i] + ay >= *p && depth[i] - ay <= *p && *p > self.ab {
                        right[i] = false;
                        *p = 0.0;
                    }
                }
            }
        }
        let fi = if self.s < 220.0 {
            "2%%c8"
        } else if self.s >= 400.0 {
            "2/g12"
        } else {
            "2/g10"
        };
        for i in 0..o {
            let props = [("L", self.am + self.v + self.af), ("bt", self.v), ("bp", self.af), ("hs", 375.0), ("Ls", self.v + self.am / 4.0), ("D", 500.0 + dd[i])];
            self.ins.bp = [1, 1, 0, 0];
            let block = match (left[i], right[i]) {
                (true, true) => "Thang0",
                (true, false) => "Dau0",
                (false, true) => "Cuoi",
                (false, false) => "Giua",
            };
            self.put(s, block, Vec2::new(x0, y0 - depth[i]), "REBAR", &props, &[("SH", "5".into()), ("FI", fi.into())], "0")?;
        }
        Ok(())
    }

    /// Draw every support and span (VD.dll's main loop).
    fn draw(&mut self, s: &mut Session, row_len: f64) -> Result<()> {
        let n = self.n;
        let p = self.p;
        let pos = |g: &Gen| Vec2::new(p.x + g.ai, p.y - g.aj);
        for k in 0..n {
            self.load(k);
            if k == 0 {
                self.title = Title { a: self.bo.x - self.v / 2.0 + self.ad, b: self.bo.y, c: self.bx[0] + 325.0, d: self.r, e: self.t, f: 200.0 };
            }
            let val = pos(self);
            let al = self.ai + self.v + self.ae - (self.v + self.af) / 2.0 + self.ad - self.ag + self.af;
            self.dims = vec![0.0, self.v / 2.0 - self.ad, self.v, self.v + self.am];
            if row_len != 0.0 && al > row_len - 1500.0 {
                // The rest goes on a new row: this support ends the old one, with a break mark.
                let ae = self.ae;
                self.ae = 0.0;
                self.aj += 6160.0;
                self.ai = 500.0;
                self.ah = self.bx[k];
                self.support(s, k, val)?;
                self.ae = ae;
                if self.f > 0 {
                    self.cross_beams(s, k, val, 1)?;
                }
                let props = [("Dp", self.aa), ("hp", self.r), ("hp1", self.r / 2.0)];
                self.put(s, "Nhipphu", Vec2::new(val.x + self.v / 2.0 + self.ad, val.y), "BEAM", &props, &[], "0")?;
                self.finish(s, val.x)?;
                let next = self.bx.get(k + 1).copied().unwrap_or(self.bx[k]);
                self.title = Title { a: p.x + self.ai, b: p.y - self.aj, c: next + 325.0, d: self.r, e: self.t, f: self.v + self.ad + 700.0 };
                let props = [("Dt", self.z), ("ht", self.w), ("ht1", self.w / 2.0)];
                self.put(s, "Nhipphu", Vec2::new(p.x + self.ai - self.v / 2.0 + self.ad, p.y - self.aj), "BEAM", &props, &[], "doixung")?;
            }
            self.bo = pos(self);
            if k != n - 1 {
                self.ah = self.bx[k + 1];
            }
            let bo = self.bo;
            self.support(s, k, bo)?;
            if k == n - 1 {
                self.finish(s, bo.x + self.v / 2.0 + self.ad)?;
            }
            if !(k == n - 1 && !self.symmetric) {
                self.span(s, k, bo)?;
                self.section(s, k, Vec2::new(bo.x + 750.0, bo.y - 6500.0))?;
                let (aa, aj, z, ab, x, w, y) = (self.aa, self.aj, self.z, self.ab, self.x, self.w, self.y);
                self.bar(s, k, aa + aj, self.aw * self.ap, 0, -z, -aa, -ab)?;
                self.bar(s, k, aa + x + aj, self.aw * self.at, 1, w + z, x + aa, y + ab)?;
                if self.au != 0.0 {
                    self.bottom_extra(s, bo)?;
                }
                self.side_bars(s, k, bo.x - self.v / 2.0 + self.ad, bo.y)?;
            }
            let l = self.aw * self.ar;
            self.top_extra(s, k, val, bo, l)?;
            if self.f > 0 {
                let f = self.f;
                self.cross_beams(s, k, bo, f)?;
            }
            self.dimension(s, Vec2::new(bo.x - self.v / 2.0 + self.ad, bo.y))?;
            self.ai += self.ae;
        }
        Ok(())
    }
}

/// Draw the beam of form `f` from point `at` (the first axis, at the beam's top).
pub fn draw(s: &mut Session, f: &Form, at: Vec2) -> Result<Value> {
    let n = supports(f);
    check(f)?;
    let d = s.doc()?;
    let missing: Vec<&str> = LAYERS.iter().copied().filter(|l| d.layer(l).is_none()).collect();
    if !missing.is_empty() {
        let layers = missing.join(", ");
        return Err(EngineError::Other(format!("VD: the drawing has no layer {layers}; draw in Beam template.dwg or copy its layers")));
    }
    if d.dim_style(DIM_STYLE).is_none() {
        return Err(EngineError::Other("VD: the drawing has no dimension style 1-50; draw in Beam template.dwg or copy it".into()));
    }
    let rows = rows(f, n);
    let row_len = vb_val(&f.row_len);
    let mut g = Gen {
        n,
        bx: row_heights(&rows, row_len),
        rows,
        cuts: f.bars.iter().map(|b| b.cut.clone()).collect(),
        bars: bars(f),
        stir: stirrup_marks(f, n)?,
        p: at,
        bo: at,
        symmetric: f.symmetric,
        level: f.level.clone(),
        name: f.name.clone(),
        qty: ri(vb_val(&f.qty)).clamp(0, 255),
        axis_label: f.axis_label.clone(),
        a8: -vb_val(&f.offset),
        slab: vb_val(&f.slab),
        aw: vb_val(&f.anchor),
        ..Default::default()
    };
    let before = s.doc()?.clone();
    let r = g.draw(s, row_len);
    if r.is_err() || !g.ins.missing.is_empty() {
        *s.doc_mut()? = before;
    }
    r?;
    if !g.ins.missing.is_empty() {
        let blocks = g.ins.missing.iter().cloned().collect::<Vec<_>>().join(", ");
        return Err(EngineError::Other(format!("VD: the drawing has no block {blocks}; draw in Beam template.dwg or insert them from it")));
    }
    for i in g.ins.issues.iter().take(10) {
        s.echo(format!("VD: {i}"));
    }
    Ok(json!({"supports": n, "issues": g.ins.issues.len()}))
}

// ---------------- the command ----------------

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("vd", "VD: draw a beam's elevation", run)
            .params("{at: [x, y] (the first axis at the beam's top)} → {supports, issues}; the beam is the form's (netlpc.vd)")
            .interactive(|_| Ok(Box::new(VdM::default()))),
    ]
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("vd", "`at` (the point to draw at) is required"))?;
    let f = s.netlpc.vd.clone();
    let r = draw(s, &f, at)?;
    s.netlpc.vd.last_name = f.name.clone();
    Ok(r)
}

/// Typed: the point (MainFrm's checks first), or with the keyword Scan ("Quét đường"), the
/// lines to fill the form from.
#[derive(Default)]
struct VdM {
    scan: Option<SelectPhase>,
}

impl Interactive for VdM {
    fn name(&self) -> &'static str {
        "VD"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match &self.scan {
            Some(sel) if sel.removing => sel.prompt(),
            Some(_) => Prompt::new("Select objects", Accept::SELECT),
            None => Prompt::new("Chọn điểm vẽ dầm", Accept::POINT).kw(&["Scan"]),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Some(sel) = &mut self.scan {
            return Ok(match sel.feed(s, &input)? {
                SelOutcome::Empty => Step::Done,
                SelOutcome::More => Step::Continue,
                SelOutcome::Done(hs) => {
                    let lines = scan_lines(s, &hs)?;
                    scan(&mut s.netlpc.vd, &lines);
                    Step::Done
                }
            });
        }
        let at = match input {
            Input::Keyword(k) if k.eq_ignore_ascii_case("Scan") => {
                self.scan = Some(SelectPhase::default());
                return Ok(Step::Continue);
            }
            Input::Point(at) => at,
            Input::Enter => return Ok(Step::Done),
            _ => return Ok(Step::Continue),
        };
        let f = s.netlpc.vd.clone();
        match check(&f) {
            Err(e) => {
                s.echo(e.to_string());
                return Ok(Step::Done);
            }
            Ok(warnings) => warnings.into_iter().for_each(|w| s.echo(w)),
        }
        match draw(s, &f, at) {
            Ok(_) => s.netlpc.vd.last_name = f.name.clone(),
            Err(e) => s.echo(e.to_string()),
        }
        Ok(Step::Done)
    }
}

// ---------------- Quét đường ----------------

/// The selected LINEs on BEAM, COLUMN and CENTER_LINE: (layer, leftmost x, length rounded).
fn scan_lines(s: &Session, hs: &[Handle]) -> Result<Vec<(String, f64, f64)>> {
    let d = s.doc()?;
    Ok(hs
        .iter()
        .filter_map(|h| d.entity(*h))
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) if ["BEAM", "COLUMN", "CENTER_LINE"].iter().any(|n| n.eq_ignore_ascii_case(&e.common.layer)) => {
                Some((e.common.layer.to_ascii_uppercase(), l.a.x.min(l.b.x), l.a.xy().dist(l.b.xy()).round_ties_even()))
            }
            _ => None,
        })
        .collect())
}

/// "Quét đường": the supports of form `f` from a plan strip, as ScanMod reads it: a COLUMN line
/// per support (its length the width), a BEAM line per cross beam, CENTER_LINE lines for axes.
/// The axis name is "-" where no axis crosses the column, left empty where one does; cross
/// beams get height 0 (both as VD.dll); beam sizes are left to fill in.
pub fn scan(f: &mut Form, lines: &[(String, f64, f64)]) {
    let r = |v: f64| v.round_ties_even();
    let mut axes: Vec<f64> = lines.iter().filter(|l| l.0 == "CENTER_LINE").map(|l| r(l.1)).collect();
    let mut cols: Vec<(f64, f64)> = lines.iter().filter(|l| l.0 == "COLUMN").map(|l| (l.1, l.2)).collect();
    let mut beams: Vec<(f64, f64)> = lines.iter().filter(|l| l.0 == "BEAM").map(|l| (l.1, l.2)).collect();
    axes.sort_by(f64::total_cmp);
    cols.sort_by(|a, b| a.0.total_cmp(&b.0));
    beams.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = cols.len();
    if n == 0 {
        return;
    }
    let mut geo: Vec<GeoRow> = Vec::with_capacity(n);
    let mut offsets: Vec<f64> = Vec::with_capacity(n);
    for (c, &(mx, ml)) in cols.iter().enumerate() {
        let mut j = None;
        for &x in &axes {
            if mx <= x && x <= mx + ml {
                j = Some(-r(x - mx - ml / 2.0) + 0.0);
            }
        }
        let jv = j.unwrap_or(0.0);
        let kk = if c == n - 1 { r(mx + 2.0 * ml) } else { r(cols[c + 1].0) };
        let mut cross = Vec::new();
        for (b, &(bx, bl)) in beams.iter().enumerate() {
            if !(mx <= bx + bl && bx + bl <= kk) {
                continue;
            }
            // Over the column (or the first beam): from the axis; else from the beam before.
            let l = match b.checked_sub(1).map(|p| beams[p]) {
                Some((px, pl)) if bx >= mx + ml => r((bx + bl / 2.0) - (px + pl / 2.0)),
                _ => r(bx - mx + bl / 2.0 - ml / 2.0 + jv),
            };
            cross.push(format!("{}a0b{}c{}", number_text(bl), number_text(l), f.slab));
        }
        geo.push(GeoRow {
            axis: if j.is_some() { String::new() } else { "-".into() },
            kind: "COT".into(),
            width: number_text(r(ml)),
            offset: number_text(jv),
            cross,
            ..Default::default()
        });
        offsets.push(jv);
    }
    for c in 1..n {
        let (m0, m1) = (cols[c - 1], cols[c]);
        geo[c - 1].spacing = number_text(r(m1.0 - m0.0 + m1.1 / 2.0 - m0.1 / 2.0 + offsets[c - 1] - offsets[c]));
    }
    geo[n - 1].spacing = "0".into();
    f.geo = geo;
    f.sync_bars();
}
