//! Structural plan tools: beams and columns on a floor plan, the pile coordinate table.
//!
//! - PLANBEAM: a beam drawn on plan as its two edges, dashed (a beam under the slab), from its
//!   axis picked point to point;
//! - PLANCOLUMN: columns `b × h` centred on picked points or on every crossing of the axis lines
//!   selected, outlined and filled;
//! - PILECOORD: the coordinate table of the piles selected, numbered in the order PILENUM uses.

use cadcraft_doc::{Common, EntityKind, Handle, Solid};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

use super::{MAX_OBJECTS, Numbering, feed_selection, hex, piles, positive, reading_order, sources, step_of};
use crate::cmd::helpers::{line, lwpoly, v3};
use crate::cmd::machines::SelectPhase;
use crate::cmd::{CommandSpec, bad, bool_or, point_param, points_param, str_param, targets};
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

/// Beam width and column size when none was given (millimetres, the usual drawing unit here).
const BEAM_WIDTH: f64 = 220.0;
const COLUMN_SIZE: (f64, f64) = (220.0, 220.0);
/// Beam edges are drawn in this linetype (loaded from the library when missing).
const BEAM_LINETYPE: &str = "HIDDEN";
/// Most axis lines PLANCOLUMN crosses with each other.
const MAX_AXIS_LINES: usize = 2_000;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("planbeam", "Beam on Plan", run_planbeam)
            .alias(&["dp", "vedamphu"])
            .menu(&["Tools", "Structural Quick Tools", "Beam on Plan"])
            .params("{from: [x,y], to: [x,y] (the beam's axis), width?: 220, dashed?: true, layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(PlanBeamM::default()))),
        CommandSpec::new("plancolumn", "Columns on Plan", run_plancolumn)
            .alias(&["vcc", "vecottrenmatbang", "vecottrenmatbang2"])
            .menu(&["Tools", "Structural Quick Tools", "Columns on Plan"])
            .params("{points?: [[x,y], ...] | handles?: [axis line, ...] (columns at their crossings), b?: 220, h?: 220, fill?: true, layer?: name} → {columns}")
            .interactive(|_| Ok(Box::new(PlanColumnM::default()))),
        CommandSpec::new("pilecoord", "Pile Coordinate Table", run_pilecoord)
            .menu(&["Tools", "Structural Quick Tools", "Pile Coordinate Table"])
            .params("{handles?: [handle, ...] (circles or block references), at: [x,y], start?: 1, prefix?: \"\", label?: bool (number the piles too)} → {rows}")
            .interactive(|_| Ok(Box::new(PileCoordM::default()))),
    ]
}

/// The current properties, on `layer` when one is given (created when missing).
pub(super) fn common_on(s: &mut Session, layer: Option<&str>) -> Result<Common> {
    let mut c = s.current_common();
    if let Some(l) = layer.map(str::trim).filter(|l| !l.is_empty()) {
        s.doc_mut()?.ensure_layer(l);
        c.layer = l.to_string();
    }
    Ok(c)
}

// ---------------------------------------------------------------------------------------------
// PLANBEAM

fn planbeam(s: &mut Session, from: Vec2, to: Vec2, width: f64, dashed: bool, layer: Option<&str>) -> Result<Vec<Handle>> {
    if !(width.is_finite() && width > 0.0) {
        return Err(bad("planbeam", "the width must be a positive number"));
    }
    let len = from.dist(to);
    if !(len.is_finite() && len > 1e-9) {
        return Err(bad("planbeam", "the beam's two points are the same"));
    }
    let half = width / 2.0;
    let n = Vec2::new(-(to.y - from.y) / len * half, (to.x - from.x) / len * half);
    let mut common = common_on(s, layer)?;
    let space = s.space();
    let d = s.doc_mut()?;
    if dashed {
        // Dashes as long as the beam is wide, gaps half that.
        super::patterned(d, &mut common, BEAM_LINETYPE, width * 1.5);
    }
    let mut out = Vec::new();
    for sign in [1.0, -1.0] {
        let off = Vec2::new(n.x * sign, n.y * sign);
        let k = line(Vec2::new(from.x + off.x, from.y + off.y), Vec2::new(to.x + off.x, to.y + off.y));
        out.push(d.add(&space, common.clone(), k)?);
    }
    Ok(out)
}

fn run_planbeam(s: &mut Session, p: &Value) -> Result<Value> {
    let from = point_param(p, "from").ok_or_else(|| bad("planbeam", "`from` and `to` (the beam's axis) are required"))?;
    let to = point_param(p, "to").ok_or_else(|| bad("planbeam", "`from` and `to` (the beam's axis) are required"))?;
    let width = p.get("width").and_then(Value::as_f64).unwrap_or(BEAM_WIDTH);
    let hs = planbeam(s, from, to, width, bool_or(p, "dashed", true), str_param(p, "layer"))?;
    Ok(json!({"handles": hex(&hs)}))
}

struct PlanBeamM {
    width: f64,
    asking_width: bool,
    from: Option<Vec2>,
    beams: usize,
}

impl Default for PlanBeamM {
    fn default() -> Self {
        PlanBeamM { width: BEAM_WIDTH, asking_width: false, from: None, beams: 0 }
    }
}

impl Interactive for PlanBeamM {
    fn name(&self) -> &'static str {
        "PLANBEAM"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.asking_width {
            return Prompt::new("Specify beam width", Accept::NUMBER).default(fmt_size(self.width));
        }
        match self.from {
            None => Prompt::new("Specify the beam axis start point", Accept::POINT).kw(&["Width"]),
            Some(p) => Prompt::new("Specify the beam axis end point", Accept::POINT).base(p),
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        let Some(from) = self.from else { return Vec::new() };
        let len = from.dist(cursor);
        if len <= 1e-9 {
            return Vec::new();
        }
        let half = self.width / 2.0;
        let n = Vec2::new(-(cursor.y - from.y) / len * half, (cursor.x - from.x) / len * half);
        [1.0, -1.0]
            .iter()
            .map(|sg| line(Vec2::new(from.x + n.x * sg, from.y + n.y * sg), Vec2::new(cursor.x + n.x * sg, cursor.y + n.y * sg)))
            .collect()
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if self.asking_width {
            match input {
                Input::Text(t) => match positive(&t) {
                    Some(w) => self.width = w,
                    None => {
                        s.echo("Requires a positive number");
                        return Ok(Step::Continue);
                    }
                },
                Input::Enter => {}
                _ => return Ok(Step::Continue),
            }
            self.asking_width = false;
            return Ok(Step::Continue);
        }
        match (input, self.from) {
            (Input::Keyword(k), None) if k.eq_ignore_ascii_case("width") => self.asking_width = true,
            (Input::Point(p), None) => self.from = Some(p),
            (Input::Point(p), Some(from)) => {
                match planbeam(s, from, p, self.width, true, None) {
                    Ok(_) => self.beams += 1,
                    Err(e) => s.echo(e.to_string()),
                }
                self.from = None;
            }
            (Input::Enter, _) => {
                let n = self.beams;
                s.echo(format!("Drew {n} beams"));
                return Ok(Step::Done);
            }
            _ => {}
        }
        Ok(Step::Continue)
    }
}

pub(super) fn fmt_size(v: f64) -> String {
    let t = format!("{v:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

// ---------------------------------------------------------------------------------------------
// PLANCOLUMN

/// `300x400`, `300*400`, `300,400` or one size for a square column.
pub(super) fn column_size(t: &str) -> Option<(f64, f64)> {
    let t = t.trim().to_ascii_lowercase();
    let mut parts = t.split(['x', '*', ',']).map(str::trim);
    let b = parts.next().and_then(positive)?;
    let h = match parts.next() {
        Some(h) => positive(h)?,
        None => b,
    };
    parts.next().is_none().then_some((b, h))
}

/// An axis line: on an axis layer (AXIS…, GRID…, TRUC…, TRỤC…, LUOI…) or drawn dash-dot.
pub(super) fn is_axis(e: &cadcraft_doc::Entity) -> bool {
    let lt = e.common.linetype.to_uppercase();
    super::axis_layer(&e.common.layer) || lt.starts_with("CENTER") || lt.starts_with("DASHDOT")
}

/// Where the axis lines among `handles` cross (each crossing once).
fn crossings(s: &Session, handles: &[Handle]) -> Result<Vec<Vec2>> {
    let lines: Vec<(bool, Vec2, Vec2)> = sources(s, "plancolumn", handles)?
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((is_axis(e), l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect();
    // Beam edges and other lines in a window cross the axes too: when some of the lines are
    // axes, only those count.
    let any_axis = lines.iter().any(|l| l.0);
    let segs: Vec<(Vec2, Vec2)> = lines.into_iter().filter(|l| l.0 || !any_axis).map(|l| (l.1, l.2)).collect();
    if segs.len() > MAX_AXIS_LINES {
        return Err(bad("plancolumn", "too many axis lines selected"));
    }
    let scale = segs.iter().map(|(a, b)| a.dist(*b)).fold(0.0_f64, f64::max).max(1.0);
    let tol = scale * 1e-9;
    let mut out: Vec<Vec2> = Vec::new();
    for (i, (a, b)) in segs.iter().enumerate() {
        for (c, d) in segs.iter().skip(i + 1) {
            let r = Vec2::new(b.x - a.x, b.y - a.y);
            let q = Vec2::new(d.x - c.x, d.y - c.y);
            let den = r.x * q.y - r.y * q.x;
            if den.abs() <= 1e-12 * r.len().max(1e-300) * q.len().max(1e-300) {
                continue;
            }
            let ac = Vec2::new(c.x - a.x, c.y - a.y);
            let t = (ac.x * q.y - ac.y * q.x) / den;
            let u = (ac.x * r.y - ac.y * r.x) / den;
            let eps = 1e-9;
            if !(-eps..=1.0 + eps).contains(&t) || !(-eps..=1.0 + eps).contains(&u) {
                continue;
            }
            let p = Vec2::new(a.x + r.x * t, a.y + r.y * t);
            if p.x.is_finite() && p.y.is_finite() && !out.iter().any(|o| o.dist(p) <= tol) {
                out.push(p);
            }
        }
    }
    Ok(out)
}

fn plancolumn(s: &mut Session, points: &[Vec2], size: (f64, f64), fill: bool, layer: Option<&str>) -> Result<usize> {
    let (b, h) = size;
    if !(b.is_finite() && b > 0.0 && h.is_finite() && h > 0.0) {
        return Err(bad("plancolumn", "the column size must be positive numbers"));
    }
    if points.len() > MAX_OBJECTS {
        return Err(bad("plancolumn", "too many columns"));
    }
    let common = common_on(s, layer)?;
    let space = s.space();
    let d = s.doc_mut()?;
    for c in points {
        let (x0, x1, y0, y1) = (c.x - b / 2.0, c.x + b / 2.0, c.y - h / 2.0, c.y + h / 2.0);
        let corners = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        d.add(&space, common.clone(), lwpoly(corners.iter().map(|p| PolyVertex::new(*p)).collect(), true))?;
        if fill {
            let [p1, p2, p3, p4] = corners.map(v3);
            // SOLID corners go 1, 2, 4, 3.
            d.add(&space, common.clone(), EntityKind::Solid(Solid { corners: [p1, p2, p4, p3] }))?;
        }
    }
    Ok(points.len())
}

fn run_plancolumn(s: &mut Session, p: &Value) -> Result<Value> {
    let size = (p.get("b").and_then(Value::as_f64).unwrap_or(COLUMN_SIZE.0), p.get("h").and_then(Value::as_f64).unwrap_or(COLUMN_SIZE.1));
    let points = match points_param(p, "points") {
        Some(pts) => pts,
        None if p.get("points").is_some() => return Err(bad("plancolumn", "`points` is a list of [x, y]")),
        None => {
            let handles = targets(s, p)?;
            crossings(s, &handles)?
        }
    };
    let n = plancolumn(s, &points, size, bool_or(p, "fill", true), str_param(p, "layer"))?;
    Ok(json!({"columns": n}))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColumnStage {
    Size,
    Points,
    Axes,
}

struct PlanColumnM {
    stage: ColumnStage,
    size: (f64, f64),
    placed: usize,
    selection: SelectPhase,
}

impl Default for PlanColumnM {
    fn default() -> Self {
        PlanColumnM { stage: ColumnStage::Size, size: COLUMN_SIZE, placed: 0, selection: SelectPhase::default() }
    }
}

impl Interactive for PlanColumnM {
    fn name(&self) -> &'static str {
        "PLANCOLUMN"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.stage {
            ColumnStage::Size => Prompt::new("Enter column size b x h (e.g. 300x400)", Accept::TEXT).default(format!(
                "{}x{}",
                fmt_size(self.size.0),
                fmt_size(self.size.1)
            )),
            ColumnStage::Points => Prompt::new("Specify column centre", Accept::POINT).kw(&["Intersections"]),
            ColumnStage::Axes if self.selection.removing => self.selection.prompt(),
            ColumnStage::Axes => Prompt::new("Select the axis lines", Accept::SELECT),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        match self.stage {
            ColumnStage::Size => {
                match input {
                    Input::Text(t) => match column_size(&t) {
                        Some(sz) => self.size = sz,
                        None => {
                            s.echo("Requires a size such as 300x400");
                            return Ok(Step::Continue);
                        }
                    },
                    Input::Enter => {}
                    _ => return Ok(Step::Continue),
                }
                self.stage = ColumnStage::Points;
                Ok(Step::Continue)
            }
            ColumnStage::Points => match input {
                Input::Keyword(k) if k.eq_ignore_ascii_case("intersections") => {
                    self.stage = ColumnStage::Axes;
                    self.selection = SelectPhase::default();
                    Ok(Step::Continue)
                }
                Input::Point(p) => {
                    self.placed += plancolumn(s, &[p], self.size, true, None)?;
                    Ok(Step::Continue)
                }
                Input::Enter => {
                    let n = self.placed;
                    s.echo(format!("Placed {n} columns"));
                    Ok(Step::Done)
                }
                _ => Ok(Step::Continue),
            },
            ColumnStage::Axes => {
                if let Some(step) = feed_selection(&mut self.selection, s, &input)? {
                    return Ok(step);
                }
                let handles = self.selection.picked.clone();
                let points = crossings(s, &handles)?;
                let n = self.placed + plancolumn(s, &points, self.size, true, None)?;
                s.echo(format!("Placed {n} columns"));
                Ok(Step::Done)
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// PILECOORD

/// Decimals of the table's coordinates: none in millimetres, 3 in metres (to the millimetre),
/// else the drawing's LUPREC.
fn coordinate_decimals(d: &cadcraft_doc::Drawing) -> usize {
    match d.header.i64("INSUNITS", 0) {
        4 => 0,
        6 => 3,
        _ => usize::try_from(d.header.i64("LUPREC", 4).clamp(0, 8)).unwrap_or(4),
    }
}

/// A coordinate as the table shows it.
fn coord(v: f64, decimals: usize) -> String {
    format!("{v:.decimals$}")
}

fn pilecoord(s: &mut Session, handles: &[Handle], at: Vec2, n: &Numbering, label: bool) -> Result<usize> {
    let found = piles(s, handles)?;
    if found.is_empty() {
        return Ok(0);
    }
    let size = super::median(found.iter().map(|p| p.size).collect()).unwrap_or(1.0);
    let ordered = reading_order(found, size);
    let decimals = coordinate_decimals(s.doc()?);
    let ucs = s.ucs();
    let names: Vec<String> =
        (0..ordered.len()).map(|i| format!("{}{}", n.prefix, n.start.saturating_add(i64::try_from(i).unwrap_or(i64::MAX)))).collect();
    let cells: Vec<Value> = ordered
        .iter()
        .zip(&names)
        .map(|(p, name)| {
            let q = ucs.to_local(p.at);
            json!([name, coord(q.x, decimals), coord(q.y, decimals)])
        })
        .collect();
    let params = json!({"at": [at.x, at.y], "rows": cells.len(), "cols": 3, "header": ["CỌC", "X", "Y"], "cells": cells});
    // Written as tall as PILENUM's numbers.
    super::sized_table(s, at, &params, size * 0.8)?;
    if label {
        let handles: Vec<Handle> = handles.to_vec();
        super::pilenum(s, &handles, n)?;
    }
    Ok(ordered.len())
}

fn run_pilecoord(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let at = point_param(p, "at").ok_or_else(|| bad("pilecoord", "`at` (the table's insertion point) is required"))?;
    let n = Numbering {
        start: step_of("pilecoord", p.get("start").and_then(Value::as_f64).unwrap_or(1.0))?,
        prefix: str_param(p, "prefix").unwrap_or("").to_string(),
        height: None,
        tolerance: None,
    };
    Ok(json!({"rows": pilecoord(s, &handles, at, &n, bool_or(p, "label", false))?}))
}

#[derive(Default)]
struct PileCoordM {
    selection: SelectPhase,
    prefix: String,
    asking_prefix: bool,
    start: Option<i64>,
}

impl Interactive for PileCoordM {
    fn name(&self) -> &'static str {
        "PILECOORD"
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
        } else if self.start.is_none() {
            Prompt::new("Enter the first number", Accept::NUMBER).kw(&["Prefix"]).default("1")
        } else {
            Prompt::new("Specify the table's insertion point", Accept::POINT)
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
        let Some(start) = self.start else {
            match input {
                Input::Keyword(k) if k.eq_ignore_ascii_case("prefix") => self.asking_prefix = true,
                Input::Enter => self.start = Some(1),
                Input::Text(t) => match t.trim().parse::<f64>().ok().map(|v| step_of("pilecoord", v)) {
                    Some(Ok(v)) => self.start = Some(v),
                    _ => s.echo("Requires a whole number"),
                },
                _ => {}
            }
            return Ok(Step::Continue);
        };
        let Input::Point(at) = input else { return Ok(Step::Continue) };
        let handles = self.selection.picked.clone();
        let n = Numbering { start, prefix: self.prefix.clone(), height: None, tolerance: None };
        let rows = pilecoord(s, &handles, at, &n, false)?;
        s.echo(format!("Listed {rows} piles"));
        Ok(Step::Done)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use cadcraft_doc::EntityKind;
    use serde_json::json;

    use super::*;

    #[test]
    fn planbeam_draws_two_dashed_edges_about_the_axis() {
        let mut s = Session::new();
        let r = s.execute("planbeam", &json!({"from": [0, 0], "to": [6000, 0], "width": 300})).unwrap();
        assert_eq!(r["handles"].as_array().unwrap().len(), 2);
        let d = s.doc().unwrap();
        let mut ys: Vec<f64> = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Line(l) => Some(l.a.y),
                _ => None,
            })
            .collect();
        ys.sort_by(f64::total_cmp);
        assert_eq!(ys, [-150.0, 150.0]);
        assert!(d.model.iter().all(|e| e.common.linetype == "HIDDEN" && (e.common.ltscale - 1200.0).abs() < 1e-6));
        assert!(d.linetype("HIDDEN").is_some());
        assert!(s.execute("planbeam", &json!({"from": [0, 0], "to": [0, 0]})).is_err());
        assert!(s.execute("planbeam", &json!({"from": [0, 0], "to": [1, 0], "width": -1})).is_err());
    }

    #[test]
    fn planbeam_at_the_command_line_keeps_drawing_until_enter() {
        let mut s = Session::new();
        for input in ["PLANBEAM", "W", "200", "0,0", "0,5000", "0,5000", "4000,5000", ""] {
            s.cmdline(input).unwrap();
        }
        assert_eq!(s.doc().unwrap().model.iter().count(), 4);
        assert!(s.log.iter().any(|l| l.contains("Drew 2 beams")), "{:?}", s.log);
    }

    #[test]
    fn plancolumn_fills_a_column_on_every_axis_crossing() {
        let mut s = Session::new();
        let g = s.execute("axisgrid", &json!({"at": [0, 0], "x": "2*6000", "y": "5000"})).unwrap();
        assert_eq!(g["xAxes"], 3);
        // A beam on axis B: its edges cross the axes but make no columns.
        s.execute("planbeam", &json!({"from": [0, 5000], "to": [12000, 5000], "width": 300})).unwrap();
        let axes: Vec<String> = s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).map(|e| e.handle.hex()).collect();
        let r = s.execute("plancolumn", &json!({"handles": axes, "b": 300, "h": 400, "layer": "COT"})).unwrap();
        assert_eq!(r["columns"], 6);
        let d = s.doc().unwrap();
        let outlines: Vec<_> = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::LwPolyline(p) if e.common.layer == "COT" => Some(p.vertices.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(outlines.len(), 6);
        assert!(outlines.iter().any(|v| v[0].p == Vec2::new(5850.0, 4800.0)), "{outlines:?}");
        assert_eq!(d.model.iter().filter(|e| matches!(e.kind, EntityKind::Solid(_))).count(), 6);
    }

    #[test]
    fn plancolumn_at_the_command_line() {
        let mut s = Session::new();
        for input in ["PLANCOLUMN", "300x300", "0,0", "1000,0", ""] {
            s.cmdline(input).unwrap();
        }
        assert_eq!(s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::LwPolyline(_))).count(), 2);
        assert_eq!(column_size("300X400"), Some((300.0, 400.0)));
        assert_eq!(column_size("250"), Some((250.0, 250.0)));
        assert_eq!(column_size("0x400"), None);
        assert_eq!(column_size("1x2x3"), None);
    }

    #[test]
    fn pilecoord_tables_the_piles_in_reading_order() {
        let mut s = Session::new();
        // A plan in millimetres: whole-number coordinates.
        s.cmdline("(setvar \"INSUNITS\" 4)").unwrap();
        let mut hs = Vec::new();
        for c in [[1000.0, 0.0], [0.0, 2000.0], [0.0, 0.0]] {
            hs.push(s.execute("circle", &json!({"center": c, "radius": 150})).unwrap()["handle"].as_str().unwrap().to_string());
        }
        let r = s.execute("pilecoord", &json!({"handles": hs, "at": [5000, 0], "prefix": "C", "label": true})).unwrap();
        assert_eq!(r["rows"], 3);
        let d = s.doc().unwrap();
        let EntityKind::Table(t) = &d.model.iter().find(|e| matches!(e.kind, EntityKind::Table(_))).unwrap().kind else { panic!() };
        // Written as tall as PILENUM's numbers: 0.8 × the pile radius.
        assert!((t.text_height - 120.0).abs() < 1e-6, "{}", t.text_height);
        let text = format!("{t:?}");
        let (c1, c2, c3) = (text.find("\"C1\"").unwrap(), text.find("\"C2\"").unwrap(), text.find("\"C3\"").unwrap());
        assert!(c1 < c2 && c2 < c3);
        assert!(text.contains("\"2000\""), "{text}");
        // Columns fit their longest text ("2000": 4 characters 120 tall, plus margins).
        assert!(t.col_widths.iter().all(|w| *w >= 4.0 * 120.0 * 0.9), "{:?}", t.col_widths);
        assert_eq!(d.model.iter().filter(|e| matches!(e.kind, EntityKind::Text(_))).count(), 3);
    }

    #[test]
    fn hostile_plan_params_never_panic() {
        let mut s = Session::new();
        let junk = [
            json!(null),
            json!({"from": [0, 0], "to": [f64::MAX, f64::MAX]}),
            json!({"points": "x"}),
            json!({"points": [[0, 0]], "b": f64::MAX, "h": -1}),
            json!({"handles": ["zz"]}),
            json!({"at": [0, 0], "start": 1e300}),
        ];
        for id in ["planbeam", "plancolumn", "pilecoord"] {
            for p in &junk {
                let _ = s.execute(id, p);
            }
        }
    }
}
