//! Locating and plan detail tools, written from what each is for:
//!
//! - LOCATE: columns, piles and pile caps dimensioned to their nearest axes: an axis through a
//!   column to both its faces, an axis beside it to its near face and its width, a pile to its
//!   centre;
//! - TANKWALL: a tank's walls from its outline (their centre line, inside or outside face), both
//!   faces drawn and the concrete hatched between;
//! - COVERSLAB: precast cover slabs side by side on plan with their lifting hooks, and the
//!   section through one.

use cadcraft_doc::{Entity, EntityKind, Handle};
use cadcraft_geom::{Bounds2, PolyVertex, Polyline, Vec2};
use serde_json::{Value, json};

use super::detail::concrete_hatch;
use super::plan::{column_size, common_on, fmt_size, is_axis};
use super::{feed_selection, hex, locked, positive, sources};
use crate::cmd::helpers::{circle, lwpoly};
use crate::cmd::machines::{SelectPhase, number};
use crate::cmd::modify::offset_polyline;
use crate::cmd::{CommandSpec, bad, bool_or, point_param, str_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// Most axis lines LOCATE looks at.
const MAX_AXIS_LINES: usize = 5_000;
/// Most slabs in one COVERSLAB row.
const MAX_SLABS: usize = 1_000;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("locate", "Locate to Axes", run_locate)
            .alias(&["dvc", "dvp", "dvpc", "dinhvicot", "dinhvicoc", "dinhvidaicoc"])
            .menu(&["Tools", "Structural Quick Tools", "Locate to Axes"])
            .params("{handles?: [handle, ...] (columns, piles, pile caps), axes?: [handle, ...] (default: every axis line in the space), offset?: d (dimension lines from the object)} → {dims, skipped}")
            .interactive(|_| Ok(Box::new(LocateM::default()))),
        CommandSpec::new("tankwall", "Tank Walls", run_tankwall)
            .alias(&["vb", "vevachbe"])
            .menu(&["Tools", "Structural Quick Tools", "Tank Walls"])
            .params("{handles?: [handle, ...] (closed polylines), thickness?: 200, side?: \"center\" (default) | \"outside\" | \"inside\" (the outline is that face), hatch?: true} → {walls, skipped}")
            .interactive(|_| Ok(Box::new(TankWallM::default()))),
        CommandSpec::new("coverslab", "Cover Slabs", run_coverslab)
            .alias(&["vtd", "tamdan"])
            .menu(&["Tools", "Structural Quick Tools", "Cover Slabs"])
            .params("{at: [x,y] (bottom left), span?: 1000, width?: 500, thickness?: 80, count?: 1, joint?: 10, hooks?: true, section?: true, layer?: name} → {slabs, handles}")
            .interactive(|_| Ok(Box::new(CoverSlabM::default()))),
    ]
}

// ---------------------------------------------------------------------------------------------
// LOCATE

/// An axis line: vertical (`at` is its X) or horizontal (`at` is its Y).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    vertical: bool,
    at: f64,
}

/// The straight axis lines among `ents` that run along X or Y.
fn axes_from(ents: &[Entity]) -> Vec<Axis> {
    ents.iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => {
                let (a, b) = (l.a.xy(), l.b.xy());
                let len = a.dist(b);
                if !(len.is_finite() && len > 1e-9) {
                    None
                } else if (b.x - a.x).abs() <= len * 1e-6 {
                    Some(Axis { vertical: true, at: (a.x + b.x) / 2.0 })
                } else if (b.y - a.y).abs() <= len * 1e-6 {
                    Some(Axis { vertical: false, at: (a.y + b.y) / 2.0 })
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect()
}

/// The axis lines LOCATE measures from: those given, else every axis line in the space.
fn axes(s: &Session, given: Option<&[Handle]>) -> Result<Vec<Axis>> {
    let ents: Vec<Entity> = match given {
        Some(hs) => sources(s, "locate", hs)?,
        None => {
            let d = s.doc()?;
            let space = s.space();
            let mut v = Vec::new();
            for e in d.space(&space).into_iter().flat_map(|st| st.iter()) {
                let e: &Entity = e;
                if is_axis(e) {
                    v.push(e.clone());
                    if v.len() > MAX_AXIS_LINES {
                        return Err(bad("locate", "too many axis lines"));
                    }
                }
            }
            v
        }
    };
    Ok(axes_from(&ents))
}

/// What LOCATE measures to: a pile's centre (circle, block reference) or a column's faces.
#[derive(Clone, Copy, Debug)]
enum Spot {
    Centre(Vec2, f64),
    Faces(Bounds2),
}

fn spot(d: &cadcraft_doc::Drawing, e: &Entity) -> Option<Spot> {
    match &e.kind {
        EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => Some(Spot::Centre(c.center.xy(), c.radius)),
        EntityKind::Insert(i) => {
            let b = cadcraft_doc::entity_bounds(d, e, 0);
            let size = if b.is_empty() { 0.0 } else { b.width().max(b.height()) / 2.0 };
            Some(Spot::Centre(i.insert.xy(), size))
        }
        EntityKind::LwPolyline(p) if p.closed => {
            let b = cadcraft_doc::entity_bounds(d, e, 0);
            (!b.is_empty() && b.width() > 0.0 && b.height() > 0.0).then_some(Spot::Faces(b))
        }
        _ => None,
    }
}

/// The dimensions one object gets along one direction, as pairs of positions on that direction.
/// `axis`: the axis position; `lo..hi` the object's faces (equal for a centre).
fn spans(axis: f64, lo: f64, hi: f64) -> Vec<(f64, f64)> {
    let tol = (hi - lo).abs().max(1.0) * 1e-9;
    if (hi - lo).abs() <= tol {
        // A centre: the distance to the axis, when it is off it.
        return if (lo - axis).abs() > tol { vec![(axis.min(lo), axis.max(lo))] } else { Vec::new() };
    }
    if axis > lo + tol && axis < hi - tol {
        vec![(lo, axis), (axis, hi)]
    } else if axis <= lo + tol {
        if lo - axis > tol { vec![(axis, lo), (lo, hi)] } else { vec![(lo, hi)] }
    } else if axis - hi > tol {
        vec![(lo, hi), (hi, axis)]
    } else {
        vec![(lo, hi)]
    }
}

fn nearest(axes: &[Axis], vertical: bool, at: f64) -> Option<f64> {
    axes.iter().filter(|a| a.vertical == vertical).map(|a| a.at).min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
}

fn dim(s: &mut Session, p1: Vec2, p2: Vec2, at: Vec2, rotation: f64) -> Result<()> {
    let spec = crate::cmd::find_command("dimlinear").ok_or_else(|| EngineError::Other("the DIMLINEAR command is missing".into()))?;
    (spec.run)(s, &json!({"p1": [p1.x, p1.y], "p2": [p2.x, p2.y], "at": [at.x, at.y], "rotation": rotation}))?;
    Ok(())
}

fn locate(s: &mut Session, handles: &[Handle], given_axes: Option<&[Handle]>, offset: Option<f64>) -> Result<(usize, usize)> {
    if let Some(o) = offset
        && !(o.is_finite() && o > 0.0)
    {
        return Err(bad("locate", "the offset must be a positive number"));
    }
    let axes = axes(s, given_axes)?;
    if axes.is_empty() {
        return Err(bad("locate", "no axis lines found: draw the axes on an AXIS layer or in a CENTER linetype, or give `axes`"));
    }
    let spots: Vec<Option<Spot>> = {
        let d = s.doc()?;
        sources(s, "locate", handles)?.iter().map(|e| spot(d, e)).collect()
    };
    let (mut dims, mut skipped) = (0, 0);
    for sp in spots {
        let Some(sp) = sp else {
            skipped += 1;
            continue;
        };
        let (b, centre) = match sp {
            Spot::Centre(c, r) => (Bounds2 { min: Vec2::new(c.x - r, c.y - r), max: Vec2::new(c.x + r, c.y + r) }, Some(c)),
            Spot::Faces(b) => (b, None),
        };
        let size = b.width().max(b.height()).max(1e-6);
        let off = offset.unwrap_or(size * 0.75);
        let c = b.center();
        // Along X: dimension lines under the object; along Y: to its left.
        let (xlo, xhi, ylo, yhi) = match centre {
            Some(p) => (p.x, p.x, p.y, p.y),
            None => (b.min.x, b.max.x, b.min.y, b.max.y),
        };
        let mut any = false;
        if let Some(ax) = nearest(&axes, true, c.x) {
            let y = b.min.y - off;
            for (a, z) in spans(ax, xlo, xhi) {
                dim(s, Vec2::new(a, c.y), Vec2::new(z, c.y), Vec2::new((a + z) / 2.0, y), 0.0)?;
                dims += 1;
                any = true;
            }
        }
        if let Some(ay) = nearest(&axes, false, c.y) {
            let x = b.min.x - off;
            for (a, z) in spans(ay, ylo, yhi) {
                dim(s, Vec2::new(c.x, a), Vec2::new(c.x, z), Vec2::new(x, (a + z) / 2.0), 90.0)?;
                dims += 1;
                any = true;
            }
        }
        if !any {
            skipped += 1;
        }
    }
    Ok((dims, skipped))
}

fn handle_list(p: &Value, key: &str) -> Result<Option<Vec<Handle>>> {
    match p.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_array()
            .map(|a| a.iter().map(|h| h.as_str().and_then(Handle::parse_hex)).collect::<Option<Vec<_>>>())
            .and_then(|x| x)
            .map(Some)
            .ok_or_else(|| bad("locate", format!("`{key}` is a list of handles"))),
    }
}

fn run_locate(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let given = handle_list(p, "axes")?;
    let offset = p.get("offset").map(|v| v.as_f64().unwrap_or(f64::NAN));
    let (dims, skipped) = locate(s, &handles, given.as_deref(), offset)?;
    Ok(json!({"dims": dims, "skipped": skipped}))
}

#[derive(Default)]
struct LocateM {
    selection: SelectPhase,
}

impl LocateM {
    fn finish(&mut self, s: &mut Session) -> Result<Step> {
        let handles = self.selection.picked.clone();
        let (dims, skipped) = locate(s, &handles, None, None)?;
        s.echo(format!("Added {dims} locating dimensions"));
        if skipped > 0 {
            s.echo(format!("{skipped} objects were left: only columns (closed polylines), piles and blocks near an axis are located"));
        }
        Ok(Step::Done)
    }
}

impl Interactive for LocateM {
    fn name(&self) -> &'static str {
        "LOCATE"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        if self.selection.done { self.finish(s) } else { Ok(Step::Continue) }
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

// ---------------------------------------------------------------------------------------------
// TANKWALL

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Center,
    Outside,
    Inside,
}

impl Side {
    fn parse(t: &str) -> Option<Side> {
        match t.trim().to_ascii_lowercase().as_str() {
            "center" | "centre" | "c" => Some(Side::Center),
            "outside" | "out" | "o" => Some(Side::Outside),
            "inside" | "in" | "i" => Some(Side::Inside),
            _ => None,
        }
    }
}

fn area(vs: &[PolyVertex]) -> f64 {
    vs.iter().zip(vs.iter().cycle().skip(1)).map(|(a, b)| a.p.x * b.p.y - b.p.x * a.p.y).sum::<f64>().abs() / 2.0
}

/// The faces of a wall along closed outline `pl`: the new polylines to draw, and whether the
/// outline itself is one of the faces.
fn faces(pl: &Polyline, t: f64, side: Side) -> Option<(Vec<Vec<PolyVertex>>, bool)> {
    match side {
        Side::Center => {
            let a = offset_polyline(pl, t / 2.0)?;
            let b = offset_polyline(pl, -t / 2.0)?;
            Some((vec![a, b], false))
        }
        Side::Outside | Side::Inside => {
            let a = offset_polyline(pl, t)?;
            let b = offset_polyline(pl, -t)?;
            let (big, small) = if area(&a) >= area(&b) { (a, b) } else { (b, a) };
            Some((vec![if side == Side::Inside { big } else { small }], true))
        }
    }
}

fn tankwall(s: &mut Session, handles: &[Handle], t: f64, side: Side, hatch: bool) -> Result<(usize, usize)> {
    if !(t.is_finite() && t > 0.0) {
        return Err(bad("tankwall", "the thickness must be a positive number"));
    }
    let space = s.space();
    let (mut walls, mut skipped) = (0, 0);
    for e in sources(s, "tankwall", handles)? {
        let pl = match &e.kind {
            EntityKind::LwPolyline(p) if p.closed && p.vertices.len() >= 3 => Polyline { vertices: p.vertices.clone(), closed: true },
            _ => {
                skipped += 1;
                continue;
            }
        };
        if locked(s.doc()?, &e) {
            skipped += 1;
            continue;
        }
        let Some((new, keeps)) = faces(&pl, t, side) else {
            skipped += 1;
            continue;
        };
        let mut loops = if keeps { vec![e.handle] } else { Vec::new() };
        {
            let d = s.doc_mut()?;
            for vs in new {
                loops.push(d.add(&space, e.common.clone(), lwpoly(vs, true))?);
            }
        }
        if hatch {
            concrete_hatch(s, &loops, t, &e.common.layer)?;
        }
        walls += 1;
    }
    Ok((walls, skipped))
}

fn run_tankwall(s: &mut Session, p: &Value) -> Result<Value> {
    let handles = targets(s, p)?;
    let t = p.get("thickness").map_or(Some(200.0), Value::as_f64).unwrap_or(f64::NAN);
    let side = match str_param(p, "side") {
        None => Side::Center,
        Some(v) => Side::parse(v).ok_or_else(|| bad("tankwall", "`side` is \"center\", \"outside\" or \"inside\""))?,
    };
    let (walls, skipped) = tankwall(s, &handles, t, side, bool_or(p, "hatch", true))?;
    Ok(json!({"walls": walls, "skipped": skipped}))
}

#[derive(Default)]
struct TankWallM {
    selection: SelectPhase,
    thickness: Option<f64>,
}

impl Interactive for TankWallM {
    fn name(&self) -> &'static str {
        "TANKWALL"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.selection = SelectPhase::begin(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if !self.selection.done {
            self.selection.prompt()
        } else if self.thickness.is_none() {
            Prompt::new("Specify wall thickness", Accept::NUMBER).default("200")
        } else {
            Prompt::new("The outline is the wall's", Accept::TEXT).kw(&["Center", "Outside", "Inside"]).default("Center")
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if !self.selection.done {
            return Ok(feed_selection(&mut self.selection, s, &input)?.unwrap_or(Step::Continue));
        }
        let Some(t) = self.thickness else {
            match input {
                Input::Text(v) => match positive(&v) {
                    Some(t) => self.thickness = Some(t),
                    None => s.echo("Requires a positive number"),
                },
                Input::Enter => self.thickness = Some(200.0),
                _ => {}
            }
            return Ok(Step::Continue);
        };
        let side = match input {
            Input::Keyword(k) | Input::Text(k) => match Side::parse(&k) {
                Some(side) => side,
                None => return Ok(Step::Continue),
            },
            Input::Enter => Side::Center,
            _ => return Ok(Step::Continue),
        };
        let handles = self.selection.picked.clone();
        let (walls, skipped) = tankwall(s, &handles, t, side, true)?;
        s.echo(format!("Drew the walls of {walls} outlines"));
        if skipped > 0 {
            s.echo(format!("{skipped} objects were left: only closed polylines get walls"));
        }
        Ok(Step::Done)
    }
}

// ---------------------------------------------------------------------------------------------
// COVERSLAB

#[derive(Clone, Copy, Debug, PartialEq)]
struct Slab {
    /// Across the trench (the slab's length), along the row, thick.
    span: f64,
    width: f64,
    thickness: f64,
    count: usize,
    joint: f64,
}

const SLAB: Slab = Slab { span: 1000.0, width: 500.0, thickness: 80.0, count: 1, joint: 10.0 };

impl Slab {
    fn check(&self) -> Result<()> {
        if ![self.span, self.width, self.thickness].iter().all(|v| v.is_finite() && *v > 0.0) || !(self.joint.is_finite() && self.joint >= 0.0) {
            return Err(bad("coverslab", "the slab's sizes must be positive numbers"));
        }
        if self.count == 0 || self.count > MAX_SLABS {
            return Err(bad("coverslab", "a row has 1 to 1000 slabs"));
        }
        let run = (self.width + self.joint) * self.count as f64;
        if !(run.is_finite() && (self.span * 2.0).is_finite()) {
            return Err(bad("coverslab", "the row is too long"));
        }
        Ok(())
    }

    /// Lifting hooks a fifth of the span in from each end, on the slab's middle.
    fn hooks(&self) -> [f64; 2] {
        [self.span / 5.0, self.span * 4.0 / 5.0]
    }

    /// The plan (outlines and hooks), then the section's outline and hook bars.
    fn shapes(&self, at: Vec2, hooks: bool, section: bool) -> (Vec<EntityKind>, Vec<EntityKind>) {
        let mut plan = Vec::new();
        let r = self.width.min(self.span) / 20.0;
        for i in 0..self.count {
            let x = at.x + i as f64 * (self.width + self.joint);
            let c =
                [Vec2::new(x, at.y), Vec2::new(x + self.width, at.y), Vec2::new(x + self.width, at.y + self.span), Vec2::new(x, at.y + self.span)];
            plan.push(lwpoly(c.iter().map(|p| PolyVertex::new(*p)).collect(), true));
            if hooks {
                for h in self.hooks() {
                    plan.push(circle(Vec2::new(x + self.width / 2.0, at.y + h), r));
                }
            }
        }
        let mut cut = Vec::new();
        if section {
            // Under the plan, the span laid along X.
            let y = at.y - self.span * 0.3 - self.thickness;
            let c = [
                Vec2::new(at.x, y),
                Vec2::new(at.x + self.span, y),
                Vec2::new(at.x + self.span, y + self.thickness),
                Vec2::new(at.x, y + self.thickness),
            ];
            cut.push(lwpoly(c.iter().map(|p| PolyVertex::new(*p)).collect(), true));
            if hooks {
                let rise = self.thickness * 0.6;
                for h in self.hooks() {
                    let (x0, x1) = (at.x + h - r, at.x + h + r);
                    let (yb, yt) = (y + self.thickness * 0.3, y + self.thickness + rise);
                    cut.push(lwpoly(
                        vec![
                            PolyVertex::new(Vec2::new(x0, yb)),
                            PolyVertex::new(Vec2::new(x0, yt)),
                            PolyVertex::new(Vec2::new(x1, yt)),
                            PolyVertex::new(Vec2::new(x1, yb)),
                        ],
                        false,
                    ));
                }
            }
        }
        (plan, cut)
    }
}

fn coverslab(s: &mut Session, slab: &Slab, at: Vec2, hooks: bool, section: bool, layer: Option<&str>) -> Result<Vec<Handle>> {
    slab.check()?;
    let common = common_on(s, layer)?;
    let space = s.space();
    let (plan, cut) = slab.shapes(at, hooks, section);
    let mut out = Vec::new();
    let mut outline = None;
    {
        let d = s.doc_mut()?;
        for k in plan {
            out.push(d.add(&space, common.clone(), k)?);
        }
        for (i, k) in cut.into_iter().enumerate() {
            let h = d.add(&space, common.clone(), k)?;
            if i == 0 {
                outline = Some(h);
            }
            out.push(h);
        }
    }
    if let Some(o) = outline {
        concrete_hatch(s, &[o], slab.thickness, &common.layer)?;
    }
    Ok(out)
}

fn run_coverslab(s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad("coverslab", "`at` (the row's bottom left corner) is required"))?;
    let f = |k: &str, d: f64| p.get(k).map_or(Some(d), Value::as_f64).unwrap_or(f64::NAN);
    let count = match p.get("count") {
        None => 1,
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad("coverslab", "a row has 1 to 1000 slabs"))?,
    };
    let slab = Slab {
        span: f("span", SLAB.span),
        width: f("width", SLAB.width),
        thickness: f("thickness", SLAB.thickness),
        count,
        joint: f("joint", SLAB.joint),
    };
    let hs = coverslab(s, &slab, at, bool_or(p, "hooks", true), bool_or(p, "section", true), str_param(p, "layer"))?;
    Ok(json!({"slabs": slab.count, "handles": hex(&hs)}))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlabAsk {
    Size,
    Thickness,
    Count,
}

struct CoverSlabM {
    slab: Slab,
    asking: Option<SlabAsk>,
}

impl Default for CoverSlabM {
    fn default() -> Self {
        CoverSlabM { slab: SLAB, asking: None }
    }
}

impl Interactive for CoverSlabM {
    fn name(&self) -> &'static str {
        "COVERSLAB"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        let sl = &self.slab;
        match self.asking {
            Some(SlabAsk::Size) => Prompt::new("Enter the slab's span x width (e.g. 1000x500)", Accept::TEXT).default(format!(
                "{}x{}",
                fmt_size(sl.span),
                fmt_size(sl.width)
            )),
            Some(SlabAsk::Thickness) => Prompt::new("Specify slab thickness", Accept::NUMBER).default(fmt_size(sl.thickness)),
            Some(SlabAsk::Count) => Prompt::new("Enter the number of slabs", Accept::NUMBER).default(sl.count.to_string()),
            None => Prompt::new("Specify the row's bottom left corner", Accept::POINT).kw(&["Size", "Thickness", "Count"]),
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        if self.asking.is_some() || self.slab.check().is_err() {
            return Vec::new();
        }
        let (mut plan, cut) = self.slab.shapes(cursor, true, true);
        plan.extend(cut);
        plan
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
            let mut next = self.slab;
            let ok = match ask {
                SlabAsk::Size => column_size(&text).map(|(a, b)| {
                    next.span = a;
                    next.width = b;
                }),
                SlabAsk::Thickness => positive(&text).map(|t| next.thickness = t),
                SlabAsk::Count => number(&text).filter(|v| v.fract() == 0.0 && *v >= 1.0 && *v <= MAX_SLABS as f64).map(|v| next.count = v as usize),
            };
            match (ok, next.check()) {
                (Some(()), Ok(())) => {
                    self.slab = next;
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
                    "size" => Some(SlabAsk::Size),
                    "thickness" => Some(SlabAsk::Thickness),
                    "count" => Some(SlabAsk::Count),
                    _ => None,
                };
                Ok(Step::Continue)
            }
            Input::Point(p) => {
                coverslab(s, &self.slab, p, true, true, None)?;
                let n = self.slab.count;
                s.echo(format!("Drew {n} cover slabs"));
                Ok(Step::Done)
            }
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

#[cfg(test)]
#[path = "locate_tests.rs"]
mod tests;
