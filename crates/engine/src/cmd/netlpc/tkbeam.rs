//! TK.dll's beam schedules: TKD (a beam's elevation: spans, sections, bars, title) and TKMC (one
//! section). Section blocks are drawn at 2.5 times, hence TK.dll's `/ 2.5`.
//!
//! Fixed from TK.dll: a short span (`Nhipngan`, under 3500, whose block has no DAINHIP) counts its
//! stirrups at its own DAIGOI spacing, the one VD writes on it; TK.dll took the DAINHIP left over
//! from the span before (a span at a100 counted at a200), and failed on a first short span.

use super::tk::{AM, Blk, DAI, LUOI, MOCTRAI, Row, Schedule, Settings, THANG, instr, left, mid, pa, pg, ri, right, sort_by_mark};
use super::sht::vb_val;
use crate::{EngineError, Result};

const SPANS: [&str; 3] = ["Nhipdam", "Nhipngan", "Nhipdx"];

/// What TK.dll's row dispatcher reads.
#[derive(Clone, Debug, Default)]
struct Disp {
    kind: &'static str,
    e: f64,
    f: f64,
    g: f64,
    au: f64,
    at: f64,
    nhanh: f64,
    sh: String,
    sh1: String,
    dia: i64,
    dia1: i64,
    count: i64,
}

/// TK.dll's row dispatcher: an anchored or straight bar, or a span's stirrup with its tie row
/// (3 or 5 legs; `tie: false` leaves the tie row out).
fn dispatch(rows: &mut Vec<Row>, d: &Disp, qty: i64, tie: bool) {
    let mut count = d.count;
    let (l, block) = match d.kind {
        "Neo1" => ([ri(d.f / 2.5), ri(d.e - 30.0), 0], MOCTRAI),
        "Neo2" => ([ri(d.f / 2.5), ri(d.e - 60.0), ri(d.g / 2.5)], AM),
        "Thang0" => ([ri(d.e), 0, 0], THANG),
        _ => {
            let mut l3 = ri(d.at / 2.5 - 50.0);
            if d.nhanh == 4.0 {
                l3 = ri(((d.at / 2.5 - 50.0) / 14.8648).round_ties_even() * 10.0);
                count *= 2;
            }
            if d.nhanh == 5.0 {
                l3 = ri(((d.at - 250.0) * 0.03).round_ties_even() * 10.0 + 40.0);
                count *= 2;
            }
            ([d.dia * 10, ri(d.au / 2.5 - 50.0), l3], DAI)
        }
    };
    rows.push(Row { sh: d.sh.clone(), dia: d.dia, count, qty, l, block });
    if block == DAI && tie && (d.nhanh == 3.0 || d.nhanh == 5.0) {
        if d.nhanh == 5.0 {
            count = ri(count as f64 / 2.0);
        }
        rows.push(Row { sh: d.sh1.clone(), dia: d.dia1, count, qty, l: [d.dia1 * 10, ri(d.au / 2.5 - 50.0), d.dia1 * 10], block: LUOI });
    }
}

/// TK.dll's tie row: mark 6, across the beam's width.
fn tie_row(rows: &mut Vec<Row>, ties: i64, dia: i64, at: f64, qty: i64) {
    if ties > 0 {
        rows.push(Row { sh: "6".into(), dia, count: ties, qty, l: [dia * 10, ri(at / 2.5 - 50.0), dia * 10], block: LUOI });
    }
}

/// "D1 (SL:2)": the member's name and quantity. `name_end`: where the name ends.
fn title(t: &str, cmd: &str, name_end: impl Fn(&str, usize) -> Option<usize>) -> Result<(String, i64)> {
    let (p, q) = (instr(t, ":"), instr(t, ")"));
    let bad = || EngineError::Other(format!("{cmd}: the title \"{t}\" is not like \"D1 (SL:2)\""));
    if p == 0 || q <= p {
        return Err(bad());
    }
    let qty = ri(vb_val(&mid(t, p + 1, q - p - 1)));
    let end = name_end(t, p).ok_or_else(bad)?;
    Ok((left(t, end), qty))
}

fn need(v: f64, cmd: &str, what: &str) -> Result<f64> {
    if v == 0.0 { Err(EngineError::Other(format!("{cmd}: {what} has no spacing"))) } else { Ok(v) }
}

// ---------------- TKD ----------------

struct Bar {
    sh: String,
    count: i64,
    dia: i64,
    len: f64,
    f: f64,
    g: f64,
    xl: f64,
    xr: f64,
    y: f64,
}

struct Span {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

pub(super) fn tkd(blks: &[Blk], notes: &mut Vec<String>) -> Result<Schedule> {
    let mut stirrups: Vec<Disp> = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut bars: Vec<Bar> = Vec::new();
    let mut header: Option<(String, i64)> = None;
    let mut last_at = 0.0;
    let mcs: Vec<&Blk> = blks.iter().filter(|b| b.name == "MC").collect();
    for b in blks {
        if let Some(kind) = SPANS.iter().copied().find(|n| *n == b.name) {
            let mcname = b.attr("MC").unwrap_or_default();
            let (mut dia, mut spg, mut dia1, mut spm) = (0, 0.0, 0, 0.0);
            if let Some(sg) = b.attr("DAIGOI").filter(|v| !v.is_empty()) {
                (dia, spg) = pa(sg, "TKD")?;
            }
            if let Some(sm) = b.attr("DAINHIP").filter(|v| !v.is_empty()) {
                (dia1, spm) = pa(sm, "TKD")?;
            }
            let p = |n: &str| b.prop(n).unwrap_or(0.0);
            let (f, g, clear, au, hc, hn) = (p("L1"), p("L2"), p("NhipThongThuy"), p("DamCao"), p("HaCot"), p("HaTrongNhip"));
            spans.push(Span { left: b.x(), right: b.x() + clear, top: b.y() - hc - hn, bottom: b.y() - au - hc - hn });
            for mc in &mcs {
                let mut mcref = mc.attr("MC").unwrap_or_default().to_string();
                if !mcref.is_empty() {
                    mcref = right(&mcref, mcref.chars().count() - instr(&mcref, "-"));
                }
                if mcname.is_empty() || mcref != mcname {
                    continue;
                }
                let mut d1 = if dia1 == 0 { dia } else { dia1 };
                if let Some(fi1) = mc.attr("FI1").filter(|v| !v.is_empty()) {
                    d1 = pa(fi1, "TKD")?.0;
                }
                let at = mc.prop("DamRong").map_or(0.0, |v| ri(v) as f64);
                last_at = at;
                let nhanh = mc.prop("NhanhDai").unwrap_or(0.0);
                let count = if kind == "Nhipdam" {
                    ri(ri(2.0 * f / need(spg, "TKD", "DAIGOI")? + g / need(spm, "TKD", "DAINHIP")?) as f64)
                } else {
                    let sp = if spm != 0.0 { spm } else { spg };
                    ri(ri(clear / need(sp, "TKD", "DAINHIP")?) as f64)
                };
                let (sh, sh1) = (mc.attr("SH").unwrap_or_default().to_string(), mc.attr("SH1").unwrap_or_default().to_string());
                stirrups.push(Disp { kind, f, g, au, at, nhanh, sh, sh1, dia, dia1: d1, count, e: 0.0 });
            }
        } else if b.name == "Finish" {
            let t = b.attr("TENDAM").unwrap_or_default();
            header = Some(title(t, "TKD", |_, p| p.checked_sub(5))?);
        } else if b.layer == "REBAR" {
            let sh = b.attr("SH").unwrap_or_default().to_string();
            let fi = b.attr("FI").unwrap_or_default().to_lowercase();
            let (count, dia) = if fi.is_empty() { (0, 0) } else { pg(&fi, "TKD")? };
            let p = |n: &str| b.prop(n).unwrap_or(0.0);
            let e = ri(p("L")) as f64 - ri(p("bp")) as f64;
            let flip = b.prop("F1").map_or(0, ri);
            let (xl, xr) = if flip == 0 { (b.x(), b.x() + e) } else { (b.x() - e, b.x()) };
            bars.push(Bar { sh, count, dia, len: e, f: ri(p("L1")) as f64, g: ri(p("L2")) as f64, xl, xr, y: b.y() });
        }
    }
    let qty = header.as_ref().map_or(1, |h| h.1);
    let mut rows = Vec::new();
    // Stirrups, in the order selected; one row per mark, the tie mark's row once.
    let mut used_sh1: Vec<String> = Vec::new();
    let mut taken = vec![false; stirrups.len()];
    for k in 0..stirrups.len() {
        if taken[k] {
            continue;
        }
        let mut d = stirrups[k].clone();
        for j in k + 1..stirrups.len() {
            if !taken[j] && stirrups[j].sh == d.sh {
                taken[j] = true;
                d.count += stirrups[j].count;
            }
        }
        let tie = !used_sh1.contains(&d.sh1);
        if tie {
            used_sh1.push(d.sh1.clone());
        } else {
            notes.push(format!("TKD: the tie mark {sh1} is already counted with another span's stirrups", sh1 = d.sh1));
        }
        dispatch(&mut rows, &d, qty, tie);
    }
    // Ties of side bars: every 300 along a span, for bars of more than 2 between top and bottom.
    let mut ties = 0i64;
    for s in &spans {
        for b in &bars {
            if b.y >= s.bottom + 50.0 && b.y <= s.top - 50.0 && b.xr >= s.left + 300.0 && b.xl <= s.right - 300.0 && b.count > 2 {
                ties = ri(ties as f64 + (s.right.min(b.xr) - s.left.max(b.xl)) / 300.0);
            }
        }
    }
    // Bars: one row per mark, the pieces' lengths added.
    sort_by_mark(&mut bars, |b| &b.sh);
    let mut merged: Vec<Bar> = Vec::new();
    for b in bars {
        match merged.iter_mut().find(|m| m.sh == b.sh) {
            Some(m) => {
                m.len += b.len;
                m.f = m.f.max(b.f);
                m.g = m.g.max(b.g);
            }
            None => merged.push(b),
        }
    }
    for b in merged {
        let (kind, f) = match (b.f > 0.0, b.g > 0.0) {
            (true, true) => ("Neo2", b.f),
            (false, true) => ("Neo1", b.g),
            (true, false) => ("Neo1", b.f),
            (false, false) => ("Thang0", b.f),
        };
        let d = Disp { kind, e: b.len, f, g: b.g, sh: b.sh, dia: b.dia, count: b.count, ..Default::default() };
        dispatch(&mut rows, &d, qty, false);
    }
    tie_row(&mut rows, ties, 8, last_at, qty);
    Ok(Schedule { rows, header: Some(header.unwrap_or((String::new(), 1))) })
}

// ---------------- TKMC ----------------

pub(super) fn tkmc(blks: &[Blk], st: &Settings) -> Result<Schedule> {
    let mc = blks.iter().find(|b| b.name == "MC").ok_or_else(|| EngineError::Other("TKMC: select a section block MC with its bars".into()))?;
    let (r0, s0) = (mc.x(), mc.y());
    let a = |t: &str| mc.attr(t).unwrap_or_default().to_string();
    let (shs, fis, mct, sh1, fi1s) = (a("SH"), a("FI").to_lowercase(), a("MC"), a("SH1"), a("FI1"));
    let (lspan, bt, bp) = (vb_val(&a("L")), vb_val(&a("BT")), vb_val(&a("BP")));
    let p = |n: &str| mc.prop(n).unwrap_or(0.0);
    let (w, h) = (p("DamRong") / 2.5, p("DamCao") / 2.5);
    let nh = ri(p("NhanhDai"));
    let hc = ri(p("HaCot") / 2.5) as f64;
    let (mut dias, mut sps) = (0, 0.0);
    if !fis.is_empty() {
        (dias, sps) = pa(&fis, "TKMC")?;
    }
    let mut dia1 = 0;
    if !fi1s.is_empty() {
        dia1 = pa(&fi1s, "TKMC")?.0;
    }
    let (name, qty) = if mct.is_empty() {
        (String::new(), 1)
    } else {
        title(&mct, "TKMC", |t, _| {
            let r = match instr(t, " (") {
                0 => instr(t, "("),
                r => r,
            };
            r.checked_sub(1)
        })?
    };
    struct Entry {
        sh: String,
        dia: i64,
        count: i64,
        cat: u8,
    }
    let mut list: Vec<Entry> = Vec::new();
    for b in blks.iter().filter(|b| b.name == "SHthep" || b.name == "Moc") {
        let (t, u) = (b.x(), b.y());
        if !(t >= r0 - 1500.0 && t <= r0 + w * 2.5 + 1500.0 && u >= s0 - (hc + h) * 2.5 - 1500.0 && u <= s0 + 1500.0) {
            continue;
        }
        let sh = b.attr("SH").unwrap_or_default().to_string();
        let fib = b.attr("FI").unwrap_or_default().to_lowercase();
        let (count, dia, cat) = if b.name == "Moc" {
            let (dia, sp) = if fib.is_empty() { (0, 1.0) } else { pa(&fib, "TKMC")? };
            (ri(lspan / need(sp, "TKMC", "a tie Moc")?), dia, 6)
        } else {
            let (count, dia) = if fib.is_empty() { (0, 0) } else { pg(&fib, "TKMC")? };
            let cat = if u > s0 - hc * 2.5 - 500.0 {
                1
            } else if u < s0 - (hc + h) * 2.5 + 500.0 {
                2
            } else {
                5
            };
            (count, dia, cat)
        };
        list.push(Entry { sh, dia, count, cat });
    }
    if list.is_empty() {
        return Err(EngineError::Other("TKMC: no bar (SHthep or Moc) near the section MC".into()));
    }
    // One row per category: top, bottom, side bars, ties; the first one's mark and diameter.
    let mut merged: Vec<Entry> = Vec::new();
    for e in list {
        match merged.iter_mut().find(|m| m.cat == e.cat) {
            Some(m) => m.count += e.count,
            None => merged.push(e),
        }
    }
    let at = ri(w * 2.5) as f64;
    let mut rows = Vec::new();
    if !shs.is_empty() {
        let d = Disp { kind: "Nhipdam", sh: shs, sh1, count: ri(lspan / need(sps, "TKMC", "the stirrup")?), at, au: ri(h * 2.5) as f64, dia: dias, dia1, nhanh: nh as f64, ..Default::default() };
        dispatch(&mut rows, &d, qty, true);
    }
    sort_by_mark(&mut merged, |e| &e.sh);
    for e in merged {
        let mut d = Disp { sh: e.sh, dia: e.dia, count: e.count, ..Default::default() };
        match e.cat {
            1 | 2 => {
                let a = (e.dia * st.lap) as f64;
                let la = if bt == 0.0 { a } else { a.min(bt - 30.0).round_ties_even() };
                let lb = if bp == 0.0 { a } else { a.min(bp - 30.0).round_ties_even() };
                d.e = (la + lb + lspan).round_ties_even();
                d.f = (a - bt + 30.0).round_ties_even();
                d.g = (a - bp + 30.0).round_ties_even();
                if (bt == 0.0 && bp == 0.0) || (a <= bt - 30.0 && a <= bp - 30.0) {
                    d.kind = "Thang0";
                } else if la == a && lb < a {
                    d.kind = "Neo1";
                    d.f = (d.g * 2.5).round_ties_even();
                } else if la < a && lb == a {
                    d.kind = "Neo1";
                    d.e += 30.0;
                    d.f = (d.f * 2.5).round_ties_even();
                } else {
                    d.kind = "Neo2";
                    d.e += 60.0;
                    d.f = (d.f * 2.5).round_ties_even();
                    d.g = (d.g * 2.5).round_ties_even();
                }
                dispatch(&mut rows, &d, qty, false);
            }
            5 => {
                let la = if bt == 0.0 { (e.dia * 25) as f64 } else { (bt - 30.0).round_ties_even() };
                let lb = if bp == 0.0 { (e.dia * 25) as f64 } else { (bp - 30.0).round_ties_even() };
                d.e = (la + lb + lspan).round_ties_even();
                d.kind = "Thang0";
                dispatch(&mut rows, &d, qty, false);
            }
            _ => tie_row(&mut rows, e.count, e.dia, at, qty),
        }
    }
    Ok(Schedule { rows, header: Some((name, qty)) })
}
