//! MEP points and runs (design §6.2): symbols and runs on the layer of their system. On water and
//! electrical plans a run names its schedule row and is labelled from it, and free labels are
//! refused: sizes there are UbotBuild's data, which the AI may only copy from a row.

use std::collections::BTreeSet;

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, Hatch, HatchLoop, LwPolyline, VAlign};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Map, Value, json};

use super::calc_schedule::{self, RowRec};
use super::fixture::{symbol_block, tag_point};
use super::ops::{Discipline, MepPoint, MepRun, MepSystem, ScheduleKind};
use super::plan::{self, PlanRec};
use super::ramp::readable;
use super::schedule::natural;
use super::tag::{self, read_tag};
use super::text::{label as text_label, line};
use super::wall::VALID_TOL;
use super::{Build, Ctx, LIMIT, Role, invalid, units};
use crate::Result;
use crate::cmd::blocks;

pub(crate) const POINT_KIND: &str = "mep_point";
pub(crate) const RUN_KIND: &str = "mep_run";

/// A point's `ref` and `label` text: height and offset from the insertion point.
const POINT_TEXT_MM: f64 = 200.0;
const POINT_TEXT_OFFSET_MM: f64 = 250.0;
/// How far below the `ref` a point's `label` stands.
const POINT_LINE_MM: f64 = 300.0;
const LABEL_CHARS: usize = 64;

/// A run label's height and its distance from the line.
const RUN_TEXT_MM: f64 = 200.0;
const RUN_TEXT_GAP_MM: f64 = 150.0;
/// A drain's flow arrow: length and half width.
const ARROW_MM: f64 = 200.0;
const ARROW_HALF_MM: f64 = 70.0;

/// Most points one run takes.
const MAX_RUN_POINTS: usize = 1000;

impl MepSystem {
    pub(crate) const ALL: [MepSystem; 6] =
        [MepSystem::Cold, MepSystem::Hot, MepSystem::Drain, MepSystem::Vent, MepSystem::Lighting, MepSystem::Power];

    pub(crate) fn role(self) -> Role {
        match self {
            MepSystem::Cold => Role::WaterCold,
            MepSystem::Hot => Role::WaterHot,
            MepSystem::Drain => Role::Drain,
            MepSystem::Vent => Role::Vent,
            MepSystem::Lighting => Role::Lighting,
            MepSystem::Power => Role::Power,
        }
    }

    fn discipline(self) -> Discipline {
        match self {
            MepSystem::Cold | MepSystem::Hot | MepSystem::Drain | MepSystem::Vent => Discipline::Water,
            MepSystem::Lighting | MepSystem::Power => Discipline::Electrical,
        }
    }
}

/// The water or electrical plan the object is on, with its system checked against it; `None` on
/// any other plan, where MEP is only sketched.
fn discipline_plan(on: Option<&PlanRec>, system: MepSystem) -> Result<Option<&PlanRec>> {
    let Some(p) = on.filter(|p| matches!(p.discipline, Discipline::Water | Discipline::Electrical)) else { return Ok(None) };
    if system.discipline() != p.discipline {
        return Err(invalid(format!("system `{}` does not go on a {} plan", system.name(), p.discipline.name())));
    }
    Ok(Some(p))
}

impl Build for MepPoint {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let angle = self.angle.unwrap_or(0.0);
        if !(angle.is_finite() && angle.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a number of degrees"));
        }
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), at)?;
        if discipline_plan(on.as_ref(), self.system)?.is_some() && self.label.is_some() {
            return Err(invalid("free labels are not allowed on water and electrical plans; use `ref`"));
        }
        let reference = self.reference.as_deref().map(|r| line("ref", r)).transpose()?;
        let free = self.label.as_deref().map(|l| line("label", l)).transpose()?;
        if free.is_some_and(|l| l.chars().count() > LABEL_CHARS) {
            return Err(invalid(format!("`label` is longer than {LABEL_CHARS} characters")));
        }
        let symbol = self.symbol.trim();
        let (blk, scale) = symbol_block(cx, symbol)?;
        let id = tag::new_id(self.id.as_deref(), "e", &tag::ids(cx.doc, POINT_KIND), POINT_KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "system": self.system.name(),
            "symbol": symbol,
            "at": [at.x, at.y],
            "angle": angle,
            "ref": reference,
            "label": free,
        });
        let role = self.system.role();
        let reference_block = blocks::reference(&blk, at, Vec2::new(scale, scale), angle.to_radians(), None, &Map::new());
        let mut made = vec![cx.add_tagged(role, EntityKind::Insert(reference_block), POINT_KIND, &data)?];
        let height = units::mm(cx.doc, POINT_TEXT_MM);
        let offset = units::mm(cx.doc, POINT_TEXT_OFFSET_MM);
        let mut corner = at + Vec2::new(offset, offset);
        for value in [reference, free].into_iter().flatten() {
            let t = text_label(cx, corner, value, height, HAlign::Left, VAlign::Baseline);
            made.push(cx.add_tagged(role, EntityKind::Text(t), POINT_KIND, &data)?);
            corner.y -= units::mm(cx.doc, POINT_LINE_MM);
        }
        cx.id = Some(id);
        Ok(made)
    }
}

impl Build for MepRun {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        if self.path.len() > MAX_RUN_POINTS {
            return Err(invalid(format!("`path` takes at most {MAX_RUN_POINTS} points")));
        }
        let path = self.path.iter().map(|l| l.point("path")).collect::<Result<Vec<_>>>()?;
        let segments: Vec<(Vec2, Vec2)> = path.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).filter(|(a, b)| a.dist(*b) > 0.0).collect();
        let Some(&(a0, b0)) = segments.iter().max_by(|p, q| p.0.dist(p.1).total_cmp(&q.0.dist(q.1))) else {
            return Err(invalid("`path` needs at least two different points"));
        };
        let first = path.first().copied().unwrap_or_default();
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), first)?;
        let reference = self.reference.as_deref().map(|r| line("ref", r)).transpose()?;
        let row = match discipline_plan(on.as_ref(), self.system)? {
            Some(p) => {
                let table = if p.discipline == Discipline::Water { ScheduleKind::Water } else { ScheduleKind::Electrical };
                let r = reference.ok_or_else(|| invalid(format!("a run on a {} plan needs `ref`", p.discipline.name())))?;
                let row = row_of(cx, table, p, r)?;
                let system = row.cells.get("system").and_then(|v| v.as_str()).unwrap_or_default();
                if system != self.system.name() {
                    return Err(invalid(format!("ref `{r}` is a {system} row, not {}", self.system.name())));
                }
                Some((r, row))
            }
            None => None,
        };
        let id = tag::new_id(self.id.as_deref(), "o", &tag::ids(cx.doc, RUN_KIND), RUN_KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "system": self.system.name(),
            "path": path.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "ref": reference,
        });
        let role = self.system.role();
        let polyline = EntityKind::LwPolyline(LwPolyline {
            vertices: path.iter().copied().map(PolyVertex::new).collect(),
            closed: false,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        });
        let mut made = vec![cx.add_tagged(role, polyline, RUN_KIND, &data)?];
        if let Some((key, row)) = row {
            let u = (b0 - a0).normalized();
            let mid = a0.mid(b0);
            let rotation = readable(u.y.atan2(u.x));
            let up = Vec2::new(-rotation.sin(), rotation.cos());
            let value = format!("{key} — {}", row.cells.get("label").and_then(|v| v.as_str()).unwrap_or_default());
            let at = mid + up * units::mm(cx.doc, RUN_TEXT_GAP_MM);
            let mut t = text_label(cx, at, &value, units::mm(cx.doc, RUN_TEXT_MM), HAlign::Center, VAlign::Bottom);
            t.rotation = rotation;
            made.push(cx.add_tagged(role, EntityKind::Text(t), RUN_KIND, &data)?);
            if self.system == MepSystem::Drain {
                made.push(cx.add_tagged(role, flow_arrow(mid, u, units::mm(cx.doc, ARROW_MM), units::mm(cx.doc, ARROW_HALF_MM)), RUN_KIND, &data)?);
            }
        }
        cx.id = Some(id);
        Ok(made)
    }
}

/// Row `key` of plan `p`'s `table` schedule.
fn row_of(cx: &Ctx, table: ScheduleKind, p: &PlanRec, key: &str) -> Result<RowRec> {
    let mut rows = calc_schedule::rows_of_plan(cx.doc, table, &p.id);
    if rows.is_empty() {
        return Err(invalid(format!("there is no {} schedule on plan `{}`; draw it with cad_schedule first", table.name(), p.id)));
    }
    rows.remove(key).ok_or_else(|| {
        let mut keys: Vec<&str> = rows.keys().map(String::as_str).collect();
        keys.sort_by(|a, b| natural(a, b));
        invalid(format!("ref `{key}` is not in the {} schedule; the keys there are {}", table.name(), keys.join(", ")))
    })
}

/// A solid triangle centred on `at`, pointing along `u`.
fn flow_arrow(at: Vec2, u: Vec2, length: f64, half: f64) -> EntityKind {
    let n = u.perp() * half;
    let tip = at + u * (length / 2.0);
    let back = at - u * (length / 2.0);
    EntityKind::Hatch(Hatch {
        pattern: "SOLID".into(),
        solid: true,
        loops: vec![HatchLoop { vertices: [tip, back + n, back - n].into_iter().map(PolyVertex::new).collect(), outer: true, sources: Vec::new() }],
        scale: 1.0,
        angle: 0.0,
        associative: false,
        style: 0,
        elevation: 0.0,
        gradient: None,
        origin: Vec2::ZERO,
        background: None,
        pattern_lines: Vec::new(),
    })
}

/// An MEP point whose INSERT stands where its tag puts it.
pub(crate) struct PointRec {
    pub plan: Option<String>,
    pub at: Vec2,
    pub symbol: String,
    pub system: MepSystem,
}

/// An MEP run whose polyline lies where its tag puts it.
pub(crate) struct RunRec {
    pub plan: Option<String>,
    pub first: Vec2,
    pub system: MepSystem,
}

fn system_of(data: &Value) -> Option<MepSystem> {
    serde_json::from_value(data.get("system")?.clone()).ok()
}

/// The MEP points whose INSERT stands where their tag puts it; the first of a repeated id wins.
pub(crate) fn points(doc: &Drawing) -> Vec<PointRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Insert(i) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != POINT_KIND {
            continue;
        }
        let (Some(id), Some(at), Some(symbol), Some(system)) =
            (data.get("id").and_then(Value::as_str), tag_point(&data, "at"), data.get("symbol").and_then(Value::as_str), system_of(&data))
        else {
            continue;
        };
        if i.insert.xy().near(at, VALID_TOL) && seen.insert(id.to_string()) {
            out.push(PointRec { plan: data.get("plan").and_then(Value::as_str).map(str::to_string), at, symbol: symbol.to_string(), system });
        }
    }
    out
}

/// The MEP runs whose polyline lies where their tag puts it; the first of a repeated id wins.
pub(crate) fn runs(doc: &Drawing) -> Vec<RunRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != RUN_KIND {
            continue;
        }
        let (Some(id), Some(system), Some(path)) =
            (data.get("id").and_then(Value::as_str), system_of(&data), data.get("path").and_then(Value::as_array))
        else {
            continue;
        };
        let path: Option<Vec<Vec2>> = path.iter().map(|v| Some(Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?))).collect();
        let Some(path) = path else { continue };
        let placed = p.vertices.len() == path.len() && p.vertices.iter().zip(&path).all(|(v, w)| v.p.near(*w, VALID_TOL));
        if let (true, Some(first)) = (placed, path.first().copied())
            && seen.insert(id.to_string())
        {
            out.push(RunRec { plan: data.get("plan").and_then(Value::as_str).map(str::to_string), first, system });
        }
    }
    out
}
