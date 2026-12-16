//! The `beam` op: a beam seen from below the cut plane, its two side lines drawn hidden on the beam
//! layer; drawn by mark, its size comes from the schedule row and its label `D1 (220x400)` runs
//! along it.

use std::collections::BTreeSet;

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, VAlign};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::calc_schedule::mm_text;
use super::column::MARK_TEXT_MM;
use super::joins::line;
use super::member::{self, Member};
use super::ops::{Beam, Discipline};
use super::ramp::readable;
use super::tag::{self, read_tag};
use super::text::label;
use super::wall::VALID_TOL;
use super::{Build, Ctx, LIMIT, Role, invalid, plan, positive, units};
use crate::Result;

pub(crate) const KIND: &str = "beam";

/// A concept beam: where a beam may run, with no size; the engineer sizes it.
pub(crate) const CONCEPT_KIND: &str = "concept_beam";

/// The label along a concept beam.
const CONCEPT_LABEL: &str = "DẦM SƠ BỘ";

/// A concept beam whose line lies where its tag puts it.
pub(crate) struct ConceptBeam {
    pub id: String,
    pub plan: Option<String>,
    pub a: Vec2,
    pub b: Vec2,
}

/// A beam whose side lines lie where its tag puts them.
pub(crate) struct BeamRec {
    pub id: String,
    pub plan: Option<String>,
    pub a: Vec2,
    pub b: Vec2,
    pub width: f64,
    pub depth: f64,
    pub top: f64,
    pub mark: Option<String>,
}

impl Build for Beam {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let (a, b) = match self.path.as_slice() {
            [a, b] => (a.point("path")?, b.point("path")?),
            _ => return Err(invalid("`path` needs two different points")),
        };
        if a.dist(b) <= 0.0 {
            return Err(invalid("`path` needs two different points"));
        }
        if self.concept {
            return self.concept(cx, a, b);
        }
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), a)?;
        let structure = on.as_ref().is_some_and(|p| p.discipline == Discipline::Structure);
        let mark = self.mark.as_deref();
        member::one_source(self.width.is_some() || self.depth.is_some(), mark, structure, "width` and `depth")?;
        let (width, depth) = match (mark, self.width, self.depth) {
            (Some(m), ..) => match member::member_size(cx.doc, m, Member::Beam)?.0.as_slice() {
                [b, h] => (*b, *h),
                _ => return Err(invalid(format!("row `{m}` of the member schedule needs `b` and `h`"))),
            },
            (None, Some(width), Some(depth)) => (positive("width", width)?, positive("depth", depth)?),
            _ => return Err(invalid("a beam needs `width` and `depth`, or `mark`")),
        };
        let top = self.top.unwrap_or(0.0);
        if !(top.is_finite() && top.abs() <= LIMIT) {
            return Err(invalid(format!("`top` must be a number within ±{LIMIT:e}")));
        }
        let id = tag::new_id(self.id.as_deref(), "d", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "path": [[a.x, a.y], [b.x, b.y]],
            "width": width,
            "depth": depth,
            "top": top,
            "mark": mark,
        });
        let mut made = Vec::with_capacity(3);
        for (p, q) in sides(a, b, width) {
            made.push(cx.add_tagged(Role::Beam, line(p, q), KIND, &data)?);
        }
        if let Some(mark) = mark {
            // The label names the size in mm whatever the drawing's units.
            let size = format!("{mark} ({}x{})", mm_text(width / units::mm(cx.doc, 1.0)), mm_text(depth / units::mm(cx.doc, 1.0)));
            let u = b - a;
            let mut text = label(cx, a.mid(b), &size, units::mm(cx.doc, MARK_TEXT_MM), HAlign::Center, VAlign::Middle);
            text.rotation = readable(u.y.atan2(u.x));
            made.push(cx.add_tagged(Role::Mark, EntityKind::Text(text), KIND, &data)?);
        }
        cx.id = Some(id);
        Ok(made)
    }
}

impl Beam {
    /// One centre line on the concept layer and its label: no width, depth, mark or top, so the
    /// drawing claims no size nobody worked out.
    fn concept(&self, cx: &mut Ctx, a: Vec2, b: Vec2) -> Result<Vec<Handle>> {
        if self.width.is_some() || self.depth.is_some() || self.mark.is_some() || self.top.is_some() {
            return Err(invalid("a concept beam takes no `width`, `depth`, `mark` or `top`: it shows where a beam may run, not its size"));
        }
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), a)?;
        let id = tag::new_id(self.id.as_deref(), "cb", &tag::ids(cx.doc, CONCEPT_KIND), CONCEPT_KIND)?;
        let data = json!({"id": id, "plan": on.map(|p| p.id), "path": [[a.x, a.y], [b.x, b.y]], "concept": true});
        let ltscale = units::linetype_scale(cx.doc, cx.scale.k);
        let centre = cx.add_tagged(Role::Concept, line(a, b), CONCEPT_KIND, &data)?;
        cx.doc.modify_entity(centre, |e| e.common.ltscale = ltscale)?;
        let u = b - a;
        let mut text = label(cx, a.mid(b), CONCEPT_LABEL, units::mm(cx.doc, MARK_TEXT_MM), HAlign::Center, VAlign::Bottom);
        text.rotation = readable(u.y.atan2(u.x));
        let mark = cx.add_tagged(Role::Concept, EntityKind::Text(text), CONCEPT_KIND, &data)?;
        cx.id = Some(id);
        cx.facts.insert("engineering".into(), json!("CONCEPT_ONLY"));
        Ok(vec![centre, mark])
    }
}

/// The concept beams whose centre line lies where their tag puts it; the first of a repeated id wins.
pub(crate) fn concept_beams(doc: &Drawing) -> Vec<ConceptBeam> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Line(l) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != CONCEPT_KIND {
            continue;
        }
        let point = |v: &Value| Some(Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?));
        let path = data.get("path").and_then(Value::as_array);
        let Some((a, b)) = path.and_then(|p| match p.as_slice() {
            [a, b] => Some((point(a)?, point(b)?)),
            _ => None,
        }) else {
            continue;
        };
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        let (p, q) = (l.a.xy(), l.b.xy());
        let placed = (p.near(a, VALID_TOL) && q.near(b, VALID_TOL)) || (p.near(b, VALID_TOL) && q.near(a, VALID_TOL));
        if placed && seen.insert(id.to_string()) {
            out.push(ConceptBeam { id: id.to_string(), plan: data.get("plan").and_then(Value::as_str).map(str::to_string), a, b });
        }
    }
    out
}

/// The two side lines, `width / 2` either side of `a`-`b`.
fn sides(a: Vec2, b: Vec2, width: f64) -> [(Vec2, Vec2); 2] {
    let n = (b - a).normalized().perp() * (width / 2.0);
    [(a + n, b + n), (a - n, b - n)]
}

/// The beams with a side line where their tag puts it; the first of a repeated id wins.
pub(crate) fn beams(doc: &Drawing) -> Vec<BeamRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Line(l) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let Some(rec) = from_tag(&data) else { continue };
        let (p, q) = (l.a.xy(), l.b.xy());
        let placed = sides(rec.a, rec.b, rec.width)
            .iter()
            .any(|(s, t)| (p.near(*s, VALID_TOL) && q.near(*t, VALID_TOL)) || (p.near(*t, VALID_TOL) && q.near(*s, VALID_TOL)));
        if placed && !seen.contains(&rec.id) {
            seen.insert(rec.id.clone());
            out.push(rec);
        }
    }
    out
}

fn from_tag(data: &Value) -> Option<BeamRec> {
    let path = data.get("path")?.as_array()?;
    let point = |v: &Value| Some(Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?));
    let (a, b) = match path.as_slice() {
        [a, b] => (point(a)?, point(b)?),
        _ => return None,
    };
    let size = |k: &str| data.get(k).and_then(Value::as_f64).filter(|v| *v > 0.0 && *v <= LIMIT);
    if a.dist(b) <= 0.0 {
        return None;
    }
    Some(BeamRec {
        id: data.get("id")?.as_str()?.to_string(),
        plan: data.get("plan").and_then(Value::as_str).map(str::to_string),
        a,
        b,
        width: size("width")?,
        depth: size("depth")?,
        top: data.get("top").and_then(Value::as_f64).unwrap_or(0.0),
        mark: data.get("mark").and_then(Value::as_str).map(str::to_string),
    })
}
