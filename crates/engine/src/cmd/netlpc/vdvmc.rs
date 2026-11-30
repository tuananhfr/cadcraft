//! VD.dll's VMC: one beam section from Form3 ("Thông số dầm", "Thông số chung"), drawn as MCN
//! draws its sections; "Lấy thông số dầm" reads a section VMC drew back into the form. The form
//! is kept for the session, as Form3 is.
//!
//! Fixed from VD.dll: a group of bars left empty when only the bottom bars go in two layers is not
//! drawn (VD.dll drew a tag "0/g0"); reading back a section whose name is not "name (SL:n)" keeps
//! the form's name and quantity (VD.dll failed); an empty L, BT or BP reads as 0.

use cadcraft_doc::Handle;
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::number_text;
use super::sht::vb_val;
use super::tk::{blocks, instr, left, mid, right, ri};
use super::vd::Put;
use super::vdmcn::{Bar, Section, check_template, draw_section, settle, stirrup_text};
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, point_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// Form3's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub name: String,
    pub qty: String,
    pub width: String,
    pub height: String,
    pub axis: String,
    pub offset: String,
    pub clear: String,
    pub left: String,
    pub right: String,
    pub top: String,
    pub bottom: String,
    pub stirrup: String,
    pub anchor: String,
    pub slab: String,
    pub level: String,
}

impl Default for Form {
    fn default() -> Self {
        let s = |v: &str| v.to_string();
        Form {
            name: s("D.2-1"),
            qty: s("2"),
            width: s("200"),
            height: s("400"),
            axis: s("A"),
            offset: s("100"),
            clear: s("5000"),
            left: s("200"),
            right: s("300"),
            top: s("2d22"),
            bottom: s("2d20"),
            stirrup: s("2d10a150"),
            anchor: s("45"),
            slab: s("140"),
            level: s("%%p0.000"),
        }
    }
}

/// "2d22": (count, Ø); empty: none.
fn nd(s: &str) -> (i64, i64) {
    if s.is_empty() {
        return (0, 0);
    }
    let (n, pd) = (s.chars().count(), instr(s, "d"));
    (ri(vb_val(&left(s, pd.saturating_sub(1)))), ri(vb_val(&right(s, n.saturating_sub(pd)))))
}

/// The section of form `f`, and VD.dll's warning when the stirrup has too many legs.
pub fn section(f: &Form) -> (Section, Option<String>) {
    let i = (vb_val(&f.width) * 2.5).round_ties_even();
    let j = (vb_val(&f.height) * 2.5).round_ties_even();
    let k = (vb_val(&f.slab) * 2.5).round_ties_even();
    let mut m = -vb_val(&f.offset) * 2.5 + i / 2.0;
    let (tc, td) = nd(&f.top);
    let (bc, bd) = nd(&f.bottom);
    let st = &f.stirrup;
    let (n, pd, pa) = (st.chars().count(), instr(st, "d"), instr(st, "a"));
    let spacing = ri(vb_val(&right(st, n.saturating_sub(pa))));
    let dst = ri(vb_val(&mid(st, pd + 1, pa.saturating_sub(pd + 1))));
    let mut legs = ri(vb_val(&left(st, pd.saturating_sub(1))));
    let mut warn = None;
    if legs < 2 {
        legs = 2;
    }
    if legs > 5 {
        warn = Some("Chỉ tự động vẽ tối đa đai 5 nhánh, nhiều hơn phải triển khai thủ công!".to_string());
        legs = 5;
    }
    let bar = |kind: f64, sh: &str, dia: i64, cnt: i64| Bar { kind, sh: sh.into(), dia, cnt, depth: 0.0 };
    let mut t = vec![bar(1.0, "1", td, tc), bar(6.0, "2", bd, bc)];
    // A second layer where the bars do not fit 30 apart (single precision, as Form3 works it out).
    let wmm = i as f32 / 2.5;
    let room = |dia: i64| wmm - 50.0 - 2.0 * dst as f32 - dia as f32;
    if room(td) / (tc - 1) as f32 - (td as f32) < 30.0 {
        let fit = (room(td) / (30.0 + td as f32) + 1.0).floor() as i64;
        t[0].cnt = fit;
        t.push(bar(3.0, "1", td, tc - fit));
    }
    if room(bd) / (bc - 1) as f32 - (bd as f32) < 30.0 {
        let fit = (room(bd) / (30.0 + bd as f32) + 1.0).floor() as i64;
        t[1].cnt = fit;
        t.push(bar(4.0, "2", bd, bc - fit));
    }
    let nn = if m > 0.0 { 0.0 } else { std::f64::consts::PI };
    m = m.abs();
    if m == 0.0 {
        m = 0.001;
    }
    let sec = Section {
        b: "3".into(),
        d: f.axis.clone(),
        e: dst as f64,
        f: legs as f64,
        g: spacing as f64,
        i,
        j,
        k,
        m,
        n: nn,
        q: vb_val(&f.clear),
        r: vb_val(&f.left),
        s: vb_val(&f.right),
        t,
        ..Default::default()
    };
    (sec, warn)
}

/// The section's name: "D.2-1 (SL:02)".
pub fn title(f: &Form) -> String {
    let q = ri(vb_val(&f.qty)).clamp(0, 255);
    format!("{} (SL:{}{q})", f.name, if q > 9 { "" } else { "0" })
}

/// Draw form `f`'s section at `at`.
pub fn draw(s: &mut Session, f: &Form, at: Vec2) -> Result<Value> {
    check_template(s, "VMC")?;
    let (sec, warn) = section(f);
    if let Some(w) = &warn {
        s.echo(w.clone());
    }
    let before = s.doc()?.clone();
    let mut ins = Put::default();
    let r = draw_section(s, &mut ins, at, &sec, &title(f));
    settle(s, "VMC", before, r, &ins)?;
    Ok(json!({"bars": sec.t.iter().filter(|b| b.cnt > 0).count()}))
}

/// "Lấy thông số dầm": the first section among `handles` (and its bar tags) into form `f`.
pub fn read_back(s: &Session, f: &mut Form, handles: &[Handle]) -> Result<()> {
    let blks = blocks(s, handles, &["REBAR_LINE", "ketcau-8", "SECTION"])?;
    let mc = blks.iter().find(|b| b.name == "MC").ok_or_else(|| EngineError::Other("VMC: select a section VMC drew".into()))?;
    let (u0, v0) = (mc.x(), mc.y());
    let num = |tag: &str| mc.attr(tag).map(vb_val).unwrap_or(0.0);
    let width = mc.prop("DamRong").unwrap_or(0.0) / 2.5;
    let height = mc.prop("DamCao").unwrap_or(0.0) / 2.5;
    let slab = mc.prop("SanCao").unwrap_or(0.0) / 2.5;
    let legs = mc.prop("NhanhDai").unwrap_or(0.0);
    let mut off = (mc.prop("LechTruc").unwrap_or(0.0) / 2.5).round_ties_even();
    let angle = mc.prop("Angle1").unwrap_or(0.0);
    let aq = ri(mc.prop("HaCot").unwrap_or(0.0) / 2.5) as f64;
    let (dia, spacing) = stirrup_text(mc.attr("FI").unwrap_or(""));
    let text = mc.attr("MC").unwrap_or("");
    let (p1, p2) = (instr(text, ":"), instr(text, ")"));
    let p3 = match instr(text, " (") {
        0 => instr(text, "("),
        p => p,
    };
    if p1 > 0 && p2 > p1 && p3 > 0 {
        f.qty = number_text(vb_val(&mid(text, p1 + 1, p2 - p1 - 1)).round_ties_even());
        f.name = left(text, p3 - 1);
    }
    off = if (std::f64::consts::FRAC_PI_2..=3.0 * std::f64::consts::FRAC_PI_2).contains(&angle) { width / 2.0 + off } else { -off + width / 2.0 };
    // Bar tags inside the section: top, bottom (side bars between).
    let (mut top, mut bottom) = ((0, 0), (0, 0));
    for b in blks.iter().filter(|b| b.name == "SHthep") {
        let (x, y) = (b.x(), b.y());
        if x < u0 - 1500.0 || x > u0 + width * 2.5 + 1500.0 || y < v0 - (aq + height) * 2.5 - 1500.0 || y > v0 + 1500.0 {
            continue;
        }
        let fi = b.attr("FI").unwrap_or("");
        let n = fi.chars().count();
        let pg = match instr(fi, "/g") {
            0 => instr(fi, "%%c"),
            p => p,
        };
        let cnt = ri(vb_val(&left(fi, pg.saturating_sub(1))));
        let mut d = ri(vb_val(&right(fi, n.saturating_sub(pg + 1))));
        if d == 0 {
            d = ri(vb_val(&right(fi, n.saturating_sub(pg + 2))));
        }
        if y > v0 - aq * 2.5 - 500.0 {
            top = (top.0 + cnt, d);
        } else if y < v0 - (aq + height) * 2.5 + 500.0 {
            bottom = (bottom.0 + cnt, d);
        }
    }
    let bars = |(c, d): (i64, i64)| if c == 0 || d == 0 { String::new() } else { format!("{c}d{d}") };
    f.width = number_text(width);
    f.height = number_text(height);
    f.axis = mc.attr("TRUC").unwrap_or("").to_string();
    f.offset = number_text(off);
    f.clear = number_text(num("L"));
    f.left = number_text(num("BT"));
    f.right = number_text(num("BP"));
    f.top = bars(top);
    f.bottom = bars(bottom);
    f.stirrup = format!("{}d{}a{}", number_text(legs), number_text(dia), number_text(spacing));
    f.slab = number_text(slab);
    Ok(())
}

// ---------------- the command ----------------

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("vmc", "VMC: draw a beam section", run)
            .params("{at: [x, y]} draws the form's section (netlpc.vmc); {read: true, handles} reads a section VMC drew into the form → {bars} | {read}")
            .interactive(|_| Ok(Box::new(VmcM::default()))),
    ]
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    if p.get("read").and_then(Value::as_bool) == Some(true) {
        let hs = targets(s, p)?;
        let mut f = s.netlpc.vmc.clone();
        read_back(s, &mut f, &hs)?;
        s.netlpc.vmc = f;
        return Ok(json!({"read": true}));
    }
    let at = point_param(p, "at").ok_or_else(|| bad("vmc", "`at` (the point to draw at) is required"))?;
    let f = s.netlpc.vmc.clone();
    draw(s, &f, at)
}

/// Typed: the point, or with the keyword Read ("Lấy thông số dầm"), the section to read.
#[derive(Default)]
struct VmcM {
    read: Option<SelectPhase>,
}

impl Interactive for VmcM {
    fn name(&self) -> &'static str {
        "VMC"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match &self.read {
            Some(sel) if sel.removing => sel.prompt(),
            Some(_) => Prompt::new("Select objects", Accept::SELECT),
            None => Prompt::new("Chọn điểm vẽ mặt cắt ngang", Accept::POINT).kw(&["Read"]),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Some(sel) = &mut self.read {
            return Ok(match sel.feed(s, &input)? {
                SelOutcome::Empty => Step::Done,
                SelOutcome::More => Step::Continue,
                SelOutcome::Done(hs) => {
                    let mut f = s.netlpc.vmc.clone();
                    match read_back(s, &mut f, &hs) {
                        Ok(()) => s.netlpc.vmc = f,
                        Err(e) => s.echo(e.to_string()),
                    }
                    Step::Done
                }
            });
        }
        match input {
            Input::Keyword(k) if k.eq_ignore_ascii_case("Read") => {
                self.read = Some(SelectPhase::default());
                Ok(Step::Continue)
            }
            Input::Point(at) => {
                let f = s.netlpc.vmc.clone();
                if let Err(e) = draw(s, &f, at) {
                    s.echo(e.to_string());
                }
                Ok(Step::Done)
            }
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}
