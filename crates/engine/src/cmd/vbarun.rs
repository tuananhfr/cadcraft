//! VBARUN / -VBARUN. UbotCAD does not run VBA: the LPC macros that LISP wrappers start with
//! `(command "_-vbarun" "tub12")` (TUB.dvb, TKTHEP.dvb) are rewritten here from what they do,
//! and any other macro name is refused with a clear message. See docs/lpc-tools.md.

use cadcraft_doc::{EntityKind, Handle, dynblock};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, point_param, str_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const MAX_OBJECTS: usize = 100_000;
const MAX_ROWS: usize = 10_000;
/// Row pitch of the schedules the VBA macros insert (`PNT(1) = PNT(1) - 1000`).
const ROW_STEP: f64 = 1000.0;
/// Diameters closer than this are one row (`Abs(dia(i) - dk(j)) < 0.01`).
const SAME_DIAMETER: f64 = 0.01;

/// TUBxy: the UBOT void-former box UB-x becomes UB-y. TUB34 has no VBA macro although TUB.lsp
/// defines `c:tub34`; it is the missing UB-3 → UB-4 swap.
const SWAPS: &[(&str, u8, u8)] = &[
    ("TUB12", 1, 2),
    ("TUB21", 2, 1),
    ("TUB13", 1, 3),
    ("TUB31", 3, 1),
    ("TUB23", 2, 3),
    ("TUB32", 3, 2),
    ("TUB14", 1, 4),
    ("TUB41", 4, 1),
    ("TUB24", 2, 4),
    ("TUB42", 4, 2),
    ("TUB34", 3, 4),
    ("TUB43", 4, 3),
];

/// The rebar blocks TKTHEP's selection filter accepts.
const TKTHEP_BLOCKS: &[&str] = &[
    "tkt1",
    "tkt2",
    "tkt3",
    "tkt4",
    "tkt5",
    "tkt6",
    "tkt7",
    "tkt8",
    "tkt9",
    "tkt10",
    "tkt11",
    "tkt12",
    "luoi-ntluyen",
    "thang-ntluyen",
    "am-ntluyen",
    "moctrai-ntluyen",
    "tron-ntluyen",
    "dai-ntluyen",
];
const TKTHEP_TABLE: [&str; 3] = ["tkkhoiluong", "tkkhoiluong1", "txh_bangtonghopkl"];
const SLD_BLOCK: &str = "11B";
const SLD_TABLE: [&str; 2] = ["tkt_title_dam", "tkdam"];

/// NETLOAD, VBALOAD and ARX load AutoCAD plug-ins UbotCAD cannot run: each says so, and what to
/// use instead, rather than being an unknown command.
pub(super) fn plugin_specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("netload", "Load .NET Application", |_, _| {
            refuse("UbotCAD does not run .NET plug-ins for AutoCAD (DLL). Tell the UbotCAD team which of their commands you use.")
        }),
        CommandSpec::new("vbaload", "Load VBA Project", |_, _| {
            refuse(
                "UbotCAD does not run VBA projects (DVB). The LPC macros TUB and TKTHEP are built in: load TUB.lsp or TKTHEP.lsp with APPLOAD, or use VBARUN.",
            )
        }),
        CommandSpec::new("arx", "ObjectARX Applications", |_, _| refuse("UbotCAD does not run ObjectARX applications for AutoCAD (ARX, CRX, DBX).")),
    ]
}

fn refuse(msg: &str) -> Result<Value> {
    Err(EngineError::Other(msg.into()))
}

pub(super) fn spec() -> CommandSpec {
    CommandSpec::new("vbarun", "Macros...", run)
        .menu(&["Tools", "Macro", "Macros..."])
        .params(
            "{macro: TUB12|TUB21|TUB13|TUB31|TUB23|TUB32|TUB14|TUB41|TUB24|TUB42|TUB34|TUB43|TKTHEP|SLD (a `file.dvb!Module.` prefix is ignored), handles?: [handle, ...] (default: the selection), at?: [x,y] (TKTHEP/SLD: where the schedule goes)} → {macro, replaced?, rows?, total?}",
        )
        .interactive(|_| Ok(Box::new(VbaRunM::default())))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Macro {
    Swap { name: &'static str, from: u8, to: u8 },
    Tkthep,
    Sld,
}

impl Macro {
    fn name(self) -> &'static str {
        match self {
            Macro::Swap { name, .. } => name,
            Macro::Tkthep => "TKTHEP",
            Macro::Sld => "SLD",
        }
    }
}

/// The macro a -VBARUN name means: `TUB.dvb!ThisDrawing.TUB12`, `ThisDrawing.TUB12` and `tub12`
/// are all TUB12.
fn lookup(typed: &str) -> Result<Macro> {
    let typed = typed.trim().trim_matches('"');
    let bare = typed.rsplit('!').next().unwrap_or(typed);
    let bare = bare.rsplit('.').next().unwrap_or(bare).trim();
    if let Some(&(name, from, to)) = SWAPS.iter().find(|(name, ..)| name.eq_ignore_ascii_case(bare)) {
        return Ok(Macro::Swap { name, from, to });
    }
    if bare.eq_ignore_ascii_case("TKTHEP") {
        return Ok(Macro::Tkthep);
    }
    if bare.eq_ignore_ascii_case("SLD") {
        return Ok(Macro::Sld);
    }
    let shown: String = typed.chars().take(80).collect();
    Err(EngineError::Other(format!(
        "VBA_UNSUPPORTED: UbotCAD does not run VBA; macro {shown} is not supported (rewritten: TUB12…TUB43, TKTHEP, SLD)"
    )))
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let typed = str_param(p, "macro").ok_or_else(|| bad("vbarun", "`macro` is required"))?;
    let m = lookup(typed)?;
    if p.get("handles").and_then(Value::as_array).is_some_and(|h| h.len() > MAX_OBJECTS) || s.state()?.selection.len() > MAX_OBJECTS {
        return Err(bad("vbarun", "too many objects selected"));
    }
    let mut handles = targets(s, p)?;
    // Selection order decides which diameter a row keeps, so duplicates go but order stays.
    let mut seen = std::collections::HashSet::new();
    handles.retain(|h| seen.insert(*h));
    match m {
        Macro::Swap { name, from, to } => swap(s, name, from, to, &handles),
        Macro::Tkthep => {
            let at = point_param(p, "at").ok_or_else(|| bad("vbarun", "`at` (the schedule's insertion point) is required"))?;
            tkthep(s, &handles, at)
        }
        Macro::Sld => {
            let at = point_param(p, "at").ok_or_else(|| bad("vbarun", "`at` (the schedule's insertion point) is required"))?;
            sld(s, &handles, at)
        }
    }
}

/// The block a reference stands for: its own name, or a dynamic block's definition.
fn block_of(d: &cadcraft_doc::Drawing, h: Handle) -> Option<String> {
    match &d.entity(h)?.kind {
        EntityKind::Insert(_) => dynblock::effective_name(d, h),
        _ => None,
    }
}

// ---------------- TUBxy ----------------

/// Every selected reference of UB-`from` becomes UB-`to` at the same insertion point, scale 1 and
/// rotation 0, as the VBA re-insert does. It stays on its own layer and space (the VBA put it on
/// the current layer in model space), and nothing changes when UB-`to` is missing (the VBA had
/// already deleted the box by then).
fn swap(s: &mut Session, name: &str, from: u8, to: u8, handles: &[Handle]) -> Result<Value> {
    let (from, to) = (format!("UB-{from}"), format!("UB-{to}"));
    let drawing = s.doc()?;
    let target = drawing
        .block(&to)
        .cloned()
        .ok_or_else(|| EngineError::Other(format!("{name}: the drawing has no block {to}; insert it from TEMPLATE THAY UBOT.dwg and run again")))?;
    if target.xref_path.is_some() {
        return Err(EngineError::Other(format!("{name}: {to} is an external reference and cannot be swapped")));
    }
    let mut picked = Vec::new();
    let (mut other, mut locked) = (0usize, 0usize);
    for &h in handles {
        if block_of(drawing, h).is_some_and(|b| b.eq_ignore_ascii_case(&from)) {
            if crate::cmd::curves::is_locked(s, h) {
                locked += 1;
            } else {
                picked.push(h);
            }
        } else {
            other += 1;
        }
    }
    let mut replaced = drawing.clone();
    for &h in &picked {
        replaced.modify_entity(h, |e| {
            if let EntityKind::Insert(ins) = &mut e.kind {
                ins.block = target.name.clone();
                ins.scale = cadcraft_geom::Vec3::new(1.0, 1.0, 1.0);
                ins.rotation = 0.0;
                ins.attribs = crate::cmd::blocks::default_attribs(&target, ins);
            }
        })?;
    }
    if !picked.is_empty() {
        *s.doc_mut()? = replaced;
    }
    Ok(json!({"macro": name, "from": from, "to": target.name, "replaced": picked.len(), "skipped": other, "locked": locked}))
}

// ---------------- TKTHEP ----------------

/// A number as the VBA reads an attribute: `CDbl` of its text. Text that is not a number is 0
/// there (On Error Resume Next skips the assignment); here it is `None` so the caller can say so.
/// A diameter may carry its symbol (`%%c16`, `Ø16`), which CDbl would have refused.
fn vb_num(text: &str) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_prefix("%%c").or_else(|| t.strip_prefix("%%C")).unwrap_or(t);
    let t = t.trim_start_matches(['Ø', 'ø', 'Φ', 'φ', 'D', 'd']).trim();
    if t.is_empty() {
        return None;
    }
    let t = if !t.contains('.') && t.matches(',').count() == 1 { t.replace(',', ".") } else { t.to_string() };
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `CStr` of a Double: at most 15 significant digits, no trailing zeros.
fn vb_str(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let rounded: f64 = format!("{v:.14e}").parse().unwrap_or(v);
    rounded.to_string()
}

/// VB's `Round(v, 2)`: half to even.
fn vb_round2(v: f64) -> f64 {
    (v * 100.0).round_ties_even() / 100.0
}

/// The value of the last attribute tagged one of `tags` (the VBA loop lets the last one win).
fn attr<'a>(ins: &'a cadcraft_doc::Insert, tags: &[&str]) -> Option<&'a str> {
    ins.attribs.iter().rev().find(|a| tags.iter().any(|t| a.tag.eq_ignore_ascii_case(t))).map(|a| a.text.value.as_str())
}

#[derive(Debug, PartialEq)]
struct SteelRow {
    diameter: f64,
    length: f64,
    mass: f64,
}

/// TKTHEP's totals: lengths (TONGCD/TCD) and masses (KL/TKL) summed per diameter (DK), sorted by
/// diameter. Also how many attribute values were not numbers and counted as 0.
fn steel_rows(d: &cadcraft_doc::Drawing, handles: &[Handle]) -> Result<(Vec<SteelRow>, usize, usize)> {
    let mut rows: Vec<SteelRow> = Vec::new();
    let (mut used, mut not_numbers) = (0usize, 0usize);
    for &h in handles {
        let Some(name) = block_of(d, h) else { continue };
        if !TKTHEP_BLOCKS.iter().any(|b| b.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let Some(EntityKind::Insert(ins)) = d.entity(h).map(|e| &e.kind) else { continue };
        used += 1;
        let mut value = |tags: &[&str]| match attr(ins, tags) {
            Some(text) => vb_num(text).unwrap_or_else(|| {
                not_numbers += 1;
                0.0
            }),
            None => 0.0,
        };
        let (diameter, length, mass) = (value(&["DK"]), value(&["TONGCD", "TCD"]), value(&["KL", "TKL"]));
        if let Some(r) = rows.iter_mut().find(|r| (diameter - r.diameter).abs() < SAME_DIAMETER) {
            r.length += length;
            r.mass += mass;
        } else if rows.len() >= MAX_ROWS {
            return Err(bad("vbarun", "too many diameters"));
        } else {
            rows.push(SteelRow { diameter, length, mass });
        }
    }
    rows.sort_by(|a, b| a.diameter.total_cmp(&b.diameter));
    Ok((rows, used, not_numbers))
}

fn missing_blocks(s: &Session, names: &[&str]) -> Result<Vec<String>> {
    let d = s.doc()?;
    Ok(names.iter().filter(|n| d.block(n).is_none()).map(|n| n.to_string()).collect())
}

fn values(pairs: &[(&str, String)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| (k.to_string(), Value::String(v.clone()))).collect()
}

/// The steel summary at `at`: the title block, one `tkkhoiluong1` row per diameter going down by
/// 1000, then `txh_bangtonghopkl` with the total mass in tonnes, as TKTHEP.dvb ends.
fn tkthep(s: &mut Session, handles: &[Handle], at: Vec2) -> Result<Value> {
    let missing = missing_blocks(s, &TKTHEP_TABLE)?;
    if !missing.is_empty() {
        let missing = missing.join(", ");
        return Err(EngineError::Other(format!(
            "TKTHEP: the drawing has no schedule block {missing}; insert it from TEMPLATE TKKL.dwg and run again"
        )));
    }
    let (rows, used, not_numbers) = steel_rows(s.doc()?, handles)?;
    if rows.is_empty() {
        return Err(EngineError::Other("TKTHEP: no rebar blocks (tkt1…tkt12, *-ntluyen) among the selected objects".into()));
    }
    crate::cmd::blocks::insert(s, TKTHEP_TABLE[0], at, 1.0, 0.0, &Map::new())?;
    let mut p = at;
    let mut total = 0.0;
    for (i, r) in rows.iter().enumerate() {
        let blank = r.diameter == 0.0;
        let shown = |v: f64| if blank { String::new() } else { vb_str(v) };
        let vals = values(&[("DK", shown(r.diameter)), ("STT", (i + 1).to_string()), ("TONGCD", shown(r.length)), ("KL", vb_str(r.mass))]);
        crate::cmd::blocks::insert(s, TKTHEP_TABLE[1], p, 1.0, 0.0, &vals)?;
        total += r.mass;
        p.y -= ROW_STEP;
    }
    let tonnes = vb_round2(total / 1000.0);
    crate::cmd::blocks::insert(s, TKTHEP_TABLE[2], p, 1.0, 0.0, &values(&[("KL", vb_str(tonnes))]))?;
    let rows_json: Vec<Value> = rows.iter().map(|r| json!({"dk": r.diameter, "tongcd": r.length, "kl": r.mass})).collect();
    Ok(json!({"macro": "TKTHEP", "blocks": used, "rows": rows_json, "total": tonnes, "notNumbers": not_numbers}))
}

// ---------------- SLD ----------------

#[derive(Debug, PartialEq)]
struct BeamRow {
    name: String,
    section: String,
    length: String,
    count: usize,
}

/// SLD's beam schedule: the `11B` references grouped by beam name and section (TENDAM,
/// TIETDIENDAM), each with the first segment length (CHIEUDAIDOAN) seen and how many there are.
fn beam_rows(d: &cadcraft_doc::Drawing, handles: &[Handle]) -> Result<Vec<BeamRow>> {
    let mut rows: Vec<BeamRow> = Vec::new();
    for &h in handles {
        if !block_of(d, h).is_some_and(|b| b.eq_ignore_ascii_case(SLD_BLOCK)) {
            continue;
        }
        let Some(EntityKind::Insert(ins)) = d.entity(h).map(|e| &e.kind) else { continue };
        let get = |tag: &str| attr(ins, &[tag]).unwrap_or("").to_string();
        let (name, section) = (get("TENDAM"), get("TIETDIENDAM"));
        if let Some(r) = rows.iter_mut().find(|r| r.name == name && r.section == section) {
            r.count += 1;
        } else if rows.len() >= MAX_ROWS {
            return Err(bad("vbarun", "too many beams"));
        } else {
            rows.push(BeamRow { name, section, length: get("CHIEUDAIDOAN"), count: 1 });
        }
    }
    Ok(rows)
}

/// The beam schedule at `at`: `tkt_title_dam`, then one `tkdam` row per beam going down by 1000.
fn sld(s: &mut Session, handles: &[Handle], at: Vec2) -> Result<Value> {
    let missing = missing_blocks(s, &SLD_TABLE)?;
    if !missing.is_empty() {
        let missing = missing.join(", ");
        return Err(EngineError::Other(format!("SLD: the drawing has no beam schedule block {missing}; insert it and run again")));
    }
    let rows = beam_rows(s.doc()?, handles)?;
    if rows.is_empty() {
        return Err(EngineError::Other(format!("SLD: no {SLD_BLOCK} blocks among the selected objects")));
    }
    crate::cmd::blocks::insert(s, SLD_TABLE[0], at, 1.0, 0.0, &Map::new())?;
    let mut p = at;
    for r in &rows {
        let name = if r.name.trim() == "0" { String::new() } else { r.name.clone() };
        let vals = values(&[("TEN", name), ("CHIEUDAI", r.length.clone()), ("SOLUONG", r.count.to_string()), ("KIEU", r.section.clone())]);
        crate::cmd::blocks::insert(s, SLD_TABLE[1], p, 1.0, 0.0, &vals)?;
        p.y -= ROW_STEP;
    }
    let rows_json: Vec<Value> =
        rows.iter().map(|r| json!({"ten": r.name, "tietdien": r.section, "chieudai": r.length, "soluong": r.count})).collect();
    Ok(json!({"macro": "SLD", "rows": rows_json}))
}

// ---------------- the command line ----------------

#[derive(Default)]
struct VbaRunM {
    macro_: Option<Macro>,
    selection: SelectPhase,
}

impl VbaRunM {
    /// Run with what was asked, report it and end: a failed macro has nothing to re-prompt for.
    fn finish(&mut self, s: &mut Session, m: Macro, at: Option<Vec2>) -> Result<Step> {
        let handles: Vec<String> = self.selection.picked.iter().map(|h| h.hex()).collect();
        let mut p = json!({"macro": m.name(), "handles": handles});
        if let Some(at) = at {
            p["at"] = json!([at.x, at.y]);
        }
        match run(s, &p) {
            Ok(r) => report(s, &r),
            Err(e) => s.echo(e.to_string()),
        }
        Ok(Step::Done)
    }
}

/// What a run did, one line each.
fn report(s: &mut Session, r: &Value) {
    let n = |k: &str| r.get(k).and_then(Value::as_u64).unwrap_or(0);
    let rows = r.get("rows").and_then(Value::as_array).map_or(0, Vec::len);
    match r.get("macro").and_then(Value::as_str) {
        Some("TKTHEP") => {
            let (blocks, count) = (n("blocks"), n("notNumbers"));
            let total = r.get("total").and_then(Value::as_f64).map_or_else(String::new, vb_str);
            s.echo(format!("TKTHEP: {blocks} rebar blocks, {rows} rows, total {total} t"));
            if count > 0 {
                s.echo(format!("Values that are not numbers, counted as 0: {count}"));
            }
        }
        Some("SLD") => s.echo(format!("SLD: {rows} beam rows")),
        Some(name) => {
            let (replaced, skipped, locked) = (n("replaced"), n("skipped"), n("locked"));
            let from = r.get("from").and_then(Value::as_str).unwrap_or("");
            let to = r.get("to").and_then(Value::as_str).unwrap_or("");
            s.echo(format!("{name}: {from} → {to}, replaced: {replaced}"));
            if skipped > 0 {
                s.echo(format!("Skipped, not {from} (explode box-layout blocks and arrays first): {skipped}"));
            }
            if locked > 0 {
                s.echo(format!("Skipped on locked layers: {locked}"));
            }
        }
        None => {}
    }
}

impl Interactive for VbaRunM {
    fn name(&self) -> &'static str {
        "VBARUN"
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.macro_ {
            None => Prompt::new("Macro name", Accept::TEXT),
            Some(_) if self.selection.removing => self.selection.prompt(),
            Some(_) if !self.selection.done => Prompt::new("Select objects", Accept::SELECT),
            Some(_) => Prompt::new("Specify insertion point of the table", Accept::POINT),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        let Some(m) = self.macro_ else {
            return match input {
                Input::Text(t) | Input::Keyword(t) => match lookup(&t) {
                    Ok(m) => {
                        self.macro_ = Some(m);
                        // The VBA asks with SelectOnScreen: a pickfirst selection is not used.
                        self.selection = SelectPhase::default();
                        Ok(Step::Continue)
                    }
                    Err(e) => {
                        s.echo(e.to_string());
                        Ok(Step::Done)
                    }
                },
                Input::Enter => Ok(Step::Done),
                _ => Ok(Step::Continue),
            };
        };
        if !self.selection.done {
            if let Input::Pick(hs) = &input
                && self.selection.picked.len().saturating_add(hs.len()) > MAX_OBJECTS
            {
                return Err(bad("vbarun", "too many objects selected"));
            }
            return match self.selection.feed(s, &input)? {
                SelOutcome::Empty => Ok(Step::Done),
                SelOutcome::More => Ok(Step::Continue),
                SelOutcome::Done(_) if matches!(m, Macro::Swap { .. }) => self.finish(s, m, None),
                SelOutcome::Done(_) => Ok(Step::Continue),
            };
        }
        match input {
            Input::Point(at) => self.finish(s, m, Some(at)),
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

#[cfg(test)]
#[path = "vbarun_tests.rs"]
mod tests;
