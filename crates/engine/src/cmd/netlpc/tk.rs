//! TK.dll (Thống kê thép, SUSCONS): steel schedules from LPC's template blocks, one row block per
//! bar mark, and SS to edit a row.
//!
//! - TKS: slab bars (blocks on REBAR: ST-Am, ST-AmM, ST-Duong, ST-DuongG, ST-2Lop, ST-SH1, ST-SH2).
//! - TKD: a beam from its elevation (spans Nhipdam/Nhipngan/Nhipdx, sections MC, the title
//!   Finish, bars on REBAR); see [`super::tkbeam`].
//! - TKMC: a beam from one section MC (bars SHthep, ties Moc); see [`super::tkbeam`].
//! - TKTC: a column (ThepDoc, GCThepDoc, Dai*, Tang, TD, Mong); see [`super::tkcol`].
//! - HTC: the story heights and critical zones of the column's Tang blocks; see [`super::tkcol`].
//! - TKT: bars from mark blocks SHTK (title TENCKSHTK).
//! - SS: edit schedule rows (mark, count, diameter, lengths, members; lap and bar length).
//!
//! Rows are the blocks thang-, moctrai-, am-, dai-, luoi-, tron-ntluyen at scale 125 on layer
//! TKT-Steel, 562.5 apart going down from the point picked; the header TenSLCK (member name and
//! quantity) on TEXT1 beside them. Lengths add a lap of `lap × Ø` for each full bar length
//! (`lap-module`, 45-11700 by default; SS changes them for the session, TK.dll kept them in the
//! registry).
//!
//! Blocks are recognised as TK.dll recognises them: dynamic blocks by name, the bars of TKS and
//! TKD by their layer. Fixed from TK.dll, which kept every value in globals: a value a block does
//! not have is not the previous block's; `%%c16` reads Ø16 (TK.dll read the last digit only);
//! a one-sided anchor does not add the previous row's third length; a missing block or layer
//! stops before anything is drawn, and a failure takes back the rows drawn (TK.dll left them);
//! TKMC adds the tie row of a 3- or 5-leg stirrup once, not after every bar; TKD keeps the
//! stirrups of a span whose tie mark another span already has; TKTC gives the rows the column's
//! quantity also without stirrups; SS edits every row selected, a stirrup's length doubled each
//! time. The beam height TKTC asks for takes 600 on Enter (Esc ends the command in UbotCAD).

use std::f64::consts::PI;

use cadcraft_doc::{EntityKind, Handle, dynblock};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::number_text;
use super::sht::vb_val;
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, point_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub const ROW_LAYER: &str = "TKT-Steel";
pub const HEADER_LAYER: &str = "TEXT1";
pub const HEADER: &str = "TenSLCK";
const ROW_PITCH: f64 = 562.5;
const SCALE: f64 = 125.0;
const MAX_OBJECTS: usize = 100_000;
pub const THANG: &str = "thang-ntluyen";
pub const MOCTRAI: &str = "moctrai-ntluyen";
pub const AM: &str = "am-ntluyen";
pub const DAI: &str = "dai-ntluyen";
pub const LUOI: &str = "luoi-ntluyen";
pub const TRON: &str = "tron-ntluyen";
/// The rows SS edits (not tron-ntluyen, as in TK.dll).
pub const SS_ROWS: [&str; 5] = [MOCTRAI, AM, DAI, LUOI, THANG];

/// TK's settings: lap = `lap × Ø`, a lap for each full `module` (mm) of bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub lap: i64,
    pub module: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { lap: 45, module: 11700 }
    }
}

/// What TK keeps in a session: its settings, and the rows SS has yet to edit (the interface
/// shows its dialog for each).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub settings: Settings,
    pub ss_queue: Vec<Handle>,
}

// ---------------- VB helpers ----------------

/// `(int)Math.Round(x)`: half to even.
pub(super) fn ri(x: f64) -> i64 {
    if x.is_finite() && x.abs() < 9.0e18 { x.round_ties_even() as i64 } else { 0 }
}

fn r2(x: f64) -> f64 {
    if x.abs() < 1e16 { (x * 100.0).round_ties_even() / 100.0 } else { x }
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// VB's InStr (1-based, 0 when absent).
pub(super) fn instr(s: &str, pat: &str) -> usize {
    let (s, p) = (chars(s), chars(pat));
    if p.is_empty() || p.len() > s.len() {
        return 0;
    }
    s.windows(p.len()).position(|w| w == p.as_slice()).map_or(0, |i| i + 1)
}

/// VB's Mid(s, start, len) (start from 1; past the end is empty).
pub(super) fn mid(s: &str, start: usize, len: usize) -> String {
    s.chars().skip(start.saturating_sub(1)).take(len).collect()
}

/// VB's Right(s, n).
pub(super) fn right(s: &str, n: usize) -> String {
    let c = chars(s);
    c[c.len().saturating_sub(n)..].iter().collect()
}

/// VB's Left(s, n).
pub(super) fn left(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// "Ø d a s" (`%%c8a150`): (diameter, spacing). TK.dll needs the `a` third or later.
pub(super) fn pa(s: &str, cmd: &str) -> Result<(i64, f64)> {
    let p = instr(s, "a");
    if p < 3 {
        return Err(EngineError::Other(format!("{cmd}: \"{s}\" is not a bar spacing like %%c8a150")));
    }
    let spacing = vb_val(&right(s, s.chars().count() - p));
    let mut dia = vb_val(&mid(s, p - 2, 2));
    if dia == 0.0 {
        dia = vb_val(&mid(s, p - 1, 1));
    }
    Ok((ri(dia), spacing))
}

/// "n Ø d" (`4/g20`, `4%%c20`): (count, diameter).
pub(super) fn pg(s: &str, cmd: &str) -> Result<(i64, i64)> {
    let mut p = instr(s, "/g");
    if p == 0 {
        p = instr(s, "%%c");
    }
    if p == 0 {
        return Err(EngineError::Other(format!("{cmd}: \"{s}\" is not bars like 4/g20 or 4%%c20")));
    }
    let n = s.chars().count();
    let count = vb_val(&left(s, p - 1));
    let mut dia = vb_val(&right(s, n.saturating_sub(p + 1)));
    if dia == 0.0 {
        dia = vb_val(&right(s, n.saturating_sub(p + 2)));
    }
    Ok((ri(count), ri(dia)))
}

/// TK.dll's sort of marks: ignoring case, as text (`10` before `2`); stable.
pub(super) fn sort_by_mark<T>(v: &mut [T], mark: impl Fn(&T) -> &str) {
    v.sort_by_cached_key(|x| mark(x).to_lowercase());
}

// ---------------- blocks of the drawing ----------------

/// A block reference as TK reads it.
#[derive(Clone, Debug)]
pub(super) struct Blk {
    pub h: Handle,
    /// The dynamic block's name; a block that is not dynamic is "False", as in TK.dll.
    pub name: String,
    pub layer: String,
    pub at: Vec2,
    pub attrs: Vec<(String, String)>,
    pub props: Vec<(String, String)>,
}

impl Blk {
    pub fn attr(&self, tag: &str) -> Option<&str> {
        self.attrs.iter().find(|(t, _)| t == tag).map(|(_, v)| v.as_str())
    }
    pub fn prop(&self, name: &str) -> Option<f64> {
        self.prop_text(name).map(vb_val)
    }
    pub fn prop_text(&self, name: &str) -> Option<&str> {
        self.props.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    pub fn x(&self) -> f64 {
        self.at.x
    }
    pub fn y(&self) -> f64 {
        self.at.y
    }
}

/// The block references among `handles` (in their order), on one of `layers` when given.
pub(super) fn blocks(s: &Session, handles: &[Handle], layers: &[&str]) -> Result<Vec<Blk>> {
    let d = s.doc()?;
    let mut out = Vec::new();
    for &h in handles {
        let Some(e) = d.entity(h) else { continue };
        let EntityKind::Insert(ins) = &e.kind else { continue };
        if !layers.is_empty() && !layers.iter().any(|l| l.eq_ignore_ascii_case(&e.common.layer)) {
            continue;
        }
        let (name, props) = match dynblock::all_properties(d, h) {
            Some((_, p)) => (dynblock::effective_name(d, h).unwrap_or_else(|| ins.block.clone()), p.into_iter().map(|p| (p.name, p.value)).collect()),
            None => ("False".to_string(), Vec::new()),
        };
        let attrs = ins.attribs.iter().map(|a| (a.tag.clone(), a.text.value.clone())).collect();
        out.push(Blk { h, name, layer: e.common.layer.clone(), at: Vec2::new(ins.insert.x, ins.insert.y), attrs, props });
    }
    Ok(out)
}

// ---------------- schedule rows ----------------

/// One schedule row: mark, diameter, bars per member, members, the three lengths, the block.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub sh: String,
    pub dia: i64,
    pub count: i64,
    pub qty: i64,
    pub l: [i64; 3],
    pub block: &'static str,
}

/// A schedule: its rows and its header (member name, quantity), if it has one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schedule {
    pub rows: Vec<Row>,
    pub header: Option<(String, i64)>,
}

/// The row's attributes as TK.dll's row emitter writes them.
pub(super) fn row_values(r: &Row, st: &Settings) -> Result<Map<String, Value>> {
    let module = if r.dia < 10 { 999_999 } else { st.module };
    if module <= 0 {
        return Err(EngineError::Other("TK: the bar length (module) must be above 0".into()));
    }
    let sum = r.l[0] + r.l[1] + r.l[2];
    let laps = (sum as f64 / module as f64).floor();
    let nlap = ri(laps);
    let mut cd = sum as f64 + (st.lap * r.dia * nlap) as f64;
    if r.block == DAI {
        cd *= 2.0;
    }
    let sltb = r.count * r.qty;
    let tcd = r2(cd / 1000.0 * sltb as f64);
    let tkl = ((r.dia as f64 / 2.0).powi(2) * PI * tcd * 0.00785).round_ties_even();
    let mut m = Map::new();
    let mut put = |k: &str, v: String| {
        m.insert(k.into(), Value::String(v));
    };
    put("SH", r.sh.clone());
    put("DK", r.dia.to_string());
    put("SLKC", r.qty.to_string());
    put("SLT", r.count.to_string());
    put("L1", r.l[0].to_string());
    put("L2", r.l[1].to_string());
    put("L3", r.l[2].to_string());
    put("CD", number_text(cd));
    put("SLTB", sltb.to_string());
    put("TCD", number_text(tcd));
    put("TKL", number_text(tkl));
    if nlap > 0 {
        put("CDTONG", format!("({sum}+{}*{})", number_text(laps), r.dia * st.lap));
    }
    Ok(m)
}

/// Insert the schedule at `at`: rows going down, then the header beside their middle. Checks
/// first that the blocks and layers are there; takes back what it drew if a row fails.
pub(super) fn emit(s: &mut Session, cmd: &str, at: Vec2, sch: &Schedule) -> Result<Value> {
    let st = s.netlpc.tk.settings.clone();
    let mut need: Vec<&str> = Vec::new();
    for r in &sch.rows {
        if !need.contains(&r.block) {
            need.push(r.block);
        }
    }
    if sch.header.is_some() {
        need.push(HEADER);
    }
    let d = s.doc()?;
    let missing: Vec<&str> = need.iter().copied().filter(|b| d.block(b).is_none()).collect();
    if !missing.is_empty() {
        let names = missing.join(", ");
        return Err(EngineError::Other(format!("{cmd}: the drawing has no block {names}; insert it from the template drawing and run again")));
    }
    for (layer, used) in [(ROW_LAYER, !sch.rows.is_empty()), (HEADER_LAYER, sch.header.is_some())] {
        if used && d.layer(layer).is_none() {
            return Err(EngineError::Other(format!("{cmd}: the drawing has no layer {layer}")));
        }
    }
    let before = d.clone();
    let mut run = || -> Result<()> {
        let mut bf = 0.0;
        for r in &sch.rows {
            let vals = row_values(r, &st)?;
            let h = crate::cmd::blocks::insert(s, r.block, Vec2::new(at.x, at.y - bf), SCALE, 0.0, &vals)?;
            s.doc_mut()?.modify_entity(h, |e| e.common.layer = ROW_LAYER.into())?;
            bf += ROW_PITCH;
        }
        if let Some((name, qty)) = &sch.header {
            let mut vals = Map::new();
            vals.insert("TENCK".into(), json!(name));
            vals.insert("SL".into(), json!(format!("{}{qty}", if *qty < 10 { "0" } else { "" })));
            let h = crate::cmd::blocks::insert(s, HEADER, Vec2::new(at.x, at.y - bf / 2.0), SCALE, 0.0, &vals)?;
            s.doc_mut()?.modify_entity(h, |e| e.common.layer = HEADER_LAYER.into())?;
        }
        Ok(())
    };
    if let Err(e) = run() {
        *s.doc_mut()? = before;
        return Err(e);
    }
    Ok(json!({"rows": sch.rows.len()}))
}

// ---------------- TKS ----------------

struct Slab {
    sh: String,
    name: String,
    kieu: String,
    dia: i64,
    len: i64,
    ln1: i64,
    ln2: i64,
    cov1: i64,
    cov2: i64,
    count: i64,
}

fn byte(v: f64, cmd: &str, what: &str) -> Result<i64> {
    let r = ri(v);
    if (0..=255).contains(&r) { Ok(r) } else { Err(EngineError::Other(format!("{cmd}: {what} {r} is not from 0 to 255"))) }
}

fn bars_of(spacing: f64, width: f64, sh: &str) -> Result<i64> {
    if spacing == 0.0 {
        return Err(EngineError::Other(format!("TKS: the bar {sh} has no spacing (FI like %%c8a150)")));
    }
    Ok(ri(ri(width / spacing + 1.0) as f64))
}

pub(super) fn tks(blks: &[Blk]) -> Result<(Schedule, Vec<String>)> {
    let mut list: Vec<Slab> = Vec::new();
    let mut notes = Vec::new();
    for b in blks {
        let (mut l, mut ln1, mut ln2) = (0.0, 0i64, 0i64);
        let mut width = b.prop("b").unwrap_or(0.0);
        let (mut cov1, mut cov2) = (0, 0);
        let mut kieu = b.prop_text("Kieuthep").unwrap_or_default().to_string();
        if let Some(v) = b.prop("Ln1") {
            ln1 = ri(v);
        }
        if let Some(v) = b.prop("Ln2") {
            ln2 = ri(v);
        }
        if let Some(v) = b.prop("L") {
            l = v;
        }
        if let Some(v) = b.prop("LopBV1") {
            cov1 = byte(v, "TKS", "LopBV1")?;
        }
        if let Some(v) = b.prop("LopBV2") {
            cov2 = byte(v, "TKS", "LopBV2")?;
        }
        let sh = b.attr("SH").unwrap_or_default().to_string();
        let fi = b.attr("FI").unwrap_or_default().to_lowercase();
        let sha = b.attr("SHA").unwrap_or_default().to_string();
        let fia = b.attr("FIA").unwrap_or_default().to_string();
        if let Some(v) = b.attr("NEOTRAI") {
            ln1 = ri(vb_val(v));
        }
        if let Some(v) = b.attr("NEOPHAI") {
            ln2 = ri(vb_val(v));
        }
        if let Some(v) = b.attr("CHIEUDAI") {
            l = vb_val(v);
        }
        if let Some(v) = b.attr("KIEUTHEP") {
            kieu = v.to_string();
        }
        if b.name == "False" {
            if !notes.contains(&b.name) {
                notes.push(b.name.clone());
            }
            continue;
        }
        let (dia, sp) = if fi.is_empty() { (0, 0.0) } else { pa(&fi, "TKS")? };
        width = width.max(0.0);
        let len = ri(ri(l / 10.0) as f64 * 10.0);
        let mut count = bars_of(sp, width, &sh)?;
        if kieu == "Doi" {
            count *= 2;
        }
        list.push(Slab { sh, name: b.name.clone(), kieu: kieu.clone(), dia, len, ln1, ln2, cov1, cov2, count });
        if b.name == "ST-SH2" || b.name == "ST-2Lop" {
            let (dia2, sp2) = if fia.is_empty() { (0, 0.0) } else { pa(&fia, "TKS")? };
            let count = bars_of(sp2, width, &sha)?;
            list.push(Slab { sh: sha, name: "ST-Duong".into(), kieu, dia: dia2, len, ln1, ln2, cov1, cov2, count });
        }
    }
    sort_by_mark(&mut list, |e| &e.sh);
    let mut merged: Vec<Slab> = Vec::new();
    for e in list {
        match merged.iter_mut().find(|m| m.sh == e.sh) {
            Some(m) => m.count += e.count,
            None => merged.push(e),
        }
    }
    let mut rows = Vec::new();
    for e in merged {
        let body = e.len - e.cov1 - e.cov2;
        let straight = ([body, 0, 0], THANG);
        let tie = ([e.dia * 10, body, e.dia * 10], LUOI);
        let anchor = if e.ln1 > 30 && e.ln2 > 30 {
            ([e.ln1, body, e.ln2], AM)
        } else if e.ln1 > 30 || e.ln2 > 30 {
            ([e.ln1.max(e.ln2), body, 0], MOCTRAI)
        } else {
            straight
        };
        let (l, block) = match e.name.as_str() {
            "ST-Am" | "ST-Duong" | "ST-DuongG" => anchor,
            "ST-AmM" => tie,
            "ST-2Lop" => {
                if e.kieu == "Neo" {
                    anchor
                } else {
                    straight
                }
            }
            "ST-SH1" => {
                if e.kieu == "M" {
                    tie
                } else {
                    anchor
                }
            }
            "ST-SH2" => {
                if e.kieu == "N" {
                    anchor
                } else {
                    straight
                }
            }
            _ => continue,
        };
        rows.push(Row { sh: e.sh, dia: e.dia, count: e.count, qty: 1, l, block });
    }
    let notes = if notes.is_empty() { Vec::new() } else { vec!["TKS: blocks on REBAR that are not dynamic are left out".to_string()] };
    Ok((Schedule { rows, header: None }, notes))
}

// ---------------- TKT ----------------

pub(super) fn tkt(blks: &[Blk]) -> Result<Schedule> {
    struct Mark {
        sh: String,
        kt: String,
        dia: i64,
        count: i64,
        d: i64,
        l1: i64,
        l2: i64,
    }
    let mut header = (String::new(), 1i64);
    let mut list = Vec::new();
    for b in blks {
        match b.name.as_str() {
            "TENCKSHTK" => {
                if let Some(v) = b.attr("TENCK") {
                    header.0 = v.to_string();
                }
                if let Some(v) = b.attr("SL") {
                    header.1 = ri(vb_val(v));
                }
            }
            "SHTK" => {
                let kt = b.prop_text("KT").unwrap_or_default().to_string();
                let sh = b.attr("SH").unwrap_or_default().to_string();
                let fi = b.attr("FI").unwrap_or_default().to_lowercase();
                let num = |t: &str| b.attr(t).map(|v| ri(vb_val(v))).unwrap_or(0);
                let (l, l1, l2, mut d) = (num("L"), num("L1"), num("L2"), num("D"));
                let (mut count, mut dia) = (0, 0);
                if !fi.is_empty() {
                    let mut p = instr(&fi, "/g");
                    if p == 0 {
                        p = instr(&fi, "%%c");
                    }
                    if p == 0 {
                        return Err(EngineError::Other(format!("TKT: \"{fi}\" is not bars like 4/g20 or 4%%c20")));
                    }
                    let pa = instr(&fi, "a");
                    count = ri(vb_val(&left(&fi, p - 1)));
                    let n = fi.chars().count();
                    let mut v = if pa == 0 { vb_val(&right(&fi, n.saturating_sub(p + 1))) } else { vb_val(&mid(&fi, p + 2, pa.saturating_sub(p + 2))) };
                    if v == 0.0 {
                        v = if pa == 0 { vb_val(&right(&fi, n.saturating_sub(p + 2))) } else { vb_val(&mid(&fi, p + 3, pa.saturating_sub(p + 3))) };
                    }
                    dia = ri(v);
                }
                if kt != "O" {
                    d = l;
                }
                list.push(Mark { sh, kt, dia, count, d, l1, l2 });
            }
            _ => {}
        }
    }
    sort_by_mark(&mut list, |m| &m.sh);
    let mut rows = Vec::new();
    for m in list {
        let (l, block) = match m.kt.as_str() {
            "U" => ([m.l1, m.d, m.l2], AM),
            "L" => ([m.l1, m.d, 0], MOCTRAI),
            "I" => ([m.d, 0, 0], THANG),
            "C" => ([10 * m.dia, m.d, 10 * m.dia], LUOI),
            "D" => ([10 * m.dia, m.d, m.l1], DAI),
            "O" => ([30 * m.dia, ri(ri(m.d as f64 * PI) as f64), 30 * m.dia], TRON),
            _ => continue,
        };
        rows.push(Row { sh: m.sh, dia: m.dia, count: m.count, qty: header.1, l, block });
    }
    Ok(Schedule { rows, header: Some(header) })
}

// ---------------- SS ----------------

/// SS's fields as typed (`None` or empty: keep the row's value).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SsFields {
    pub sh: String,
    pub sl: String,
    pub fi: String,
    pub l1: String,
    pub l2: String,
    pub l3: String,
    pub slck: String,
}

/// Which of L1, L2, L3 a row block takes in SS (the others are greyed out).
pub fn ss_lengths(block: &str) -> [bool; 3] {
    match block {
        MOCTRAI => [true, true, false],
        AM => [true, true, true],
        DAI => [false, true, true],
        LUOI => [false, true, false],
        _ => [true, false, false],
    }
}

/// The row's block name as SS reads it.
fn ss_block(s: &Session, h: Handle) -> Option<String> {
    let d = s.doc().ok()?;
    let EntityKind::Insert(ins) = &d.entity(h)?.kind else { return None };
    Some(if ins.block.starts_with('*') { dynblock::effective_name(d, h).unwrap_or_else(|| ins.block.clone()) } else { ins.block.clone() })
}

/// The fields SS shows for row `h` (its attributes).
pub fn ss_read(s: &Session, h: Handle) -> Option<(String, SsFields)> {
    let block = ss_block(s, h)?;
    let d = s.doc().ok()?;
    let EntityKind::Insert(ins) = &d.entity(h)?.kind else { return None };
    let a = |t: &str| ins.attribs.iter().find(|x| x.tag == t).map(|x| x.text.value.clone()).unwrap_or_default();
    let on = ss_lengths(&block);
    let keep = |i: usize, t: &str| if on[i] { a(t) } else { String::new() };
    let f = SsFields { sh: a("SH"), sl: a("SLT"), fi: a("DK"), l1: keep(0, "L1"), l2: keep(1, "L2"), l3: keep(2, "L3"), slck: a("SLKC") };
    Some((block, f))
}

/// Write SS's fields into row `h` and work its lengths and weights out again.
pub fn ss_write(s: &mut Session, h: Handle, f: &SsFields) -> Result<()> {
    let block = ss_block(s, h).ok_or_else(|| bad("ss", "not a schedule row"))?;
    let st = s.netlpc.tk.settings.clone();
    if st.module <= 0 {
        return Err(EngineError::Other("TK: the bar length (module) must be above 0".into()));
    }
    let filled = |t: &str| !t.trim().is_empty();
    let n = byte(vb_val(&f.fi), "SS", "FI")?;
    let on = ss_lengths(&block);
    let (e, fv, g) = match block.as_str() {
        MOCTRAI => (ri(vb_val(&f.l1)), ri(vb_val(&f.l2)), 0),
        AM => (ri(vb_val(&f.l1)), ri(vb_val(&f.l2)), ri(vb_val(&f.l3))),
        DAI => (n * 10 + 50, ri(vb_val(&f.l2)), ri(vb_val(&f.l3))),
        LUOI => (n * 10 + 50, ri(vb_val(&f.l2)), n * 10 + 50),
        _ => (ri(vb_val(&f.l1)), 0, 0),
    };
    let t = if block == DAI { 2.0 } else { 1.0 };
    let d = s.doc()?;
    let EntityKind::Insert(ins) = &d.entity(h).ok_or_else(|| bad("ss", "no such row"))?.kind else { return Err(bad("ss", "not a schedule row")) };
    let cur = |tag: &str| ins.attribs.iter().find(|x| x.tag == tag).map(|x| x.text.value.clone()).unwrap_or_default();
    let mut set: Vec<(&str, String)> = Vec::new();
    let pick = |set: &mut Vec<(&str, String)>, tag: &'static str, box_filled: bool, new: i64| -> i64 {
        if box_filled {
            set.push((tag, new.to_string()));
            new
        } else {
            ri(vb_val(&cur(tag)))
        }
    };
    if filled(&f.sh) {
        set.push(("SH", f.sh.clone()));
    }
    let dia = pick(&mut set, "DK", filled(&f.fi), n);
    let qty = pick(&mut set, "SLKC", filled(&f.slck), ri(vb_val(&f.slck)));
    let cnt = pick(&mut set, "SLT", filled(&f.sl), ri(vb_val(&f.sl)));
    let a = pick(&mut set, "L1", on[0] && filled(&f.l1), e);
    let b = pick(&mut set, "L2", on[1] && filled(&f.l2), fv);
    let c = pick(&mut set, "L3", on[2] && filled(&f.l3), g);
    let sum = a + b + c;
    let laps = (sum as f64 / st.module as f64).floor();
    let nlap = ri(laps);
    let cd = (sum as f64 + (st.lap * dia * nlap) as f64) * t;
    let sltb = cnt * qty;
    let tcd = r2(cd / 1000.0 * sltb as f64);
    let tkl = ((dia as f64 / 2.0).powi(2) * PI * tcd * 0.00785).round_ties_even();
    set.push(("CD", number_text(cd)));
    set.push(("SLTB", sltb.to_string()));
    set.push(("TCD", number_text(tcd)));
    set.push(("TKL", number_text(tkl)));
    set.push(("CDTONG", if nlap > 0 { format!("({sum}+{}*{})", number_text(laps), dia * st.lap) } else { String::new() }));
    s.doc_mut()?.modify_entity(h, |e| {
        if let EntityKind::Insert(ins) = &mut e.kind {
            for at in &mut ins.attribs {
                if let Some((_, v)) = set.iter().rev().find(|(t, _)| *t == at.tag) {
                    at.text.value = v.clone();
                }
            }
        }
    })?;
    Ok(())
}

// ---------------- commands ----------------

pub(super) fn specs() -> Vec<CommandSpec> {
    let sched = "{handles?: [handle, ...] (default: the selection), at: [x,y]} → {rows}";
    vec![
        CommandSpec::new("tks", "TKS: slab steel schedule", |s, p| run_schedule(s, p, Kind::Tks)).params(sched).interactive(|_| Ok(Box::new(TkM::new(Kind::Tks)))),
        CommandSpec::new("tkd", "TKD: beam steel schedule (elevation and sections)", |s, p| run_schedule(s, p, Kind::Tkd))
            .params(sched)
            .interactive(|_| Ok(Box::new(TkM::new(Kind::Tkd)))),
        CommandSpec::new("tkmc", "TKMC: beam steel schedule from a section", |s, p| run_schedule(s, p, Kind::Tkmc))
            .params(sched)
            .interactive(|_| Ok(Box::new(TkM::new(Kind::Tkmc)))),
        CommandSpec::new("tktc", "TKTC: column steel schedule", |s, p| run_schedule(s, p, Kind::Tktc))
            .params("{handles?: [handle, ...], at: [x,y], beam?: typical beam height (600)} → {rows}")
            .interactive(|_| Ok(Box::new(TkM::new(Kind::Tktc)))),
        CommandSpec::new("tkt", "TKT: steel schedule from SHTK marks", |s, p| run_schedule(s, p, Kind::Tkt)).params(sched).interactive(|_| Ok(Box::new(TkM::new(Kind::Tkt)))),
        CommandSpec::new("htc", "HTC: story heights and critical zones of column stories", run_htc)
            .params("{handles?: [handle, ...] (default: the selection)} → {stories, errors}")
            .interactive(|_| Ok(Box::new(TkM::new(Kind::Htc)))),
        CommandSpec::new("ss", "SS: edit steel schedule rows", run_ss)
            .params("{handles?: [handle, ...], sh?, sl?, fi?, l1?, l2?, l3?, slck?, lap?, module?} → {rows}")
            .interactive(|_| Ok(Box::new(TkM::new(Kind::Ss)))),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Tks,
    Tkd,
    Tkmc,
    Tktc,
    Tkt,
    Htc,
    Ss,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Tks => "TKS",
            Kind::Tkd => "TKD",
            Kind::Tkmc => "TKMC",
            Kind::Tktc => "TKTC",
            Kind::Tkt => "TKT",
            Kind::Htc => "HTC",
            Kind::Ss => "SS",
        }
    }
    /// The layers its selection takes.
    fn layers(self) -> &'static [&'static str] {
        match self {
            Kind::Tks | Kind::Tkt => &["REBAR"],
            Kind::Tkd => &["REBAR", "BEAM", "SECTION", "DIM"],
            Kind::Tkmc => &["REBAR_LINE", "ketcau-8", "SECTION"],
            Kind::Tktc | Kind::Htc => &["REBAR", "STORY"],
            Kind::Ss => &[],
        }
    }
}

fn schedule(s: &mut Session, kind: Kind, handles: &[Handle], beam: Option<i64>) -> Result<Schedule> {
    if handles.len() > MAX_OBJECTS {
        return Err(bad(kind.name(), "too many objects selected"));
    }
    let blks = blocks(s, handles, kind.layers())?;
    let st = s.netlpc.tk.settings.clone();
    Ok(match kind {
        Kind::Tks => {
            let (sch, notes) = tks(&blks)?;
            for n in notes {
                s.echo(n);
            }
            sch
        }
        Kind::Tkt => tkt(&blks)?,
        Kind::Tkd => {
            let mut notes = Vec::new();
            let sch = super::tkbeam::tkd(&blks, &mut notes)?;
            for n in notes {
                s.echo(n);
            }
            sch
        }
        Kind::Tkmc => super::tkbeam::tkmc(&blks, &st)?,
        Kind::Tktc => super::tkcol::tktc(&blks, beam.unwrap_or(600))?,
        Kind::Htc | Kind::Ss => Schedule::default(),
    })
}

fn run_schedule(s: &mut Session, p: &Value, kind: Kind) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad(kind.name(), "`at` (the schedule's point) is required"))?;
    let handles = targets(s, p)?;
    let beam = p.get("beam").and_then(Value::as_f64).map(ri);
    let sch = schedule(s, kind, &handles, beam)?;
    emit(s, kind.name(), at, &sch)
}

fn run_htc(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let blks = blocks(s, &handles, Kind::Htc.layers())?;
    super::tkcol::htc(s, &blks)
}

fn run_ss(s: &mut Session, p: &Value) -> Result<Value> {
    let text = |k: &str| match p.get(k) {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    for (k, field) in [("lap", 0), ("module", 1)] {
        if p.get(k).is_some() {
            let v = ri(vb_val(&text(k)));
            if field == 0 {
                s.netlpc.tk.settings.lap = v;
            } else {
                s.netlpc.tk.settings.module = v;
            }
        }
    }
    let f = SsFields { sh: text("sh"), sl: text("sl"), fi: text("fi"), l1: text("l1"), l2: text("l2"), l3: text("l3"), slck: text("slck") };
    let handles = targets(s, p)?;
    let rows: Vec<Handle> = handles.into_iter().filter(|&h| ss_block(s, h).is_some_and(|b| SS_ROWS.contains(&b.as_str()))).collect();
    for &h in &rows {
        ss_write(s, h, &f)?;
    }
    Ok(json!({"rows": rows.len()}))
}

// ---------------- the command line ----------------

struct TkM {
    kind: Kind,
    selection: SelectPhase,
    at: Option<Vec2>,
    /// TKTC's typical beam height prompt is due.
    beam: bool,
}

impl TkM {
    fn new(kind: Kind) -> Self {
        TkM { kind, selection: SelectPhase::default(), at: None, beam: false }
    }
    fn finish(&mut self, s: &mut Session, beam: Option<i64>) -> Step {
        let at = self.at.unwrap_or_default();
        let handles = self.selection.picked.clone();
        let r = schedule(s, self.kind, &handles, beam).and_then(|sch| emit(s, self.kind.name(), at, &sch));
        if let Err(e) = r {
            s.echo(e.to_string());
        }
        Step::Done
    }
}

impl Interactive for TkM {
    fn name(&self) -> &'static str {
        self.kind.name()
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::default();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.beam {
            Prompt::new("Nhập chiều cao dầm điển hình, Enter để lấy giá trị 600", Accept::NUMBER).default("600")
        } else if self.selection.done {
            Prompt::new("Chọn vị tri chèn thống kê", Accept::POINT)
        } else if self.selection.removing {
            self.selection.prompt()
        } else {
            Prompt::new("Select objects", Accept::SELECT)
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if self.beam {
            return Ok(match input {
                Input::Enter => self.finish(s, Some(600)),
                Input::Text(t) => match t.trim().parse::<i64>() {
                    Ok(v) => self.finish(s, Some(v)),
                    Err(_) => {
                        s.echo("Requires an integer value.");
                        Step::Continue
                    }
                },
                _ => Step::Continue,
            });
        }
        if !self.selection.done {
            if let Input::Pick(hs) = &input
                && self.selection.picked.len().saturating_add(hs.len()) > MAX_OBJECTS
            {
                return Err(bad(self.kind.name(), "too many objects selected"));
            }
            return match self.selection.feed(s, &input)? {
                SelOutcome::Empty => Ok(Step::Done),
                SelOutcome::More => Ok(Step::Continue),
                SelOutcome::Done(hs) => match self.kind {
                    Kind::Htc => {
                        let blks = blocks(s, &hs, Kind::Htc.layers())?;
                        if let Err(e) = super::tkcol::htc(s, &blks) {
                            s.echo(e.to_string());
                        }
                        Ok(Step::Done)
                    }
                    Kind::Ss => {
                        let rows: Vec<Handle> = hs.into_iter().filter(|&h| ss_block(s, h).is_some_and(|b| SS_ROWS.contains(&b.as_str()))).collect();
                        s.netlpc.tk.ss_queue = rows;
                        Ok(Step::Done)
                    }
                    _ => Ok(Step::Continue),
                },
            };
        }
        let Input::Point(at) = input else {
            return Ok(if matches!(input, Input::Enter) { Step::Done } else { Step::Continue });
        };
        self.at = Some(at);
        if self.kind == Kind::Tktc {
            let blks = blocks(s, &self.selection.picked, Kind::Tktc.layers())?;
            if super::tkcol::needs_beam_height(&blks) {
                self.beam = true;
                return Ok(Step::Continue);
            }
        }
        Ok(self.finish(s, None))
    }
}
