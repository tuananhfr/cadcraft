//! SHT.dll's RTS (rải thép sàn): bars laid across slab outlines, one rebar block per group of
//! bars of about the same length side by side.
//!
//! The form (Form2 in SHT.dll, a dialog in the interface) keeps the sample block's settings as
//! one text (`ST-DuongktDonlt250lp250x3300tb4566at184tt300ap180td0di0`: block, then each dynamic
//! property after its marker), the left and right extensions, the bar's diameter Fi and spacing
//! a, and the direction X or Y. "Thép mẫu" reads a sample block's properties into that text;
//! "Tiến hành" asks for the outlines (closed polylines and circles on ST-Slab, ST-Drop, ST-Beam,
//! ST-Open, holes by odd parity) and lays the bars.
//!
//! The bars are SHT.dll's ANSI31 hatch lines: along X (or Y) every `a` drawing units through the
//! origin, cut by the outlines. They are grouped as SHT.dll groups them (same spacing apart,
//! lengths within 20%, starts within 20% of the length), and each group of two or more gets one
//! block on layer REBAR, its properties from the sample text and the group's span.
//!
//! Fixed from SHT.dll: Esc at the sample pick keeps the sample (SHT.dll emptied it, and the next
//! run failed); a sample without its `ab` part (the form's default) works for ST-SH2 and ST-2Lop;
//! a missing block is one message, not one per group. A hatch line lying on an outline's edge
//! is not a bar, and one through a corner keeps what is inside on both sides of it (UNSURE how
//! AutoCAD's hatch treats these).

use std::f64::consts::{FRAC_PI_2, PI};

use cadcraft_doc::{EntityKind, Handle, dynblock};
use cadcraft_geom::{Vec2, bulge_to_arc, ccw_sweep};
use serde_json::{Map, Value, json};

use super::sht::vb_val;
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::vbarun::vb_str;
use crate::cmd::{CommandSpec, bad, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const LAYER: &str = "REBAR";
const OUTLINE_LAYERS: [&str; 4] = ["ST-Slab", "ST-Drop", "ST-Beam", "ST-Open"];
const SLAB: &str = "ST-Slab";
pub const SAMPLES: [&str; 7] = ["ST-2Lop", "ST-Duong", "ST-DuongG", "ST-Am", "ST-AmM", "ST-SH1", "ST-SH2"];
pub const DEFAULT_SAMPLE: &str = "ST-DuongktDonlt250lp250x3300tb4566at184tt300ap180td0di0";
/// `(double)0.2f`.
const TOL: f64 = 0.2f32 as f64;
const MAX_LINES: f64 = 200_000.0;
const MAX_OUTLINES: usize = 100_000;
const TOO_FEW: &str = "Số lượng thanh thép quá ít";
const NOT_SAMPLE: &str = "Không chọn được block mẫu, bạn có muốn chọn lại";

/// Form2's fields as typed (numbers are read with VB's `Val`).
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub sample: String,
    pub ext_left: String,
    pub ext_right: String,
    pub fi: String,
    pub a: String,
    /// "X", else Y.
    pub dir: String,
}

impl Default for Form {
    fn default() -> Self {
        Form { sample: DEFAULT_SAMPLE.into(), ext_left: String::new(), ext_right: String::new(), fi: "10".into(), a: "150".into(), dir: "X".into() }
    }
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("rts", "RTS: lay slab bars across outlines", run)
            .params(
                "{handles?: [handle, ...] (the outlines; default: the selection), sample?, ext_left?, ext_right?, fi?, a?, dir?: \"X\"|\"Y\" (default: the form's)} → {groups}",
            )
            .interactive(|_| Ok(Box::new(RtsM::default()))),
    ]
}

// ---------------- the bars ----------------

/// A piece of an outline, in the frame where the bars run along x: a segment, or a part of a
/// circle that goes only up or only down (`right`: on the side of larger x).
#[derive(Clone, Copy, Debug)]
enum Piece {
    Seg(Vec2, Vec2),
    Half { c: Vec2, r: f64, right: bool, y0: f64, y1: f64 },
}

impl Piece {
    fn ys(&self) -> (f64, f64) {
        match *self {
            Piece::Seg(a, b) => (a.y, b.y),
            Piece::Half { y0, y1, .. } => (y0, y1),
        }
    }
    /// Where the line y = `y` crosses it, counting an end on the line on one side only.
    fn cross(&self, y: f64) -> Option<f64> {
        let (y0, y1) = self.ys();
        if (y0 > y) == (y1 > y) {
            return None;
        }
        Some(match *self {
            Piece::Seg(a, b) => a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y),
            Piece::Half { c, r, right, .. } => {
                let dx = (r * r - (y - c.y) * (y - c.y)).max(0.0).sqrt();
                if right { c.x + dx } else { c.x - dx }
            }
        })
    }
}

/// The frame where the bars run along x: X bars as drawn, Y bars with x and y swapped.
fn local(p: Vec2, along_x: bool) -> Vec2 {
    if along_x { p } else { Vec2::new(p.y, p.x) }
}

/// An arc (counter-clockwise from `start`, `sweep` radians) cut where it turns up or down.
fn arc_pieces(out: &mut Vec<Piece>, c: Vec2, r: f64, start: f64, sweep: f64) {
    let mut t0 = start;
    let end = start + sweep;
    while t0 < end - 1e-12 {
        // The next top or bottom (π/2 + kπ) after t0.
        let k = ((t0 - FRAC_PI_2) / PI).floor() + 1.0;
        let t1 = (FRAC_PI_2 + k * PI).min(end);
        let tm = (t0 + t1) / 2.0;
        out.push(Piece::Half { c, r, right: tm.cos() > 0.0, y0: c.y + r * t0.sin(), y1: c.y + r * t1.sin() });
        t0 = t1;
    }
}

/// An arc of the drawing in the local frame: swapping x and y turns angle t into π/2 − t.
fn local_arc(out: &mut Vec<Piece>, c: Vec2, r: f64, start: f64, end: f64, along_x: bool) {
    let sweep = ccw_sweep(start, end);
    let start = if along_x { start } else { FRAC_PI_2 - start - sweep };
    arc_pieces(out, local(c, along_x), r, start, sweep);
}

/// The outlines' pieces, and whether one is on ST-Slab.
fn outlines(s: &Session, handles: &[Handle], along_x: bool) -> Result<(Vec<Piece>, bool)> {
    let d = s.doc()?;
    let mut pieces = Vec::new();
    let mut slab = false;
    for &h in handles {
        let Some(e) = d.entity(h) else { continue };
        if !OUTLINE_LAYERS.iter().any(|l| l.eq_ignore_ascii_case(&e.common.layer)) {
            continue;
        }
        match &e.kind {
            EntityKind::Circle(c) if c.radius > 0.0 => {
                local_arc(&mut pieces, c.center.xy(), c.radius, 0.0, 0.0, along_x);
            }
            EntityKind::LwPolyline(p) if p.vertices.len() >= 2 => {
                let v = &p.vertices;
                if !p.closed && !v[0].p.near(v[v.len() - 1].p, 1e-9) {
                    return Err(EngineError::Other("RTS: an outline is not closed; close it (PEDIT Close) and run again".into()));
                }
                for i in 0..v.len() {
                    let (a, b) = (v[i].p, v[(i + 1) % v.len()].p);
                    if i + 1 == v.len() && !p.closed {
                        break;
                    }
                    match bulge_to_arc(a, b, v[i].bulge) {
                        Some((arc, _)) => local_arc(&mut pieces, arc.center, arc.radius, arc.start, arc.end, along_x),
                        None => pieces.push(Piece::Seg(local(a, along_x), local(b, along_x))),
                    }
                }
            }
            _ => continue,
        }
        if e.common.layer.eq_ignore_ascii_case(SLAB) {
            slab = true;
        }
    }
    Ok((pieces, slab))
}

/// A bar in the local frame: from (`a`, `p`) along x, `len` long.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bar {
    a: f64,
    p: f64,
    len: f64,
}

/// The hatch lines y = k·spacing inside the outlines (odd parity), line after line, each from
/// its left end, as SHT.dll reads its exploded hatch.
fn bars(pieces: &[Piece], spacing: f64) -> Result<Vec<Bar>> {
    let (lo, hi) = pieces.iter().flat_map(|p| {
        let (a, b) = p.ys();
        [a, b]
    })
    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| (lo.min(y), hi.max(y)));
    if !lo.is_finite() || !hi.is_finite() {
        return Ok(Vec::new());
    }
    let (k0, k1) = ((lo / spacing).ceil(), (hi / spacing).floor());
    if k1 - k0 > MAX_LINES {
        return Err(EngineError::Other("RTS: too many bars; the outlines are too big for this spacing a".into()));
    }
    let scale = hi.abs().max(lo.abs()).max(1.0);
    let mut out = Vec::new();
    let mut k = k0;
    while k <= k1 {
        let y = k * spacing;
        // A line through a corner or along an edge: what is inside just above and just below it.
        let corner = pieces.iter().any(|p| {
            let (a, b) = p.ys();
            (a - y).abs() <= 1e-9 * scale || (b - y).abs() <= 1e-9 * scale
        });
        let spans = if corner {
            let d = 1e-8 * scale;
            overlap(&intervals(pieces, y - d), &intervals(pieces, y + d))
        } else {
            intervals(pieces, y)
        };
        out.extend(spans.into_iter().filter(|(xa, xb)| xb - xa > 1e-9 * scale).map(|(xa, xb)| Bar { a: xa, p: y, len: xb - xa }));
        k += 1.0;
    }
    Ok(out)
}

/// Where the line y = `y` is inside the outlines (odd parity), left to right.
fn intervals(pieces: &[Piece], y: f64) -> Vec<(f64, f64)> {
    let mut xs: Vec<f64> = pieces.iter().filter_map(|p| p.cross(y)).collect();
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>().0.iter().map(|[a, b]| (*a, *b)).collect()
}

/// Where two sets of intervals (each left to right, apart) overlap.
fn overlap(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        let (lo, hi) = (a[i].0.max(b[j].0), a[i].1.min(b[j].1));
        if hi > lo {
            out.push((lo, hi));
        }
        if a[i].1 < b[j].1 { i += 1 } else { j += 1 }
    }
    out
}

/// SHT.dll's grouping: each bar not yet taken starts a group; the bars after it join while they
/// are `spacing` from the last one joined, of about its length and start; a bar farther than
/// `spacing` ends the group. A group is (its bars, their total length).
fn groups(bars: &[Bar], spacing: i64) -> Vec<(Vec<Bar>, f64)> {
    let mut consumed = vec![false; bars.len()];
    let mut out = Vec::new();
    for k in 0..bars.len() {
        if k > 0 && consumed[k] {
            continue;
        }
        let mut sum = bars[k].len;
        let mut grp = vec![bars[k]];
        let mut back = 1;
        for l in k + 1..bars.len() {
            let (p, q) = (bars[l - back], bars[l]);
            let d = (p.p - q.p).abs().round_ties_even();
            let d = if d < 9.0e18 { d as i64 } else { i64::MAX };
            let same = d == spacing && p.len > q.len - q.len * TOL && p.len - p.len * TOL < q.len && (p.a - q.a).abs() < TOL * p.len;
            if same {
                sum += q.len;
                grp.push(q);
                consumed[l] = true;
                back = 1;
            } else {
                if d > spacing {
                    break;
                }
                back += 1;
            }
        }
        if grp.len() >= 2 {
            out.push((grp, sum));
        }
    }
    out
}

/// The group's span as SHT.dll gives it to the block: (x1, y1, x2, y2) in the drawing.
fn span(grp: &[Bar], sum: f64, along_x: bool) -> (f64, f64, f64, f64) {
    let n = grp.len();
    let (up, down) = (n.div_ceil(2), n / 2);
    let (p1, p2) = (grp[0].p, grp[n - 1].p);
    let a1 = (grp[up].a + grp[down].a) / 2.0;
    let a2 = a1 + sum / n as f64;
    if along_x { (a1, p1, a2, p2) } else { (p1, a1, p2, a2) }
}

// ---------------- the sample text ----------------

/// The sample text read as SHT.dll reads it (VB's InStr, Mid and Val).
struct Sample {
    name: String,
    kieuthep: String,
    chars: Vec<char>,
    at: Map<String, Value>,
}

fn bad_sample() -> EngineError {
    EngineError::Other("RTS: the sample text is not <block>kt…lt…lp…x…tb…at…tt…ap…td…di…; pick the sample block again (Thép mẫu)".into())
}

impl Sample {
    fn parse(s: &str) -> Result<Sample> {
        let chars: Vec<char> = s.chars().collect();
        let kt = instr(&chars, "kt");
        if kt == 0 {
            return Err(bad_sample());
        }
        let mut sample = Sample { name: chars[..kt - 1].iter().collect(), kieuthep: String::new(), chars, at: Map::new() };
        for m in ["kt", "lt", "lp", "x", "tb", "at", "tt", "ap", "td", "ab", "di"] {
            sample.at.insert(m.into(), json!(instr(&sample.chars, m)));
        }
        sample.kieuthep = sample.between("kt", "lt", 2)?;
        Ok(sample)
    }
    fn pos(&self, m: &str) -> usize {
        self.at.get(m).and_then(Value::as_u64).unwrap_or(0) as usize
    }
    /// `Mid(s, from + skip, to − from − skip)`.
    fn between(&self, from: &str, to: &str, skip: usize) -> Result<String> {
        let (f, t) = (self.pos(from), self.pos(to));
        let len = t.checked_sub(f + skip).ok_or_else(bad_sample)?;
        Ok(self.chars.iter().skip(f + skip - 1).take(len).collect())
    }
    fn num(&self, from: &str, to: &str, skip: usize) -> Result<f64> {
        Ok(vb_val(&self.between(from, to, skip)?))
    }
    /// `Val(Right(s, Len(s) − di − 1))`: what follows `di`.
    fn distance(&self) -> f64 {
        let di = self.pos("di");
        let n = self.chars.len().saturating_sub(di + 1);
        vb_val(&self.chars[self.chars.len() - n..].iter().collect::<String>())
    }
}

/// VB's InStr: the 1-based place of the first `pat`, 0 when absent.
fn instr(s: &[char], pat: &str) -> usize {
    let p: Vec<char> = pat.chars().collect();
    s.windows(p.len()).position(|w| w == p.as_slice()).map_or(0, |i| i + 1)
}

/// The sample text a sample block gives (`<name>kt…lt…lp…x…tb…at…tt…ap…td…ab…di…`).
pub fn sample_text(name: &str, props: &[dynblock::CustomProperty]) -> String {
    let get = |n: &str| props.iter().find(|p| p.name == n).map(|p| p.value.as_str());
    let num = |n: &str| vb_str(get(n).map(vb_val).unwrap_or(0.0));
    format!(
        "{name}kt{}lt{}lp{}x{}tb{}at{}tt{}ap{}td{}ab{}di{}",
        get("Kieuthep").unwrap_or_default(),
        num("Ln1"),
        num("Ln2"),
        num("X"),
        num("TrinhBay"),
        num("Angle1"),
        num("Ttren"),
        num("Angle2"),
        num("Tduoi"),
        num("Angle3"),
        num("Distance"),
    )
}

// ---------------- the run ----------------

struct Settings {
    sample: Sample,
    ext_l: f64,
    ext_r: f64,
    fi: u8,
    spacing: i64,
    along_x: bool,
}

fn settings(f: &Form) -> Result<Settings> {
    let fi = vb_val(&f.fi).round_ties_even();
    if !(0.0..=255.0).contains(&fi) {
        return Err(EngineError::Other("RTS: Fi is a bar diameter from 0 to 255".into()));
    }
    let a = vb_val(&f.a).round_ties_even();
    if !(1.0..=1.0e9).contains(&a) {
        return Err(EngineError::Other("RTS: a is the bar spacing, above 0".into()));
    }
    Ok(Settings {
        sample: Sample::parse(&f.sample)?,
        ext_l: vb_val(&f.ext_left),
        ext_r: vb_val(&f.ext_right),
        fi: fi as u8,
        spacing: a as i64,
        along_x: f.dir == "X",
    })
}

/// The block for one group (SHT.dll's `g.a(x1, y1, x2, y2, dir, isSlab)`): where, its turn, its
/// dynamic properties in order.
fn place(st: &Settings, (x1, y1, x2, y2): (f64, f64, f64, f64), slab: bool) -> Result<(Vec2, f64, Vec<(&'static str, f64)>)> {
    let sm = &st.sample;
    let (el, er) = (st.ext_l, st.ext_r);
    let (along, across) = if st.along_x { ((x2 - x1).abs(), (y2 - y1).abs()) } else { ((y2 - y1).abs(), (x2 - x1).abs()) };
    let (bvt, bvp) = if slab { (if el > 0.0 { 0.0 } else { 100.0 }, if er > 0.0 { 0.0 } else { 100.0 }) } else { (0.0, 0.0) };
    let mut props = vec![
        ("L", along + el + er),
        ("Y", across / 2.0),
        ("b", across),
        ("X", sm.num("x", "tb", 1)?),
        ("Ln1", sm.num("lt", "lp", 2)?),
        ("Ln2", sm.num("lp", "x", 2)?),
        ("Nut", 0.0001),
        ("TrinhBay", sm.num("tb", "at", 2)?),
        ("Angle1", sm.num("at", "tt", 2)?),
        ("Ttren", sm.num("tt", "ap", 2)?),
        ("Angle2", sm.num("ap", "td", 2)?),
        ("bvt", bvt),
        ("bvp", bvp),
    ];
    let (mut at, rot) = if st.along_x { (Vec2::new(x1 - el, y1 + (y2 - y1) / 2.0), 0.0) } else { (Vec2::new(x1 + (x2 - x1) / 2.0, y1 - el), FRAC_PI_2) };
    match sm.name.as_str() {
        "ST-DuongG" => {
            at = Vec2::new((x1 + x2) / 2.0, (y1 + y2) / 2.0);
            let half = if st.along_x { ((x2 - x1) / 2.0).abs() } else { ((y2 - y1) / 2.0).abs() };
            props[0] = ("L1", half + el);
            props.push(("L2", half + er));
            // With no `ab` (the form's default) SHT.dll reads from the 2nd character: 0.
            let angle3 = if sm.pos("ab") > 0 { sm.num("ab", "di", 2)? } else { vb_val(&sm.chars.iter().skip(1).take(sm.pos("di").saturating_sub(2)).collect::<String>()) };
            props.push(("Angle3", angle3));
        }
        "ST-SH2" | "ST-2Lop" => {
            let tduoi = if sm.pos("ab") > 0 { sm.num("td", "ab", 2)? } else { sm.num("td", "di", 2)? };
            props.push(("Tduoi", tduoi));
            props.push(("Distance", sm.distance()));
        }
        _ => {}
    }
    Ok((at, rot, props))
}

fn insert(s: &mut Session, st: &Settings, at: Vec2, rot: f64, props: &[(&str, f64)]) -> Result<()> {
    let fi = st.fi;
    let a = st.spacing;
    let text = if fi < 10 { format!("%%c{fi}a{a}") } else { format!("/g{fi}a{a}") };
    let mut vals = Map::new();
    vals.insert("SH".into(), json!("1"));
    vals.insert("FI".into(), json!(text));
    vals.insert("SHA".into(), json!("1a"));
    vals.insert("FIA".into(), json!(text));
    let strings = [("Kieuthep", st.sample.kieuthep.as_str()), ("DX", "0")];
    super::insert_dyn(s, "RTS", &st.sample.name, at, rot, LAYER, props, &strings, &vals)?;
    Ok(())
}

fn lay(s: &mut Session, handles: &[Handle], form: &Form) -> Result<usize> {
    if handles.len() > MAX_OUTLINES {
        return Err(bad("rts", "too many objects selected"));
    }
    let st = settings(form)?;
    let (pieces, slab) = outlines(s, handles, st.along_x)?;
    if pieces.is_empty() {
        return Ok(0);
    }
    let bars = bars(&pieces, st.spacing as f64)?;
    if bars.len() < 2 {
        return Err(EngineError::Other(TOO_FEW.into()));
    }
    let groups = groups(&bars, st.spacing);
    if groups.is_empty() {
        return Ok(0);
    }
    let name = &st.sample.name;
    if s.doc()?.block(name).is_none() {
        return Err(EngineError::Other(format!("Block {name} does not exist.")));
    }
    if s.doc()?.layer(LAYER).is_none() {
        return Err(EngineError::Other("RTS: the drawing has no layer REBAR".into()));
    }
    let before = s.doc()?.clone();
    let mut run = || -> Result<()> {
        for (grp, sum) in &groups {
            let (at, rot, props) = place(&st, span(grp, *sum, st.along_x), slab)?;
            insert(s, &st, at, rot, &props)?;
        }
        Ok(())
    };
    if let Err(e) = run() {
        *s.doc_mut()? = before;
        return Err(e);
    }
    Ok(groups.len())
}

fn text_param(p: &Value, key: &str, or: &str) -> String {
    match p.get(key) {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => or.to_string(),
    }
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let f = &s.netlpc.rts;
    let form = Form {
        sample: text_param(p, "sample", &f.sample),
        ext_left: text_param(p, "ext_left", &f.ext_left),
        ext_right: text_param(p, "ext_right", &f.ext_right),
        fi: text_param(p, "fi", &f.fi),
        a: text_param(p, "a", &f.a),
        dir: text_param(p, "dir", &f.dir),
    };
    let handles = targets(s, p)?;
    let groups = lay(s, &handles, &form)?;
    Ok(json!({"groups": groups}))
}

/// "Thép mẫu": the sample text of block reference `h`, or why it is not a sample.
pub fn read_sample(s: &Session, h: Handle) -> Result<String> {
    let d = s.doc()?;
    let Some(EntityKind::Insert(ins)) = d.entity(h).map(|e| &e.kind) else {
        return Err(EngineError::Other("Entity is not a block.".into()));
    };
    let name = dynblock::effective_name(d, h).unwrap_or_else(|| ins.block.clone());
    if !SAMPLES.contains(&name.as_str()) {
        return Err(EngineError::Other(NOT_SAMPLE.into()));
    }
    let props = dynblock::all_properties(d, h).map(|(_, p)| p).unwrap_or_default();
    Ok(sample_text(&name, &props))
}

// ---------------- the command line ----------------

#[derive(Default)]
struct RtsM {
    selection: SelectPhase,
    sample: bool,
}

impl Interactive for RtsM {
    fn name(&self) -> &'static str {
        "RTS"
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        // GetSelection with a filter: a pickfirst selection is not used.
        self.selection = SelectPhase::default();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.sample {
            Prompt::new("Chọn block mẫu", Accept::SELECT)
        } else if self.selection.removing {
            self.selection.prompt()
        } else {
            Prompt::new("Select objects", Accept::SELECT).kw(&["Sample"])
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if self.sample {
            return match input {
                Input::Pick(hs) => {
                    let Some(&h) = hs.first() else { return Ok(Step::Continue) };
                    match read_sample(s, h) {
                        Ok(text) => {
                            s.netlpc.rts.sample = text;
                            Ok(Step::Done)
                        }
                        Err(e) => {
                            s.echo(e.to_string());
                            Ok(Step::Continue)
                        }
                    }
                }
                Input::Enter => Ok(Step::Done),
                _ => Ok(Step::Continue),
            };
        }
        if let Input::Text(t) | Input::Keyword(t) = &input {
            let t = t.trim().to_ascii_lowercase();
            if !t.is_empty() && "sample".starts_with(&t) && self.selection.picked.is_empty() {
                self.sample = true;
                return Ok(Step::Continue);
            }
        }
        if let Input::Pick(hs) = &input
            && self.selection.picked.len().saturating_add(hs.len()) > MAX_OUTLINES
        {
            return Err(bad("rts", "too many objects selected"));
        }
        match self.selection.feed(s, &input)? {
            SelOutcome::Empty => Ok(Step::Done),
            SelOutcome::More => Ok(Step::Continue),
            SelOutcome::Done(_) => {
                let handles = self.selection.picked.clone();
                let form = s.netlpc.rts.clone();
                if let Err(e) = lay(s, &handles, &form) {
                    s.echo(e.to_string());
                }
                Ok(Step::Done)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod for_tests {
    use super::*;

    /// The block one group gets: where, its turn, its properties.
    pub fn place(form: &Form, span: (f64, f64, f64, f64), slab: bool) -> Result<(Vec2, f64, Vec<(&'static str, f64)>)> {
        super::place(&settings(form)?, span, slab)
    }
}
