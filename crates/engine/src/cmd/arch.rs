//! ARCH.APPLY: a batch of architectural drawing operations (grids, walls, openings, rooms,
//! dimensions, text and raw engine commands) applied as one command for agents. The batch is all
//! or nothing, and it is one undo step.

mod dims;
mod grid;
mod layers;
mod ops;
mod place;
mod raw;
mod tag;
mod text;

use std::sync::Arc;

use cadcraft_doc::{DimKind, Drawing, Entity, EntityKind, Handle, Space, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};
use serde::Deserialize;
use serde_json::{Value, json};

use layers::LayerNames;
pub(crate) use layers::{Layers, Role};
use ops::{Op, Opening, Pt, Raw, Room, Wall};

use super::{CommandSpec, bad};
use crate::undoctl::UndoCtl;
use crate::{EngineError, Result, Session, Snapshot};

const ID: &str = "arch.apply";

const PARAMS: &str = "{ops: [{op: grid|wall|opening|room|dims|text|raw, ...}] (1 to 500; all or nothing, one undo step), \
                      layers?: {grid?, wall?, door?, window?, room?, dims?, text?: layer name}}";

/// The most ops one batch takes.
const MAX_OPS: usize = 500;

/// The largest coordinate or size taken, in drawing units: anything bigger is a mistake, and it
/// would overflow the arithmetic that follows.
pub(crate) const LIMIT: f64 = 1e9;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(ID, "Architectural Batch", run).params(PARAMS)]
}

/// Something the batch did that the caller should know about; it never stops the batch.
pub(crate) struct Warning {
    pub code: &'static str,
    pub op: usize,
    pub message: String,
}

/// What a non-raw op builds on: the batch's copy of the drawing, the layers by role, the
/// batch's warnings and the op's index in the batch.
pub(crate) struct Ctx<'a> {
    pub doc: &'a mut Drawing,
    pub layers: &'a Layers,
    pub warnings: &'a mut Vec<Warning>,
    pub op: usize,
}

impl Ctx<'_> {
    /// Add `kind` to model space on the layer of `role`.
    pub(crate) fn add(&mut self, role: Role, kind: EntityKind) -> Result<Handle> {
        let common = self.layers.common(self.doc, role);
        Ok(self.doc.add(&Space::Model, common, kind)?)
    }

    pub(crate) fn warn(&mut self, code: &'static str, message: impl Into<String>) {
        self.warnings.push(Warning { code, op: self.op, message: message.into() });
    }
}

/// An op that draws into the batch's copy of the drawing; returns the objects it made.
pub(crate) trait Build {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>>;
}

impl Build for Wall {
    fn build(&self, _: &mut Ctx) -> Result<Vec<Handle>> {
        Err(not_yet("wall"))
    }
}

impl Build for Opening {
    fn build(&self, _: &mut Ctx) -> Result<Vec<Handle>> {
        Err(not_yet("opening"))
    }
}

impl Build for Room {
    fn build(&self, _: &mut Ctx) -> Result<Vec<Handle>> {
        Err(not_yet("room"))
    }
}

fn not_yet(op: &str) -> EngineError {
    invalid(format!("the `{op}` op is not yet supported"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    ops: Vec<Value>,
    #[serde(default)]
    layers: LayerNames,
}

fn parse(p: &Value) -> Result<(Vec<Op>, Layers)> {
    let params = Params::deserialize(p).map_err(|e| invalid(e.to_string()))?;
    if params.ops.is_empty() || params.ops.len() > MAX_OPS {
        return Err(invalid(format!("`ops` needs 1 to {MAX_OPS} operations")));
    }
    let ops = params.ops.iter().enumerate().map(|(i, v)| Op::deserialize(v).map_err(|e| invalid(format!("op {i}: {e}")))).collect::<Result<_>>()?;
    Ok((ops, Layers::new(&params.layers).map_err(invalid)?))
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let (ops, layers) = parse(p)?;
    let entry = Entry::take(s)?;
    let result = apply(s, &entry, &ops, &layers);
    entry.restore(s, result.is_err());
    result
}

/// The tab as the batch found it (Decision 3).
struct Entry {
    uid: u64,
    doc: Arc<Drawing>,
    selection: Vec<Handle>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    undo_ctl: UndoCtl,
}

impl Entry {
    fn take(s: &Session) -> Result<Self> {
        let st = s.state()?;
        Ok(Entry {
            uid: st.uid,
            doc: st.doc.clone(),
            selection: st.selection.clone(),
            undo: st.undo.clone(),
            redo: st.redo.clone(),
            undo_ctl: st.undo_ctl.clone(),
        })
    }

    /// Raw ops record undo steps of their own, but the batch is one step, recorded by `execute`
    /// for the whole command: the history goes back either way. A failed batch puts back the
    /// drawing and selection too.
    fn restore(self, s: &mut Session, failed: bool) {
        if failed && let Some(i) = s.docs.iter().position(|d| d.uid == self.uid) {
            s.active = i;
        }
        let Some(st) = s.docs.iter_mut().find(|d| d.uid == self.uid) else { return };
        st.undo = self.undo;
        st.redo = self.redo;
        st.undo_ctl = self.undo_ctl;
        if failed {
            st.doc = self.doc;
            st.selection = self.selection;
        }
    }
}

enum Step<'a> {
    Build(&'a dyn Build),
    Raw(&'a Raw),
}

fn step(op: &Op) -> Step<'_> {
    match op {
        Op::Grid(o) => Step::Build(o),
        Op::Wall(o) => Step::Build(o),
        Op::Opening(o) => Step::Build(o),
        Op::Room(o) => Step::Build(o),
        Op::Dims(o) => Step::Build(o),
        Op::Text(o) => Step::Build(o),
        Op::Raw(o) => Step::Raw(o),
    }
}

fn apply(s: &mut Session, entry: &Entry, ops: &[Op], layers: &Layers) -> Result<Value> {
    let mut warnings: Vec<Warning> = units_warning(&entry.doc).into_iter().collect();
    // Built ops go into one copy of the drawing; it is put in place before a raw op so the raw
    // command sees them, and at the end.
    let mut work: Option<Drawing> = None;
    let mut results = Vec::with_capacity(ops.len());
    let mut created = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let handles = match step(op) {
            Step::Build(b) => {
                if work.is_none() {
                    work = Some(tab(s, entry.uid)?.doc.as_ref().clone());
                }
                let Some(doc) = work.as_mut() else { return Err(EngineError::NoDocument) };
                let mut cx = Ctx { doc, layers, warnings: &mut warnings, op: i };
                b.build(&mut cx).map_err(|e| failed(i, op, e))?
            }
            Step::Raw(raw) => {
                if let Some(d) = work.take() {
                    tab_mut(s, entry.uid)?.doc = Arc::new(d);
                }
                let handles = raw::run(s, raw).map_err(|e| failed(i, op, e))?;
                if s.state()?.uid != entry.uid {
                    return Err(failed(i, op, invalid("the command switched to another drawing")));
                }
                handles
            }
        };
        let mut result = json!({"op": op.name(), "handles": handles.iter().map(|h| h.hex()).collect::<Vec<_>>()});
        if let Some(id) = op.id() {
            result["id"] = json!(id);
        }
        results.push(result);
        created.extend(handles);
    }
    let st = tab_mut(s, entry.uid)?;
    if let Some(d) = work.take() {
        st.doc = Arc::new(d);
    }
    // A raw command may have made another layer current; the batch leaves CLAYER as it was.
    let clayer = entry.doc.header.str("CLAYER", "0");
    if st.doc.header.str("CLAYER", "0") != clayer {
        Arc::make_mut(&mut st.doc).header.set_str("CLAYER", &clayer);
    }
    let bbox = created.iter().filter_map(|h| st.doc.entity(*h)).fold(Bounds2::EMPTY, |b, e| b.union(&covers(&st.doc, e)));
    Ok(json!({
        "ops": results,
        "bbox": if bbox.is_empty() { Value::Null } else { json!([[bbox.min.x, bbox.min.y], [bbox.max.x, bbox.max.y]]) },
        "warnings": warnings.iter().map(|w| json!({"code": w.code, "op": w.op, "message": w.message})).collect::<Vec<_>>(),
        // `drawing.check` over `bbox` fills this in once that command exists.
        "check": {"findings": [], "checked": 0},
    }))
}

fn tab(s: &Session, uid: u64) -> Result<&crate::DocState> {
    s.docs.iter().find(|d| d.uid == uid).ok_or(EngineError::NoDocument)
}

fn tab_mut(s: &mut Session, uid: u64) -> Result<&mut crate::DocState> {
    s.docs.iter_mut().find(|d| d.uid == uid).ok_or(EngineError::NoDocument)
}

/// What an entity covers. A dimension has no geometry of its own until it is drawn, so it
/// covers its definition points and the ends of its dimension line.
fn covers(d: &Drawing, e: &Entity) -> Bounds2 {
    match &e.kind {
        EntityKind::Dimension(dm) => {
            let (p1, p2, at) = (dm.p13.xy(), dm.p14.xy(), dm.defpt.xy());
            let mut b = Bounds2::from_points([p1, p2, at]);
            if let DimKind::Linear { rotation } = dm.kind {
                let along = Vec2::from_angle(rotation);
                b.add(at + along * (p1 - at).dot(along));
                b.add(at + along * (p2 - at).dot(along));
            }
            b
        }
        _ => entity_bounds(d, e, 0),
    }
}

/// A unitless drawing (INSUNITS 0) is drawn on as millimetres; the caller hears how sure that is.
fn units_warning(d: &Drawing) -> Option<Warning> {
    if d.header.i64("INSUNITS", 0) != 0 {
        return None;
    }
    let ext = d.extents(&Space::Model);
    let message = if ext.is_empty() {
        "The drawing has no units (INSUNITS 0) and is empty; values are taken as millimetres."
    } else if ext.width().max(ext.height()) >= 1000.0 {
        "The drawing has no units (INSUNITS 0); its size suggests millimetres, so values are taken as millimetres."
    } else {
        "The drawing has no units (INSUNITS 0) and is under 1000 units across, so its units are unknown; values are taken \
         as millimetres. Ask the user which units the drawing uses."
    };
    Some(Warning { code: "UNITS_ASSUMED", op: 0, message: message.into() })
}

/// Name the failing op; the batch has been undone by the time the caller reads this.
fn failed(i: usize, op: &Op, e: EngineError) -> EngineError {
    let why = match e {
        EngineError::BadParams { cmd, msg } if cmd == ID => msg,
        other => other.to_string(),
    };
    invalid(format!("op {i} ({}) failed, nothing was drawn: {why}", op.name()))
}

pub(crate) fn invalid(msg: impl Into<String>) -> EngineError {
    bad(ID, msg)
}

/// A point within [`LIMIT`].
pub(crate) fn point(field: &str, [x, y]: Pt) -> Result<Vec2> {
    if x.is_finite() && y.is_finite() && x.abs() <= LIMIT && y.abs() <= LIMIT {
        Ok(Vec2::new(x, y))
    } else {
        Err(invalid(format!("`{field}` holds a point beyond ±{LIMIT:e}")))
    }
}

pub(crate) fn positive(field: &str, v: f64) -> Result<f64> {
    if v.is_finite() && v > 0.0 && v <= LIMIT { Ok(v) } else { Err(invalid(format!("`{field}` must be a positive number up to {LIMIT:e}"))) }
}

pub(crate) fn non_negative(field: &str, v: f64) -> Result<f64> {
    if (0.0..=LIMIT).contains(&v) { Ok(v) } else { Err(invalid(format!("`{field}` must be zero or a positive number up to {LIMIT:e}"))) }
}
