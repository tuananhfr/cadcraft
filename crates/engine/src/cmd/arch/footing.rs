//! The `footing` op: a pad footing on a structure plan, its outline `B × L` and a cross
//! at its centre on the footing layer and its mark beside it, all sized by its mark's schedule row.

use std::collections::BTreeSet;

use cadcraft_doc::{Drawing, EntityKind, Handle, LwPolyline};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

use super::column::{mark_text, outline_of};
use super::joins::line;
use super::member::{self, Member};
use super::ops::{ColumnShape, Discipline, Footing};
use super::tag::{self, read_tag};
use super::wall::VALID_TOL;
use super::{Build, Ctx, LIMIT, Role, invalid, plan, units};
use crate::Result;

pub(crate) const KIND: &str = "footing";

const CROSS_MM: f64 = 300.0;

/// A footing whose outline lies where its tag puts it.
pub(crate) struct FootingRec {
    pub id: String,
    pub plan: Option<String>,
    pub at: Vec2,
    pub outline: Vec<Vec2>,
    pub depth: f64,
    pub top: f64,
    pub mark: String,
}

impl Build for Footing {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), at)?
            .filter(|p| p.discipline == Discipline::Structure)
            .ok_or_else(|| invalid("a footing goes on a structure plan"))?;
        let angle = self.angle.unwrap_or(0.0);
        if !(angle.is_finite() && angle.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a number of degrees"));
        }
        let top = self.top.unwrap_or(0.0);
        if !(top.is_finite() && top.abs() <= LIMIT) {
            return Err(invalid(format!("`top` must be a number within ±{LIMIT:e}")));
        }
        let (b, l, depth) = match member::member_size(cx.doc, &self.mark, Member::Footing)?.0.as_slice() {
            [b, l, h] => (*b, *l, *h),
            _ => return Err(invalid(format!("row `{}` of the member schedule needs `B`, `L` and `H`", self.mark))),
        };
        let id = tag::new_id(self.id.as_deref(), "m", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.id,
            "at": [at.x, at.y],
            "angle": angle,
            "mark": self.mark,
            "size": [b, l],
            "depth": depth,
            "top": top,
        });
        let outline = outline_of(ColumnShape::Rect, at, &[b, l], angle);
        let edge = EntityKind::LwPolyline(LwPolyline {
            vertices: outline.iter().copied().map(PolyVertex::new).collect(),
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        });
        let mut made = vec![cx.add_tagged(Role::Footing, edge, KIND, &data)?];
        let half = units::mm(cx.doc, CROSS_MM) / 2.0;
        let along = Vec2::polar(Vec2::ZERO, half, angle.to_radians());
        for arm in [along, along.perp()] {
            made.push(cx.add_tagged(Role::Footing, line(at - arm, at + arm), KIND, &data)?);
        }
        made.push(mark_text(cx, &outline, &self.mark, KIND, &data)?);
        cx.id = Some(id);
        Ok(made)
    }
}

/// The footings whose outline lies where their tag puts it; the first of a repeated id wins.
pub(crate) fn footings(doc: &Drawing) -> Vec<FootingRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let Some(rec) = from_tag(&data) else { continue };
        let placed = p.closed && p.vertices.len() == rec.outline.len() && p.vertices.iter().zip(&rec.outline).all(|(v, w)| v.p.near(*w, VALID_TOL));
        if placed && seen.insert(rec.id.clone()) {
            out.push(rec);
        }
    }
    out
}

fn from_tag(data: &Value) -> Option<FootingRec> {
    let at = data.get("at")?;
    let at = Vec2::new(at.get(0)?.as_f64()?, at.get(1)?.as_f64()?);
    let length = |v: &Value| v.as_f64().filter(|v| *v > 0.0 && *v <= LIMIT);
    let size: Vec<f64> = data.get("size")?.as_array()?.iter().map(length).collect::<Option<_>>()?;
    let [b, l] = size.as_slice() else { return None };
    let angle = data.get("angle").and_then(Value::as_f64).unwrap_or(0.0);
    Some(FootingRec {
        id: data.get("id")?.as_str()?.to_string(),
        plan: data.get("plan").and_then(Value::as_str).map(str::to_string),
        outline: outline_of(ColumnShape::Rect, at, &[*b, *l], angle),
        at,
        depth: length(data.get("depth")?)?,
        top: data.get("top").and_then(Value::as_f64).unwrap_or(0.0),
        mark: data.get("mark")?.as_str()?.to_string(),
    })
}
