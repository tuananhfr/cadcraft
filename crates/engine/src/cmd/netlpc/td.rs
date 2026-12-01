//! TD.dll: the pile coordinate schedule (one `TDC` block per pile: STT, SH, X, Y).
//!
//! - TD: the schedule's insertion point, then each pile picked in turn ("Chọn tọa độ thứ N");
//!   every pick adds its row at once. Enter or Esc ends; so does a pick at 0,0, as in TD.dll,
//!   which reads a cancelled pick as that point.
//! - TDT: the pile blocks selected (INSERTs on a layer `PILE*`), then the insertion point; one
//!   row per pile, sorted by SHC then STT (as text), numbered from 1, SH = `STT-CSHC`.
//!
//! Rows go down by 8 drawing units from the insertion point. The drawing must have the `TDC`
//! block (Pile template.dwg).

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::vb_coord;
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, point_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const BLOCK: &str = "TDC";
const ROW_STEP: f64 = 8.0;
const MAX_ROWS: usize = 100_000;
const PILE_LAYERS: &str = "PILE*";
const NO_PILES: &str = "LAYER CỌC PHẢI CÓ DẠNG \"PILE...\"";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("td", "TD: pile coordinates, picked", run_td)
            .params("{at: [x,y] (the schedule), points: [[x,y], ...] (the piles)} → {rows}")
            .interactive(|_| Ok(Box::new(TdM::default()))),
        CommandSpec::new("tdt", "TDT: pile coordinates, from pile blocks", run_tdt)
            .params("{handles?: [handle, ...] (default: the selection), at: [x,y]} → {rows}")
            .interactive(|_| Ok(Box::new(TdtM::default()))),
    ]
}

fn need_block(s: &Session) -> Result<()> {
    if s.doc()?.block(BLOCK).is_none() {
        return Err(EngineError::Other("TD: the drawing has no block TDC; insert it from Pile template.dwg and run again".into()));
    }
    Ok(())
}

/// Row `n` (from 1) of the schedule at `at`.
fn row(s: &mut Session, at: Vec2, n: usize, sh: &str, p: Vec2) -> Result<Handle> {
    let mut vals = Map::new();
    vals.insert("STT".into(), Value::String(n.to_string()));
    vals.insert("SH".into(), Value::String(sh.to_string()));
    vals.insert("X".into(), Value::String(vb_coord(p.x)));
    vals.insert("Y".into(), Value::String(vb_coord(p.y)));
    let y = at.y - (n as f64 - 1.0) * ROW_STEP;
    crate::cmd::blocks::insert(s, BLOCK, Vec2::new(at.x, y), 1.0, 0.0, &vals)
}

fn points(p: &Value, key: &str) -> Result<Vec<Vec2>> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad("td", format!("`{key}` ([[x,y], ...]) is required")))?;
    if a.len() > MAX_ROWS {
        return Err(bad("td", "too many points"));
    }
    a.iter()
        .map(|v| {
            let xy = v.as_array().filter(|xy| xy.len() >= 2).and_then(|xy| Some(Vec2::new(xy[0].as_f64()?, xy[1].as_f64()?)));
            xy.filter(|p| p.x.is_finite() && p.y.is_finite()).ok_or_else(|| bad("td", "each point is [x, y]"))
        })
        .collect()
}

fn run_td(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("td", "`at` (the schedule's insertion point) is required"))?;
    let pts = points(p, "points")?;
    need_block(s)?;
    // TD.dll wrote the points GetPoint gave: in the current UCS.
    let ucs = s.ucs();
    for (i, q) in pts.iter().enumerate() {
        row(s, at, i + 1, &(i + 1).to_string(), ucs.to_local(*q))?;
    }
    Ok(json!({"rows": pts.len()}))
}

/// A pile of TDT: STT and SHC from its attributes, its insertion point.
#[derive(Debug, PartialEq)]
struct Pile {
    stt: i64,
    shc: String,
    at: Vec2,
}

/// `Conversions.ToInteger` of an attribute: a number rounded half to even. Text that is not a
/// number stopped TD.dll with an error; here too.
fn vb_int(text: &str) -> Option<i64> {
    let t = text.trim();
    if t.is_empty() {
        return Some(0);
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 2_147_483_648.0).map(|v| v.round_ties_even() as i64)
}

fn piles(s: &Session, handles: &[Handle]) -> Result<Vec<Pile>> {
    let d = s.doc()?;
    let mut out = Vec::new();
    for &h in handles {
        let Some(e) = d.entity(h) else { continue };
        let EntityKind::Insert(ins) = &e.kind else { continue };
        if !crate::cmd::qselect::wildcard(PILE_LAYERS, &e.common.layer) {
            continue;
        }
        let (mut stt, mut shc) = (0, String::new());
        for a in &ins.attribs {
            if a.tag == "STT" {
                let value = &a.text.value;
                stt = vb_int(value).ok_or_else(|| EngineError::Other(format!("TDT: STT \"{value}\" is not a number")))?;
            }
            if a.tag == "SHC" {
                shc = a.text.value.to_uppercase();
            }
        }
        out.push(Pile { stt, shc, at: Vec2::new(ins.insert.x, ins.insert.y) });
    }
    // CaseInsensitiveComparer on SHC & STT as one text.
    out.sort_by_cached_key(|p| format!("{}{}", p.shc, p.stt).to_lowercase());
    Ok(out)
}

fn tdt(s: &mut Session, handles: &[Handle], at: Vec2) -> Result<Value> {
    let rows = piles(s, handles)?;
    if rows.is_empty() {
        return Err(EngineError::Other(NO_PILES.into()));
    }
    need_block(s)?;
    for (i, p) in rows.iter().enumerate() {
        row(s, at, i + 1, &format!("{}-C{}", p.stt, p.shc), p.at)?;
    }
    Ok(json!({"rows": rows.len()}))
}

fn run_tdt(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("tdt", "`at` (the schedule's insertion point) is required"))?;
    let handles = targets(s, p)?;
    if handles.len() > MAX_ROWS {
        return Err(bad("tdt", "too many objects selected"));
    }
    tdt(s, &handles, at)
}

// ---------------- the command line ----------------

#[derive(Default)]
struct TdM {
    at: Option<Vec2>,
    rows: usize,
}

impl Interactive for TdM {
    fn name(&self) -> &'static str {
        "TD"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.at {
            None => Prompt::new("Chọn điểm chèn thống kê", Accept::POINT),
            Some(_) => {
                let n = self.rows + 1;
                Prompt::tf("Chọn tọa độ thứ {n}", vec![("n", crate::prompt::PromptArg::Text(n.to_string()))], Accept::POINT)
            },
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        let Input::Point(p) = input else {
            return Ok(if matches!(input, Input::Enter) { Step::Done } else { Step::Continue });
        };
        let Some(at) = self.at else {
            self.at = Some(p);
            return Ok(Step::Continue);
        };
        // TD.dll took GetPoint's point, in the current UCS (and stopped at its origin); the
        // schedule still goes where it was picked.
        let p = s.ucs().to_local(p);
        if p == Vec2::ZERO {
            return Ok(Step::Done);
        }
        if self.rows >= MAX_ROWS {
            return Err(bad("td", "too many rows"));
        }
        need_block(s)?;
        self.rows += 1;
        row(s, at, self.rows, &self.rows.to_string(), p)?;
        Ok(Step::Continue)
    }
}

#[derive(Default)]
struct TdtM {
    selection: SelectPhase,
}

impl Interactive for TdtM {
    fn name(&self) -> &'static str {
        "TDT"
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        // GetSelection with a filter: a pickfirst selection is not used.
        self.selection = SelectPhase::default();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.selection.removing {
            self.selection.prompt()
        } else if !self.selection.done {
            Prompt::new("Select objects", Accept::SELECT)
        } else {
            Prompt::new("Chon vi tri chen thong ke", Accept::POINT)
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            if let Input::Pick(hs) = &input
                && self.selection.picked.len().saturating_add(hs.len()) > MAX_ROWS
            {
                return Err(bad("tdt", "too many objects selected"));
            }
            return match self.selection.feed(s, &input)? {
                SelOutcome::Empty => {
                    s.echo(NO_PILES);
                    Ok(Step::Done)
                }
                SelOutcome::More | SelOutcome::Done(_) => Ok(Step::Continue),
            };
        }
        match input {
            Input::Point(at) => {
                let handles = self.selection.picked.clone();
                match tdt(s, &handles, at) {
                    Ok(_) => {}
                    Err(e) => s.echo(e.to_string()),
                }
                Ok(Step::Done)
            }
            Input::Enter => {
                s.echo(NO_PILES);
                Ok(Step::Done)
            }
            _ => Ok(Step::Continue),
        }
    }
}
