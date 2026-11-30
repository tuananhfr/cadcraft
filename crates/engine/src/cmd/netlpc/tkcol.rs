//! TK.dll's column commands: TKTC (the schedule of a column's bars ThepDoc and stirrups Dai*,
//! from its stories Tang and title Mong) and HTC (the stories' heights and critical zones).
//! The windows (3300, 10000, 8000, ±200, …) are TK.dll's, made for LPC's column template.

use std::f64::consts::PI;

use serde_json::{Value, json};

use super::tk::{AM, Blk, DAI, LUOI, MOCTRAI, Row, Schedule, THANG, TRON, left, pa, pg, ri, right, sort_by_mark};
use super::sht::vb_val;
use crate::{EngineError, Result, Session};

fn inside(v: f64, lo: f64, hi: f64) -> bool {
    v > lo && v < hi
}

/// SOTANG ("x3"): the stories a Tang stands for, 1 when empty or 0.
fn stories(b: &Blk) -> i64 {
    match b.attr("SOTANG").filter(|t| !t.is_empty()) {
        Some(t) => match ri(vb_val(&right(t, t.chars().count() - 1))) {
            0 => 1,
            n => n,
        },
        None => 1,
    }
}

/// Whether TKTC asks for the typical beam height (a story with a column's critical zones).
pub(super) fn needs_beam_height(blks: &[Blk]) -> bool {
    blks.iter().any(|b| b.name == "Tang" && b.prop_text("NoiThep").is_some_and(|t| t.contains("-Cot-DD")))
}

struct Vert {
    sh: String,
    kieu: String,
    anch: i64,
    h: i64,
    lapx: i64,
    count: i64,
    dia: i64,
}

struct Stir {
    name: String,
    sh: String,
    dia: i64,
    e: i64,
    f: i64,
    count: i64,
}

/// Merge by mark (the first one's values, counts added), then sort by mark.
fn merge<T>(v: Vec<T>, sh: impl Fn(&T) -> &str, add: impl Fn(&mut T, &T)) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for x in v {
        match out.iter_mut().find(|m| sh(m) == sh(&x)) {
            Some(m) => add(m, &x),
            None => out.push(x),
        }
    }
    sort_by_mark(&mut out, |x| sh(x));
    out
}

pub(super) fn tktc(blks: &[Blk], beam: i64) -> Result<Schedule> {
    let mut lapk = 0i64;
    let mut header: Option<(String, i64)> = None;
    let mut verts = Vec::new();
    let mut stirs = Vec::new();
    for b in blks {
        match b.name.as_str() {
            "ThepDoc" => {
                let len = b.prop("L").map_or(0, ri);
                let lenf = len as f64;
                let kieu = b.prop_text("KieuThep").unwrap_or_default().to_string();
                let mut v = Vert { sh: b.attr("SH").unwrap_or_default().to_string(), anch: if b.prop_text("KieuThep").is_some_and(|k| k != "Thang") { 100 } else { 0 }, kieu, h: 0, lapx: 0, count: 0, dia: 0 };
                // A two-story bar without a story between: the stories at the next TD to the right.
                let mut flag = false;
                let (mut tdx, mut tdy) = (0.0, 0.0);
                if len >= 7000 {
                    let mut found = false;
                    for o in blks {
                        if o.name == "Tang" && o.y() + 700.0 > b.y() + 3300.0 && o.y() + 3200.0 < b.y() + lenf && b.x() > o.x() && b.x() < o.x() + 10000.0 {
                            found = true;
                            break;
                        }
                        if o.name == "TD" && o.x() > b.x() && (tdx == 0.0 || o.x() < tdx) {
                            (tdx, tdy) = (o.x(), o.y());
                        }
                    }
                    if tdx == 0.0 {
                        tdx = 0.1;
                    }
                    flag = !found;
                }
                let mut fi = String::new();
                let mut nst = 0i64;
                let add_story = |o: &Blk, v: &mut Vert, nst: &mut i64| {
                    if let Some(t) = o.attr("TANGCAO") {
                        v.h = ri(v.h as f64 + vb_val(t));
                    }
                    if let Some(t) = o.attr("SOTANG").filter(|t| !t.is_empty()) {
                        *nst = ri(*nst as f64 + vb_val(&right(t, t.chars().count() - 1)));
                        if *nst == 1 {
                            *nst = 0;
                        }
                    }
                };
                for o in blks {
                    let in_bar = inside(o.y(), b.y(), b.y() + lenf) && inside(o.x(), b.x(), b.x() + 8000.0);
                    if o.name == "GCThepDoc" && in_bar && o.attr("SH") == Some(v.sh.as_str()) {
                        fi = o.attr("FI").unwrap_or_default().to_lowercase();
                    }
                    if o.name == "DaiVong" && v.anch > 99 && in_bar {
                        for p in ["b", "h"] {
                            if let Some(val) = o.prop(p)
                                && val / 4.0 > v.anch as f64
                            {
                                v.anch = ri((val / 400.0).round_ties_even() * 100.0);
                            }
                        }
                    }
                    if o.name == "Tang" && o.y() + 700.0 > b.y() && o.y() + 3200.0 < b.y() + lenf && inside(b.x(), o.x(), o.x() + 10000.0) {
                        add_story(o, &mut v, &mut nst);
                        if lapk == 0
                            && let Some(nt) = o.prop_text("NoiThep")
                        {
                            lapk = if nt.ends_with("-DD") { 45 } else { 35 };
                        }
                    }
                    if flag && o.name == "Tang" && inside(o.x(), tdx - 200.0, tdx + 200.0) && inside(o.y(), tdy - 200.0, tdy + 200.0) {
                        add_story(o, &mut v, &mut nst);
                    }
                }
                (v.count, v.dia) = if fi.is_empty() { (0, 0) } else { pg(&fi, "TKTC")? };
                if nst == 0 {
                    nst = 1;
                }
                v.count = if len > 7000 { v.count * ((nst as f64 / 2.0).ceil() as i64) } else { v.count * nst };
                v.lapx = if len > 7000 || (3400 < len && len < 4300) {
                    lapk * v.dia
                } else if (2000 < len && len < 3000) || (1100 < len && len < 2000) || (0 < len && len < 1100) {
                    -(lapk + 10) * v.dia
                } else if 3000 < len && len < 3200 {
                    -10 * v.dia
                } else {
                    0
                };
                verts.push(v);
            }
            "Mong" => {
                header = Some((b.attr("TENCOT").unwrap_or_default().to_string(), b.attr("SOLUONG").map_or(1, |t| ri(vb_val(t)))));
            }
            "Tang" => {
                let n = |t: &str| b.attr(t).map_or(0.0, |v| ri(vb_val(v)) as f64);
                let (th, lt, lb) = (n("TANGCAO"), n("LCRT"), n("LCRB"));
                let ns = stories(b);
                let nt = b.prop_text("NoiThep").unwrap_or_default().to_string();
                let width = b.prop("TrinhBay").map_or(0, ri) as f64 + b.prop("TrinhBay1").map_or(0, ri) as f64;
                let beamh = if nt.contains("-Cot-DD") { beam as f64 } else { 0.0 };
                for d in blks {
                    if !d.name.starts_with("Dai") || !inside(d.y(), b.y(), b.y() + 3300.0) || !inside(d.x(), b.x(), b.x() + width) {
                        continue;
                    }
                    let fi = d.attr("FI").unwrap_or_default().to_lowercase();
                    let dia = if fi.is_empty() { 0 } else { pa(&fi, "TKTC")?.0 };
                    let (mut e, mut f) = (0, 0);
                    if let Some(v) = d.prop("b") {
                        e = ri(v / 20.0) * 10 - 50;
                    }
                    if let Some(v) = d.prop("h") {
                        f = ri(v / 20.0) * 10 - 50;
                    }
                    if let Some(v) = d.prop("rad") {
                        e = ri(v / 10.0) * 10;
                    }
                    let count = match nt.as_str() {
                        "1Tang-Vach-DD" | "2Tang-Vach-DD" => ri(th / 150.0),
                        "1Tang-Cot-DD" | "2Tang-Cot-DD" => {
                            let z = lb + lt + beamh;
                            if z > th { ri(th / 100.0) } else { ri(z / 100.0 + (th - z) / 200.0) }
                        }
                        _ => {
                            if lb > th {
                                ri(th / 150.0)
                            } else {
                                ri(lb / 150.0 + (th - lb) / 200.0)
                            }
                        }
                    };
                    stirs.push(Stir { name: d.name.clone(), sh: d.attr("SH").unwrap_or_default().to_string(), dia, e, f, count: count * ns });
                }
            }
            _ => {}
        }
    }
    if verts.is_empty() && stirs.is_empty() {
        return Err(EngineError::Other("TKTC: select the column's bars ThepDoc or stirrups Dai* with its stories Tang".into()));
    }
    let qty = header.as_ref().map_or(1, |h| h.1);
    let mut rows = Vec::new();
    for s in merge(stirs, |s| &s.sh, |m, x| m.count += x.count) {
        let (l, block, count) = match s.name.as_str() {
            "DaiUp" => ([s.f, s.e, s.f], AM, s.count * 2),
            "DaiVong" => ([15 * s.dia, s.e, s.f], DAI, s.count),
            "DaiMoc" => ([10 * s.dia, s.e, 10 * s.dia], LUOI, s.count),
            "DaiTron" => ([20 * s.dia, ri(ri(s.e as f64 * PI) as f64), 20 * s.dia], TRON, s.count),
            _ => continue,
        };
        rows.push(Row { sh: s.sh, dia: s.dia, count, qty, l, block });
    }
    if verts.is_empty() {
        return Ok(Schedule { rows, header: None });
    }
    for v in merge(verts, |v| &v.sh, |m, x| m.count += x.count) {
        let len = v.h + v.lapx;
        let (l, block) = match v.kieu.as_str() {
            "Thang" => ([len, 0, 0], THANG),
            "NeoTren" => ([v.anch, len - 30, 0], MOCTRAI),
            "NeoDuoi" => ([500, len - 30, 0], MOCTRAI),
            "Neo" => ([v.anch, len - 60, 500], AM),
            _ => continue,
        };
        rows.push(Row { sh: v.sh, dia: v.dia, count: v.count, qty, l, block });
    }
    Ok(Schedule { rows, header: Some(header.unwrap_or((String::new(), 1))) })
}

/// A level CAODO in mm (`%%p0.000` and the like are 0).
fn level(b: &Blk) -> Option<i64> {
    b.attr("CAODO").map(|t| if left(t, 3) == "%%p" { 0 } else { ri(vb_val(t) * 1000.0) })
}

fn ceil50(v: f64) -> f64 {
    (v / 50.0).ceil() * 50.0
}

/// HTC: each story Tang gets its height (its level less the one below, over its stories) and its
/// critical zones LCRB, LCRT. More than 5 errors take every change back.
pub(super) fn htc(s: &mut Session, blks: &[Blk]) -> Result<Value> {
    let before = s.doc()?.clone();
    let mut errors = 0;
    let mut done = 0;
    for t in blks.iter().filter(|b| b.name == "Tang") {
        let width = t.prop("TrinhBay").map_or(0, ri) as f64 + t.prop("TrinhBay1").map_or(0, ri) as f64;
        let name = t.attr("TANG").unwrap_or_default().to_string();
        let ns = stories(t);
        let (mut maxd, mut half, mut low) = (0i64, 0.0f64, 0i64);
        for o in blks {
            if o.name == "GCThepDoc" && inside(o.y(), t.y() - 3300.0, t.y() + 3300.0) && inside(o.x(), t.x(), t.x() + width) {
                let fi = o.attr("FI").unwrap_or_default().to_lowercase();
                if !fi.is_empty() {
                    maxd = maxd.max(pg(&fi, "HTC").map_or(0, |(_, d)| d));
                }
            }
            if o.name == "DaiVong" && inside(o.y(), t.y(), t.y() + 3300.0) {
                for p in ["b", "h"] {
                    if let Some(v) = o.prop(p)
                        && (v + 100.0) / 2.0 > half
                    {
                        half = ((v + 100.0) / 2.0).round_ties_even();
                    }
                }
            }
            let below = (o.name == "Tang" && inside(o.y(), t.y() - 3500.0, t.y() - 3100.0)) || ((o.name == "Mong" || o.name == "TD") && inside(o.y(), t.y() - 100.0, t.y() + 100.0));
            if below
                && inside(o.x(), t.x() - 1000.0, t.x() + 1000.0)
                && let Some(l) = level(o)
            {
                low = l;
            }
        }
        let top = level(t).unwrap_or(0);
        let th = ri((top - low) as f64 / ns as f64);
        if th <= 0 {
            s.echo(format!("HTC: wrong story height at story {name}"));
            errors += 1;
            if errors > 5 {
                *s.doc_mut()? = before;
                s.echo("HTC: too many errors; check how the stories are set up");
                return Ok(json!({"stories": 0, "errors": errors}));
            }
        }
        let zone = half.max(ceil50(th as f64 / 6.0)).max(500.0);
        let md = maxd as f64;
        let lcrb = match t.prop_text("NoiThep").unwrap_or_default() {
            "1Tang-Cot-DD" | "1Tang-Vach-DD" => zone.max(100.0 * md),
            "2Tang-Cot-DD" | "2Tang-Vach-DD" => zone.max(ceil50(45.0 * md)),
            "1Tang-Cot/Vach" => zone.max(ceil50(80.0 * md)),
            "2Tang-Cot/Vach" => zone.max(ceil50(35.0 * md)),
            _ => zone,
        };
        let set = [("TANGCAO", th.to_string()), ("LCRB", super::number_text(lcrb)), ("LCRT", super::number_text(zone))];
        s.doc_mut()?.modify_entity(t.h, |e| {
            if let cadcraft_doc::EntityKind::Insert(ins) = &mut e.kind {
                for a in &mut ins.attribs {
                    if let Some((_, v)) = set.iter().find(|(tag, _)| *tag == a.tag) {
                        a.text.value = v.clone();
                    }
                }
            }
        })?;
        done += 1;
    }
    Ok(json!({"stories": done, "errors": errors}))
}
