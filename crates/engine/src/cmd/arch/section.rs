//! Sections and elevations drawn from the tagged plans (design §4.3): a 2.5D model of the building,
//! projected onto a vertical plane with exact hidden-line removal.

pub(super) mod annotate;
pub(super) mod emit;
pub(super) mod hidden;
pub(super) mod model;
pub(super) mod project;
mod stairs;

use cadcraft_doc::{Drawing, Handle};
use serde_json::{Value, json};

use super::ops::{Discipline, Look, Section};
use super::tag::{self, read_tag};
use super::{Build, Ctx, LIMIT, invalid, plan, positive};
use crate::Result;
use model::Building;
use project::Frame;

pub(crate) const KIND: &str = "section";

/// The kind of a section's mark on its plan, erased with the section it marks.
const MARK_KIND: &str = "section_mark";

/// Sections and elevations share their ids.
pub(super) const ELEVATION_KIND: &str = "elevation";

impl Build for Section {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let on = plan::plans(cx.doc).remove(&self.plan).ok_or_else(|| invalid(format!("there is no plan `{}` in the drawing", self.plan)))?;
        let (a, b) = (self.cut[0].point("cut")?, self.cut[1].point("cut")?);
        if a == b {
            return Err(invalid("`cut` needs two different points"));
        }
        let at = self.at.point("at")?;
        let depth = self.depth.map(|d| positive("depth", d)).transpose()?;
        let ground = ground(cx.doc, self.ground)?;
        let id = claim(cx.doc, self.id.as_deref(), self.replace, "mc", KIND)?;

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
        warn_unplaced(cx, &building);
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
        let view =
            annotate::View { at, cut: (a, b), levels: &levels, axes: &axes, whole_axes: false, ground, title: &title, kind: KIND, data: &data };
        made.extend(annotate::annotate(cx, &projection, &view)?);
        made.extend(annotate::plan_mark(cx, (a, b), look, &id)?);
        cx.id = Some(id);
        Ok(made)
    }
}

/// The ground line's elevation: the one given, else the lowest architecture level's.
pub(super) fn ground(doc: &Drawing, given: Option<f64>) -> Result<f64> {
    match given {
        Some(g) if g.is_finite() && g.abs() <= LIMIT => Ok(g),
        Some(_) => Err(invalid(format!("`ground` must be a number within ±{LIMIT:e}"))),
        None => Ok(lowest_arch_level(doc)),
    }
}

/// The id of a new section or elevation (`kind`), from the one space they share: the caller's,
/// whose old view is erased first under `replace`, else the first free `<prefix><n>`.
pub(super) fn claim(doc: &mut Drawing, given: Option<&str>, replace: bool, prefix: &str, kind: &str) -> Result<String> {
    let sections = tag::ids(doc, KIND);
    let elevations = tag::ids(doc, ELEVATION_KIND);
    if let Some(id) = given
        && (sections.contains(id) || elevations.contains(id))
    {
        if !replace {
            let holder = if elevations.contains(id) { "an elevation" } else { "a section" };
            return Err(invalid(format!("{holder} with id `{id}` is already in the drawing")));
        }
        erase(doc, id);
    }
    let mut taken = tag::ids(doc, KIND);
    taken.extend(tag::ids(doc, ELEVATION_KIND));
    tag::new_id(given, prefix, &taken, kind)
}

pub(super) fn warn_unplaced(cx: &mut Ctx, building: &Building) {
    if building.unplaced > 0 {
        cx.warn(
            "SECTION_UNPLACED",
            format!("{} walls, openings or stairs belong to no plan and are left out of sections; draw a `plan` that covers them", building.unplaced),
        );
    }
}

/// The elevation of the lowest level an architecture plan shows, else of the lowest level.
fn lowest_arch_level(doc: &Drawing) -> f64 {
    let ordered = plan::ordered(doc);
    let lowest =
        |arch_only: bool| ordered.iter().filter(|p| !arch_only || p.discipline == Discipline::Arch).map(|p| p.level.elevation).min_by(f64::total_cmp);
    lowest(true).or_else(|| lowest(false)).unwrap_or(0.0)
}

/// Remove the section or elevation `id`, and a section's plan mark.
fn erase(doc: &mut Drawing, id: &str) {
    let old: Vec<Handle> = doc
        .model
        .iter()
        .filter(|e| {
            read_tag(&e.common).is_some_and(|(kind, data)| {
                [KIND, MARK_KIND, ELEVATION_KIND].contains(&kind.as_str()) && data.get("id").and_then(Value::as_str) == Some(id)
            })
        })
        .map(|e| e.handle)
        .collect();
    for h in old {
        doc.remove_entity(h);
    }
}
