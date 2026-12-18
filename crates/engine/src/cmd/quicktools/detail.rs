//! Structural detail tools, written from what each is for (no other program's code or data):
//!
//! - OPENING: a floor or wall opening, its outline crossed by its diagonals (the usual mark of a
//!   hole through a slab);
//! - BOXCULVERT: a box culvert's cross-section: walls, slabs, haunched cells, concrete hatch;
//! - CIRCLE2BLOCK: circles replaced by references to a block of the same circle, so piles can be
//!   counted, listed and swapped as blocks;
//! - ELEVCOPY: an elevation mark copied up or down, its value following the distance moved.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadcraft_doc::{Block, Common, Entity, EntityKind, Handle, Text};
use cadcraft_geom::{Mat3, PolyVertex, Vec2};
use serde_json::{Value, json};

use super::plan::{column_size, common_on, fmt_size};
use super::{MAX_OBJECTS, feed_selection, hex, locked, positive, sources};
use crate::cmd::helpers::{circle, line, lwpoly};
use crate::cmd::machines::{SelectPhase, number};
use crate::cmd::{CommandSpec, bad, bool_or, point_param, points_param, str_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// Most cells of one culvert.
const MAX_CELLS: usize = 20;
/// Most copies ELEVCOPY makes in one run.
const MAX_COPIES: usize = 1_000;
/// Concrete hatch of a culvert section.
const CONCRETE: &str = "AR-CONC";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("opening", "Opening", run_opening)
            .alias(&["lkt", "lk2", "lokythuat", "lokythuat2"])
            .menu(&["Tools", "Structural Quick Tools", "Opening"])
            .params("{from: [x,y], to: [x,y] (opposite corners), cross?: \"x\" (both diagonals, default) | \"one\" | \"none\", layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(OpeningM::default()))),
        CommandSpec::new("boxculvert", "Box Culvert Section", run_boxculvert)
            .alias(&["vch", "conghop"])
            .menu(&["Tools", "Structural Quick Tools", "Box Culvert Section"])
            .params(
                "{at: [x,y] (bottom centre), width?: 2000, height?: 2000 (clear opening of each cell), wall?: 250, top?: wall, bottom?: wall, midwall?: wall, haunch?: 150, cells?: 1, hatch?: true, layer?: name} → {handles, hatch?}",
            )
            .interactive(|_| Ok(Box::new(CulvertM::default()))),
        CommandSpec::new("circle2block", "Circles to Blocks", run_circle2block)
            .alias(&["ctb", "circletoblock"])
            .menu(&["Tools", "Structural Quick Tools", "Circles to Blocks"])
            .params("{handles?: [handle, ...] (circles), name?: block (default: one block per diameter, COC_D300…)} → {replaced, blocks}")
            .interactive(|_| Ok(Box::new(Circle2BlockM::default()))),
        CommandSpec::new("elevcopy", "Copy Elevation Mark", run_elevcopy)
            .alias(&["ccd", "kcs_copy_caodo"])
            .menu(&["Tools", "Structural Quick Tools", "Copy Elevation Mark"])
            .params(
                "{handles?: [handle, ...] (the mark: symbol and its text), from: [x,y], to: [[x,y], ...], perMetre?: drawing units in a metre (default from INSUNITS: 1000 in millimetres)} → {copies, changed}",
            )
            .interactive(|_| Ok(Box::new(ElevCopyM::default()))),
    ]
}

// ---------------------------------------------------------------------------------------------
// OPENING

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cross {
    Both,
    One,
    Off,
}

impl Cross {
    fn parse(t: &str) -> Option<Cross> {
        match t.trim().to_ascii_lowercase().as_str() {
            "x" | "both" => Some(Cross::Both),
            "one" | "single" => Some(Cross::One),
            "none" | "off" => Some(Cross::Off),
            _ => None,
        }
    }
}

/// The opening between corners `a` and `b`: its outline, then its diagonals.
fn opening_shape(a: Vec2, b: Vec2, cross: Cross) -> Vec<EntityKind> {
    let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
    let c = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
    let mut v = vec![lwpoly(c.iter().map(|p| PolyVertex::new(*p)).collect(), true)];
    if cross != Cross::Off {
        v.push(line(c[0], c[2]));
    }
    if cross == Cross::Both {
        v.push(line(c[1], c[3]));
    }
    v
}

fn opening(s: &mut Session, a: Vec2, b: Vec2, cross: Cross, layer: Option<&str>) -> Result<Vec<Handle>> {
    let (w, h) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    if !(w.is_finite() && h.is_finite() && w > 1e-9 && h > 1e-9) {
        return Err(bad("opening", "the opening's corners must differ in both X and Y"));
    }
    let common = common_on(s, layer)?;
    let space = s.space();
    let d = s.doc_mut()?;
    let mut out = Vec::new();
    for k in opening_shape(a, b, cross) {
        out.push(d.add(&space, common.clone(), k)?);
    }
    Ok(out)
}

fn run_opening(s: &mut Session, p: &Value) -> Result<Value> {
    let need = || bad("opening", "`from` and `to` (opposite corners) are required");
    let from = point_param(p, "from").ok_or_else(need)?;
    let to = point_param(p, "to").ok_or_else(need)?;
    let cross = match str_param(p, "cross") {
        None => Cross::Both,
        Some(t) => Cross::parse(t).ok_or_else(|| bad("opening", "`cross` is \"x\", \"one\" or \"none\""))?,
    };
    let hs = opening(s, from, to, cross, str_param(p, "layer"))?;
    Ok(json!({"handles": hex(&hs)}))
}

struct OpeningM {
    cross: Cross,
    asking_cross: bool,
    first: Option<Vec2>,
    made: usize,
}

impl Default for OpeningM {
    fn default() -> Self {
        OpeningM { cross: Cross::Both, asking_cross: false, first: None, made: 0 }
    }
}

impl Interactive for OpeningM {
    fn name(&self) -> &'static str {
        "OPENING"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.asking_cross {
            return Prompt::new("Cross the opening with", Accept::TEXT).kw(&["Both", "One", "None"]).default(match self.cross {
                Cross::Both => "Both",
                Cross::One => "One",
                Cross::Off => "None",
            });
        }
        match self.first {
            None => Prompt::new("Specify the opening's first corner", Accept::POINT).kw(&["Cross"]),
            Some(p) => Prompt::new("Specify the opposite corner", Accept::POINT).base(p),
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        match self.first {
            Some(a) if (cursor.x - a.x).abs() > 1e-9 && (cursor.y - a.y).abs() > 1e-9 => opening_shape(a, cursor, self.cross),
            _ => Vec::new(),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if self.asking_cross {
            match input {
                Input::Keyword(k) | Input::Text(k) => match Cross::parse(&k) {
                    Some(c) => self.cross = c,
                    None => return Ok(Step::Continue),
                },
                Input::Enter => {}
                _ => return Ok(Step::Continue),
            }
            self.asking_cross = false;
            return Ok(Step::Continue);
        }
        match (input, self.first) {
            (Input::Keyword(k), None) if k.eq_ignore_ascii_case("cross") => self.asking_cross = true,
            (Input::Point(p), None) => self.first = Some(p),
            (Input::Point(p), Some(a)) => {
                match opening(s, a, p, self.cross, None) {
                    Ok(_) => self.made += 1,
                    Err(e) => s.echo(e.to_string()),
                }
                self.first = None;
            }
            (Input::Enter, _) => {
                let n = self.made;
                s.echo(format!("Drew {n} openings"));
                return Ok(Step::Done);
            }
            _ => {}
        }
        Ok(Step::Continue)
    }
}

// ---------------------------------------------------------------------------------------------
// BOXCULVERT

#[derive(Clone, Copy, Debug, PartialEq)]
struct Culvert {
    /// Clear opening of each cell.
    width: f64,
    height: f64,
    /// Outer walls, top and bottom slabs, the walls between cells.
    wall: f64,
    top: f64,
    bottom: f64,
    midwall: f64,
    /// The legs of the 45° haunch in each corner of a cell (0: square corners).
    haunch: f64,
    cells: usize,
}

const CULVERT: Culvert = Culvert { width: 2000.0, height: 2000.0, wall: 250.0, top: 250.0, bottom: 300.0, midwall: 250.0, haunch: 150.0, cells: 1 };

impl Culvert {
    fn outer(&self) -> (f64, f64) {
        let n = self.cells as f64;
        (n * self.width + 2.0 * self.wall + (n - 1.0) * self.midwall, self.bottom + self.height + self.top)
    }

    fn check(&self) -> Result<()> {
        let sizes = [self.width, self.height, self.wall, self.top, self.bottom, self.midwall];
        if !sizes.iter().all(|v| v.is_finite() && *v > 0.0) || !(self.haunch.is_finite() && self.haunch >= 0.0) {
            return Err(bad("boxculvert", "the culvert's sizes must be positive numbers"));
        }
        if self.cells == 0 || self.cells > MAX_CELLS {
            return Err(bad("boxculvert", "a box culvert has 1 to 20 cells"));
        }
        if self.haunch * 2.0 >= self.width.min(self.height) {
            return Err(bad("boxculvert", "the haunch must be less than half the opening"));
        }
        let (w, h) = self.outer();
        if !(w.is_finite() && h.is_finite()) {
            return Err(bad("boxculvert", "the culvert is too large"));
        }
        Ok(())
    }

    /// The section's loops with its bottom centre at `at`: the outside, then each cell.
    fn loops(&self, at: Vec2) -> Vec<Vec<Vec2>> {
        let (w, h) = self.outer();
        let (left, a) = (at.x - w / 2.0, self.haunch);
        let mut out = vec![vec![Vec2::new(left, at.y), Vec2::new(left + w, at.y), Vec2::new(left + w, at.y + h), Vec2::new(left, at.y + h)]];
        for i in 0..self.cells {
            let x0 = left + self.wall + i as f64 * (self.width + self.midwall);
            let (x1, y0) = (x0 + self.width, at.y + self.bottom);
            let y1 = y0 + self.height;
            out.push(if a > 0.0 {
                vec![
                    Vec2::new(x0 + a, y0),
                    Vec2::new(x1 - a, y0),
                    Vec2::new(x1, y0 + a),
                    Vec2::new(x1, y1 - a),
                    Vec2::new(x1 - a, y1),
                    Vec2::new(x0 + a, y1),
                    Vec2::new(x0, y1 - a),
                    Vec2::new(x0, y0 + a),
                ]
            } else {
                vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
            });
        }
        out
    }

    fn shapes(&self, at: Vec2) -> Vec<EntityKind> {
        self.loops(at).into_iter().map(|l| lwpoly(l.into_iter().map(PolyVertex::new).collect(), true)).collect()
    }
}

/// The section's outlines, and its concrete hatch when `hatch`.
fn boxculvert(s: &mut Session, c: &Culvert, at: Vec2, hatch: bool, layer: Option<&str>) -> Result<(Vec<Handle>, Option<Handle>)> {
    c.check()?;
    let common = common_on(s, layer)?;
    let space = s.space();
    let mut out = Vec::new();
    {
        let d = s.doc_mut()?;
        for k in c.shapes(at) {
            out.push(d.add(&space, common.clone(), k)?);
        }
    }
    if !hatch {
        return Ok((out, None));
    }
    let thin = c.wall.min(c.top).min(c.bottom).min(if c.cells > 1 { c.midwall } else { f64::INFINITY });
    let h = concrete_hatch(s, &out, thin, &common.layer)?;
    Ok((out, h))
}

/// Concrete hatch inside the closed outlines `loops` (the inner ones are holes), on `layer`.
/// Several stones across the thinnest member `thin`, as a section is read at its print scale.
pub(super) fn concrete_hatch(s: &mut Session, loops: &[Handle], thin: f64, layer: &str) -> Result<Option<Handle>> {
    let spec = crate::cmd::find_command("hatch").ok_or_else(|| EngineError::Other("the HATCH command is missing".into()))?;
    let params = json!({"handles": hex(loops), "pattern": CONCRETE, "scale": thin / 100.0, "style": "normal", "associative": false});
    let made = (spec.run)(s, &params)?;
    let h = made.get("handle").or_else(|| made.get("handles").and_then(|v| v.get(0))).and_then(Value::as_str).and_then(Handle::parse_hex);
    if let Some(h) = h {
        let layer = layer.to_string();
        s.doc_mut()?.modify_entity(h, |e| e.common.layer = layer)?;
    }
    Ok(h)
}

fn size_param(p: &Value, key: &str, default: f64) -> f64 {
    p.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn run_boxculvert(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("boxculvert", "`at` (the section's bottom centre) is required"))?;
    let wall = size_param(p, "wall", CULVERT.wall);
    // Thicknesses not given follow the wall's when it was given, else the defaults.
    let follow = |key: &str, default: f64| size_param(p, key, if p.get("wall").is_some() { wall } else { default });
    let cells = match p.get("cells") {
        None => 1,
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad("boxculvert", "a box culvert has 1 to 20 cells"))?,
    };
    let c = Culvert {
        width: size_param(p, "width", CULVERT.width),
        height: size_param(p, "height", CULVERT.height),
        wall,
        top: follow("top", CULVERT.top),
        bottom: follow("bottom", CULVERT.bottom),
        midwall: follow("midwall", CULVERT.midwall),
        haunch: size_param(p, "haunch", CULVERT.haunch),
        cells,
    };
    let (hs, hatch) = boxculvert(s, &c, at, bool_or(p, "hatch", true), str_param(p, "layer"))?;
    let mut r = json!({"handles": hex(&hs)});
    if let Some(h) = hatch {
        r["hatch"] = json!(h.hex());
    }
    Ok(r)
}

/// `250` (every member), or `wall,top,bottom`.
fn thicknesses(t: &str) -> Option<(f64, f64, f64)> {
    let v: Vec<f64> = t.split([',', ';', '/']).map(|x| positive(x.trim())).collect::<Option<_>>()?;
    match v.as_slice() {
        [t] => Some((*t, *t, *t)),
        [w, t, b] => Some((*w, *t, *b)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CulvertAsk {
    Size,
    Thickness,
    Haunch,
    Cells,
}

struct CulvertM {
    c: Culvert,
    asking: Option<CulvertAsk>,
}

impl Default for CulvertM {
    fn default() -> Self {
        CulvertM { c: CULVERT, asking: None }
    }
}

impl Interactive for CulvertM {
    fn name(&self) -> &'static str {
        "BOXCULVERT"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        let c = &self.c;
        match self.asking {
            Some(CulvertAsk::Size) => Prompt::new("Enter the clear opening of each cell b x h (e.g. 2000x2000)", Accept::TEXT).default(format!(
                "{}x{}",
                fmt_size(c.width),
                fmt_size(c.height)
            )),
            Some(CulvertAsk::Thickness) => Prompt::new("Enter the wall, top slab and bottom slab thickness (e.g. 250,250,300)", Accept::TEXT)
                .default(format!("{},{},{}", fmt_size(c.wall), fmt_size(c.top), fmt_size(c.bottom))),
            Some(CulvertAsk::Haunch) => Prompt::new("Enter the haunch size (0: none)", Accept::NUMBER).default(fmt_size(c.haunch)),
            Some(CulvertAsk::Cells) => Prompt::new("Enter the number of cells", Accept::NUMBER).default(c.cells.to_string()),
            None => Prompt::new("Specify the section's bottom centre", Accept::POINT).kw(&["Size", "Thickness", "Haunch", "Cells"]),
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        if self.asking.is_some() || self.c.check().is_err() {
            return Vec::new();
        }
        self.c.shapes(cursor)
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Some(ask) = self.asking {
            let text = match input {
                Input::Text(t) => t,
                Input::Enter => {
                    self.asking = None;
                    return Ok(Step::Continue);
                }
                _ => return Ok(Step::Continue),
            };
            let mut next = self.c;
            let ok = match ask {
                CulvertAsk::Size => column_size(&text).map(|(w, h)| {
                    next.width = w;
                    next.height = h;
                }),
                CulvertAsk::Thickness => thicknesses(&text).map(|(w, t, b)| {
                    next.wall = w;
                    next.midwall = w;
                    next.top = t;
                    next.bottom = b;
                }),
                CulvertAsk::Haunch => number(&text).filter(|v| v.is_finite() && *v >= 0.0).map(|v| next.haunch = v),
                CulvertAsk::Cells => {
                    number(&text).filter(|v| v.fract() == 0.0 && *v >= 1.0 && *v <= MAX_CELLS as f64).map(|v| next.cells = v as usize)
                }
            };
            match (ok, next.check()) {
                (Some(()), Ok(())) => {
                    self.c = next;
                    self.asking = None;
                }
                (Some(()), Err(e)) => s.echo(e.to_string()),
                (None, _) => s.echo("Invalid value"),
            }
            return Ok(Step::Continue);
        }
        match input {
            Input::Keyword(k) => {
                self.asking = match k.to_ascii_lowercase().as_str() {
                    "size" => Some(CulvertAsk::Size),
                    "thickness" => Some(CulvertAsk::Thickness),
                    "haunch" => Some(CulvertAsk::Haunch),
                    "cells" => Some(CulvertAsk::Cells),
                    _ => None,
                };
                Ok(Step::Continue)
            }
            Input::Point(p) => {
                boxculvert(s, &self.c, p, true, None)?;
                let (w, h) = self.c.outer();
                let (w, h) = (fmt_size(w), fmt_size(h));
                s.echo(format!("Drew a box culvert section {w} x {h}"));
                Ok(Step::Done)
            }
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// CIRCLE2BLOCK

/// The block a circle of diameter `d` becomes when no name was given.
fn diameter_block(d: f64) -> String {
    format!("COC_D{}", fmt_size(d))
}

/// Make block `name` holding one circle of `radius` about its base point, on layer 0 (so each
/// reference shows in its own layer's properties).
fn define_circle_block(s: &mut Session, name: &str, radius: f64) -> Result<()> {
    let d = s.doc_mut()?;
    let mut b = Block::new(name);
    let e = Entity { handle: d.new_handle(), common: Common { layer: "0".into(), ..Common::default() }, kind: circle(Vec2::new(0.0, 0.0), radius) };
    b.entities.push(e);
    d.blocks.insert(name.to_string(), Arc::new(b));
    Ok(())
}

fn circle2block(s: &mut Session, handles: &[Handle], name: Option<&str>) -> Result<(usize, Vec<String>)> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    if let Some(n) = name
        && !crate::cmd::blocks::valid_block_name(n)
    {
        return Err(bad("circle2block", "invalid block name"));
    }
    let circles: Vec<(Entity, Vec2, f64)> = {
        let d = s.doc()?;
        sources(s, "circle2block", handles)?
            .into_iter()
            .filter(|e| !locked(d, e))
            .filter_map(|e| match &e.kind {
                EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => {
                    let (at, r) = (c.center.xy(), c.radius);
                    Some((e, at, r))
                }
                _ => None,
            })
            .collect()
    };
    // The radius of each block this run defines (a reference to it is scaled to its circle);
    // a block the drawing already has is used as it is.
    let mut defined: BTreeMap<String, f64> = BTreeMap::new();
    let space = s.space();
    let mut used: Vec<String> = Vec::new();
    for (e, at, r) in &circles {
        let block = name.map_or_else(|| diameter_block(r * 2.0), str::to_string);
        let existing = s.doc()?.blocks.keys().find(|k| k.eq_ignore_ascii_case(&block)).cloned();
        let (block, scale) = match (existing, defined.get(&block)) {
            (_, Some(r0)) => (block.clone(), r / r0),
            (Some(k), None) => (k, 1.0),
            (None, None) => {
                define_circle_block(s, &block, *r)?;
                defined.insert(block.clone(), *r);
                (block, 1.0)
            }
        };
        let Some(blk) = s.doc()?.block(&block).cloned() else { continue };
        let ins = crate::cmd::blocks::reference(&blk, *at, Vec2::new(scale, scale), 0.0, None, &serde_json::Map::new());
        let d = s.doc_mut()?;
        d.add(&space, e.common.clone(), EntityKind::Insert(ins))?;
        d.remove_entity(e.handle);
        if !used.contains(&block) {
            used.push(block);
        }
    }
    if !circles.is_empty() {
        s.set_selection(Vec::new());
    }
    Ok((circles.len(), used))
}

fn run_circle2block(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let (n, blocks) = circle2block(s, &handles, str_param(p, "name"))?;
    Ok(json!({"replaced": n, "blocks": blocks}))
}

#[derive(Default)]
struct Circle2BlockM {
    selection: SelectPhase,
}

impl Interactive for Circle2BlockM {
    fn name(&self) -> &'static str {
        "CIRCLE2BLOCK"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.selection.done { Prompt::new("Enter the block name (Enter: one block per diameter)", Accept::TEXT) } else { self.selection.prompt() }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(feed_selection(&mut self.selection, s, &input)?.unwrap_or(Step::Continue));
        }
        let name = match input {
            Input::Text(t) => Some(t),
            Input::Enter => None,
            _ => return Ok(Step::Continue),
        };
        let handles = self.selection.picked.clone();
        let (n, blocks) = circle2block(s, &handles, name.as_deref())?;
        let blocks = blocks.join(", ");
        s.echo(format!("Replaced {n} circles with blocks: {blocks}"));
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// ELEVCOPY

/// An elevation value found in a text: `+3.600`, `-1.20`, `±0.000`, `%%p0.000`, `3,600`.
#[derive(Clone, Debug, PartialEq)]
struct Level {
    /// Byte range of the sign and number in the text.
    start: usize,
    end: usize,
    value: f64,
    decimals: usize,
    comma: bool,
    /// The text wrote a sign (so a positive value keeps its `+`).
    signed: bool,
    /// How the text wrote ± (`±` or `%%p`).
    plus_minus: &'static str,
}

/// The last number with decimals in `text`, with the sign written before it. Whole numbers are
/// not elevations (a mark's label, a storey number).
fn level(text: &str) -> Option<Level> {
    let b = text.as_bytes();
    let mut found = None;
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let mut sep = None;
        if i + 1 < b.len() && (b[i] == b'.' || b[i] == b',') && b[i + 1].is_ascii_digit() {
            sep = Some(b[i]);
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        if let Some(sep) = sep {
            found = Some((start, i, sep));
        }
    }
    let (start, end, sep) = found?;
    let digits = text.get(start..end)?;
    let decimals = digits.len() - digits.find(['.', ','])? - 1;
    let mut value: f64 = digits.replace(',', ".").parse().ok()?;
    let head = text.get(..start)?;
    let (sign_start, signed, plus_minus) = if let Some(h) = head.strip_suffix("%%p").or_else(|| head.strip_suffix("%%P")) {
        (h.len(), true, "%%p")
    } else {
        match head.chars().next_back() {
            Some(c @ ('+' | '-' | '−' | '±')) => {
                if c == '-' || c == '−' {
                    value = -value;
                }
                (start - c.len_utf8(), true, "±")
            }
            _ => (start, false, "±"),
        }
    };
    value.is_finite().then_some(Level { start: sign_start, end, value, decimals, comma: sep == b',', signed, plus_minus })
}

/// `text` with its elevation raised by `dz`; `None` when it has none.
fn shifted(text: &str, dz: f64) -> Option<String> {
    let l = level(text)?;
    let unit = 10f64.powi(i32::try_from(l.decimals).ok()?);
    let v = ((l.value + dz) * unit).round() / unit;
    if !v.is_finite() {
        return None;
    }
    let decimals = l.decimals;
    let mut num = format!("{:.decimals$}", v.abs());
    if l.comma {
        num = num.replace('.', ",");
    }
    let written = if v == 0.0 {
        if l.signed { format!("{}{num}", l.plus_minus) } else { num }
    } else if v < 0.0 {
        format!("-{num}")
    } else if l.signed {
        format!("+{num}")
    } else {
        num
    };
    Some(format!("{}{written}{}", text.get(..l.start)?, text.get(l.end..)?))
}

/// Drawing units in a metre, from INSUNITS: elevations are written in metres.
fn per_metre(s: &Session) -> Result<f64> {
    Ok(match s.doc()?.header.i64("INSUNITS", 0) {
        5 => 100.0,
        6 => 1.0,
        // Millimetres, and the unitless plans that are drawn in millimetres.
        _ => 1000.0,
    })
}

/// Copy the mark `handles` from `from` to each of `to`, its elevation texts following the
/// vertical distance. Returns the copies made and the texts changed.
fn elevcopy(s: &mut Session, handles: &[Handle], from: Vec2, to: &[Vec2], per_m: f64) -> Result<(usize, usize)> {
    if !(per_m.is_finite() && per_m > 0.0) {
        return Err(bad("elevcopy", "`perMetre` must be a positive number"));
    }
    if handles.len() > MAX_OBJECTS || to.len() > MAX_COPIES {
        return Err(bad("elevcopy", "too many copies"));
    }
    let mut changed = 0;
    for t in to {
        let dv = Vec2::new(t.x - from.x, t.y - from.y);
        let dz = dv.y / per_m;
        let copies = crate::cmd::modify::transform_entities(s, handles, &Mat3::translate(dv), true)?;
        let d = s.doc_mut()?;
        for h in copies {
            let Some(e) = d.entity(h) else { continue };
            let new = match &e.kind {
                EntityKind::Text(t) => shifted(&t.value, dz).map(|v| EntityKind::Text(Text { value: v, ..t.clone() })),
                EntityKind::MText(m) if cadcraft_fonts::plain_mtext(&m.contents) == m.contents => shifted(&m.contents, dz).map(|v| {
                    let mut m = m.clone();
                    m.contents = v;
                    EntityKind::MText(m)
                }),
                EntityKind::Insert(i) if i.attribs.iter().any(|a| level(&a.text.value).is_some()) => {
                    let mut i = i.clone();
                    for a in &mut i.attribs {
                        if let Some(v) = shifted(&a.text.value, dz) {
                            a.text.value = v;
                        }
                    }
                    Some(EntityKind::Insert(i))
                }
                _ => None,
            };
            if let Some(k) = new {
                d.modify_entity(h, |e| e.kind = k)?;
                changed += 1;
            }
        }
    }
    Ok((to.len(), changed))
}

fn run_elevcopy(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let from = point_param(p, "from").ok_or_else(|| bad("elevcopy", "`from` and `to` are required"))?;
    let to = points_param(p, "to").ok_or_else(|| bad("elevcopy", "`from` and `to` are required"))?;
    let per_m = match p.get("perMetre") {
        Some(v) => v.as_f64().unwrap_or(f64::NAN),
        None => per_metre(s)?,
    };
    let (copies, changed) = elevcopy(s, &handles, from, &to, per_m)?;
    Ok(json!({"copies": copies, "changed": changed}))
}

#[derive(Default)]
struct ElevCopyM {
    selection: SelectPhase,
    from: Option<Vec2>,
    copies: usize,
    changed: usize,
}

impl Interactive for ElevCopyM {
    fn name(&self) -> &'static str {
        "ELEVCOPY"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.from {
            _ if !self.selection.done => self.selection.prompt(),
            None => Prompt::new("Specify base point", Accept::POINT),
            Some(p) => Prompt::new("Specify where to copy the mark (Enter: done)", Accept::POINT).base(p),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(feed_selection(&mut self.selection, s, &input)?.unwrap_or(Step::Continue));
        }
        match (input, self.from) {
            (Input::Point(p), None) => self.from = Some(p),
            (Input::Point(p), Some(from)) => {
                let handles = self.selection.picked.clone();
                let per_m = per_metre(s)?;
                let (n, c) = elevcopy(s, &handles, from, &[p], per_m)?;
                self.copies += n;
                self.changed += c;
            }
            (Input::Enter, _) => {
                let (copies, changed) = (self.copies, self.changed);
                s.echo(format!("Made {copies} copies, {changed} elevations updated"));
                return Ok(Step::Done);
            }
            _ => {}
        }
        Ok(Step::Continue)
    }
}

#[cfg(test)]
#[path = "detail_tests.rs"]
mod tests;
