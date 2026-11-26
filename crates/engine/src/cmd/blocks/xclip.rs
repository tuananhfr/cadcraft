//! XCLIP: clip block references and xrefs to a boundary, as AutoCAD does. The boundary is kept on
//! the reference (in the block's own coordinates, so it follows every move, turn and scale) and
//! saved to DWG/DXF as AutoCAD's SPATIAL_FILTER; drawing, plotting, picking and extents show only
//! what lies inside it (outside it for an inverted clip). XCLIPFRAME shows the boundary.

use cadcraft_doc::{Drawing, EntityKind, Handle, XClip};
use cadcraft_geom::{Bounds2, PolyVertex, Vec2};
use serde_json::{Value, json};

use crate::cmd::helpers::{lwpoly, rect_vertices};
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::curves::handle_value;
use crate::cmd::{CommandSpec, bad, bool_or, point_value, points_param, str_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub(super) fn xclip_spec() -> CommandSpec {
    CommandSpec::new("xclip", "Clip Block Reference", run_xclip)
        .menu(&["Modify", "Clip", "Xref"])
        .params(
            "{handles?, mode?: new|on|off|delete|polyline|clipdepth, corners?: [[x,y],[x,y]] | points?: [[x,y]…] | object?: polyline, invert?: bool, front?, back?, remove?: bool} → {handles}",
        )
        .interactive(|_| Ok(Box::new(XclipM::default())))
}

/// The block references among `hs`.
fn references(d: &Drawing, hs: &[Handle]) -> Vec<Handle> {
    hs.iter().copied().filter(|h| d.entity(*h).is_some_and(|e| matches!(e.kind, EntityKind::Insert(_)))).collect()
}

/// The world-to-block transform of reference `h`: (inverse transform, block base point).
fn to_block(d: &Drawing, h: Handle) -> Option<cadcraft_geom::Mat3> {
    let e = d.entity(h)?;
    let EntityKind::Insert(ins) = &e.kind else { return None };
    let base = d.block(&ins.block).map(|b| b.base.xy()).unwrap_or_default();
    ins.transform(base).inverse()
}

/// A closed outline (world) from a polyline: its vertices, arcs flattened, open ends joined.
fn polyline_outline(d: &Drawing, h: Handle) -> Option<Vec<Vec2>> {
    let e = d.entity(h)?;
    match &e.kind {
        EntityKind::LwPolyline(p) => {
            let closed = cadcraft_doc::LwPolyline { closed: true, ..p.clone() };
            cadcraft_render::clip::boundary_polygon(&EntityKind::LwPolyline(closed))
        }
        EntityKind::Polyline3d(p) => {
            let mut c = p.clone();
            c.closed = true;
            cadcraft_render::clip::boundary_polygon(&EntityKind::Polyline3d(c))
        }
        _ => None,
    }
}

/// XCLIP: `{handles?, mode?, corners? | points? | object?, invert?, front?, back?, remove?}`.
pub(crate) fn run_xclip(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "xclip";
    let hs = references(s.doc()?, &targets(s, p)?);
    if hs.is_empty() {
        return Err(bad(cmd, "no block references selected"));
    }
    let mode = str_param(p, "mode").unwrap_or("new").trim().to_ascii_lowercase();
    let mut done = Vec::new();
    match mode.as_str() {
        "on" | "off" => {
            let on = mode == "on";
            for h in &hs {
                let mut changed = false;
                s.doc_mut()?.modify_entity(*h, |e| {
                    if let EntityKind::Insert(ins) = &mut e.kind
                        && let Some(c) = &mut ins.clip
                    {
                        c.enabled = on;
                        changed = true;
                    }
                })?;
                if changed {
                    done.push(*h);
                }
            }
        }
        "delete" => {
            for h in &hs {
                let mut changed = false;
                s.doc_mut()?.modify_entity(*h, |e| {
                    if let EntityKind::Insert(ins) = &mut e.kind {
                        changed = ins.clip.take().is_some();
                    }
                })?;
                if changed {
                    done.push(*h);
                }
            }
        }
        "polyline" => {
            let mut made = Vec::new();
            for h in &hs {
                let d = s.doc()?;
                let Some(EntityKind::Insert(ins)) = d.entity(*h).map(|e| &e.kind) else { continue };
                let Some(c) = &ins.clip else { continue };
                let base = d.block(&ins.block).map(|b| b.base.xy()).unwrap_or_default();
                let m = ins.transform(base);
                let vs: Vec<PolyVertex> = c.boundary.iter().map(|q| PolyVertex { p: m.apply(*q), ..PolyVertex::default() }).collect();
                made.push(s.add_entity(lwpoly(vs, true))?);
            }
            return Ok(json!({ "handles": made.iter().map(|h| h.hex()).collect::<Vec<_>>() }));
        }
        "clipdepth" => {
            let remove = bool_or(p, "remove", false);
            let front = p.get("front").and_then(Value::as_f64);
            let back = p.get("back").and_then(Value::as_f64);
            if !remove && front.is_none() && back.is_none() {
                return Err(bad(cmd, "pass `front`, `back` or `remove`"));
            }
            for h in &hs {
                let mut changed = false;
                s.doc_mut()?.modify_entity(*h, |e| {
                    if let EntityKind::Insert(ins) = &mut e.kind
                        && let Some(c) = &mut ins.clip
                    {
                        if remove {
                            (c.front, c.back) = (None, None);
                        }
                        if let Some(f) = front.filter(|f| f.is_finite()) {
                            c.front = Some(f);
                        }
                        if let Some(b) = back.filter(|b| b.is_finite()) {
                            c.back = Some(b);
                        }
                        changed = true;
                    }
                })?;
                if changed {
                    done.push(*h);
                }
            }
        }
        "new" => {
            // The boundary in world coordinates.
            let (outline, rect) = if let Some(c) = p.get("corners") {
                let pts: Vec<Vec2> = c.as_array().map(|a| a.iter().filter_map(point_value).collect()).unwrap_or_default();
                let [a, b] = pts.as_slice() else { return Err(bad(cmd, "`corners` must be two points")) };
                let r = Bounds2::new(*a, *b);
                (rect_vertices(r.min, r.max).into_iter().map(|v| v.p).collect::<Vec<_>>(), true)
            } else if let Some(pts) = points_param(p, "points") {
                (pts, false)
            } else if let Some(o) = p.get("object") {
                let h = handle_value(o).ok_or_else(|| bad(cmd, "`object` must be an object handle"))?;
                (polyline_outline(s.doc()?, h).ok_or_else(|| bad(cmd, "the clipping boundary must be a polyline with area"))?, false)
            } else {
                return Err(bad(cmd, "pass `corners`, `points` or `object`"));
            };
            let invert = bool_or(p, "invert", false);
            for h in &hs {
                let Some(inv) = to_block(s.doc()?, *h) else { continue };
                let local: Vec<Vec2> = outline.iter().map(|q| inv.apply(*q)).collect();
                let Some(mut c) = XClip::new(local) else { return Err(bad(cmd, "the clipping boundary has no area")) };
                // Two corners are enough when the rectangle is still upright in the block.
                c.rectangular = rect && c.boundary.len() == 4 && is_upright_rectangle(&c.boundary);
                c.inverted = invert;
                s.doc_mut()?.modify_entity(*h, |e| {
                    if let EntityKind::Insert(ins) = &mut e.kind {
                        ins.clip = Some(c);
                    }
                })?;
                done.push(*h);
            }
        }
        _ => return Err(bad(cmd, "mode must be new, on, off, delete, polyline or clipdepth")),
    }
    Ok(json!({ "handles": done.iter().map(|h| h.hex()).collect::<Vec<_>>() }))
}

/// Four corners of an axis-aligned rectangle.
fn is_upright_rectangle(pts: &[Vec2]) -> bool {
    let b = Bounds2::from_points(pts.iter().copied());
    let tol = 1e-9 * (1.0 + b.width().max(b.height()));
    pts.iter().all(|q| ((q.x - b.min.x).abs() < tol || (q.x - b.max.x).abs() < tol) && ((q.y - b.min.y).abs() < tol || (q.y - b.max.y).abs() < tol))
}

#[derive(Clone, Debug)]
enum Stage {
    Select(SelectPhase),
    /// "Enter clipping option [ON/OFF/Clipdepth/Delete/generate Polyline/New boundary] <New boundary>".
    Option,
    /// "Delete old boundary(s)? [Yes/No] <Yes>".
    DeleteOld,
    /// "Specify clipping boundary or select invert option [Select polyline/Polygonal/Rectangular/Invert clip] <Rectangular>".
    Boundary,
    Corner,
    Opposite(Vec2),
    Polygon(Vec<Vec2>),
    PickPolyline,
    /// Clip depth: front (true) or back plane.
    Depth(bool),
    DepthDistance(bool),
}

/// XCLIP typed at the command line.
pub(super) struct XclipM {
    stage: Stage,
    refs: Vec<Handle>,
    invert: bool,
}

impl Default for XclipM {
    fn default() -> Self {
        XclipM { stage: Stage::Select(SelectPhase::default()), refs: Vec::new(), invert: false }
    }
}

impl XclipM {
    fn run(&self, s: &mut Session, p: Value) -> Result<Value> {
        let mut p = p;
        if let Some(o) = p.as_object_mut() {
            o.insert("handles".into(), json!(self.refs.iter().map(|h| h.hex()).collect::<Vec<_>>()));
        }
        run_xclip(s, &p)
    }
    fn clipped(&self, s: &Session) -> bool {
        s.doc().ok().is_some_and(|d| self.refs.iter().any(|h| d.entity(*h).is_some_and(|e| matches!(&e.kind, EntityKind::Insert(i) if i.clip.is_some()))))
    }
    fn after_select(&mut self, s: &mut Session, hs: Vec<Handle>) -> Result<Step> {
        self.refs = s.doc().map(|d| references(d, &hs)).unwrap_or_default();
        if self.refs.is_empty() {
            s.echo("No block references selected.");
            return Ok(Step::Done);
        }
        self.stage = Stage::Option;
        Ok(Step::Continue)
    }
    fn new_boundary(&mut self, s: &Session) {
        self.stage = if self.clipped(s) { Stage::DeleteOld } else { Stage::Boundary };
    }
    fn finish(&mut self, s: &mut Session, p: Value) -> Result<Step> {
        let mut p = p;
        if let Some(o) = p.as_object_mut() {
            o.insert("mode".into(), json!("new"));
            o.insert("invert".into(), json!(self.invert));
        }
        self.run(s, p)?;
        Ok(Step::Done)
    }
}

impl Interactive for XclipM {
    fn name(&self) -> &'static str {
        "XCLIP"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        let sel = SelectPhase::begin(s);
        if sel.done {
            return self.after_select(s, sel.picked);
        }
        self.stage = Stage::Select(sel);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match &self.stage {
            Stage::Select(sel) => sel.prompt(),
            Stage::Option => Prompt::new("Enter clipping option", Accept::TEXT)
                .kw(&["ON", "OFF", "Clipdepth", "Delete", "generate Polyline", "New boundary"])
                .default("New boundary"),
            Stage::DeleteOld => Prompt::new("Delete old boundary(s)?", Accept::TEXT).kw(&["Yes", "No"]).default("Yes"),
            Stage::Boundary => Prompt::new("Specify clipping boundary or select invert option", Accept::POINT)
                .kw(&["Select polyline", "Polygonal", "Rectangular", "Invert clip"])
                .default("Rectangular"),
            Stage::Corner => Prompt::new("Specify first corner", Accept::POINT),
            Stage::Opposite(a) => {
                let mut pr = Prompt::new("Specify opposite corner", Accept::POINT);
                pr.base = Some(*a);
                pr.corner = true;
                pr
            }
            Stage::Polygon(pts) if pts.is_empty() => Prompt::new("Specify first point", Accept::POINT),
            Stage::Polygon(pts) => {
                let mut pr = Prompt::new("Specify next point", Accept::POINT).kw(&["Undo"]);
                pr.base = pts.last().copied();
                pr
            }
            Stage::PickPolyline => Prompt::new("Select polyline", Accept::SELECT),
            Stage::Depth(true) => Prompt::new("Specify front clip point", Accept::POINT).kw(&["Distance", "Remove"]),
            Stage::Depth(false) => Prompt::new("Specify back clip point", Accept::POINT).kw(&["Distance", "Remove"]),
            Stage::DepthDistance(_) => Prompt::new("Specify distance from boundary", Accept::NUMBER),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let key = match &i {
            Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase(),
            _ => String::new(),
        };
        match std::mem::replace(&mut self.stage, Stage::Option) {
            Stage::Select(mut sel) => match sel.feed(s, &i)? {
                SelOutcome::More => {
                    self.stage = Stage::Select(sel);
                    Ok(Step::Continue)
                }
                SelOutcome::Done(hs) => self.after_select(s, hs),
                SelOutcome::Empty => Ok(Step::Done),
            },
            Stage::Option => {
                let k = if matches!(i, Input::Enter) { "new boundary".to_string() } else { key };
                match k.as_str() {
                    "on" | "off" => {
                        self.run(s, json!({ "mode": k }))?;
                        Ok(Step::Done)
                    }
                    "delete" | "d" => {
                        self.run(s, json!({ "mode": "delete" }))?;
                        Ok(Step::Done)
                    }
                    "generate polyline" | "p" => {
                        let r = self.run(s, json!({ "mode": "polyline" }))?;
                        if r["handles"].as_array().is_none_or(Vec::is_empty) {
                            s.echo("No clipping boundary found.");
                        }
                        Ok(Step::Done)
                    }
                    "clipdepth" | "c" => {
                        if !self.clipped(s) {
                            s.echo("No clipping boundary found.");
                            return Ok(Step::Done);
                        }
                        self.stage = Stage::Depth(true);
                        Ok(Step::Continue)
                    }
                    "new boundary" | "n" => {
                        self.new_boundary(s);
                        Ok(Step::Continue)
                    }
                    _ => Err(EngineError::Other("Requires a point or option keyword.".into())),
                }
            }
            Stage::DeleteOld => match (&i, key.as_str()) {
                (Input::Enter, _) | (_, "yes" | "y") => {
                    self.stage = Stage::Boundary;
                    Ok(Step::Continue)
                }
                (_, "no" | "n") => Ok(Step::Done),
                _ => {
                    self.stage = Stage::DeleteOld;
                    Err(EngineError::Other("Requires a point or option keyword.".into()))
                }
            },
            Stage::Boundary => match (&i, key.as_str()) {
                (Input::Enter, _) | (_, "rectangular" | "r") => {
                    self.stage = Stage::Corner;
                    Ok(Step::Continue)
                }
                (Input::Point(a), _) => {
                    self.stage = Stage::Opposite(*a);
                    Ok(Step::Continue)
                }
                (_, "polygonal" | "p") => {
                    self.stage = Stage::Polygon(Vec::new());
                    Ok(Step::Continue)
                }
                (_, "select polyline" | "s") => {
                    self.stage = Stage::PickPolyline;
                    Ok(Step::Continue)
                }
                (_, "invert clip" | "i") => {
                    self.invert = !self.invert;
                    s.echo(if self.invert {
                        "Inside mode - Objects inside boundary will be hidden."
                    } else {
                        "Outside mode - Objects outside boundary will be hidden."
                    });
                    self.stage = Stage::Boundary;
                    Ok(Step::Continue)
                }
                _ => {
                    self.stage = Stage::Boundary;
                    Err(EngineError::Other("Requires a point or option keyword.".into()))
                }
            },
            Stage::Corner => match i {
                Input::Point(a) => {
                    self.stage = Stage::Opposite(a);
                    Ok(Step::Continue)
                }
                Input::Cancel => Ok(Step::Cancel),
                _ => {
                    self.stage = Stage::Corner;
                    Ok(Step::Continue)
                }
            },
            Stage::Opposite(a) => match i {
                Input::Point(b) => self.finish(s, json!({ "corners": [[a.x, a.y], [b.x, b.y]] })),
                Input::Cancel => Ok(Step::Cancel),
                _ => {
                    self.stage = Stage::Opposite(a);
                    Ok(Step::Continue)
                }
            },
            Stage::Polygon(mut pts) => match i {
                Input::Point(q) => {
                    if pts.len() < MAX_TYPED_POINTS {
                        pts.push(q);
                    }
                    self.stage = Stage::Polygon(pts);
                    Ok(Step::Continue)
                }
                Input::Keyword(_) | Input::Text(_) if key == "undo" || key == "u" => {
                    pts.pop();
                    self.stage = Stage::Polygon(pts);
                    Ok(Step::Continue)
                }
                Input::Enter if pts.len() >= 3 => {
                    let v: Vec<[f64; 2]> = pts.iter().map(|q| [q.x, q.y]).collect();
                    self.finish(s, json!({ "points": v }))
                }
                Input::Enter => {
                    s.echo("At least three points are needed.");
                    self.stage = Stage::Polygon(pts);
                    Ok(Step::Continue)
                }
                Input::Cancel => Ok(Step::Cancel),
                _ => {
                    self.stage = Stage::Polygon(pts);
                    Ok(Step::Continue)
                }
            },
            Stage::PickPolyline => {
                let h = match &i {
                    Input::Pick(hs) => hs.first().copied(),
                    Input::Point(q) => crate::cmd::curves::pick_at(s, *q),
                    Input::Enter | Input::Cancel => return Ok(Step::Cancel),
                    _ => None,
                };
                let Some(h) = h.filter(|h| s.doc().ok().and_then(|d| polyline_outline(d, *h)).is_some()) else {
                    s.echo("Select a polyline with area.");
                    self.stage = Stage::PickPolyline;
                    return Ok(Step::Continue);
                };
                self.finish(s, json!({ "object": h.hex() }))
            }
            Stage::Depth(front) => match (&i, key.as_str()) {
                (Input::Point(_), _) => self.depth(s, front, 0.0),
                (_, "distance" | "d") => {
                    self.stage = Stage::DepthDistance(front);
                    Ok(Step::Continue)
                }
                (_, "remove" | "r") => {
                    self.run(s, json!({ "mode": "clipdepth", "remove": true }))?;
                    Ok(Step::Done)
                }
                (Input::Enter, _) if !front => Ok(Step::Done),
                (Input::Enter, _) => {
                    self.stage = Stage::Depth(false);
                    Ok(Step::Continue)
                }
                _ => {
                    self.stage = Stage::Depth(front);
                    Err(EngineError::Other("Requires a point or option keyword.".into()))
                }
            },
            Stage::DepthDistance(front) => {
                let n = match &i {
                    Input::Text(t) | Input::Keyword(t) => crate::cmd::machines::number(t),
                    _ => None,
                };
                match n {
                    Some(v) => self.depth(s, front, v),
                    None if matches!(i, Input::Cancel) => Ok(Step::Cancel),
                    None => {
                        self.stage = Stage::DepthDistance(front);
                        Err(EngineError::Other("Requires a number.".into()))
                    }
                }
            }
        }
    }
    fn preview(&self, _s: &Session, c: Vec2) -> Vec<EntityKind> {
        match &self.stage {
            Stage::Opposite(a) => vec![lwpoly(rect_vertices(*a, c), true)],
            Stage::Polygon(pts) if !pts.is_empty() => {
                let vs: Vec<PolyVertex> = pts.iter().chain(std::iter::once(&c)).map(|q| PolyVertex { p: *q, ..PolyVertex::default() }).collect();
                vec![lwpoly(vs, true)]
            }
            _ => Vec::new(),
        }
    }
}

impl XclipM {
    fn depth(&mut self, s: &mut Session, front: bool, v: f64) -> Result<Step> {
        let key = if front { "front" } else { "back" };
        self.run(s, json!({ "mode": "clipdepth", key: v }))?;
        if front {
            self.stage = Stage::Depth(false);
            Ok(Step::Continue)
        } else {
            Ok(Step::Done)
        }
    }
}

/// Most points a typed polygonal boundary takes.
const MAX_TYPED_POINTS: usize = 10_000;
