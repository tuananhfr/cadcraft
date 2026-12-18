//! Structural quick tools: everyday drafting helpers structural engineers asked for, written from
//! what each tool is for (no other program's code, data or artwork):
//!
//! - OFFSET2: both sides of a centre line at once (a beam or wall outline from its axis);
//! - TEXTALIGN: texts lined up in a column (same X) or a row (same Y);
//! - TEXTCOPY: one text's words written into other texts;
//! - TEXTCOUNT: how many times each text occurs (a list, or a table in the drawing);
//! - TEXTINC: the last number in each text raised by a step (C12 → C13);
//! - DIMRESET: dimensions show their measured value again (their typed text is removed);
//! - AXISGRID: an axis grid from its spacings, with numbered and lettered bubbles;
//! - PILENUM: piles (circles or block references) numbered row by row, top to bottom;
//! - PLANBEAM, PLANCOLUMN, PILECOORD: beams, columns and the pile table on plan ([`plan`]);
//! - OPENING, BOXCULVERT, CIRCLE2BLOCK, ELEVCOPY: openings, culvert sections, pile blocks and
//!   elevation marks ([`detail`]).

use std::cmp::Ordering;
use std::collections::BTreeMap;

use cadcraft_doc::{Common, Drawing, Entity, EntityKind, HAlign, Handle, Text, VAlign};
use cadcraft_geom::{Polyline, Vec2};
use serde_json::{Value, json};

use super::helpers::{circle, line, lwpoly};
use super::inquiry::readable::{readable, readable_mtext, writable};
use super::machines::{SelOutcome, SelectPhase, number};
use super::modify::{offset_kind, offset_polyline};
use super::{CommandSpec, bad, bool_or, point_param, str_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// Most objects one run takes.
const MAX_OBJECTS: usize = 100_000;
/// Most axes in one direction of a grid.
const MAX_AXES: usize = 500;
/// The layer an axis grid goes on when none is given.
const AXIS_LAYER: &str = "AXIS";
/// Axis lines are dash-dot.
const AXIS_LINETYPE: &str = "CENTER";

mod detail;
mod locate;
mod members;
mod plan;

pub(crate) fn specs() -> Vec<CommandSpec> {
    let mut v = vec![
        CommandSpec::new("offset2", "Offset Both Sides", run_offset2)
            .alias(&["vd2", "offset2ben", "offset2ben2"])
            .menu(&["Tools", "Structural Quick Tools", "Offset Both Sides"])
            .params("{handles?: [handle, ...] (default: the selection), distance: d (each side) | width: w (total), erase?: bool} → {handles, skipped}")
            .interactive(|_| Ok(Box::new(Offset2M::default()))),
        CommandSpec::new("textalign", "Line Up Texts", run_textalign)
            .menu(&["Tools", "Structural Quick Tools", "Line Up Texts"])
            .params("{handles?: [handle, ...], axis?: \"column\" (same X, default) | \"row\" (same Y), at?: [x,y] (default: the first text)} → {moved}")
            .interactive(|_| Ok(Box::new(TextAlignM::default()))),
        CommandSpec::new("textalign.column", "Line Up Texts in a Column", |s, p| run_textalign(s, &with_axis(p, "column")))
            .alias(&["ctx", "canhletextx"])
            .menu(&["Tools", "Structural Quick Tools", "Line Up Texts in a Column"])
            .params("{handles?: [handle, ...], at?: [x,y] (default: the first text)} → {moved}: TEXTALIGN with axis \"column\"")
            .interactive(|_| Ok(Box::new(TextAlignM { how: Lineup::Column, ..Default::default() }))),
        CommandSpec::new("textalign.row", "Line Up Texts in a Row", |s, p| run_textalign(s, &with_axis(p, "row")))
            .alias(&["cty", "canhletexty"])
            .menu(&["Tools", "Structural Quick Tools", "Line Up Texts in a Row"])
            .params("{handles?: [handle, ...], at?: [x,y] (default: the first text)} → {moved}: TEXTALIGN with axis \"row\"")
            .interactive(|_| Ok(Box::new(TextAlignM { how: Lineup::Row, ..Default::default() }))),
        CommandSpec::new("quickalign", "Line Up Objects", run_quickalign)
            .alias(&["qa", "quickalignx"])
            .menu(&["Tools", "Structural Quick Tools", "Line Up Objects"])
            .params("{handles?: [handle, ...], axis?: \"column\" (same centre X, default) | \"row\" (same centre Y), at?: [x,y] (default: the first object's centre)} → {moved}")
            .interactive(|_| Ok(Box::new(TextAlignM { objects: true, ..Default::default() }))),
        CommandSpec::new("textcopy", "Copy Text Contents", run_textcopy)
            .alias(&["mmt", "copytext"])
            .menu(&["Tools", "Structural Quick Tools", "Copy Text Contents"])
            .params("{from: handle (a text), handles?: [handle, ...] (the texts to change)} → {changed}")
            .interactive(|_| Ok(Box::new(TextCopyM::default()))),
        CommandSpec::new("textcount", "Count Texts", run_textcount)
            .alias(&["thongketext"])
            .menu(&["Tools", "Structural Quick Tools", "Count Texts"])
            .params("{handles?: [handle, ...], at?: [x,y] (insert the counts as a table there)} → {rows: [{text, count}], total}")
            .interactive(|_| Ok(Box::new(TextCountM::default()))),
        CommandSpec::new("textinc", "Increase Text Numbers", run_textinc)
            .alias(&["tt", "tangsohieu"])
            .menu(&["Tools", "Structural Quick Tools", "Increase Text Numbers"])
            .params("{handles?: [handle, ...], step?: n (default 1, may be negative)} → {changed, skipped}")
            .interactive(|_| Ok(Box::new(TextIncM::default()))),
        CommandSpec::new("dimreset", "Restore Dimension Values", run_dimreset)
            .alias(&["sd", "suadim"])
            .menu(&["Tools", "Structural Quick Tools", "Restore Dimension Values"])
            .params("{handles?: [handle, ...]} → {restored}")
            .interactive(|_| Ok(Box::new(DimResetM::default()))),
        CommandSpec::new("axisgrid", "Axis Grid", run_axisgrid)
            .alias(&["dg", "veluoicot"])
            .menu(&["Tools", "Structural Quick Tools", "Axis Grid"])
            .params(
                "{at: [x,y], x?: \"6000,2*4500\" | [spacing, ...], y?: (same), bubble?: diameter, extend?: d, xStart?: \"1\", yStart?: \"A\", layer?: \"AXIS\"} → {xAxes, yAxes}",
            )
            .interactive(|_| Ok(Box::new(AxisGridM::default()))),
        CommandSpec::new("pilenum", "Number Piles", run_pilenum)
            .menu(&["Tools", "Structural Quick Tools", "Number Piles"])
            .params("{handles?: [handle, ...] (circles or block references), start?: 1, prefix?: \"\", height?: h, tolerance?: d (rows)} → {numbered}")
            .interactive(|_| Ok(Box::new(PileNumM::default()))),
    ];
    v.extend(plan::specs());
    v.extend(detail::specs());
    v.extend(locate::specs());
    v.extend(members::specs());
    v
}

// ---------------------------------------------------------------------------------------------
// Shared

fn locked(d: &Drawing, e: &Entity) -> bool {
    d.layer(&e.common.layer).is_some_and(|l| l.locked)
}

fn sources(s: &Session, cmd: &str, handles: &[Handle]) -> Result<Vec<Entity>> {
    if handles.len() > MAX_OBJECTS {
        return Err(bad(cmd, "too many objects selected"));
    }
    let d = s.doc()?;
    Ok(handles.iter().filter_map(|h| d.entity(*h)).map(|e| (**e).clone()).collect())
}

/// Give `common` linetype `name` (copied from the library when the drawing lacks it), scaled so
/// one repeat of its pattern is about `period` drawing units at the drawing's LTSCALE: a plan in
/// millimetres shows its dashes without the user setting a linetype scale.
pub(super) fn patterned(d: &mut Drawing, common: &mut Common, name: &str, period: f64) {
    if d.linetype(name).is_none()
        && let Some(lt) = cadcraft_doc::library::standard_linetypes_for(d).into_iter().find(|l| l.name.eq_ignore_ascii_case(name))
    {
        d.linetypes.push(lt);
    }
    let Some(lt) = d.linetype(name) else { return };
    let len: f64 = lt.pattern.iter().map(|e| e.length.abs()).sum();
    let global = d.header.f64("LTSCALE", 1.0);
    let scale = period / len / global;
    if scale.is_finite() && scale > 0.0 {
        common.linetype = lt.name.clone();
        common.ltscale = scale;
    }
}

/// A layer axis grids are drawn on: AXIS…, GRID…, TRUC…, TRỤC…, LUOI…, LƯỚI….
pub(super) fn axis_layer(layer: &str) -> bool {
    let layer = layer.to_uppercase();
    ["AXIS", "GRID", "TRUC", "TRỤC", "LUOI", "LƯỚI"].iter().any(|k| layer.contains(k))
}

/// A table from TABLE's JSON form, scaled about `at` so its text is `text_height` tall (the table
/// style's text is sized for paper, not for a plan drawn in millimetres).
pub(super) fn sized_table(s: &mut Session, at: Vec2, params: &Value, text_height: f64) -> Result<()> {
    let spec = super::find_command("table").ok_or_else(|| EngineError::Other("the TABLE command is missing".into()))?;
    let made = (spec.run)(s, params)?;
    let Some(h) = made.get("handle").and_then(Value::as_str).and_then(Handle::parse_hex) else { return Ok(()) };
    let current = match s.doc()?.entity(h).map(|e| &e.kind) {
        Some(EntityKind::Table(t)) => t.text_height,
        _ => return Ok(()),
    };
    let f = text_height / current;
    if f.is_finite() && f > 0.0 && (f - 1.0).abs() > 1e-9 {
        super::modify::transform_entities(s, &[h], &cadcraft_geom::Mat3::scale_about(at, f), false)?;
    }
    // Each column as wide as its longest text (header included), with a margin each side.
    let mut chars: Vec<usize> = Vec::new();
    let rows = params.get("header").into_iter().chain(params.get("cells").and_then(Value::as_array).into_iter().flatten());
    for row in rows {
        for (i, cell) in row.as_array().into_iter().flatten().enumerate() {
            let n = cell.as_str().map_or(0, |t| t.chars().count());
            match chars.get_mut(i) {
                Some(c) => *c = (*c).max(n),
                None => chars.push(n),
            }
        }
    }
    s.doc_mut()?.modify_entity(h, |e| {
        if let EntityKind::Table(t) = &mut e.kind {
            let th = t.text_height;
            for (w, n) in t.col_widths.iter_mut().zip(&chars) {
                *w = (*w).max(*n as f64 * th * 0.9 + th * 1.5);
            }
        }
    })?;
    Ok(())
}

fn hex(hs: &[Handle]) -> Vec<String> {
    hs.iter().map(|h| h.hex()).collect()
}

/// A selection prompt, then the command's own prompts: the selection part of every tool here.
/// `begin` takes the pickfirst selection.
fn feed_selection(sel: &mut SelectPhase, s: &mut Session, input: &Input) -> Result<Option<Step>> {
    if let Input::Pick(hs) = input
        && sel.picked.len().saturating_add(hs.len()) > MAX_OBJECTS
    {
        return Err(EngineError::Other("too many objects selected".into()));
    }
    Ok(match sel.feed(s, input)? {
        SelOutcome::Empty => Some(Step::Done),
        SelOutcome::More => Some(Step::Continue),
        SelOutcome::Done(_) => None,
    })
}

fn positive(t: &str) -> Option<f64> {
    number(t).filter(|v| v.is_finite() && *v > 0.0)
}

// ---------------------------------------------------------------------------------------------
// OFFSET2

/// The copies of `k` `dist` away on each side. Lines, arcs, circles and polylines; an arc or
/// circle smaller than `dist` gets only its outer copy.
fn both_sides(k: &EntityKind, dist: f64) -> Vec<EntityKind> {
    match k {
        EntityKind::Line(l) => {
            let (a, b) = (l.a.xy(), l.b.xy());
            let len = a.dist(b);
            if len <= 1e-12 {
                return Vec::new();
            }
            let n = Vec2::new(-(b.y - a.y) / len, (b.x - a.x) / len);
            let mid = Vec2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            [Vec2::new(mid.x + n.x, mid.y + n.y), Vec2::new(mid.x - n.x, mid.y - n.y)].iter().filter_map(|side| offset_kind(k, dist, *side)).collect()
        }
        EntityKind::Circle(c) => round_sides(k, c.center.xy(), c.radius, dist),
        EntityKind::Arc(a) => round_sides(k, a.center.xy(), a.radius, dist),
        EntityKind::LwPolyline(p) => {
            let pl = Polyline { vertices: p.vertices.clone(), closed: p.closed };
            [dist, -dist]
                .iter()
                .filter_map(|o| offset_polyline(&pl, *o))
                .map(|vs| {
                    let mut k = lwpoly(vs, p.closed);
                    if let EntityKind::LwPolyline(n) = &mut k {
                        n.const_width = p.const_width;
                        n.elevation = p.elevation;
                    }
                    k
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

fn round_sides(k: &EntityKind, center: Vec2, radius: f64, dist: f64) -> Vec<EntityKind> {
    let outside = Vec2::new(center.x + 2.0 * radius + dist + 1.0, center.y);
    [center, outside].iter().filter_map(|side| offset_kind(k, dist, *side)).collect()
}

fn offset2(s: &mut Session, handles: &[Handle], dist: f64, erase: bool) -> Result<Value> {
    if !(dist.is_finite() && dist > 0.0) {
        return Err(bad("offset2", "the distance must be a positive number"));
    }
    let mut made = Vec::new();
    let mut skipped = 0usize;
    for e in sources(s, "offset2", handles)? {
        let copies = both_sides(&e.kind, dist);
        let d = s.doc_mut()?;
        let Some(space) = d.space_of(e.handle).filter(|_| !copies.is_empty()) else {
            skipped += 1;
            continue;
        };
        for k in copies {
            made.push(d.add(&space, e.common.clone(), k)?);
        }
        if erase && !locked(d, &e) {
            d.remove_entity(e.handle);
        }
    }
    Ok(json!({"handles": hex(&made), "skipped": skipped}))
}

fn run_offset2(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let dist = match (p.get("distance").and_then(Value::as_f64), p.get("width").and_then(Value::as_f64)) {
        (Some(d), None) => d,
        (None, Some(w)) => w / 2.0,
        _ => return Err(bad("offset2", "give `distance` (each side) or `width` (the total)")),
    };
    offset2(s, &handles, dist, bool_or(p, "erase", false))
}

fn report_offset2(s: &mut Session, r: &Value) {
    let made = r["handles"].as_array().map_or(0, Vec::len);
    s.echo(format!("Offset {made} objects to both sides"));
    let skipped = r["skipped"].as_u64().unwrap_or(0);
    if skipped > 0 {
        s.echo(format!("{skipped} objects were left: only lines, arcs, circles and polylines are offset"));
    }
}

#[derive(Default)]
struct Offset2M {
    width: bool,
    dist: Option<f64>,
    selection: SelectPhase,
}

impl Interactive for Offset2M {
    fn name(&self) -> &'static str {
        "OFFSET2"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.dist {
            None if self.width => Prompt::new("Specify total width", Accept::NUMBER),
            None => Prompt::new("Specify offset distance each side", Accept::NUMBER).kw(&["Width"]),
            Some(_) => self.selection.prompt(),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if self.dist.is_none() {
            return Ok(match input {
                Input::Keyword(k) if k.eq_ignore_ascii_case("width") => {
                    self.width = true;
                    Step::Continue
                }
                Input::Text(t) => {
                    match positive(&t) {
                        Some(v) => {
                            self.dist = Some(if self.width { v / 2.0 } else { v });
                            self.selection = SelectPhase::begin(s);
                            if self.selection.done {
                                return self.finish(s);
                            }
                        }
                        None => s.echo("Requires a positive number"),
                    }
                    Step::Continue
                }
                Input::Enter => Step::Cancel,
                _ => Step::Continue,
            });
        }
        if let Some(step) = feed_selection(&mut self.selection, s, &input)? {
            return Ok(step);
        }
        self.finish(s)
    }
}

impl Offset2M {
    fn finish(&mut self, s: &mut Session) -> Result<Step> {
        let handles = self.selection.picked.clone();
        let r = offset2(s, &handles, self.dist.unwrap_or(0.0), false)?;
        report_offset2(s, &r);
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// TEXTALIGN

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Lineup {
    /// Same X: one above the other.
    #[default]
    Column,
    /// Same Y: side by side.
    Row,
}

/// The point a text is placed by.
fn anchor(k: &EntityKind) -> Option<Vec2> {
    match k {
        EntityKind::Text(t) => Some(t.justify_point()),
        EntityKind::MText(m) => Some(m.insert.xy()),
        _ => None,
    }
}

fn shift(k: &mut EntityKind, dv: Vec2) {
    let mv = |p: cadcraft_geom::Vec3| Vec2::new(p.x + dv.x, p.y + dv.y).to3(p.z);
    match k {
        EntityKind::Text(t) => {
            t.insert = mv(t.insert);
            t.align_pt = t.align_pt.map(mv);
        }
        EntityKind::MText(m) => m.insert = mv(m.insert),
        _ => {}
    }
}

fn textalign(s: &mut Session, handles: &[Handle], how: Lineup, at: Option<Vec2>) -> Result<usize> {
    let texts: Vec<Entity> = sources(s, "textalign", handles)?.into_iter().filter(|e| anchor(&e.kind).is_some()).collect();
    let Some(to) = at.or_else(|| texts.first().and_then(|e| anchor(&e.kind))) else { return Ok(0) };
    let d = s.doc_mut()?;
    let mut moved = 0;
    for e in texts {
        let Some(from) = anchor(&e.kind) else { continue };
        if locked(d, &e) {
            continue;
        }
        let dv = match how {
            Lineup::Column => Vec2::new(to.x - from.x, 0.0),
            Lineup::Row => Vec2::new(0.0, to.y - from.y),
        };
        if dv.x.abs() + dv.y.abs() <= 1e-12 {
            continue;
        }
        d.modify_entity(e.handle, |e| shift(&mut e.kind, dv))?;
        moved += 1;
    }
    Ok(moved)
}

fn run_textalign(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let how = lineup_of("textalign", p)?;
    let moved = textalign(s, &handles, how, point_param(p, "at"))?;
    Ok(json!({"moved": moved}))
}

/// `p` with its `axis` set (TEXTALIGN's column and row forms).
fn with_axis(p: &Value, axis: &str) -> Value {
    let mut p = if p.is_object() { p.clone() } else { json!({}) };
    p["axis"] = json!(axis);
    p
}

fn lineup_of(cmd: &str, p: &Value) -> Result<Lineup> {
    match str_param(p, "axis").map(str::to_ascii_lowercase).as_deref() {
        None | Some("column") | Some("x") => Ok(Lineup::Column),
        Some("row") | Some("y") => Ok(Lineup::Row),
        Some(_) => Err(bad(cmd, "`axis` is \"column\" or \"row\"")),
    }
}

/// Any objects lined up by the centres of their extents (QUICKALIGN).
fn quickalign(s: &mut Session, handles: &[Handle], how: Lineup, at: Option<Vec2>) -> Result<usize> {
    let centres: Vec<(Handle, Vec2)> = {
        let d = s.doc()?;
        sources(s, "quickalign", handles)?
            .iter()
            .filter(|e| !locked(d, e))
            .filter_map(|e| {
                let b = cadcraft_doc::entity_bounds(d, e, 0);
                (!b.is_empty()).then(|| (e.handle, b.center()))
            })
            .collect()
    };
    let Some(to) = at.or_else(|| centres.first().map(|c| c.1)) else { return Ok(0) };
    let mut moved = 0;
    for (h, c) in centres {
        let dv = match how {
            Lineup::Column => Vec2::new(to.x - c.x, 0.0),
            Lineup::Row => Vec2::new(0.0, to.y - c.y),
        };
        if !(dv.x.is_finite() && dv.y.is_finite()) || dv.x.abs() + dv.y.abs() <= 1e-12 {
            continue;
        }
        super::modify::transform_entities(s, &[h], &cadcraft_geom::Mat3::translate(dv), false)?;
        moved += 1;
    }
    Ok(moved)
}

fn run_quickalign(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let how = lineup_of("quickalign", p)?;
    Ok(json!({"moved": quickalign(s, &handles, how, point_param(p, "at"))?}))
}

/// TEXTALIGN's prompts, and QUICKALIGN's (`objects`: any objects by their centres).
#[derive(Default)]
struct TextAlignM {
    how: Lineup,
    objects: bool,
    selection: SelectPhase,
}

impl Interactive for TextAlignM {
    fn name(&self) -> &'static str {
        if self.objects { "QUICKALIGN" } else { "TEXTALIGN" }
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if !self.selection.done {
            return self.selection.prompt();
        }
        match (self.objects, self.how) {
            (false, Lineup::Column) => {
                Prompt::new("Specify a point to line the texts up in a column (Enter: the first text)", Accept::POINT).kw(&["Row"])
            }
            (false, Lineup::Row) => {
                Prompt::new("Specify a point to line the texts up in a row (Enter: the first text)", Accept::POINT).kw(&["Column"])
            }
            (true, Lineup::Column) => {
                Prompt::new("Specify a point to line the objects up in a column (Enter: the first object)", Accept::POINT).kw(&["Row"])
            }
            (true, Lineup::Row) => {
                Prompt::new("Specify a point to line the objects up in a row (Enter: the first object)", Accept::POINT).kw(&["Column"])
            }
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(feed_selection(&mut self.selection, s, &input)?.unwrap_or(Step::Continue));
        }
        let at = match input {
            Input::Keyword(k) => {
                self.how = if k.eq_ignore_ascii_case("row") { Lineup::Row } else { Lineup::Column };
                return Ok(Step::Continue);
            }
            Input::Point(p) => Some(p),
            Input::Enter => None,
            _ => return Ok(Step::Continue),
        };
        let handles = self.selection.picked.clone();
        if self.objects {
            let moved = quickalign(s, &handles, self.how, at)?;
            s.echo(format!("Lined up {moved} objects"));
        } else {
            let moved = textalign(s, &handles, self.how, at)?;
            s.echo(format!("Lined up {moved} texts"));
        }
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// TEXTCOPY

/// A text's words as a reader sees them (legacy Vietnamese fonts decoded).
fn words(d: &Drawing, k: &EntityKind) -> Option<String> {
    match k {
        EntityKind::Text(t) => Some(readable(d, &t.value, Some(&t.style)).text),
        EntityKind::MText(m) => Some(readable_mtext(d, &m.contents, Some(&m.style)).text),
        _ => None,
    }
}

/// Plain words as MTEXT contents: its code characters escaped, lines as `\P`.
fn mtext_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\P"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn textcopy(s: &mut Session, from: Handle, handles: &[Handle]) -> Result<usize> {
    let d = s.doc()?;
    let src = d.entity(from).map(|e| (**e).clone()).ok_or_else(|| bad("textcopy", "no such object"))?;
    let plain = words(d, &src.kind).ok_or_else(|| bad("textcopy", "the source is not a text"))?;
    let raw_mtext = match &src.kind {
        EntityKind::MText(m) => Some(m.contents.clone()),
        _ => None,
    };
    let mut changed = 0;
    for e in sources(s, "textcopy", handles)? {
        if e.handle == from {
            continue;
        }
        let d = s.doc_mut()?;
        if locked(d, &e) {
            continue;
        }
        let new = match &e.kind {
            EntityKind::Text(t) => EntityKind::Text(Text { value: writable(d, &plain, &t.style, &t.value), ..t.clone() }),
            EntityKind::MText(m) => {
                let mut m = m.clone();
                m.contents = raw_mtext.clone().unwrap_or_else(|| mtext_escaped(&plain));
                EntityKind::MText(m)
            }
            _ => continue,
        };
        d.modify_entity(e.handle, |e| e.kind = new)?;
        changed += 1;
    }
    Ok(changed)
}

fn run_textcopy(s: &mut Session, p: &Value) -> Result<Value> {
    let from = p
        .get("from")
        .and_then(Value::as_str)
        .and_then(Handle::parse_hex)
        .ok_or_else(|| bad("textcopy", "`from` (the source text's handle) is required"))?;
    let handles = targets(s, p)?;
    Ok(json!({"changed": textcopy(s, from, &handles)?}))
}

#[derive(Default)]
struct TextCopyM {
    from: Option<Handle>,
    source: SelectPhase,
    selection: SelectPhase,
}

impl Interactive for TextCopyM {
    fn name(&self) -> &'static str {
        "TEXTCOPY"
    }
    fn begin(&mut self, _s: &mut Session) -> Result<Step> {
        self.source = SelectPhase::single();
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.from {
            None => Prompt::new("Select the source text", Accept::SELECT),
            Some(_) if self.selection.removing => self.selection.prompt(),
            Some(_) => Prompt::new("Select the texts to change", Accept::SELECT),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        let Some(from) = self.from else {
            if let Some(step) = feed_selection(&mut self.source, s, &input)? {
                return Ok(step);
            }
            let first = self.source.picked.first().copied();
            let is_text = first.and_then(|h| s.doc().ok()?.entity(h).map(|e| anchor(&e.kind).is_some())).unwrap_or(false);
            if is_text {
                self.from = first;
            } else {
                s.echo("That is not a text");
                self.source = SelectPhase::single();
            }
            return Ok(Step::Continue);
        };
        if let Some(step) = feed_selection(&mut self.selection, s, &input)? {
            return Ok(step);
        }
        let handles = self.selection.picked.clone();
        let changed = textcopy(s, from, &handles)?;
        s.echo(format!("Changed {changed} texts"));
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// TEXTCOUNT

/// Natural order: digit runs compare as numbers (D8 before D10).
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut run = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        run.push(c);
                        it.next();
                    }
                    run
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let o = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

fn textcount(s: &Session, handles: &[Handle]) -> Result<Vec<(String, usize)>> {
    let d = s.doc()?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for e in sources(s, "textcount", handles)? {
        let Some(w) = words(d, &e.kind) else { continue };
        let w = w.trim().to_string();
        if !w.is_empty() {
            *counts.entry(w).or_default() += 1;
        }
    }
    let mut rows: Vec<(String, usize)> = counts.into_iter().collect();
    rows.sort_by(|a, b| natural(&a.0, &b.0));
    Ok(rows)
}

/// The texts' median height (what a table listing them is written at).
fn text_height(s: &Session, handles: &[Handle]) -> Result<Option<f64>> {
    let heights = sources(s, "textcount", handles)?
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.height),
            EntityKind::MText(m) => Some(m.height),
            _ => None,
        })
        .collect();
    Ok(median(heights))
}

fn count_table(s: &mut Session, rows: &[(String, usize)], at: Vec2, height: Option<f64>) -> Result<()> {
    let cells: Vec<Value> = rows.iter().map(|(t, n)| json!([t, n.to_string()])).collect();
    let params = json!({"at": [at.x, at.y], "rows": rows.len(), "cols": 2, "header": ["NỘI DUNG", "SỐ LƯỢNG"], "cells": cells});
    // Without a text height the table keeps its style's size.
    sized_table(s, at, &params, height.unwrap_or(f64::NAN))
}

fn run_textcount(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let rows = textcount(s, &handles)?;
    if let Some(at) = point_param(p, "at")
        && !rows.is_empty()
    {
        let h = text_height(s, &handles)?;
        count_table(s, &rows, at, h)?;
    }
    let total: usize = rows.iter().map(|r| r.1).sum();
    Ok(json!({"rows": rows.iter().map(|(t, n)| json!({"text": t, "count": n})).collect::<Vec<_>>(), "total": total}))
}

#[derive(Default)]
struct TextCountM {
    selection: SelectPhase,
    rows: Vec<(String, usize)>,
}

impl Interactive for TextCountM {
    fn name(&self) -> &'static str {
        "TEXTCOUNT"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        if self.selection.done {
            return self.counted(s);
        }
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if !self.selection.done {
            return self.selection.prompt();
        }
        Prompt::new("Specify where to put the count table (Enter: none)", Accept::POINT)
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            if let Some(step) = feed_selection(&mut self.selection, s, &input)? {
                return Ok(step);
            }
            return self.counted(s);
        }
        match input {
            Input::Point(at) => {
                let handles = self.selection.picked.clone();
                let h = text_height(s, &handles)?;
                count_table(s, &self.rows, at, h)?;
                Ok(Step::Done)
            }
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

impl TextCountM {
    fn counted(&mut self, s: &mut Session) -> Result<Step> {
        let handles = self.selection.picked.clone();
        self.rows = textcount(s, &handles)?;
        let total: usize = self.rows.iter().map(|r| r.1).sum();
        let kinds = self.rows.len();
        for (text, count) in &self.rows {
            s.echo(format!("{text}: {count}"));
        }
        s.echo(format!("Counted {total} texts, {kinds} different"));
        Ok(if self.rows.is_empty() { Step::Done } else { Step::Continue })
    }
}

// ---------------------------------------------------------------------------------------------
// TEXTINC

/// `text` with its last number raised by `step`, its zero padding kept (C09 → C10). `None`: no
/// number, or one that would go below zero or past `u64`.
fn increased(text: &str, step: i64) -> Option<String> {
    let end = text.char_indices().rev().find(|(_, c)| c.is_ascii_digit()).map(|(i, _)| i + 1)?;
    let head = text.get(..end)?;
    let start = head.char_indices().rev().take_while(|(_, c)| c.is_ascii_digit()).last().map(|(i, _)| i)?;
    let digits = text.get(start..end)?;
    let n: u64 = digits.parse().ok()?;
    let m = if step >= 0 { n.checked_add(step.unsigned_abs())? } else { n.checked_sub(step.unsigned_abs())? };
    let width = digits.len();
    Some(format!("{}{m:0width$}{}", text.get(..start)?, text.get(end..)?))
}

fn textinc(s: &mut Session, handles: &[Handle], step: i64) -> Result<(usize, usize)> {
    let (mut changed, mut skipped) = (0, 0);
    for e in sources(s, "textinc", handles)? {
        let d = s.doc_mut()?;
        let new = match &e.kind {
            EntityKind::Text(t) => increased(&t.value, step).map(|v| EntityKind::Text(Text { value: v, ..t.clone() })),
            // Only plain MTEXT: a number inside a formatting code (\H2.5x;) is not the text's.
            EntityKind::MText(m) if cadcraft_fonts::plain_mtext(&m.contents) == m.contents => increased(&m.contents, step).map(|v| {
                let mut m = m.clone();
                m.contents = v;
                EntityKind::MText(m)
            }),
            EntityKind::MText(_) => None,
            _ => continue,
        };
        match new.filter(|_| !locked(d, &e)) {
            Some(k) => {
                d.modify_entity(e.handle, |e| e.kind = k)?;
                changed += 1;
            }
            None => skipped += 1,
        }
    }
    Ok((changed, skipped))
}

fn step_of(cmd: &str, v: f64) -> Result<i64> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e15 { Ok(v as i64) } else { Err(bad(cmd, "the step is a whole number")) }
}

fn run_textinc(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let step = step_of("textinc", p.get("step").and_then(Value::as_f64).unwrap_or(1.0))?;
    let (changed, skipped) = textinc(s, &handles, step)?;
    Ok(json!({"changed": changed, "skipped": skipped}))
}

#[derive(Default)]
struct TextIncM {
    selection: SelectPhase,
}

impl Interactive for TextIncM {
    fn name(&self) -> &'static str {
        "TEXTINC"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if !self.selection.done {
            return self.selection.prompt();
        }
        Prompt::new("Enter the step to add", Accept::NUMBER).default("1")
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(feed_selection(&mut self.selection, s, &input)?.unwrap_or(Step::Continue));
        }
        let step = match input {
            Input::Enter => 1,
            Input::Text(t) => match t.trim().parse::<f64>().ok().map(|v| step_of("textinc", v)) {
                Some(Ok(v)) => v,
                _ => {
                    s.echo("Requires a whole number");
                    return Ok(Step::Continue);
                }
            },
            _ => return Ok(Step::Continue),
        };
        let handles = self.selection.picked.clone();
        let (changed, skipped) = textinc(s, &handles, step)?;
        s.echo(format!("Changed {changed} texts"));
        if skipped > 0 {
            s.echo(format!("{skipped} texts were left: they have no number to change"));
        }
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// DIMRESET

fn dimreset(s: &mut Session, handles: &[Handle]) -> Result<usize> {
    let mut restored = 0;
    for e in sources(s, "dimreset", handles)? {
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        let d = s.doc_mut()?;
        if dm.text.is_empty() || locked(d, &e) {
            continue;
        }
        d.modify_entity(e.handle, |e| {
            if let EntityKind::Dimension(dm) = &mut e.kind {
                dm.text.clear();
                dm.block = None;
            }
        })?;
        restored += 1;
    }
    Ok(restored)
}

fn run_dimreset(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    Ok(json!({"restored": dimreset(s, &handles)?}))
}

#[derive(Default)]
struct DimResetM {
    selection: SelectPhase,
}

impl Interactive for DimResetM {
    fn name(&self) -> &'static str {
        "DIMRESET"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        if self.selection.done {
            return self.finish(s);
        }
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        self.selection.prompt()
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Some(step) = feed_selection(&mut self.selection, s, &input)? {
            return Ok(step);
        }
        self.finish(s)
    }
}

impl DimResetM {
    fn finish(&mut self, s: &mut Session) -> Result<Step> {
        let handles = self.selection.picked.clone();
        let n = dimreset(s, &handles)?;
        s.echo(format!("Restored the measured value of {n} dimensions"));
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// AXISGRID

/// `6000,2*4500 3000`: spacings, a count times a spacing repeating it.
fn spacings(cmd: &str, text: &str) -> Result<Vec<f64>> {
    let mut out = Vec::new();
    for part in text.split([',', ';', ' ']).map(str::trim).filter(|p| !p.is_empty()) {
        let (n, v) = match part.split_once('*') {
            Some((n, v)) => (n.trim().parse::<usize>().ok().filter(|n| *n >= 1), v),
            None => (Some(1), part),
        };
        let v = v.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0);
        let (Some(n), Some(v)) = (n, v) else {
            return Err(bad(cmd, format!("\"{part}\" is not a spacing (a positive number, or a count times one: 2*4500)")));
        };
        if out.len().saturating_add(n) > MAX_AXES {
            return Err(bad(cmd, "too many axes"));
        }
        out.extend(std::iter::repeat_n(v, n));
    }
    Ok(out)
}

fn spacing_param(cmd: &str, p: &Value, key: &str) -> Result<Vec<f64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(t)) => spacings(cmd, t),
        Some(Value::Array(a)) => {
            if a.len() > MAX_AXES {
                return Err(bad(cmd, "too many axes"));
            }
            a.iter().map(|v| v.as_f64().filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| bad(cmd, "each spacing is a positive number"))).collect()
        }
        Some(_) => Err(bad(cmd, format!("`{key}` is a list of spacings"))),
    }
}

/// The `i`-th label (from 0) of a run starting at `start`: numbers count on (1, 2, 3), capital
/// letters run like column names (A … Z, AA, AB), a label ending in a number counts that number
/// on (K1, K2), anything else gets a number after it.
fn axis_label(start: &str, i: usize) -> String {
    let start = start.trim();
    if let Ok(n) = start.parse::<i64>() {
        return n.saturating_add(i64::try_from(i).unwrap_or(i64::MAX)).to_string();
    }
    let up = start.to_uppercase();
    if !up.is_empty() && up.len() <= 6 && up.bytes().all(|b| b.is_ascii_uppercase()) {
        let mut v: usize = 0;
        for b in up.bytes() {
            v = v.saturating_mul(26).saturating_add(usize::from(b - b'A') + 1);
        }
        let mut n = v.saturating_add(i);
        let mut letters = Vec::new();
        while n > 0 {
            let r = (n - 1) % 26;
            letters.push(char::from(b'A' + u8::try_from(r).unwrap_or(0)));
            n = (n - 1) / 26;
        }
        return letters.iter().rev().collect();
    }
    // K1 → K1, K2…: the number at its end counts on.
    match increased(start, i64::try_from(i).unwrap_or(i64::MAX)) {
        Some(label) => label,
        None => format!("{start}{}", i + 1),
    }
}

struct Grid {
    at: Vec2,
    x: Vec<f64>,
    y: Vec<f64>,
    bubble: Option<f64>,
    extend: Option<f64>,
    x_start: String,
    y_start: String,
    layer: String,
}

fn cumulative(origin: f64, steps: &[f64]) -> Vec<f64> {
    let mut out = vec![origin];
    let mut at = origin;
    for d in steps {
        at += d;
        out.push(at);
    }
    out
}

fn axisgrid(s: &mut Session, g: &Grid) -> Result<(usize, usize)> {
    if g.x.is_empty() && g.y.is_empty() {
        return Err(bad("axisgrid", "give the spacings of at least one direction"));
    }
    let smallest = g.x.iter().chain(&g.y).copied().fold(f64::INFINITY, f64::min);
    let bubble = g.bubble.unwrap_or(smallest / 8.0);
    let ext = g.extend.unwrap_or(bubble);
    if !(bubble.is_finite() && bubble > 0.0 && ext.is_finite() && ext >= 0.0) {
        return Err(bad("axisgrid", "the bubble size and extension must be positive numbers"));
    }
    let r = bubble / 2.0;
    let xs = cumulative(g.at.x, &g.x);
    let ys = cumulative(g.at.y, &g.y);
    let (x0, x1) = (xs.first().copied().unwrap_or(g.at.x), xs.last().copied().unwrap_or(g.at.x));
    let (y0, y1) = (ys.first().copied().unwrap_or(g.at.y), ys.last().copied().unwrap_or(g.at.y));
    if !(x0 - ext - bubble).is_finite() || !(y0 - ext - bubble).is_finite() || !(x1 + ext).is_finite() || !(y1 + ext).is_finite() {
        return Err(bad("axisgrid", "the grid is too large"));
    }
    let mut common = s.current_common();
    common.layer = g.layer.clone();
    let style = s.doc()?.header.str("TEXTSTYLE", "Standard");
    let space = s.space();
    let d = s.doc_mut()?;
    if d.ensure_layer(&g.layer)
        && let Some(l) = d.layers.iter_mut().find(|l| l.name == g.layer)
    {
        l.color = cadcraft_color::Color::from_aci(1);
    }
    let label = |center: Vec2, value: String| {
        EntityKind::Text(Text {
            insert: center.to3(0.0),
            align_pt: Some(center.to3(0.0)),
            height: bubble * 0.5,
            value,
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: style.clone(),
            halign: HAlign::Center,
            valign: VAlign::Middle,
        })
    };
    let mut kinds = Vec::new();
    // X axes (vertical lines) only when there is an X run; the same for Y.
    let x_axes = if g.x.is_empty() { Vec::new() } else { xs.clone() };
    let y_axes = if g.y.is_empty() { Vec::new() } else { ys.clone() };
    for (i, x) in x_axes.iter().enumerate() {
        kinds.push(line(Vec2::new(*x, y0 - ext), Vec2::new(*x, y1 + ext)));
        let c = Vec2::new(*x, y0 - ext - r);
        kinds.push(circle(c, r));
        kinds.push(label(c, axis_label(&g.x_start, i)));
    }
    for (j, y) in y_axes.iter().enumerate() {
        kinds.push(line(Vec2::new(x0 - ext, *y), Vec2::new(x1 + ext, *y)));
        let c = Vec2::new(x0 - ext - r, *y);
        kinds.push(circle(c, r));
        kinds.push(label(c, axis_label(&g.y_start, j)));
    }
    let mut axis = common.clone();
    patterned(d, &mut axis, AXIS_LINETYPE, bubble * 3.0);
    for k in kinds {
        let c = if matches!(k, EntityKind::Line(_)) { axis.clone() } else { common.clone() };
        d.add(&space, c, k)?;
    }
    Ok((x_axes.len(), y_axes.len()))
}

fn run_axisgrid(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("axisgrid", "`at` (the grid's first intersection) is required"))?;
    let positive_or_none = |key: &str| p.get(key).and_then(Value::as_f64);
    let g = Grid {
        at,
        x: spacing_param("axisgrid", p, "x")?,
        y: spacing_param("axisgrid", p, "y")?,
        bubble: positive_or_none("bubble"),
        extend: positive_or_none("extend"),
        x_start: str_param(p, "xStart").unwrap_or("1").to_string(),
        y_start: str_param(p, "yStart").unwrap_or("A").to_string(),
        layer: str_param(p, "layer").filter(|l| !l.trim().is_empty()).unwrap_or(AXIS_LAYER).to_string(),
    };
    let (x, y) = axisgrid(s, &g)?;
    Ok(json!({"xAxes": x, "yAxes": y}))
}

#[derive(Default)]
struct AxisGridM {
    at: Option<Vec2>,
    x: Option<Vec<f64>>,
}

impl Interactive for AxisGridM {
    fn name(&self) -> &'static str {
        "AXISGRID"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match (self.at, &self.x) {
            (None, _) => Prompt::new("Specify the grid's first intersection", Accept::POINT),
            (Some(_), None) => Prompt::new("Enter X spacings (e.g. 6000,2*4500)", Accept::TEXT),
            (Some(_), Some(_)) => Prompt::new("Enter Y spacings (e.g. 6000,2*4500)", Accept::TEXT),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        let Some(at) = self.at else {
            if let Input::Point(p) = input {
                self.at = Some(p);
            }
            return Ok(Step::Continue);
        };
        let text = match input {
            Input::Text(t) => t,
            Input::Enter => String::new(),
            _ => return Ok(Step::Continue),
        };
        let run = match spacings("axisgrid", &text) {
            Ok(v) => v,
            Err(e) => {
                s.echo(e.to_string());
                return Ok(Step::Continue);
            }
        };
        let Some(x) = self.x.take() else {
            self.x = Some(run);
            return Ok(Step::Continue);
        };
        let g = Grid { at, x, y: run, bubble: None, extend: None, x_start: "1".into(), y_start: "A".into(), layer: AXIS_LAYER.into() };
        let (nx, ny) = axisgrid(s, &g)?;
        s.echo(format!("Drew {nx} X axes and {ny} Y axes"));
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// PILENUM

struct Pile {
    at: Vec2,
    size: f64,
}

fn piles(s: &Session, handles: &[Handle]) -> Result<Vec<Pile>> {
    let d = s.doc()?;
    let mut out = Vec::new();
    for e in sources(s, "pilenum", handles)? {
        // An axis bubble is a circle too.
        if axis_layer(&e.common.layer) {
            continue;
        }
        match &e.kind {
            EntityKind::Circle(c) => out.push(Pile { at: c.center.xy(), size: c.radius }),
            EntityKind::Insert(i) => {
                let b = cadcraft_doc::entity_bounds(d, &e, 0);
                let size = if b.is_empty() { 0.0 } else { b.width().min(b.height()) / 2.0 };
                out.push(Pile { at: i.insert.xy(), size });
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Piles in reading order: rows from the top (piles within `tol` of a row's first one share it),
/// each row left to right.
fn reading_order(mut piles: Vec<Pile>, tol: f64) -> Vec<Pile> {
    piles.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
    let mut rows: Vec<Vec<Pile>> = Vec::new();
    for p in piles {
        match rows.last_mut() {
            Some(row) if row.first().is_some_and(|f| f.at.y - p.at.y <= tol) => row.push(p),
            _ => rows.push(vec![p]),
        }
    }
    rows.into_iter()
        .flat_map(|mut row| {
            row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
            row
        })
        .collect()
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite() && *x > 0.0);
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

struct Numbering {
    start: i64,
    prefix: String,
    height: Option<f64>,
    tolerance: Option<f64>,
}

fn pilenum(s: &mut Session, handles: &[Handle], n: &Numbering) -> Result<usize> {
    let found = piles(s, handles)?;
    if found.is_empty() {
        return Ok(0);
    }
    let size = median(found.iter().map(|p| p.size).collect()).unwrap_or(1.0);
    let height = n.height.filter(|h| h.is_finite() && *h > 0.0).unwrap_or(size * 0.8);
    let tol = n.tolerance.filter(|t| t.is_finite() && *t >= 0.0).unwrap_or(size);
    let ordered = reading_order(found, tol);
    let common = s.current_common();
    let style = s.doc()?.header.str("TEXTSTYLE", "Standard");
    let space = s.space();
    let d = s.doc_mut()?;
    for (i, p) in ordered.iter().enumerate() {
        let k = i64::try_from(i).unwrap_or(i64::MAX);
        let value = format!("{}{}", n.prefix, n.start.saturating_add(k));
        let at = p.at.to3(0.0);
        let text = Text {
            insert: at,
            align_pt: Some(at),
            height,
            value,
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: style.clone(),
            halign: HAlign::Center,
            valign: VAlign::Middle,
        };
        d.add(&space, common.clone(), EntityKind::Text(text))?;
    }
    Ok(ordered.len())
}

fn run_pilenum(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let start = step_of("pilenum", p.get("start").and_then(Value::as_f64).unwrap_or(1.0))?;
    let n = Numbering {
        start,
        prefix: str_param(p, "prefix").unwrap_or("").to_string(),
        height: p.get("height").and_then(Value::as_f64),
        tolerance: p.get("tolerance").and_then(Value::as_f64),
    };
    Ok(json!({"numbered": pilenum(s, &handles, &n)?}))
}

#[derive(Default)]
struct PileNumM {
    selection: SelectPhase,
    prefix: String,
    asking_prefix: bool,
}

impl Interactive for PileNumM {
    fn name(&self) -> &'static str {
        "PILENUM"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if !self.selection.done {
            self.selection.prompt()
        } else if self.asking_prefix {
            Prompt::new("Enter the text before each number (Enter: none)", Accept::TEXT)
        } else {
            Prompt::new("Enter the first number", Accept::NUMBER).kw(&["Prefix"]).default("1")
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(feed_selection(&mut self.selection, s, &input)?.unwrap_or(Step::Continue));
        }
        if self.asking_prefix {
            match input {
                Input::Text(t) => self.prefix = t.trim().to_string(),
                Input::Enter => self.prefix.clear(),
                _ => return Ok(Step::Continue),
            }
            self.asking_prefix = false;
            return Ok(Step::Continue);
        }
        let start = match input {
            Input::Keyword(k) if k.eq_ignore_ascii_case("prefix") => {
                self.asking_prefix = true;
                return Ok(Step::Continue);
            }
            Input::Enter => 1,
            Input::Text(t) => match t.trim().parse::<f64>().ok().map(|v| step_of("pilenum", v)) {
                Some(Ok(v)) => v,
                _ => {
                    s.echo("Requires a whole number");
                    return Ok(Step::Continue);
                }
            },
            _ => return Ok(Step::Continue),
        };
        let handles = self.selection.picked.clone();
        let n = Numbering { start, prefix: self.prefix.clone(), height: None, tolerance: None };
        let count = pilenum(s, &handles, &n)?;
        s.echo(format!("Numbered {count} piles"));
        Ok(Step::Done)
    }
}

#[cfg(test)]
#[path = "quicktools_tests.rs"]
mod tests;
