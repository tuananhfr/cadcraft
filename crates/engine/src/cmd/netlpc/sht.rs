//! SHT.dll: rebar marks (số hiệu thép). The marks are block references on layer REBAR whose
//! attributes SH/SHA take the mark number (`n`, `na`).
//!
//! - SHT: the selected marks are split by rotation (above 45°: "vertical", sorted by X; else
//!   "horizontal", sorted by Y). Vertical bars are numbered left to right, each number also given
//!   to the bars that are the same (below), then the horizontal bars left, bottom to top.
//! - SHTT: numbered in selection order, each number also given to the same bars; the count goes
//!   on from the last SHT/SHTT of the session, as in SHT.dll (including its jump: after a run it
//!   also counts every group's first bar once more).
//!
//! Two bars are the same when their block (effective name) is, their length L (dynamic property)
//! differs by less than 50, and their diameters (from the FI and FIA attributes: `%%c16a200` is
//! Ø16 at 200) are equal.
//!
//! Fixed from SHT.dll: a mark without FI/FIA reads as no diameter instead of the previous mark's;
//! a run whose marks are all vertical or all horizontal works the first time too; the "wrong
//! layer" warning, a message box for every reference in SHT.dll, is one line on the command line.

use cadcraft_doc::{EntityKind, Handle, dynblock};
use serde_json::{Value, json};

use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const LAYER: &str = "REBAR";
const MAX_MARKS: usize = 100_000;
/// `Re.Angle > 0.785398163`: above 45° a bar is "vertical".
const VERTICAL: f64 = std::f64::consts::FRAC_PI_4;
const SAME_LENGTH: i64 = 50;
const WRONG_LAYER: &str = "Bạn đặt sai layer cho block thống kê";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("sht", "SHT: number rebar marks by position", |s, p| run(s, p, Mode::Sht))
            .params("{handles?: [handle, ...] (default: the selection)} → {marks, numbers}")
            .interactive(|_| Ok(Box::new(ShtM { mode: Mode::Sht, selection: SelectPhase::default() }))),
        CommandSpec::new("shtt", "SHTT: number rebar marks in selection order", |s, p| run(s, p, Mode::Shtt))
            .params("{handles?: [handle, ...] (default: the selection)} → {marks, numbers}")
            .interactive(|_| Ok(Box::new(ShtM { mode: Mode::Shtt, selection: SelectPhase::default() }))),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Sht,
    Shtt,
}

/// A rebar mark as SHT.dll reads it.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    handle: Handle,
    block: String,
    fi: u8,
    fia: u8,
    length: i64,
    x: f64,
    y: f64,
    angle: f64,
}

fn same(p: &Mark, q: &Mark) -> bool {
    p.block == q.block && p.length > q.length - SAME_LENGTH && p.length < q.length + SAME_LENGTH && p.fi == q.fi && p.fia == q.fia
}

/// VB's `Val`: spaces, tabs and line feeds skipped anywhere, then the longest number at the
/// start (sign, digits, one point, exponent); 0 when there is none.
pub(crate) fn vb_val(text: &str) -> f64 {
    let s: String = text.chars().filter(|c| !matches!(c, ' ' | '\t' | '\n')).collect();
    let b = s.as_bytes();
    let mut end = 0;
    if b.first().is_some_and(|c| matches!(c, b'+' | b'-')) {
        end = 1;
    }
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int = digits(end);
    end += int;
    let mut frac = 0;
    if b.get(end) == Some(&b'.') {
        frac = digits(end + 1);
        end += 1 + frac;
    }
    if int + frac == 0 {
        return 0.0;
    }
    if b.get(end).is_some_and(|c| matches!(c, b'e' | b'E' | b'd' | b'D')) {
        let mut e = end + 1;
        if b.get(e).is_some_and(|c| matches!(c, b'+' | b'-')) {
            e += 1;
        }
        let n = digits(e);
        if n > 0 {
            let exp = s[end + 1..e + n].to_string();
            return format!("{}e{exp}", &s[..end]).parse().unwrap_or(0.0);
        }
    }
    s[..end].parse().unwrap_or(0.0)
}

/// The diameter in an FI/FIA text: the two characters before the first `a` (`%%c16a200` → 16),
/// else the one before it (`Ø8a150` → 8). SHT.dll stopped on a text without `a` or with it at the
/// start; so does this.
fn diameter(text: &str) -> Result<u8> {
    let chars: Vec<char> = text.chars().collect();
    let p = chars.iter().position(|c| *c == 'a').map(|i| i + 1);
    let mid = |start: usize, len: usize| -> String { chars.iter().skip(start - 1).take(len).collect() };
    let fail = || EngineError::Other(format!("SHT: \"{text}\" is not a bar like %%c16a200 (diameter, then a, then spacing)"));
    let p = p.filter(|p| *p >= 3).ok_or_else(fail)?;
    let byte = |v: f64| {
        let r = v.round_ties_even();
        if (0.0..=255.0).contains(&r) { Ok(r as u8) } else { Err(fail()) }
    };
    let two = byte(vb_val(&mid(p - 2, 2)))?;
    if two != 0 {
        return Ok(two);
    }
    byte(vb_val(&mid(p - 1, 1)))
}

#[cfg(test)]
pub(super) fn diameter_for_tests(text: &str) -> Result<u8> {
    diameter(text)
}

fn read(s: &Session, h: Handle) -> Result<Option<Mark>> {
    let d = s.doc()?;
    let Some(e) = d.entity(h) else { return Ok(None) };
    let EntityKind::Insert(ins) = &e.kind else { return Ok(None) };
    if !e.common.layer.eq_ignore_ascii_case(LAYER) {
        return Ok(None);
    }
    let block = dynblock::effective_name(d, h).unwrap_or_else(|| ins.block.clone());
    let mut m = Mark { handle: h, block, fi: 0, fia: 0, length: 0, x: ins.insert.x, y: ins.insert.y, angle: ins.rotation };
    if let Some((_, props)) = dynblock::all_properties(d, h) {
        for a in &ins.attribs {
            if a.tag == "FI" && !a.text.value.is_empty() {
                m.fi = diameter(&a.text.value)?;
            }
            if a.tag == "FIA" && !a.text.value.is_empty() {
                m.fia = diameter(&a.text.value)?;
            }
        }
        if let Some(l) = props.iter().find(|p| p.name == "L") {
            m.length = vb_val(&l.value).round_ties_even() as i64;
        }
    }
    Ok(Some(m))
}

/// SH = `n`, SHA = `na` on the mark's attributes (others untouched).
fn number(d: &mut cadcraft_doc::Drawing, h: Handle, n: i64) -> Result<()> {
    d.modify_entity(h, |e| {
        if let EntityKind::Insert(ins) = &mut e.kind {
            for a in &mut ins.attribs {
                if a.tag == "SH" {
                    a.text.value = n.to_string();
                } else if a.tag == "SHA" {
                    a.text.value = format!("{n}a");
                }
            }
        }
    })?;
    Ok(())
}

/// Whether a mark is a plain (not dynamic) block placed in the space being worked in, which
/// SHT.dll warns about ("block thống kê" on the wrong layer).
fn plain_block(s: &Session, h: Handle) -> bool {
    s.doc().is_ok_and(|d| dynblock::all_properties(d, h).is_none())
}

fn numbering(s: &mut Session, handles: &[Handle], mode: Mode) -> Result<Value> {
    let mut marks = Vec::new();
    for &h in handles {
        if let Some(m) = read(s, h)? {
            marks.push(m);
        }
    }
    if marks.iter().any(|m| plain_block(s, m.handle)) {
        s.echo(WRONG_LAYER);
    }
    let mut d = s.doc()?.clone();
    let mut numbers = 0;
    match mode {
        Mode::Sht => {
            let (mut vertical, mut horizontal): (Vec<Mark>, Vec<Mark>) = marks.into_iter().partition(|m| m.angle > VERTICAL);
            vertical.sort_by(|a, b| a.x.total_cmp(&b.x));
            horizontal.sort_by(|a, b| a.y.total_cmp(&b.y));
            let mut done_v = vec![false; vertical.len()];
            let mut done_h = vec![false; horizontal.len()];
            let mut stt = 1i64;
            for a in 0..vertical.len() {
                if done_v[a] {
                    continue;
                }
                number(&mut d, vertical[a].handle, stt)?;
                done_v[a] = true;
                for b in 0..vertical.len() {
                    if !done_v[b] && same(&vertical[a], &vertical[b]) {
                        number(&mut d, vertical[b].handle, stt)?;
                        done_v[b] = true;
                    }
                }
                for b in 0..horizontal.len() {
                    if !done_h[b] && same(&vertical[a], &horizontal[b]) {
                        number(&mut d, horizontal[b].handle, stt)?;
                        done_h[b] = true;
                    }
                }
                stt += 1;
            }
            for a in 0..horizontal.len() {
                if done_h[a] {
                    continue;
                }
                number(&mut d, horizontal[a].handle, stt)?;
                done_h[a] = true;
                for b in 0..horizontal.len() {
                    if !done_h[b] && same(&horizontal[a], &horizontal[b]) {
                        number(&mut d, horizontal[b].handle, stt)?;
                        done_h[b] = true;
                    }
                }
                stt += 1;
            }
            numbers = stt - 1;
            // SHTT goes on from the vertical bars' count.
            s.netlpc.sht_count = i64::try_from(vertical.len()).unwrap_or(i64::MAX);
        }
        Mode::Shtt => {
            let mut left: Vec<Mark> = marks.clone();
            let mut i = s.netlpc.sht_count;
            for m in &marks {
                if !left.iter().any(|l| l.handle == m.handle) {
                    continue;
                }
                i += 1;
                numbers += 1;
                number(&mut d, m.handle, i)?;
                let same_bars: Vec<Handle> = left.iter().filter(|q| q.handle != m.handle && same(q, m)).map(|q| q.handle).collect();
                for h in same_bars {
                    number(&mut d, h, i)?;
                    left.retain(|q| q.handle != h);
                }
            }
            // SHT.dll counts each bar left in its list (every group's first) once more.
            i += i64::try_from(left.len()).unwrap_or(0);
            s.netlpc.sht_count = i;
        }
    }
    *s.doc_mut()? = d;
    Ok(json!({"numbers": numbers}))
}

fn run(s: &mut Session, p: &Value, mode: Mode) -> Result<Value> {
    let handles = targets(s, p)?;
    if handles.len() > MAX_MARKS {
        return Err(bad("sht", "too many objects selected"));
    }
    numbering(s, &handles, mode)
}

struct ShtM {
    mode: Mode,
    selection: SelectPhase,
}

impl Interactive for ShtM {
    fn name(&self) -> &'static str {
        match self.mode {
            Mode::Sht => "SHT",
            Mode::Shtt => "SHTT",
        }
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        // GetSelection with a filter: a pickfirst selection is not used.
        self.selection = SelectPhase::default();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.selection.removing { self.selection.prompt() } else { Prompt::new("Select objects", Accept::SELECT) }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Input::Pick(hs) = &input
            && self.selection.picked.len().saturating_add(hs.len()) > MAX_MARKS
        {
            return Err(bad("sht", "too many objects selected"));
        }
        match self.selection.feed(s, &input)? {
            SelOutcome::Empty => Ok(Step::Done),
            SelOutcome::More => Ok(Step::Continue),
            SelOutcome::Done(_) => {
                let handles = self.selection.picked.clone();
                if let Err(e) = numbering(s, &handles, self.mode) {
                    s.echo(e.to_string());
                }
                Ok(Step::Done)
            }
        }
    }
}
