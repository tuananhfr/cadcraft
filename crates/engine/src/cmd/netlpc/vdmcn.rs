//! VD.dll's MCN (mặt cắt ngang): the sections of the beams VD drew. Each span block gives its
//! cuts (support zones and mid-span); a cut takes the bars of the elevation it crosses and the
//! sizes of the temporary section VD put under the span. Cuts alike (stirrups, sizes, bars) get
//! one number: a cut marker on the elevation, one section drawn in a row from the point picked,
//! the span's MC attribute renumbered; the temporary sections and old markers selected go.
//!
//! The section drawing (MC block, bar dots and tags, side bars, ties) is also VMC's. Fixed from
//! VD.dll: a cut that finds no bar is reported and left out (VD.dll stopped there, "Lỗi 262"); a
//! single bar is drawn in the middle (VD.dll failed); the order of bars is kept stable; only the
//! selected temporary sections and markers are erased (VD.dll erased every unchanged one in the
//! drawing).

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::number_text;
use super::sht::vb_val;
use super::tk::{Blk, blocks, instr, left, mid, right, ri};
use super::vd::{Put, aligned, g7};
use crate::cmd::{CommandSpec, bad, point_param, targets};
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub const SPANS: [&str; 3] = ["Nhipdam", "Nhipngan", "Nhipdx"];
const LAYERS_READ: [&str; 4] = ["BEAM", "REBAR", "SECTION", "Cat"];
const LAYERS: [&str; 4] = ["SECTION", "REBAR_LINE", "ketcau-8", "Cat"];
pub const DIM_STYLE: &str = "1-20";
/// The section row starts this far from the point picked; sections are this far apart.
const ORIGIN: Vec2 = Vec2 { x: 1483.6111, y: -1324.3311 };
const PITCH: f64 = 4467.2222;

fn vb_round(v: f64) -> f64 {
    v.round_ties_even()
}

/// A bar group in a section: type (1 top corners, 2 top intermediates, 3 top 2nd layer, 4 bottom
/// 2nd layer, 5 bottom intermediates, 6 bottom corners; more: not drawn), mark, Ø, count, depth.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    pub kind: f64,
    pub sh: String,
    pub dia: i64,
    pub cnt: i64,
    pub depth: f64,
}

/// A section as VD.dll records it (h.a): label, stirrup mark, key, axis; stirrup Ø, legs and
/// spacing; drop, width, height, slab (drawn), drop + drop in span; offset and its angle; where it
/// cuts; L / BT / BP (VMC); bars; merged into the cut beside it; numbered.
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub a: String,
    pub b: String,
    pub c: String,
    pub d: String,
    pub e: f64,
    pub f: f64,
    pub g: f64,
    pub h: f64,
    pub i: f64,
    pub j: f64,
    pub k: f64,
    pub l: f64,
    pub m: f64,
    pub n: f64,
    pub o: f64,
    pub p: f64,
    pub q: f64,
    pub r: f64,
    pub s: f64,
    pub t: Vec<Bar>,
    pub u: bool,
    pub v: bool,
}

/// "%%c8a100" / "/g10a100": (Ø, spacing).
pub fn stirrup_text(s: &str) -> (f64, f64) {
    let n = s.chars().count();
    let pa = instr(s, "a");
    let g = vb_round(vb_val(&right(s, n.saturating_sub(pa))));
    let mut e = if pa >= 3 { vb_round(vb_val(&mid(s, pa - 2, 2))) } else { 0.0 };
    if e == 0.0 && pa >= 2 {
        e = vb_round(vb_val(&mid(s, pa - 1, 1)));
    }
    (e, g)
}

/// "4/g25" or "2%%c8": (count, Ø).
pub fn bar_text(fi: &str) -> (i64, i64) {
    let n = fi.chars().count();
    let mut pg = instr(fi, "/g");
    let dia = if pg > 0 {
        ri(vb_val(&right(fi, n.saturating_sub(pg + 1))))
    } else {
        pg = instr(fi, "%%c");
        ri(vb_val(&right(fi, 1)))
    };
    (ri(vb_val(&left(fi, pg.saturating_sub(1)))), dia)
}

fn flipped(b: &Blk, name: &str) -> bool {
    b.prop_text(name).is_some_and(|v| v.eq_ignore_ascii_case("Flipped") || v.trim() == "1")
}

/// A bar of the elevation: from x1 to x2 at y, count, Ø, mark (6.5). `fi` carries the text of
/// the bar before when one has none, as VD.dll's static does.
fn bar_extent(b: &Blk, fi: &mut String) -> (f64, f64, f64, i64, i64, String) {
    if let Some(t) = b.attr("FI") {
        *fi = t.to_string();
    }
    let (cnt, dia) = bar_text(fi);
    let len = ri(b.prop("L").unwrap_or(0.0)) as f64;
    let mut x1 = vb_round(b.x());
    if flipped(b, "F1") {
        x1 -= len;
    }
    let y = if flipped(b, "F") { vb_round(b.y() + 75.0) } else { vb_round(b.y() - 75.0) };
    (x1, x1 + len, y, cnt, dia, b.attr("SH").unwrap_or("").to_string())
}

/// VD.dll's order of bars (h.d): by depth within 37.5; alike, the smaller group first, or the
/// larger near the top (both shallower than 500). An insertion sort: the order is not a strict
/// one, and kept stable.
fn sort_bars(t: &mut [Bar]) {
    let before = |a: &Bar, b: &Bar| -> bool {
        if (a.depth - b.depth).abs() >= 37.5 {
            return a.depth < b.depth;
        }
        let (wa, wb) = ((a.cnt * a.dia * a.dia) as f64, (b.cnt * b.dia * b.dia) as f64);
        if a.depth < 500.0 && b.depth < 500.0 { 1.0 / wa < 1.0 / wb } else { wa < wb }
    };
    for i in 1..t.len() {
        let mut j = i;
        while j > 0 && before(&t[j], &t[j - 1]) {
            t.swap(j, j - 1);
            j -= 1;
        }
    }
}

/// Types of the bar groups (sorted), and the section's key.
pub fn classify(sec: &mut Section) {
    sort_bars(&mut sec.t);
    let u = sec.t.len();
    for b in sec.t.iter_mut() {
        b.kind = b.depth;
    }
    if u > 2 {
        let (t0, tl) = (sec.t[0].depth, sec.t[u - 1].depth);
        for b in &mut sec.t[1..u - 1] {
            let mut d = b.kind;
            if t0 - 37.5 < d && d < t0 + 37.5 {
                d = 2.0;
            }
            if t0 + 37.5 < d && d < t0 + 112.5 {
                d = 3.0;
            }
            if tl - 112.5 < d && d < tl - 37.5 {
                d = 4.0;
            }
            if tl - 37.5 < d && d < tl + 37.5 {
                d = 5.0;
            }
            b.kind = d;
        }
    }
    if let Some(b) = sec.t.first_mut() {
        b.kind = 1.0;
    }
    if let Some(b) = sec.t.last_mut() {
        b.kind = 6.0;
    }
    let text: String = sec.t.iter().filter(|b| b.kind < 7.0).map(|b| format!("{}{}{}", number_text(b.kind), b.cnt, b.dia)).collect();
    sec.c = [sec.e, sec.f, sec.h, sec.i, sec.j, sec.l].iter().map(|v| number_text(*v)).collect::<String>() + &text;
}

/// The section's areas top (types 1–3) and bottom (4–6), cm², as VD.dll adds them (single,
/// rounded to one decimal at each step).
pub fn areas(sec: &Section) -> (f32, f32) {
    let sum = |kinds: [f64; 3]| {
        sec.t.iter().filter(|b| kinds.contains(&b.kind)).fold(0f32, |acc, b| {
            let v = acc as f64 + (b.cnt * b.dia * b.dia) as f64 * std::f64::consts::PI / 400.0;
            ((v * 10.0).round_ties_even() / 10.0) as f32
        })
    };
    (sum([1.0, 2.0, 3.0]), sum([4.0, 5.0, 6.0]))
}

/// What MCN reads of the selection.
struct Read {
    blks: Vec<Blk>,
    /// The stirrup text and bar text VD.dll keeps between blocks.
    stirrup: String,
    fi: String,
}

impl Read {
    /// Cut `cut` (1 left support zone, 2 mid-span, 3 right support zone) of span block `sp`.
    fn cut(&mut self, sp: &Blk, cut: u8) -> Option<Section> {
        let mut sec = Section { a: sp.attr("MC").unwrap_or("").to_string(), ..Default::default() };
        let zone = if cut == 2 { "DAINHIP" } else { "DAIGOI" };
        if let Some(t) = sp.attr(zone) {
            self.stirrup = t.to_string();
        }
        (sec.e, sec.g) = stirrup_text(&self.stirrup);
        sec.h = ri(sp.prop("HaCot").unwrap_or(0.0)) as f64;
        sec.j = sp.prop("DamCao").unwrap_or(0.0);
        let r = flipped(sp, "Flip");
        let htn = sp.prop("HaTrongNhip").unwrap_or(0.0);
        let kk = sp.prop("NetHaCot1").unwrap_or(0.0);
        let ll = sp.prop("NhipThongThuy").unwrap_or(0.0);
        let ld = sp.prop("Ld").unwrap_or(0.0);
        sec.l = sec.h + htn;
        match cut {
            1 => {
                if r {
                    sec.h += htn;
                }
                sec.o = sp.x() + 550.0;
            }
            2 => {
                if (!r && kk < ld) || (r && kk < ll - ld) {
                    sec.h += htn;
                }
                sec.o = sp.x() + ld;
            }
            _ => {
                if !r {
                    sec.h += htn;
                }
                sec.o = sp.x() + ll - 300.0;
            }
        }
        sec.p = sp.y() - sec.h;
        let low = vb_round(sec.p - sec.j - sec.l + sec.h);
        // The temporary section VD drew for the span: "%%u3-3" is span 3's.
        if !sec.a.is_empty()
            && let Some(mc) = self.blks.iter().find(|b| {
                b.name == "MC" && b.attr("MC").is_some_and(|t| t.rsplit_once('-').map_or(t, |(_, n)| n) == sec.a)
            })
        {
            sec.b = mc.attr("SH").unwrap_or("").to_string();
            sec.d = mc.attr("TRUC").unwrap_or("").to_string();
            sec.i = mc.prop("DamRong").unwrap_or(0.0);
            sec.f = mc.prop("NhanhDai").unwrap_or(0.0);
            sec.k = mc.prop("SanCao").unwrap_or(0.0);
            sec.m = mc.prop("LechTruc").unwrap_or(0.0);
            sec.n = mc.prop("Angle1").unwrap_or(0.0);
        }
        let mut fi = std::mem::take(&mut self.fi);
        for b in self.blks.iter().filter(|b| b.layer.eq_ignore_ascii_case("REBAR")) {
            let (x1, x2, y, cnt, dia, sh) = bar_extent(b, &mut fi);
            if x1 < sec.o && sec.o < x2 && sec.p > y && y > low {
                sec.t.push(Bar { kind: 0.0, sh, dia, cnt, depth: vb_round(sec.p - y) });
            }
        }
        self.fi = fi;
        if sec.t.is_empty() {
            return None;
        }
        classify(&mut sec);
        Some(sec)
    }
}

/// Sections and their numbers from selected blocks (in VD.dll's order: rows from the top, then
/// along). Returns the sections and the cuts that found no bar (span mark, cut).
fn collect(blks: Vec<Blk>) -> (Vec<Section>, Vec<String>) {
    let mut order: Vec<usize> = (0..blks.len()).collect();
    order.sort_by(|&a, &b| blks[b].y().total_cmp(&blks[a].y()));
    // Rows 1000 high, each along.
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in order {
        match rows.last_mut() {
            Some(r) if blks[r[0]].y() - 1000.0 < blks[i].y() => r.push(i),
            _ => rows.push(vec![i]),
        }
    }
    let order: Vec<usize> = rows
        .into_iter()
        .flat_map(|mut r| {
            r.sort_by(|&a, &b| blks[a].x().total_cmp(&blks[b].x()));
            r
        })
        .collect();
    let mut read = Read { blks, stirrup: String::new(), fi: String::new() };
    let mut out = Vec::new();
    let mut lost = Vec::new();
    for i in order {
        let sp = read.blks[i].clone();
        let cuts: &[u8] = match sp.name.as_str() {
            "Nhipdam" => &[1, 2, 3],
            "Nhipdx" => &[1, 2],
            "Nhipngan" => &[1],
            _ => continue,
        };
        let mut got: Vec<Option<Section>> = Vec::new();
        for &c in cuts {
            let sec = read.cut(&sp, c);
            if sec.is_none() {
                lost.push(format!("{} ({c})", sp.attr("MC").unwrap_or("")));
            }
            got.push(sec);
        }
        if got.len() >= 2 {
            let mid = got[1].as_ref().map(|s| (s.c.clone(), s.g));
            if let Some((key, g)) = mid {
                for k in [2, 0] {
                    if let Some(Some(s)) = got.get_mut(k)
                        && s.c == key
                    {
                        s.u = true;
                        s.g = g;
                    }
                }
            }
        }
        out.extend(got.into_iter().flatten());
    }
    (out, lost)
}

// ---------------- drawing a section ----------------

/// One section at `q` (§6.2, 6.3): the MC block, the bars' dots and tags, side bars, ties.
pub(super) fn draw_section(s: &mut Session, ins: &mut Put, q: Vec2, c: &Section, mc_text: &str) -> Result<()> {
    let (i, j, h, l, m, n) = (c.i, c.j, c.h, c.l, c.m, c.n);
    let hmc = j + h + 2400.0;
    let mut thep_dai = vb_round((i - 150.0) * 31.0 / 450.0) * 10.0;
    if c.f == 5.0 {
        thep_dai = vb_round((i - 250.0) * 3.0 / 40.0) * 10.0 + 100.0;
    }
    let props = [
        ("DamCao", j + l - h),
        ("DamRong", i),
        ("HaCot", h),
        ("HaThep", 75.0 + l - h),
        ("SanCao", c.k),
        ("HaSanTrai", 0.0),
        ("HaSanPhai", 0.0),
        ("hmc", hmc),
        ("LechTruc", m),
        ("Angle1", n),
        ("ThepDai", thep_dai),
        ("TrinhBay", 550.0),
    ];
    let fi = format!("{}{}a{}", if c.e < 10.0 { "%%c" } else { "/g" }, number_text(c.e), number_text(c.g));
    let mut attrs = vec![
        ("SH", c.b.clone()),
        ("FI", fi.clone()),
        ("SH1", format!("4{}", c.b.replace('3', ""))),
        ("FI1", fi),
        ("TRUC", c.d.clone()),
        ("MC", mc_text.to_string()),
    ];
    for (tag, v) in [("L", c.q), ("BT", c.r), ("BP", c.s)] {
        if v > 0.0 {
            attrs.push((tag, number_text(v)));
        }
    }
    ins.bp = [if h != 0.0 { 0 } else { 1 }, 0, 0, 0];
    ins.put(s, "MC", q, "SECTION", &props, &attrs, &number_text(c.f))?;
    let x = q.x;
    let dim = |s: &mut Session, a: f64, b: f64, y: f64, off: f64| aligned(s, a, b, y, off, DIM_STYLE).map(|_| ());
    if (-3.0..=3.0).contains(&m) || (i - 3.0..=i + 3.0).contains(&m) {
        dim(s, x, x + i, q.y - hmc + 1455.0, 350.0)?;
    } else {
        let y = q.y - hmc + 1805.0;
        if (std::f64::consts::FRAC_PI_2..=4.71238898038469).contains(&n) {
            dim(s, x - m, x, y, 350.0)?;
            dim(s, x, x + i, y, 350.0)?;
            dim(s, x - m, x + i, y, 700.0)?;
        } else if (0.0..=i).contains(&m) {
            dim(s, x, x + m, y, 350.0)?;
            dim(s, x + m, x + i, y, 350.0)?;
            dim(s, x, x + i, y, 700.0)?;
        } else {
            dim(s, x, x + i, y, 350.0)?;
            dim(s, x + i, x + m, y, 350.0)?;
            dim(s, x, x + m, y, 700.0)?;
        }
    }
    let mut ties: Vec<f64> = Vec::new();
    let mut p_static = 0.0;
    let pt = |s: &mut Session, ins: &mut Put, name: &str, layer: &str, sh: &str, fi: &str, d: f64, at: Vec2, p_static: f64| {
        ins.put(s, name, at, layer, &[("D", d), ("D1", p_static), ("L", 4.0 * d)], &[("SH", sh.to_string()), ("FI", fi.to_string())], "").map(|_| ())
    };
    // Bar dots and tags (6.3.1).
    let corner_cnt = |kind: f64| c.t.iter().find(|b| b.kind == kind).map_or(0, |b| b.cnt);
    for b in c.t.iter().filter(|b| (1.0..=6.0).contains(&b.kind)) {
        let kind = b.kind as i64;
        let (dot, lead, dy) = match kind {
            1 => ("Diemthept", 350.0, 125.0 + l),
            2 => ("Diemthept", 700.0, 125.0 + l),
            3 => ("Diemthepd", 250.0, 250.0 + l),
            4 => ("Diemthept", 250.0, h + j - 250.0),
            5 => ("Diemthepd", 700.0, l + j - 125.0),
            _ => ("Diemthepd", 350.0, l + j - 125.0),
        };
        if (kind == 3 || kind == 4) && b.cnt > 2 {
            ties.push(dy);
        }
        let dia = b.dia.to_string();
        let mut shift = 0.0;
        if kind == 2 || kind == 5 {
            // Between the corner bars, from both sides in turn.
            let b4 = if kind == 2 { c.t.first().map_or(2, |t| t.cnt) } else { corner_cnt(6.0) }.max(2) as f64;
            let g6 = vb_round((i - 250.0) / (b4 - 1.0));
            let per = (b.cnt as f64 / (b4 - 1.0)).ceil();
            let d = g6 / (per + 1.0);
            shift = d;
            let (mut xl, mut xr) = (vb_round(125.0 - d), vb_round(i - 125.0 + d));
            let (mut bl, mut br) = (1.0, 2.0);
            for qn in 1..=b.cnt {
                let qf = qn as f64;
                let at = if qn % 2 == 1 {
                    if qf > bl {
                        bl += 2.0 * per;
                    }
                    xl = vb_round(xl + d);
                    if qf == bl {
                        xl = vb_round(xl + d);
                    }
                    xl
                } else {
                    if qf > br {
                        br += 2.0 * per;
                    }
                    xr = vb_round(xr - d);
                    if qf == br {
                        xr = vb_round(xr - d);
                    }
                    xr
                };
                pt(s, ins, dot, "REBAR_LINE", &b.sh, &dia, lead, Vec2::new(x + at, q.y - dy), p_static)?;
            }
        } else if b.cnt <= 1 {
            pt(s, ins, dot, "REBAR_LINE", &b.sh, &dia, lead, Vec2::new(x + i / 2.0, q.y - dy), p_static)?;
        } else {
            let step = vb_round((i - 250.0) / (b.cnt - 1) as f64);
            for k in 0..b.cnt {
                pt(s, ins, dot, "REBAR_LINE", &b.sh, &dia, lead, Vec2::new(x + 125.0 + step * k as f64, q.y - dy), p_static)?;
            }
        }
        let top = dot == "Diemthept";
        let (mut tx, ty, mut len) = if top {
            (vb_round(125.0 + lead / 2.0), vb_round(0.866 * lead - dy), vb_round(i - lead / 2.0 + 550.0))
        } else {
            (vb_round(125.0 - lead / 2.0), vb_round(-0.866 * lead - dy), vb_round(i + lead / 2.0 + 550.0))
        };
        if kind == 2 || kind == 5 {
            tx = vb_round(tx + shift);
            len = vb_round(if top { i - lead / 2.0 } else { i + lead / 2.0 } + 550.0 - shift);
        }
        pt(s, ins, "SHthep", "ketcau-8", &b.sh, &format!("{}/g{}", b.cnt, b.dia), len, Vec2::new(x + tx, q.y + ty), p_static)?;
    }
    // Side bars (6.3.2).
    let nb = if j > 700.0 * 2.5 { ((j / 400.0 / 2.5).ceil() - 1.0) as i64 } else { 0 };
    if nb > 0 {
        let gap = vb_round(j / (nb as f64 + 1.0));
        let fi = if i < 220.0 * 2.5 {
            "2%%c8"
        } else if i >= 400.0 * 2.5 {
            "2/g12"
        } else {
            "2/g10"
        };
        for k in 1..=nb {
            let depth = l + k as f64 * gap;
            ties.push(depth);
            for at in [125.0, i - 125.0] {
                pt(s, ins, "Diemthept", "REBAR_LINE", "5", fi, 250.0, Vec2::new(x + at, q.y - depth), p_static)?;
            }
            pt(s, ins, "SHthep", "ketcau-8", "5", fi, i + 425.0, Vec2::new(x + 250.0, q.y - depth + 216.5), p_static)?;
        }
    }
    // Ties (6.3.3).
    for od in ties {
        p_static = (od - h) - j * 3.0 / 5.0;
        ins.put(s, "Moc", Vec2::new(x, q.y - od), "REBAR_LINE", &[("D", i / 4.0), ("D1", p_static), ("L", i)], &[("SH", "6".into()), ("FI", "%%c8a300".into())], "")?;
    }
    Ok(())
}

/// The layers and dimension style a section needs; an error names what is missing.
pub(super) fn check_template(s: &Session, cmd: &str) -> Result<()> {
    let d = s.doc()?;
    let missing: Vec<&str> = LAYERS.iter().copied().filter(|l| d.layer(l).is_none()).collect();
    if !missing.is_empty() {
        let layers = missing.join(", ");
        return Err(EngineError::Other(format!("{cmd}: the drawing has no layer {layers}; draw in Beam template.dwg or copy its layers")));
    }
    if d.dim_style(DIM_STYLE).is_none() {
        return Err(EngineError::Other(format!("{cmd}: the drawing has no dimension style 1-20; draw in Beam template.dwg or copy it")));
    }
    Ok(())
}

/// Take back what a command drew when it failed or a block was missing; report the values a
/// block refused.
pub(super) fn settle(s: &mut Session, cmd: &str, before: cadcraft_doc::Drawing, r: Result<()>, ins: &Put) -> Result<()> {
    if r.is_err() || !ins.missing.is_empty() {
        *s.doc_mut()? = before;
    }
    r?;
    if !ins.missing.is_empty() {
        let blocks = ins.missing.iter().cloned().collect::<Vec<_>>().join(", ");
        return Err(EngineError::Other(format!("{cmd}: the drawing has no block {blocks}; draw in Beam template.dwg or insert them from it")));
    }
    for i in ins.issues.iter().take(10) {
        s.echo(format!("{cmd}: {i}"));
    }
    Ok(())
}

fn set_attr(s: &mut Session, h: Handle, tag: &str, value: &str) -> Result<()> {
    s.doc_mut()?.modify_entity(h, |e| {
        if let EntityKind::Insert(i) = &mut e.kind
            && let Some(a) = i.attribs.iter_mut().find(|a| a.tag.eq_ignore_ascii_case(tag))
        {
            a.text.value = value.to_string();
        }
    })?;
    Ok(())
}

/// MCN on the selected blocks, the sections in a row from `at`.
pub fn mcn(s: &mut Session, handles: &[Handle], at: Vec2) -> Result<Value> {
    check_template(s, "MCN")?;
    let blks = blocks(s, handles, &LAYERS_READ)?;
    let spans: Vec<Blk> = blks.iter().filter(|b| SPANS.contains(&b.name.as_str())).cloned().collect();
    let old: Vec<Handle> = blks.iter().filter(|b| b.name == "MC" || b.name == "Cat").map(|b| b.h).collect();
    let (mut secs, lost) = collect(blks);
    for l in &lost {
        s.echo(format!("Lỗi 262: Không tìm thấy thép trong mặt cắt {l}"));
    }
    if secs.is_empty() {
        return Err(EngineError::Other("MCN: select the beams VD drew (spans, bars and their sections)".into()));
    }
    let before = s.doc()?.clone();
    let mut ins = Put::default();
    let origin = at + ORIGIN;
    let mut numbered = 0;
    let r = (|| -> Result<()> {
        let mut qx = 0.0;
        for idx in 0..secs.len() {
            if secs[idx].v {
                continue;
            }
            numbered += 1;
            let n = numbered.to_string();
            let (ats, abs) = areas(&secs[idx]);
            secs[idx].a = n.clone();
            let marker = |s: &mut Session, ins: &mut Put, o: f64, p: f64, this: &Section| {
                ins.put(s, "Cat", Vec2::new(o, p + this.l), "Cat", &[("D", this.j + this.l)], &[("1", n.clone()), ("2", n.clone()), ("ATS", g7(ats)), ("ABS", g7(abs))], "").map(|_| ())
            };
            let this = secs[idx].clone();
            if !this.u {
                marker(s, &mut ins, this.o, this.p, &this)?;
            }
            for later in secs.iter_mut().skip(idx + 1) {
                if later.c == this.c && !later.v {
                    if !later.u {
                        marker(s, &mut ins, later.o, later.p, &this)?;
                    }
                    later.a = n.clone();
                    later.v = true;
                }
            }
            let q = Vec2::new(origin.x + qx, origin.y);
            qx += PITCH;
            draw_section(s, &mut ins, q, &this, &format!("%%u{n}-{n}"))?;
        }
        // The spans' MC: the section that cuts them.
        for sp in &spans {
            let (hc, ll) = (sp.prop("HaCot").unwrap_or(0.0), sp.prop("NhipThongThuy").unwrap_or(0.0));
            if let Some(u) = secs.iter().find(|u| !u.u && sp.x() < u.o && u.o < sp.x() + ll && sp.y() - hc - 500.0 < u.p && u.p < sp.y() - hc + 500.0) {
                set_attr(s, sp.h, "MC", &u.a)?;
            }
        }
        if !old.is_empty() {
            let hs: Vec<String> = old.iter().map(|h| h.hex()).collect();
            s.execute("erase", &json!({"handles": hs}))?;
        }
        Ok(())
    })();
    settle(s, "MCN", before, r, &ins)?;
    Ok(json!({"sections": numbered, "cuts": secs.len(), "lost": lost.len()}))
}

// ---------------- the command ----------------

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("mcn", "MCN: number the beam sections and draw them", run)
            .params("{handles (the beams VD drew: spans, bars, sections), at: [x, y] (the section row)} → {sections, cuts, lost}")
            .interactive(|_| Ok(Box::new(McnM::default()))),
    ]
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("mcn", "`at` (where the sections go) is required"))?;
    let hs = targets(s, p)?;
    mcn(s, &hs, at)
}

#[derive(Default)]
struct McnM {
    selection: SelectPhase,
}

impl Interactive for McnM {
    fn name(&self) -> &'static str {
        "MCN"
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::default();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.selection.done {
            Prompt::new("Chọn điểm chèn mặt cắt ngang", Accept::POINT)
        } else if self.selection.removing {
            self.selection.prompt()
        } else {
            Prompt::new("Select objects", Accept::SELECT)
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(match self.selection.feed(s, &input)? {
                SelOutcome::Empty => Step::Done,
                SelOutcome::More | SelOutcome::Done(_) => Step::Continue,
            });
        }
        let Input::Point(at) = input else {
            return Ok(if matches!(input, Input::Enter) { Step::Done } else { Step::Continue });
        };
        let hs = self.selection.picked.clone();
        if let Err(e) = mcn(s, &hs, at) {
            s.echo(e.to_string());
        }
        Ok(Step::Done)
    }
}
