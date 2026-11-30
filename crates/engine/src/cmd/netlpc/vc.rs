//! VC.dll (vẽ cột): a column or wall elevation, story by story, from a table of stories.
//!
//! The form (Form1 in VC.dll, a dialog in the interface) keeps the element type (Cột / Vách),
//! the splice (every story or every 2 stories), seismic or not, the column's name and quantity,
//! and the stories: name, height in mm, "rebar changes here"; the base elevation in m, each
//! level above it adding the story's height.
//!
//! - "Quét đường" fills the stories from LINEs on layer STORY (their start points' Y, bottom to
//!   top; the base elevation is 0).
//! - "Vẽ" asks for the point and inserts the blocks: `Mong` (foundation) at it, a `Tang` per
//!   story row going up 3300 a row (three or more like stories in a row are one row, "X n"),
//!   and the vertical bars `ThepDoc` on layer REBAR, numbered as VC.dll numbers them.
//!
//! Fixed from VC.dll: Quét đường always brings the form back; a missing block is one message,
//! not one per row; a missing layer STORY or REBAR stops before anything is drawn, and a failure
//! midway takes back what was drawn (VC.dll left the blocks drawn so far); a first bar whose
//! type is not known yet (a story without height above it) keeps the block's type instead of
//! stopping. Numbers are read with a point whatever the Windows locale.

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::insert_dyn;
use super::sht::vb_val;
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::vbarun::vb_str;
use crate::cmd::{CommandSpec, bad, point_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const STORY: &str = "STORY";
const REBAR: &str = "REBAR";
const ROW_STEP: f64 = 3300.0;
const MAX_STORIES: usize = 10_000;
pub const NOT_NUMBER: &str = "Phải là dữ liệu dạng số!";

/// One story row of the form.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Story {
    pub name: String,
    /// Height in mm, as typed (empty: not a story; between stories, a gap VC.dll draws as zeros).
    pub height: String,
    /// "Thay đổi thép".
    pub change: bool,
}

/// Form1's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    /// "Cột", else "Vách".
    pub column: bool,
    /// "Nối thép mỗi 1 tầng", else 2.
    pub splice_one: bool,
    /// "Xét động đất: Có".
    pub seismic: bool,
    pub name: String,
    pub qty: String,
    /// The base elevation in m (the first story's bottom).
    pub base: String,
    pub stories: Vec<Story>,
}

impl Default for Form {
    fn default() -> Self {
        Form { column: true, splice_one: true, seismic: true, name: String::new(), qty: String::new(), base: String::new(), stories: Vec::new() }
    }
}

impl Form {
    /// Each level's elevation in m: the base, then each story's top (a height that is not a
    /// number adds nothing). `None` when the base is not a number.
    pub fn elevations(&self) -> Option<Vec<f64>> {
        let mut e = if self.base.trim().is_empty() { 0.0 } else { number(&self.base)? };
        let mut out = vec![e];
        for st in &self.stories {
            e += number(&st.height).unwrap_or(0.0) / 1000.0;
            out.push(e);
        }
        Some(out)
    }

    /// A name typed in row `i`: when it is a number, the stories below it are numbered on from it
    /// (Form1's edit of "Tên tầng").
    pub fn renamed(&mut self, i: usize) {
        let Some(mut n) = self.stories.get(i).and_then(|s| number(&s.name)) else { return };
        for st in self.stories.iter_mut().skip(i + 1) {
            if !st.height.trim().is_empty() {
                n += 1.0;
                st.name = vb_str(n);
            }
        }
    }

    /// A height typed in row `i`: a story without a name takes the next number (Form1's edit of
    /// "Chiều cao"). Whether the height is a number.
    pub fn height_changed(&mut self, i: usize) -> bool {
        let ok = self.stories.get(i).is_some_and(|s| number(&s.height).is_some());
        if self.stories.get(i).is_some_and(|s| s.name.trim().is_empty() || number(&s.name) == Some(0.0)) {
            let name = if i == 0 { Some(1.0) } else { number(&self.stories[i - 1].name).map(|n| n + 1.0) };
            if let Some(n) = name {
                self.stories[i].name = vb_str(n);
            }
        }
        ok
    }
}

/// A number as VB's IsNumeric/conversion reads it (a point for decimals).
fn number(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// VC.dll's elevation text: `+3.300`, `-1.500`, `%%p0.000` at 0.
pub fn elevation_text(v: f64) -> String {
    let r = (v * 1000.0).round_ties_even();
    if r == 0.0 {
        return "%%p0.000".into();
    }
    let t = format!("{v:.3}");
    if r > 0.0 { format!("+{t}") } else { t }
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("vc", "VC: column elevation by story", run)
            .params(
                "{at: [x,y] → draw, or scan: [handle, ...] (STORY lines) → fill the stories; column?, splice_one?, seismic?, name?, qty?, base?, stories?: [{name, height, change?}] (default: the form's)} → {rows, bars} or {stories}",
            )
            .interactive(|_| Ok(Box::new(VcM::default()))),
    ]
}

// ---------------- Quét đường ----------------

/// The stories from LINEs on layer STORY: their start points' Y, bottom to top.
fn scan(s: &mut Session, handles: &[Handle]) -> Result<usize> {
    let d = s.doc()?;
    let mut ys: Vec<f64> = handles
        .iter()
        .filter_map(|&h| d.entity(h))
        .filter(|e| e.common.layer.eq_ignore_ascii_case(STORY))
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some(l.a.y),
            _ => None,
        })
        .collect();
    if ys.is_empty() {
        return Ok(0);
    }
    if ys.len() < 2 {
        return Err(EngineError::Other("VC: select the STORY lines of two levels or more".into()));
    }
    if ys.len() > MAX_STORIES {
        return Err(bad("vc", "too many STORY lines"));
    }
    ys.sort_by(f64::total_cmp);
    let f = &mut s.netlpc.vc;
    f.base = "0".into();
    f.stories = ys
        .windows(2)
        .enumerate()
        .map(|(k, w)| Story { name: (k + 1).to_string(), height: vb_str((w[1] - w[0]).round_ties_even()), change: false })
        .collect();
    Ok(f.stories.len())
}

// ---------------- Vẽ ----------------

/// A story as VC.dll's ReadStories records it; a row without height between stories is a gap
/// (all zeros and empty).
#[derive(Clone, Debug, Default)]
struct Rec {
    name: String,
    height: i64,
    /// The story's top elevation, in m.
    top: f64,
    change: bool,
    bar1: String,
    bar2: String,
    /// `bar2 & bar1 & "-" & height`: like stories in a row are merged.
    sig: String,
    gap: bool,
}

fn int_height(st: &Story) -> Result<i64> {
    let v = number(&st.height)
        .filter(|v| v.abs() < 2_147_483_648.0)
        .ok_or_else(|| {
            let (height, name) = (&st.height, &st.name);
            EngineError::Other(format!("VC: the height \"{height}\" of story {name} is not a number"))
        })?;
    Ok(v.round_ties_even() as i64)
}

fn read_stories(f: &Form) -> Result<Vec<Rec>> {
    let elev = f.elevations().ok_or_else(|| EngineError::Other(NOT_NUMBER.into()))?;
    let mut out: Vec<Rec> = Vec::new();
    let (mut n1, mut n2) = (1i64, 1i64);
    for (i, st) in f.stories.iter().enumerate() {
        if st.height.trim().is_empty() {
            continue;
        }
        while out.len() < i {
            out.push(Rec { gap: true, ..Default::default() });
        }
        let a = int_height(st)?;
        let next = f.stories.get(i + 1).map(|n| n.height.as_str());
        let e = st.change;
        let (bar1, bar2) = if f.splice_one {
            let above = next.is_some_and(|h| !h.trim().is_empty());
            if above && !e && i >= 1 && a == out[i - 1].height {
                ((n1 - 1).to_string(), format!("{}a", n1 - 1))
            } else {
                n1 += 1;
                ((n1 - 1).to_string(), format!("{}a", n1 - 1))
            }
        } else if i == 0 {
            n1 += 1;
            ((n1 - 1).to_string(), "tc".to_string())
        } else if i == 1 {
            n2 += 1;
            (out[0].bar1.clone(), format!("{}a", n2 - 1))
        } else {
            // The next row's height: none above counts as 0, text that is not a number never matches.
            let h = match next {
                None => Some(0.0),
                Some(t) => number(t),
            };
            let same = !(e || out[i - 1].change) && h.is_some_and(|h| a as f64 + h == (out[i - 1].height + out[i - 2].height) as f64);
            if i % 2 == 0 {
                let b2 = out[i - 1].bar2.clone();
                if same {
                    ((n1 - 1).to_string(), b2)
                } else {
                    n1 += 1;
                    ((n1 - 1).to_string(), b2)
                }
            } else {
                let b1 = out[i - 1].bar1.clone();
                if same {
                    (b1, format!("{}a", n2 - 1))
                } else {
                    n2 += 1;
                    (b1, format!("{}a", n2 - 1))
                }
            }
        };
        let sig = format!("{bar2}{bar1}-{a}");
        out.push(Rec { name: st.name.clone(), height: a, top: elev[i + 1], change: e, bar1, bar2, sig, gap: false });
    }
    Ok(out)
}

fn attribs(pairs: &[(&str, String)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| (k.to_string(), Value::String(v.clone()))).collect()
}

/// What "Vẽ" draws, block by block: (block, where, layer, numbers, texts, attributes).
type Insert = (&'static str, Vec2, &'static str, Vec<(&'static str, f64)>, Vec<(&'static str, String)>, Map<String, Value>);

fn plan(f: &Form, at: Vec2) -> Result<Vec<Insert>> {
    let recs = read_stories(f)?;
    let elev = f.elevations().ok_or_else(|| EngineError::Other(NOT_NUMBER.into()))?;
    let qty = vb_val(&f.qty).round_ties_even() as i64;
    let splice = if f.splice_one { "1Tang" } else { "2Tang" };
    let mut out: Vec<Insert> = Vec::new();
    let qty_text = if qty < 10 { format!("0{qty}") } else { qty.to_string() };
    out.push((
        "Mong",
        at,
        STORY,
        vec![("TrinhBay", 5500.0), ("TrinhBay1", 5500.0)],
        vec![("NoiThep", splice.to_string())],
        attribs(&[("CAODO", elevation_text(elev[0])), ("TENCOT", f.name.clone()), ("SOLUONG", qty_text)]),
    ));
    let noi = if f.seismic { format!("{splice}-{}-DD", if f.column { "Cot" } else { "Vach" }) } else { format!("{splice}-Cot/Vach") };
    let n = recs.len();
    let (mut k, mut run, mut first) = (0usize, 1usize, String::new());
    let mut base = at;
    let (mut sx1, mut sx2) = (-25.0f64, -25.0f64);
    let mut alt = 1usize;
    let mut kieu: Option<&'static str> = None;
    let (mut l1, mut l2) = (0.0f64, 0.0f64);
    while k < n {
        if run == 1 {
            first = recs[k].name.clone();
        }
        if k + 2 < n && recs[k].sig == recs[k + 1].sig && recs[k + 2].sig == recs[k + 1].sig {
            run += 2;
            k += 2;
            continue;
        }
        let r = &recs[k];
        let tang = if run == 1 { r.name.clone() } else { format!("{first}-{}", r.name) };
        let sotang = if run == 1 { String::new() } else { format!("X {run}") };
        let top = if r.gap { 0.0 } else { r.top };
        out.push((
            "Tang",
            base,
            STORY,
            vec![("TrinhBay", 5500.0), ("TrinhBay1", 5500.0)],
            vec![("NoiThep", noi.clone())],
            attribs(&[
                ("TANG", tang),
                ("CAODO", elevation_text(top)),
                ("SOTANG", sotang),
                ("TANGCAO", r.height.to_string()),
                ("LCRT", "####".into()),
                ("LCRB", "####".into()),
            ]),
        ));
        let bar = |at: Vec2, l: f64, kieu: Option<&'static str>, sh: &str| -> Insert {
            ("ThepDoc", at, REBAR, vec![("TrinhBay", 1650.0), ("L", l), ("An", 0.0)], kieu.map(|k| vec![("KieuThep", k.to_string())]).unwrap_or_default(), attribs(&[("SH", sh.to_string())]))
        };
        if f.splice_one {
            if k + 1 >= n {
                kieu = Some("NeoTren");
                (l1, l2) = (3300.0, 2750.0);
            } else if recs[k + 1].height != 0 {
                kieu = Some("Thang");
                (l1, l2) = (3650.0, 3650.0);
            }
            out.push(bar(Vec2::new(base.x + 4425.0 + sx1, base.y), l1, kieu, &r.bar1));
            sx1 = -sx1;
            out.push(bar(Vec2::new(base.x + 4875.0 + sx2, base.y + 550.0), l2, kieu, &r.bar2));
            sx2 = -sx2;
        } else {
            let slot = if alt % 2 == 1 { &mut l1 } else { &mut l2 };
            if k + 2 >= n {
                kieu = Some("NeoTren");
                if k + 1 >= n {
                    *slot = 3300.0;
                } else if recs[k + 1].height != 0 {
                    *slot = 6600.0;
                }
            } else if recs[k + 2].height != 0 {
                kieu = Some("Thang");
                *slot = 7500.0;
            }
            if alt % 2 == 1 {
                out.push(bar(Vec2::new(base.x + 4425.0 + sx1, base.y), l1, kieu, &r.bar1));
                sx1 = -sx1;
            } else {
                out.push(bar(Vec2::new(base.x + 4875.0 + sx2, base.y), l2, kieu, &r.bar2));
                sx2 = -sx2;
            }
        }
        base.y += ROW_STEP;
        run = 1;
        alt += 1;
        k += 1;
    }
    Ok(out)
}

fn draw(s: &mut Session, f: &Form, at: Vec2) -> Result<Value> {
    let plan = plan(f, at)?;
    for layer in [STORY, REBAR] {
        if plan.iter().any(|p| p.2 == layer) && s.doc()?.layer(layer).is_none() {
            return Err(EngineError::Other(format!("VC: the drawing has no layer {layer}")));
        }
    }
    let mut missing: Vec<&str> = Vec::new();
    for p in &plan {
        if s.doc()?.block(p.0).is_none() && !missing.contains(&p.0) {
            missing.push(p.0);
        }
    }
    for name in &missing {
        s.echo(format!("Block {name} does not exist."));
    }
    let before = s.doc()?.clone();
    let (mut rows, mut bars) = (0, 0);
    for (name, at, layer, props, texts, attrs) in &plan {
        if missing.contains(name) {
            continue;
        }
        let texts: Vec<(&str, &str)> = texts.iter().map(|(k, v)| (*k, v.as_str())).collect();
        if let Err(e) = insert_dyn(s, "VC", name, *at, 0.0, layer, props, &texts, attrs) {
            *s.doc_mut()? = before;
            return Err(e);
        }
        match *name {
            "Tang" => rows += 1,
            "ThepDoc" => bars += 1,
            _ => {}
        }
    }
    Ok(json!({"rows": rows, "bars": bars}))
}

fn form_param(s: &Session, p: &Value) -> Result<Form> {
    let mut f = s.netlpc.vc.clone();
    let flag = |k: &str, v: &mut bool| {
        if let Some(b) = p.get(k).and_then(Value::as_bool) {
            *v = b;
        }
    };
    flag("column", &mut f.column);
    flag("splice_one", &mut f.splice_one);
    flag("seismic", &mut f.seismic);
    let text = |v: &Value| match v {
        Value::String(t) => t.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    for (k, v) in [("name", &mut f.name), ("qty", &mut f.qty), ("base", &mut f.base)] {
        if let Some(x) = p.get(k) {
            *v = text(x);
        }
    }
    if let Some(a) = p.get("stories") {
        let a = a.as_array().ok_or_else(|| bad("vc", "`stories` is [{name, height, change?}, ...]"))?;
        if a.len() > MAX_STORIES {
            return Err(bad("vc", "too many stories"));
        }
        f.stories = a
            .iter()
            .map(|r| Story {
                name: r.get("name").map(text).unwrap_or_default(),
                height: r.get("height").map(text).unwrap_or_default(),
                change: r.get("change").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect();
    }
    Ok(f)
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    if p.get("scan").is_some() {
        let handles = targets(s, &json!({"handles": p["scan"]}))?;
        let n = scan(s, &handles)?;
        return Ok(json!({"stories": n}));
    }
    let at = point_param(p, "at").ok_or_else(|| bad("vc", "`at` (the point to draw at) or `scan` (the STORY lines) is required"))?;
    let f = form_param(s, p)?;
    draw(s, &f, at)
}

// ---------------- the command line ----------------

#[derive(Default)]
struct VcM {
    scan: Option<SelectPhase>,
}

impl Interactive for VcM {
    fn name(&self) -> &'static str {
        "VC"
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
            if let Input::Pick(hs) = &input
                && sel.picked.len().saturating_add(hs.len()) > MAX_STORIES * 10
            {
                return Err(bad("vc", "too many objects selected"));
            }
            return match sel.feed(s, &input)? {
                SelOutcome::Empty => Ok(Step::Done),
                SelOutcome::More => Ok(Step::Continue),
                SelOutcome::Done(hs) => {
                    if let Err(e) = scan(s, &hs) {
                        s.echo(e.to_string());
                    }
                    Ok(Step::Done)
                }
            };
        }
        match input {
            Input::Point(at) => {
                let f = s.netlpc.vc.clone();
                if let Err(e) = draw(s, &f, at) {
                    s.echo(e.to_string());
                }
                Ok(Step::Done)
            }
            Input::Text(t) | Input::Keyword(t) if { let t = t.trim().to_ascii_lowercase(); !t.is_empty() && "scan".starts_with(&t) } => {
                self.scan = Some(SelectPhase::default());
                Ok(Step::Continue)
            }
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

#[cfg(test)]
pub(super) mod for_tests {
    /// The stories' bar marks (bar 1, bar 2) as VC.dll numbers them.
    pub fn marks(f: &super::Form) -> Vec<(String, String)> {
        super::read_stories(f).unwrap().into_iter().map(|r| (r.bar1, r.bar2)).collect()
    }
}
