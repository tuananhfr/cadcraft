//! Sections and elevations drawn from the tagged plans (design §4.3): a 2.5D model of the building,
//! projected onto a vertical plane with exact hidden-line removal.

mod annotate;
mod emit;
mod hidden;
mod model;
mod project;
mod stairs;

use cadcraft_doc::{Drawing, Handle};
use serde_json::{Value, json};

use super::ops::{Discipline, Look, Section};
use super::tag::{self, read_tag};
use super::{Build, Ctx, LIMIT, invalid, plan, positive};
use crate::Result;
use project::Frame;

pub(crate) const KIND: &str = "section";

/// The kind of a section's mark on its plan, erased with the section it marks.
const MARK_KIND: &str = "section_mark";

/// Sections and elevations share their ids.
const ELEVATION_KIND: &str = "elevation";

impl Build for Section {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let on = plan::plans(cx.doc).remove(&self.plan).ok_or_else(|| invalid(format!("there is no plan `{}` in the drawing", self.plan)))?;
        let (a, b) = (self.cut[0].point("cut")?, self.cut[1].point("cut")?);
        if a == b {
            return Err(invalid("`cut` needs two different points"));
        }
        let at = self.at.point("at")?;
        let depth = self.depth.map(|d| positive("depth", d)).transpose()?;
        let ground = match self.ground {
            Some(g) if g.is_finite() && g.abs() <= LIMIT => g,
            Some(_) => return Err(invalid(format!("`ground` must be a number within ±{LIMIT:e}"))),
            None => lowest_arch_level(cx.doc),
        };
        let mut taken = tag::ids(cx.doc, KIND);
        taken.extend(tag::ids(cx.doc, ELEVATION_KIND));
        if self.replace
            && let Some(id) = self.id.as_deref()
            && taken.remove(id)
        {
            erase(cx.doc, id);
        }
        let id = tag::new_id(self.id.as_deref(), "mc", &taken, KIND)?;

        let building = model::building(cx.doc)?;
        let along = (b - a).normalized();
        let look = match self.look {
            Look::Left => along.perp(),
            Look::Right => along.perp() * -1.0,
        };
        let frame = Frame { origin: a - on.origin, along, look, depth: depth.unwrap_or(f64::INFINITY), length: a.dist(b) };
        let projection = project::project(&building, &frame);
        if projection.cut.is_empty() && projection.stair_cut.is_empty() {
            return Err(invalid("the section `cut` crosses no wall, slab, column or beam"));
        }
        if building.unplaced > 0 {
            cx.warn(
                "SECTION_UNPLACED",
                format!(
                    "{} walls, openings or stairs belong to no plan and are left out of sections; draw a `plan` that covers them",
                    building.unplaced
                ),
            );
        }
        let data = json!({
            "id": id,
            "plan": on.id,
            "cut": [[a.x, a.y], [b.x, b.y]],
            "look": match self.look { Look::Left => "left", Look::Right => "right" },
            "depth": depth,
            "at": [at.x, at.y],
            "ground": ground,
            "inputs": format!("{:016x}", building.inputs),
        });
        let levels = plan::levels(&plan::plans(cx.doc));
        let axes = model::grid_axes(cx.doc, &on.extent);
        let mut made = emit::emit(cx, &projection, at, &data)?;
        let title = format!("MẶT CẮT {id}");
        let view = annotate::View { at, cut: (a, b), levels: &levels, axes: &axes, ground, title: &title, kind: KIND, data: &data };
        made.extend(annotate::annotate(cx, &projection, &view)?);
        made.extend(annotate::plan_mark(cx, (a, b), look, &id)?);
        cx.id = Some(id);
        Ok(made)
    }
}

/// The elevation of the lowest level an architecture plan shows, else of the lowest level.
fn lowest_arch_level(doc: &Drawing) -> f64 {
    let ordered = plan::ordered(doc);
    let lowest =
        |arch_only: bool| ordered.iter().filter(|p| !arch_only || p.discipline == Discipline::Arch).map(|p| p.level.elevation).min_by(f64::total_cmp);
    lowest(true).or_else(|| lowest(false)).unwrap_or(0.0)
}

/// Remove section `id` and its plan mark.
fn erase(doc: &mut Drawing, id: &str) {
    let old: Vec<Handle> = doc
        .model
        .iter()
        .filter(|e| {
            read_tag(&e.common).is_some_and(|(kind, data)| (kind == KIND || kind == MARK_KIND) && data.get("id").and_then(Value::as_str) == Some(id))
        })
        .map(|e| e.handle)
        .collect();
    for h in old {
        doc.remove_entity(h);
    }
}
