//! MARK_UNKNOWN: a column, beam or footing drawn by a mark the member schedule no longer holds
//! (it was redrawn without that row). BEAM_UNSUPPORTED: a beam end that rests on no column, wall
//! or other beam of its plan. COLUMN_STACK: a structure column with no column under it on the
//! structure plan of the level below.

use std::collections::BTreeMap;

use cadcraft_doc::Drawing;
use cadcraft_geom::{Line, Vec2, point_in_polygon};

use super::super::calc_schedule;
use super::super::ops::{ColumnShape, Discipline, ScheduleKind};
use super::super::plan::{self, PlanRec};
use super::super::{beam, column, detect, footing, units, wall};
use super::sections::{examine, tagged};
use super::{Report, Rule, num};

/// How far apart, in mm, a column and the one under it may stand in building coordinates.
const STACK_MM: f64 = 50.0;

pub(super) fn unknown_marks(doc: &Drawing, report: &mut Report) {
    let mut marked: Vec<(&str, String, String, Vec2)> = Vec::new();
    for c in column::columns(doc) {
        if let Some(mark) = c.mark {
            marked.push((column::KIND, c.id, mark, c.at));
        }
    }
    for b in beam::beams(doc) {
        if let Some(mark) = b.mark {
            marked.push((beam::KIND, b.id, mark, b.a.mid(b.b)));
        }
    }
    for f in footing::footings(doc) {
        marked.push((footing::KIND, f.id, f.mark, f.at));
    }
    if marked.is_empty() {
        return;
    }
    let rows = calc_schedule::rows(doc, ScheduleKind::Members);
    let handles = tagged(doc, &[column::KIND, beam::KIND, footing::KIND]);
    for (kind, id, mark, at) in marked {
        let Some(of) = handles.get(&(kind.to_string(), id.clone())) else { continue };
        examine(doc, of, report);
        if rows.contains_key(&mark) {
            continue;
        }
        report.add(Rule::MarkUnknown, at, of, || {
            format!("{kind} `{id}` has mark `{mark}`, which is not in the member schedule; redraw the schedule or the member")
        });
    }
}

pub(super) fn unsupported_beams(doc: &Drawing, report: &mut Report) {
    let beams = beam::beams(doc);
    let concepts = beam::concept_beams(doc);
    if beams.is_empty() && concepts.is_empty() {
        return;
    }
    let plans = plan::ordered(doc);
    let on = |given: Option<&str>, first: Vec2| plan_of(&plans, given, first).map(|p| p.id.clone());
    let mut columns: Vec<(Option<String>, Vec<Vec2>)> = column::columns(doc).into_iter().map(|c| (on(c.plan.as_deref(), c.at), c.outline)).collect();
    // The user's own columns carry a beam as well as those arch.apply drew.
    for c in detect::columns::columns(doc, None, false).into_iter().filter(|c| c.id.is_none()) {
        let outline = match c.shape {
            detect::columns::Shape::Rect => column::outline_of(ColumnShape::Rect, c.at, &c.size, c.angle),
            detect::columns::Shape::Round => column::outline_of(ColumnShape::Round, c.at, &c.size[..1], 0.0),
        };
        columns.push((on(None, c.at), outline));
    }
    let shapes = wall::shapes(doc);
    let walls: Vec<(Option<String>, Vec2, Vec2)> = wall::wall_faces(doc)
        .into_iter()
        .filter_map(|f| {
            let shape = shapes.get(&f.wall)?;
            Some((on(shape.plan.as_deref(), shape.path.first().copied().unwrap_or_default()), f.a, f.b))
        })
        .collect();
    let axes: Vec<(&str, Option<String>, Vec2, Vec2)> = beams
        .iter()
        .map(|b| (b.id.as_str(), on(b.plan.as_deref(), b.a), b.a, b.b))
        .chain(concepts.iter().map(|b| (b.id.as_str(), on(b.plan.as_deref(), b.a), b.a, b.b)))
        .collect();
    let handles = tagged(doc, &[beam::KIND, beam::CONCEPT_KIND]);
    for b in &beams {
        let Some(of) = handles.get(&(beam::KIND.to_string(), b.id.clone())) else { continue };
        examine(doc, of, report);
        let plan = on(b.plan.as_deref(), b.a);
        let reach = b.width * (1.0 + 1e-9);
        for end in [b.a, b.b] {
            let rests = columns.iter().any(|(p, outline)| *p == plan && outline_distance(end, outline) <= reach)
                || walls.iter().any(|(p, a, c)| *p == plan && segment_distance(end, *a, *c) <= reach)
                || axes.iter().any(|(id, p, a, c)| *id != b.id && *p == plan && segment_distance(end, *a, *c) <= reach);
            if rests {
                continue;
            }
            report.add(Rule::BeamUnsupported, end, of, || {
                format!("an end of beam `{}` at [{}, {}] rests on no column, wall or beam", b.id, num(end.x) + 0.0, num(end.y) + 0.0)
            });
        }
    }
    // A concept beam has no width: its end must reach a support within half a wide beam.
    let reach = units::mm(doc, CONCEPT_REACH_MM) * (1.0 + 1e-9);
    for b in &concepts {
        let Some(of) = handles.get(&(beam::CONCEPT_KIND.to_string(), b.id.clone())) else { continue };
        examine(doc, of, report);
        let plan = on(b.plan.as_deref(), b.a);
        for end in [b.a, b.b] {
            let rests = columns.iter().any(|(p, outline)| *p == plan && outline_distance(end, outline) <= reach)
                || walls.iter().any(|(p, a, c)| *p == plan && segment_distance(end, *a, *c) <= reach)
                || axes.iter().any(|(id, p, a, c)| *id != b.id && *p == plan && segment_distance(end, *a, *c) <= reach);
            if !rests {
                report.add(Rule::BeamUnsupported, end, of, || {
                    format!("an end of concept beam `{}` at [{}, {}] rests on no column, wall or beam", b.id, num(end.x) + 0.0, num(end.y) + 0.0)
                });
            }
        }
    }
}

/// How far, in mm, a concept beam's end may stop short of its support: half a 500 mm wide beam.
const CONCEPT_REACH_MM: f64 = 250.0;

pub(super) fn unstacked_columns(doc: &Drawing, report: &mut Report) {
    let plans = plan::ordered(doc);
    let structure: BTreeMap<String, PlanRec> =
        plans.iter().filter(|p| p.discipline == Discipline::Structure).map(|p| (p.id.clone(), p.clone())).collect();
    if structure.len() < 2 {
        return;
    }
    let levels = plan::levels(&structure);
    let on_structure = |given: Option<&str>, first: Vec2| plan_of(&plans, given, first).filter(|p| p.discipline == Discipline::Structure);
    let columns = column::columns(doc);
    let placed: Vec<(&column::ColumnRec, &PlanRec)> = columns.iter().filter_map(|c| Some((c, on_structure(c.plan.as_deref(), c.at)?))).collect();
    let footings: Vec<(footing::FootingRec, &PlanRec)> =
        footing::footings(doc).into_iter().filter_map(|f| on_structure(f.plan.as_deref(), f.at).map(|p| (f, p))).collect();
    let reach = units::mm(doc, STACK_MM) * (1.0 + 1e-9);
    let handles = tagged(doc, &[column::KIND]);
    for (c, p) in &placed {
        let Some(of) = handles.get(&(column::KIND.to_string(), c.id.clone())) else { continue };
        examine(doc, of, report);
        // The lowest structure level stands on the ground.
        let Some(below) = plan::below(&levels, &p.level.id) else { continue };
        let here = c.at - p.origin;
        let on_column = placed.iter().any(|(d, q)| q.level.id == below.id && (d.at - q.origin).dist(here) <= reach);
        // A foundation plan holds footings, not columns: a footing under the column carries it.
        let on_footing = || footings.iter().any(|(f, q)| q.level.id == below.id && outline_distance(here + q.origin, &f.outline) <= reach);
        if on_column || on_footing() {
            continue;
        }
        let under = plans.iter().find(|q| q.discipline == Discipline::Structure && q.level.id == below.id).map_or("", |q| q.id.as_str());
        report.add(Rule::ColumnStack, c.at, of, || format!("column `{}` has no column under it on plan `{under}`", c.id));
    }
}

/// The plan an element names, else the first in drawing order whose extent holds `first`.
fn plan_of<'a>(plans: &'a [PlanRec], given: Option<&str>, first: Vec2) -> Option<&'a PlanRec> {
    match given {
        Some(id) => plans.iter().find(|p| p.id == id),
        None => plans.iter().find(|p| p.extent.contains(first)),
    }
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    Line::new(a, b).closest(p).dist(p)
}

/// How far `p` lies outside the closed `outline`; 0 inside it.
fn outline_distance(p: Vec2, outline: &[Vec2]) -> f64 {
    if point_in_polygon(outline, p) {
        return 0.0;
    }
    outline.iter().zip(outline.iter().cycle().skip(1)).map(|(a, b)| segment_distance(p, *a, *b)).fold(f64::INFINITY, f64::min)
}
