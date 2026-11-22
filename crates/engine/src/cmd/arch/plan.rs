//! The `plan` op: a floor plan's region, its building origin and the level it shows, marked by a
//! title under the region that carries the plan's tag (contract B-C2). There is no level op: a
//! level lives in the plans that name it, so plans of one level must agree on it. A plan with a
//! `base` draws that architecture plan as its grey background.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, Text, VAlign, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Map, Value, json};

use super::background;
use super::ops::{Discipline, Plan, PlanLevel};
use super::tag::{self, read_tag};
use super::text::{label, line};
use super::wall::VALID_TOL;
use super::{Build, Ctx, LIMIT, Role, invalid, place, point, positive, units};
use crate::Result;

pub(crate) const KIND: &str = "plan";

/// The title's height, and how far below the extent its top lies.
const TITLE_MM: f64 = 500.0;
const TITLE_GAP_MM: f64 = 1000.0;

/// How far below its extent a title may lie and still mark the plan; further away it is a moved
/// copy.
const TITLE_REACH_MM: f64 = 3000.0;

/// How much of the plan's width a title too long for it is shrunk to.
const TITLE_FIT: f64 = 0.98;

/// The kinds `drawing.profile` counts for the building, by distinct id.
const COUNTED: [&str; 15] = [
    "wall",
    "opening",
    "column",
    "beam",
    "slab",
    "stair",
    "lift",
    "ramp",
    "footing",
    "fixture",
    "mep_point",
    "mep_run",
    "section",
    "elevation",
    "schedule",
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LevelRec {
    pub id: String,
    pub name: String,
    pub elevation: f64,
    pub height: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct PlanRec {
    pub id: String,
    pub discipline: Discipline,
    pub origin: Vec2,
    pub extent: Bounds2,
    pub level: LevelRec,
    pub base: Option<String>,
}

impl Build for Plan {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let origin = self.origin.point("origin")?;
        let (a, b) = (point("extent", self.extent[0])?, point("extent", self.extent[1])?);
        if a.x == b.x || a.y == b.y {
            return Err(invalid("`extent` must have two corners that differ in x and y"));
        }
        let extent = Bounds2::new(a, b);
        let level = checked_level(&self.level)?;
        let title = match &self.title {
            Some(t) => line("title", t)?.to_string(),
            None => format!("MẶT BẰNG {}", level.name.to_uppercase()),
        };
        let taken = tag::ids(cx.doc, KIND);
        let replacing = self.replace && taken.contains(&self.id);
        let free: BTreeSet<String> = taken.into_iter().filter(|t| !replacing || *t != self.id).collect();
        let id = tag::new_id(Some(&self.id), "p", &free, KIND)?;
        let others: Vec<PlanRec> = ordered(cx.doc).into_iter().filter(|p| p.id != id).collect();
        for other in &others {
            let known = &other.level;
            if known.id == level.id && *known != level {
                return Err(invalid(format!(
                    "level `{}` is at elevation {} in plan `{}`; give the same values or another level id",
                    level.id,
                    num(known.elevation),
                    other.id
                )));
            }
            if known.id != level.id && known.elevation == level.elevation {
                return Err(invalid(format!(
                    "levels `{}` and `{}` are both at elevation {}; a plan at that floor reuses level `{}` (same id, name and elevation)",
                    known.id,
                    level.id,
                    num(level.elevation),
                    known.id
                )));
            }
        }
        let base = match self.base.as_deref() {
            Some(b) => {
                Some(others.iter().find(|p| p.id == b && p.discipline == Discipline::Arch).ok_or_else(|| invalid("`base` must name an arch plan"))?)
            }
            None => None,
        };
        for other in others.iter().filter(|p| overlaps(&p.extent, &extent)) {
            cx.warn("PLAN_OVERLAP", format!("plan `{id}` overlaps plan `{}`; objects there go to the plan named first", other.id));
        }

        let data = json!({
            "id": id,
            "discipline": self.discipline.name(),
            "origin": [origin.x, origin.y],
            "extent": [[extent.min.x, extent.min.y], [extent.max.x, extent.max.y]],
            "level": {"id": level.id, "name": level.name, "elevation": level.elevation, "height": level.height},
            "base": self.base,
        });
        let at = Vec2::new((extent.min.x + extent.max.x) / 2.0, extent.min.y - units::mm(cx.doc, TITLE_GAP_MM));
        let height = units::mm(cx.doc, TITLE_MM);
        let old = if replacing { titles(cx.doc, &id) } else { Vec::new() };
        let mut text = label(cx, at, &title, height, HAlign::Center, VAlign::Top);
        fit_title(cx, &mut text, &extent, &id, &old);
        let text = EntityKind::Text(text);
        let made = match old.split_first() {
            // In place, so the plan keeps its handle and its turn among plans that overlap.
            Some((first, rest)) => {
                for h in rest {
                    cx.doc.remove_entity(*h);
                }
                cx.warn_missing_layer(Role::Plan);
                let mut common = cx.layers.common(cx.doc, Role::Plan);
                tag::tag(&mut common, KIND, &data);
                cx.doc.modify_entity(*first, |e| {
                    e.common = common;
                    e.kind = text;
                })?;
                *first
            }
            None => cx.add_tagged(Role::Plan, text, KIND, &data)?,
        };
        let mut made = vec![made];
        if replacing {
            background::erase(cx.doc, &id);
        }
        if let Some(base) = base {
            made.extend(background::draw(cx, &id, origin, base)?);
        }
        cx.id = Some(id);
        Ok(made)
    }
}

/// The title kept within the plan's width, shrunk when it is longer, and moved off the texts
/// already there (its own old title aside) while it stays under the extent, close enough to mark
/// the plan.
fn fit_title(cx: &mut Ctx, t: &mut Text, extent: &Bounds2, id: &str, old: &[Handle]) {
    let width = place::text_box(cx.doc, t).width();
    if width > extent.width() * TITLE_FIT {
        t.height *= extent.width() * TITLE_FIT / width;
    }
    let want = place::text_box(cx.doc, t);
    let reach = units::mm(cx.doc, TITLE_REACH_MM);
    let own: Vec<Bounds2> = old.iter().filter_map(|h| cx.doc.entity(*h)).map(|e| entity_bounds(cx.doc, e, 0)).collect();
    let mut taken = cx.texts.near(cx.doc, want.expand(place::search_margin(t.height, place::TEXT_RINGS)));
    taken.retain(|b| !own.contains(b));
    let under = |b: &Bounds2| {
        b.min.x >= extent.min.x - VALID_TOL && b.max.x <= extent.max.x + VALID_TOL && b.max.y <= extent.min.y && b.max.y >= extent.min.y - reach
    };
    match place::free_offset(want, &taken, t.height, &under, place::TEXT_RINGS) {
        Some(off) if off == Vec2::ZERO => {}
        Some(off) => {
            t.insert = (t.insert.xy() + off).to3(0.0);
            t.align_pt = t.align_pt.map(|p| (p.xy() + off).to3(0.0));
            cx.warn("LABEL_MOVED", format!("the title of plan `{id}` was moved by [{}, {}] off a text already there", num(off.x), num(off.y)));
        }
        None if !want.is_empty() => cx.warn("LABEL_CROWDED", format!("the title of plan `{id}` overlaps other texts and was left under the plan")),
        None => {}
    }
}

fn checked_level(l: &PlanLevel) -> Result<LevelRec> {
    let id = line("level.id", &l.id)?;
    let name = line("level.name", &l.name)?;
    if !(l.elevation.is_finite() && l.elevation.abs() <= LIMIT) {
        return Err(invalid(format!("`level.elevation` must be a number within ±{LIMIT:e}")));
    }
    let height = l.height.map(|h| positive("level.height", h)).transpose()?;
    Ok(LevelRec { id: id.to_string(), name: name.to_string(), elevation: l.elevation, height })
}

/// Whether two extents share some area; touching edges do not count.
fn overlaps(a: &Bounds2, b: &Bounds2) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// Every object tagged as plan `id`, trusted or not.
fn titles(doc: &Drawing, id: &str) -> Vec<Handle> {
    doc.model
        .iter()
        .filter(|e| read_tag(&e.common).is_some_and(|(k, d)| k == KIND && d.get("id").and_then(Value::as_str) == Some(id)))
        .map(|e| e.handle)
        .collect()
}

/// The plans whose title lies where its tag puts it, in drawing order: the first of a repeated id
/// wins.
pub(crate) fn ordered(doc: &Drawing) -> Vec<PlanRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Text(t) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let Some(rec) = from_tag(&data) else { continue };
        let at = t.align_pt.unwrap_or(t.insert).xy();
        let (x, y) = (
            rec.extent.min.x - VALID_TOL..=rec.extent.max.x + VALID_TOL,
            rec.extent.min.y - units::mm(doc, TITLE_REACH_MM) - VALID_TOL..=rec.extent.min.y + VALID_TOL,
        );
        if x.contains(&at.x) && y.contains(&at.y) && seen.insert(rec.id.clone()) {
            out.push(rec);
        }
    }
    out
}

fn from_tag(data: &Value) -> Option<PlanRec> {
    let pt = |v: &Value| Some(Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?));
    let extent = data.get("extent")?;
    let level = data.get("level")?;
    let discipline = match data.get("discipline") {
        None | Some(Value::Null) => Discipline::Arch,
        Some(d) => serde_json::from_value(d.clone()).ok()?,
    };
    Some(PlanRec {
        id: data.get("id")?.as_str()?.to_string(),
        discipline,
        origin: pt(data.get("origin")?)?,
        extent: Bounds2::new(pt(extent.get(0)?)?, pt(extent.get(1)?)?),
        level: LevelRec {
            id: level.get("id")?.as_str()?.to_string(),
            name: level.get("name")?.as_str()?.to_string(),
            elevation: level.get("elevation")?.as_f64()?,
            height: level.get("height").and_then(Value::as_f64),
        },
        base: data.get("base").and_then(Value::as_str).map(str::to_string),
    })
}

/// The plans whose title lies where its tag puts it, by id.
pub(crate) fn plans(doc: &Drawing) -> BTreeMap<String, PlanRec> {
    ordered(doc).into_iter().map(|p| (p.id.clone(), p)).collect()
}

/// The plan named `given`, which must exist; else the first plan in drawing order whose extent
/// holds `at`, if any.
pub(crate) fn plan_for(doc: &Drawing, given: Option<&str>, at: Vec2) -> Result<Option<PlanRec>> {
    match given {
        Some(id) => plans(doc).remove(id).map(Some).ok_or_else(|| invalid(format!("there is no plan `{id}` in the drawing"))),
        None => Ok(ordered(doc).into_iter().find(|p| p.extent.contains(at))),
    }
}

/// The levels the plans name, one per id, lowest first.
pub(crate) fn levels(plans: &BTreeMap<String, PlanRec>) -> Vec<LevelRec> {
    let mut out: Vec<LevelRec> = Vec::new();
    for p in plans.values() {
        if !out.iter().any(|l| l.id == p.level.id) {
            out.push(p.level.clone());
        }
    }
    out.sort_by(|a, b| a.elevation.total_cmp(&b.elevation).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Level `id`'s floor-to-floor height: as given, else up to the next level.
pub(crate) fn storey_height(levels: &[LevelRec], id: &str) -> Option<f64> {
    let level = levels.iter().find(|l| l.id == id)?;
    level.height.or_else(|| above(levels, id).map(|next| next.elevation - level.elevation))
}

pub(crate) fn below<'a>(levels: &'a [LevelRec], id: &str) -> Option<&'a LevelRec> {
    let i = levels.iter().position(|l| l.id == id)?;
    i.checked_sub(1).and_then(|i| levels.get(i))
}

pub(crate) fn above<'a>(levels: &'a [LevelRec], id: &str) -> Option<&'a LevelRec> {
    let i = levels.iter().position(|l| l.id == id)?;
    levels.get(i + 1)
}

/// `drawing.profile`'s `building` section: the plans, lowest level first, and how many of each
/// building object the drawing holds. `None` without a plan.
pub(crate) fn building_section(doc: &Drawing) -> Option<Value> {
    let plans = plans(doc);
    if plans.is_empty() {
        return None;
    }
    let levels = levels(&plans);
    let mut rows: Vec<&PlanRec> = plans.values().collect();
    rows.sort_by(|a, b| a.level.elevation.total_cmp(&b.level.elevation).then_with(|| a.id.cmp(&b.id)));
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "discipline": p.discipline.name(),
                "level": p.level.id,
                "elevation": p.level.elevation,
                "height": storey_height(&levels, &p.level.id),
                "extent": [[p.extent.min.x, p.extent.min.y], [p.extent.max.x, p.extent.max.y]],
                "origin": [p.origin.x, p.origin.y],
                "base": p.base,
            })
        })
        .collect();
    let mut ids: BTreeMap<&str, BTreeSet<String>> = COUNTED.iter().map(|k| (*k, BTreeSet::new())).collect();
    for (kind, data) in doc.model.iter().filter_map(|e| read_tag(&e.common)) {
        if let (Some(set), Some(id)) = (ids.get_mut(kind.as_str()), data.get("id").and_then(Value::as_str)) {
            set.insert(id.to_string());
        }
    }
    let counts: Map<String, Value> = ids.into_iter().map(|(k, set)| (k.to_string(), json!(set.len()))).collect();
    Some(json!({"plans": rows, "counts": counts}))
}

/// A value for a message, to a thousandth, without a negative zero.
fn num(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0 + 0.0
}
