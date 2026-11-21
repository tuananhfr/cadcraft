//! The building as a section sees it (design §4.3 step 1): every tagged element of the plans as a
//! vertical prism in building coordinates (model point minus its plan's origin), placed in height
//! by its plan's level and discipline (§2.4), and the stairs as their runs and landings.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Drawing, EntityKind};
use cadcraft_geom::{Bounds2, Vec2, shoelace};
use serde_json::Value;

use super::super::grid::GRID_KIND;
use super::super::ops::Discipline;
use super::super::plan::{self, LevelRec, PlanRec};
use super::super::stair_layout::Layout;
use super::super::tag::read_tag;
use super::super::wall::{self, Shape, VALID_TOL};
use super::super::{beam, column, footing, invalid, opening, slab, stair, units};
use crate::Result;

/// The most prisms one building gives.
const MAX_PRISMS: usize = 20_000;

const WAIST_MM: f64 = 120.0;
const WINDOW_SILL_MM: f64 = 900.0;
const HEAD_MM: f64 = 2200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Material {
    Masonry,
    Concrete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrismKind {
    Wall,
    Column,
    Beam,
    Slab,
    Footing,
}

/// An opening in a wall prism: from `t0` to `t1` along the prism's axis, `sill` to `head` above
/// the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WallOpening {
    pub t0: f64,
    pub t1: f64,
    pub sill: f64,
    pub head: f64,
    pub door: bool,
}

/// An element standing from `z0` to `z1` over its footprint (counter-clockwise) less its holes.
#[derive(Clone, Debug)]
pub(crate) struct Prism {
    pub source: String,
    #[allow(dead_code, reason = "only tests tell prisms apart by kind so far")]
    pub kind: PrismKind,
    pub footprint: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
    pub z0: f64,
    pub z1: f64,
    pub material: Material,
    /// A wall segment's path, which its openings' `t` run along.
    pub axis: Option<(Vec2, Vec2)>,
    pub openings: Vec<WallOpening>,
}

#[derive(Clone, Debug)]
pub(crate) struct StairPrism {
    pub source: String,
    pub layout: Layout,
    pub riser: f64,
    pub going: f64,
    pub waist: f64,
}

/// The prisms and stairs, how many elements lay on no plan, and the hash of the tags read.
pub(crate) struct Building {
    pub prisms: Vec<Prism>,
    pub stairs: Vec<StairPrism>,
    pub unplaced: usize,
    pub inputs: u64,
}

/// What reading the plans needs: the plans by id and in drawing order, their levels, and where
/// columns, beams and slabs come from.
struct Plans {
    by_id: BTreeMap<String, PlanRec>,
    ordered: Vec<PlanRec>,
    levels: Vec<LevelRec>,
    /// Structure plans win columns, beams and slabs when there is one, so nothing counts twice.
    members_from: Discipline,
}

/// Where an element stands: on a plan, on none (counted), or on a plan a section does not read
/// it from.
enum Placed<'a> {
    On(&'a PlanRec),
    Nowhere,
    Elsewhere,
}

impl Plans {
    fn read(doc: &Drawing) -> Plans {
        let ordered = plan::ordered(doc);
        let by_id: BTreeMap<String, PlanRec> = ordered.iter().map(|p| (p.id.clone(), p.clone())).collect();
        let levels = plan::levels(&by_id);
        let members_from = if ordered.iter().any(|p| p.discipline == Discipline::Structure) { Discipline::Structure } else { Discipline::Arch };
        Plans { by_id, ordered, levels, members_from }
    }

    /// The plan the element names, else the first in drawing order whose extent holds `first`,
    /// if it is of `discipline`.
    fn place(&self, given: Option<&str>, first: Vec2, discipline: Discipline) -> Placed<'_> {
        let found = match given {
            Some(id) => self.by_id.get(id),
            None => self.ordered.iter().find(|p| p.extent.contains(first)),
        };
        match found {
            None => Placed::Nowhere,
            Some(p) if p.discipline == discipline => Placed::On(p),
            Some(_) => Placed::Elsewhere,
        }
    }

    /// `H(L)`; the top level must give it.
    fn height(&self, p: &PlanRec, what: &str) -> Result<f64> {
        plan::storey_height(&self.levels, &p.level.id).ok_or_else(|| invalid(format!("the top level `{}` needs a `height` for {what}", p.level.id)))
    }
}

pub(crate) fn building(doc: &Drawing) -> Result<Building> {
    let plans = Plans::read(doc);
    let mut out = Building { prisms: Vec::new(), stairs: Vec::new(), unplaced: 0, inputs: 0 };
    let mut read: BTreeSet<(&str, String)> = plans.by_id.keys().map(|id| (plan::KIND, id.clone())).collect();

    let shapes = wall::shapes(doc);
    let openings = wall_openings(doc, &shapes);
    for shape in shapes.values() {
        let first = shape.path.first().copied().unwrap_or_default();
        let p = match plans.place(shape.plan.as_deref(), first, Discipline::Arch) {
            Placed::On(p) => p,
            Placed::Nowhere => {
                out.unplaced += 1;
                continue;
            }
            Placed::Elsewhere => continue,
        };
        let z0 = p.level.elevation + shape.base;
        let z1 = z0
            + match shape.height {
                Some(h) => h,
                None => plans.height(p, &format!("wall `{}`", shape.id))?,
            };
        read.insert((wall::KIND, shape.id.clone()));
        let (l, r) = shape.offsets();
        let (left, right) = (shape.face(l), shape.face(r));
        for (i, (a, b)) in shape.segments().into_iter().enumerate() {
            let (Some(&(la, lb)), Some(&(ra, rb))) = (left.get(i), right.get(i)) else { continue };
            let mut on_segment = Vec::new();
            for (id, seg, o) in openings.iter().filter(|(_, (w, _), _)| *w == shape.id) {
                if seg.1 == i {
                    on_segment.push(*o);
                    read.insert((opening::KIND, id.clone()));
                }
            }
            let o = p.origin;
            add(
                &mut out,
                Prism {
                    source: shape.id.clone(),
                    kind: PrismKind::Wall,
                    footprint: vec![ra - o, rb - o, lb - o, la - o],
                    holes: Vec::new(),
                    z0,
                    z1,
                    material: Material::Masonry,
                    axis: Some((a - o, b - o)),
                    openings: on_segment,
                },
            )?;
        }
    }

    for c in column::columns(doc) {
        let p = match plans.place(c.plan.as_deref(), c.at, plans.members_from) {
            Placed::On(p) => p,
            Placed::Nowhere => {
                out.unplaced += 1;
                continue;
            }
            Placed::Elsewhere => continue,
        };
        let e = p.level.elevation;
        let (z0, z1) = if p.discipline == Discipline::Structure {
            // A structure plan of level L shows the columns that carry L: from the level below.
            match plan::below(&plans.levels, &p.level.id) {
                Some(below) => (below.elevation, e),
                None => (e, e + plans.height(p, &format!("column `{}`", c.id))?),
            }
        } else {
            let height = match c.height {
                Some(h) => h,
                None => plans.height(p, &format!("column `{}`", c.id))?,
            };
            (e + c.base, e + c.base + height)
        };
        read.insert((column::KIND, c.id.clone()));
        let footprint = c.outline.iter().map(|v| *v - p.origin).collect();
        add(&mut out, member(c.id, PrismKind::Column, footprint, Vec::new(), z0, z1))?;
    }

    for bm in beam::beams(doc) {
        let p = match plans.place(bm.plan.as_deref(), bm.a, plans.members_from) {
            Placed::On(p) => p,
            Placed::Nowhere => {
                out.unplaced += 1;
                continue;
            }
            Placed::Elsewhere => continue,
        };
        // An arch plan sees beams overhead, under the next floor; a structure plan of L, at L.
        let floor = if p.discipline == Discipline::Structure {
            p.level.elevation
        } else {
            p.level.elevation + plans.height(p, &format!("beam `{}`", bm.id))?
        };
        let z1 = floor + bm.top;
        let n = (bm.b - bm.a).normalized().perp() * (bm.width / 2.0);
        let (a, b) = (bm.a - p.origin, bm.b - p.origin);
        read.insert((beam::KIND, bm.id.clone()));
        add(&mut out, member(bm.id, PrismKind::Beam, vec![a - n, b - n, b + n, a + n], Vec::new(), z1 - bm.depth, z1))?;
    }

    for s in slab::slabs(doc) {
        let first = s.boundary.first().copied().unwrap_or_default();
        let p = match plans.place(s.plan.as_deref(), first, plans.members_from) {
            Placed::On(p) => p,
            Placed::Nowhere => {
                out.unplaced += 1;
                continue;
            }
            Placed::Elsewhere => continue,
        };
        let z1 = p.level.elevation + s.top;
        let shift = |ring: &[Vec2]| ccw(ring.iter().map(|v| *v - p.origin).collect());
        let holes = s.holes.iter().map(|h| shift(h)).collect();
        read.insert((slab::KIND, s.id.clone()));
        add(&mut out, member(s.id, PrismKind::Slab, shift(&s.boundary), holes, z1 - s.thickness, z1))?;
    }

    // Footings stand only on structure plans, which exist whenever a footing was drawn.
    for f in footing::footings(doc) {
        let p = match plans.place(f.plan.as_deref(), f.at, Discipline::Structure) {
            Placed::On(p) => p,
            Placed::Nowhere => {
                out.unplaced += 1;
                continue;
            }
            Placed::Elsewhere => continue,
        };
        let z1 = p.level.elevation + f.top;
        let footprint = f.outline.iter().map(|v| *v - p.origin).collect();
        read.insert((footing::KIND, f.id.clone()));
        add(&mut out, member(f.id, PrismKind::Footing, footprint, Vec::new(), z1 - f.depth, z1))?;
    }

    for st in stair::stairs(doc) {
        let first = st.layout.runs.first().map_or(Vec2::ZERO, |r| r.start);
        let p = match plans.place(st.plan.as_deref(), first, Discipline::Arch) {
            Placed::On(p) => p,
            Placed::Nowhere => {
                out.unplaced += 1;
                continue;
            }
            Placed::Elsewhere => continue,
        };
        read.insert((stair::KIND, st.id.clone()));
        out.stairs.push(StairPrism {
            source: st.id,
            layout: placed_layout(st.layout, p.origin, p.level.elevation),
            riser: st.riser,
            going: st.going,
            waist: st.waist.unwrap_or_else(|| units::mm(doc, WAIST_MM)),
        });
    }

    let mut texts: BTreeSet<String> = doc
        .model
        .iter()
        .filter_map(|e| read_tag(&e.common))
        .filter(|(kind, data)| data.get("id").and_then(Value::as_str).is_some_and(|id| read.contains(&(kind.as_str(), id.to_string()))))
        .map(|(kind, mut data)| {
            data["kind"] = Value::String(kind);
            serde_json::to_string(&data).unwrap_or_default()
        })
        .collect();
    // Sections draw the axes of their plan, so a moved axis makes them stale too.
    texts.extend(plans.ordered.iter().flat_map(|p| grid_axes(doc, &p.extent)).map(|a| a.tag));
    out.inputs = fnv64(&texts.into_iter().collect::<Vec<_>>());
    Ok(out)
}

/// A grid axis line in model space, with its label and its tag's text.
#[derive(Clone, Debug)]
pub(crate) struct GridAxisLine {
    pub label: String,
    pub a: Vec2,
    pub b: Vec2,
    pub tag: String,
}

/// The tagged grid axis lines that lie where their tag puts them and whose middle is in `extent`.
/// Grids name no plan, so the extent tells which plan an axis belongs to.
pub(crate) fn grid_axes(doc: &Drawing, extent: &Bounds2) -> Vec<GridAxisLine> {
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Line(l) = &e.kind else { continue };
        let Some((kind, mut data)) = read_tag(&e.common) else { continue };
        if kind != GRID_KIND {
            continue;
        }
        let (Some(label), Some(dir), Some(at)) =
            (data.get("axis").and_then(Value::as_str), data.get("dir").and_then(Value::as_str), data.get("at").and_then(Value::as_f64))
        else {
            continue;
        };
        let (a, b) = (l.a.xy(), l.b.xy());
        let placed = match dir {
            "x" => (a.x - at).abs() <= VALID_TOL && (b.x - at).abs() <= VALID_TOL,
            "y" => (a.y - at).abs() <= VALID_TOL && (b.y - at).abs() <= VALID_TOL,
            _ => false,
        };
        if !placed || a == b || !extent.contains(a.mid(b)) {
            continue;
        }
        let label = label.to_string();
        data["kind"] = Value::String(kind);
        out.push(GridAxisLine { label, a, b, tag: serde_json::to_string(&data).unwrap_or_default() });
    }
    out
}

/// Add `prism`, refusing a building too big to draw.
fn add(out: &mut Building, prism: Prism) -> Result<()> {
    out.prisms.push(prism);
    if out.prisms.len() > MAX_PRISMS {
        return Err(invalid(format!("the building has more than {MAX_PRISMS} elements; cut a smaller `depth`")));
    }
    Ok(())
}

/// FNV-1a 64 over `parts` in order, each ended by a newline so the split between parts counts.
pub(crate) fn fnv64(parts: &[String]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = OFFSET;
    for byte in parts.iter().flat_map(|p| p.bytes().chain(std::iter::once(b'\n'))) {
        h ^= u64::from(byte);
        h = h.wrapping_mul(PRIME);
    }
    h
}

fn member(source: String, kind: PrismKind, footprint: Vec<Vec2>, holes: Vec<Vec<Vec2>>, z0: f64, z1: f64) -> Prism {
    Prism { source, kind, footprint, holes, z0, z1, material: Material::Concrete, axis: None, openings: Vec::new() }
}

fn ccw(ring: Vec<Vec2>) -> Vec<Vec2> {
    if shoelace(&ring) < 0.0 { ring.into_iter().rev().collect() } else { ring }
}

/// A layout read from a tag, which starts at height 0 in model space, moved to building
/// coordinates and up to its level.
fn placed_layout(mut l: Layout, origin: Vec2, elevation: f64) -> Layout {
    for r in &mut l.runs {
        r.start -= origin;
        r.z = (r.z.0 + elevation, r.z.1 + elevation);
    }
    for pad in &mut l.pads {
        pad.ring = pad.ring.iter().map(|v| *v - origin).collect();
        pad.z += elevation;
    }
    for (pt, z) in &mut l.walk {
        *pt -= origin;
        *z += elevation;
    }
    l
}

/// Each tagged opening once, with its wall, the index of the wall segment it lies on, and its
/// place along that segment and in height. A tag without `sill` or `head` takes the defaults.
fn wall_openings(doc: &Drawing, shapes: &BTreeMap<String, Shape>) -> Vec<(String, (String, usize), WallOpening)> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (_, data) in opening::members(doc, shapes) {
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let Some((shape, at, width)) = opening::placed(&data, shapes) else { continue };
        let Some(spot) = opening::nearest(std::iter::once(shape), at) else { continue };
        let start = spot.at(0.0, 0.0);
        let Some(i) = shape.segments().iter().position(|(a, _)| *a == start) else { continue };
        let door = data.get("type").and_then(Value::as_str) != Some("window");
        let sill = data.get("sill").and_then(Value::as_f64).unwrap_or_else(|| units::mm(doc, if door { 0.0 } else { WINDOW_SILL_MM }));
        let head = data.get("head").and_then(Value::as_f64).unwrap_or_else(|| units::mm(doc, HEAD_MM));
        let o = WallOpening { t0: spot.along - width / 2.0, t1: spot.along + width / 2.0, sill, head, door };
        out.push((id.to_string(), (shape.id.clone(), i), o));
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::Session;

    fn plan_op(id: &str, discipline: &str, level: &str, elevation: f64, height: Option<f64>, origin: [f64; 2]) -> Value {
        let [x, y] = origin;
        json!({
            "op": "plan", "id": id, "discipline": discipline,
            "level": {"id": level, "name": level, "elevation": elevation, "height": height},
            "origin": origin, "extent": [[x - 3000.0, y - 3000.0], [x + 15000.0, y + 15000.0]],
        })
    }

    fn session(ops: Value) -> Session {
        let mut s = Session::new();
        s.new_drawing(true);
        apply(&mut s, ops);
        s
    }

    fn apply(s: &mut Session, ops: Value) {
        s.execute("arch.apply", &json!({"ops": ops})).unwrap_or_else(|e| panic!("arch.apply failed: {e}"));
    }

    fn of(b: &Building, kind: PrismKind) -> Vec<&Prism> {
        b.prisms.iter().filter(|p| p.kind == kind).collect()
    }

    fn wall(at: [f64; 2]) -> Value {
        json!({"op": "wall", "path": [at, [at[0] + 8000.0, at[1]]], "thickness": 220})
    }

    #[test]
    fn two_floors_stack_by_level() {
        let s = session(json!([
            plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
            plan_op("A-T2", "arch", "L2", 3600.0, Some(3300.0), [20000.0, 0.0]),
            wall([0.0, 0.0]),
            wall([20000.0, 0.0]),
        ]));
        let b = building(s.doc().unwrap()).unwrap();
        let walls = of(&b, PrismKind::Wall);
        assert_eq!(walls.len(), 2);
        let mut z: Vec<(f64, f64)> = walls.iter().map(|w| (w.z0, w.z1)).collect();
        z.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(z, [(0.0, 3600.0), (3600.0, 6900.0)]);
        assert_eq!(walls[0].footprint.len(), walls[1].footprint.len());
        assert!(walls[0].footprint.iter().zip(&walls[1].footprint).all(|(a, b)| a.near(*b, 1e-6)), "{walls:?}");
        assert_eq!(walls[0].material, Material::Masonry);
    }

    #[test]
    fn a_window_becomes_a_wall_opening() {
        let s = session(json!([
            plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
            wall([0.0, 0.0]),
            {"op": "opening", "type": "window", "at": [4000, 0], "width": 1200},
        ]));
        let b = building(s.doc().unwrap()).unwrap();
        let walls = of(&b, PrismKind::Wall);
        assert_eq!(walls.len(), 1);
        assert_eq!(walls[0].openings, [WallOpening { t0: 3400.0, t1: 4600.0, sill: 900.0, head: 2200.0, door: false }]);
        assert_eq!(walls[0].axis, Some((Vec2::new(0.0, 0.0), Vec2::new(8000.0, 0.0))));
    }

    /// A member schedule of column C1 (300x300) and footing M1 (1500x1200x500).
    fn member_schedule() -> Value {
        let cells = |member: &str, sizes: Value| {
            let mut cells = json!({"member": member, "concrete": "B20", "rebar": "4Ø16", "element": "E", "module": "M"});
            cells.as_object_mut().unwrap().extend(sizes.as_object().unwrap().clone());
            cells
        };
        json!({
            "op": "schedule", "kind": "members", "at": [90000, 0],
            "source": {"system": "ubotbuild", "project_id": 1, "jobs": ["1"], "calculation_ids": [], "reviewed": false},
            "rows": [
                {"key": "C1", "cells": cells("column", json!({"b": 300, "h": 300}))},
                {"key": "M1", "cells": cells("footing", json!({"B": 1500, "L": 1200, "H": 500}))},
            ],
        })
    }

    #[test]
    fn structure_plans_win_columns() {
        let arch = json!([
            plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
            {"op": "column", "at": [0, 0], "size": [300, 300], "plan": "A-T1"},
        ]);
        let mut s = session(arch.clone());
        apply(
            &mut s,
            json!([
                plan_op("S-T2", "structure", "L2", 3600.0, Some(3300.0), [20000.0, 0.0]),
                member_schedule(),
                {"op": "column", "at": [20000, 0], "mark": "C1", "plan": "S-T2"},
            ]),
        );
        let b = building(s.doc().unwrap()).unwrap();
        let columns = of(&b, PrismKind::Column);
        assert_eq!(columns.len(), 1);
        assert_eq!((columns[0].source.as_str(), columns[0].z0, columns[0].z1), ("c2", 0.0, 3600.0));
        assert_eq!(columns[0].material, Material::Concrete);
        let alone = session(arch);
        let b = building(alone.doc().unwrap()).unwrap();
        let columns = of(&b, PrismKind::Column);
        assert_eq!(columns.len(), 1);
        assert_eq!((columns[0].source.as_str(), columns[0].z0, columns[0].z1), ("c1", 0.0, 3600.0));
    }

    #[test]
    fn footings_hang_from_the_top_of_their_level() {
        let s = session(json!([
            plan_op("S-MONG", "structure", "M", -1500.0, Some(1500.0), [20000.0, 0.0]),
            member_schedule(),
            {"op": "footing", "at": [20000, 0], "mark": "M1", "top": -200, "plan": "S-MONG"},
        ]));
        let b = building(s.doc().unwrap()).unwrap();
        let footings = of(&b, PrismKind::Footing);
        assert_eq!(footings.len(), 1);
        assert_eq!((footings[0].z0, footings[0].z1), (-2200.0, -1700.0));
        let lo = footings[0].footprint.iter().fold(Vec2::new(f64::MAX, f64::MAX), |m, p| Vec2::new(m.x.min(p.x), m.y.min(p.y)));
        assert!(lo.near(Vec2::new(-750.0, -600.0), 1e-9), "{lo:?}");
        assert_eq!(footings[0].material, Material::Concrete);
    }

    #[test]
    fn arch_beams_hang_from_the_level_above() {
        let s = session(json!([
            plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
            {"op": "beam", "path": [[0, 0], [6000, 0]], "width": 220, "depth": 400},
        ]));
        let b = building(s.doc().unwrap()).unwrap();
        let beams = of(&b, PrismKind::Beam);
        assert_eq!(beams.len(), 1);
        assert_eq!((beams[0].z0, beams[0].z1), (3200.0, 3600.0));
    }

    #[test]
    fn elements_outside_plans_are_counted() {
        let s = session(json!([plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]), wall([50000.0, 0.0])]));
        let b = building(s.doc().unwrap()).unwrap();
        assert_eq!(b.unplaced, 1);
        assert!(b.prisms.is_empty());
    }

    #[test]
    fn inputs_change_with_the_plans() {
        let mut s = session(json!([plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]), wall([0.0, 0.0])]));
        let first = building(s.doc().unwrap()).unwrap().inputs;
        assert_eq!(building(s.doc().unwrap()).unwrap().inputs, first);
        apply(&mut s, json!([{"op": "opening", "type": "window", "at": [4000, 0], "width": 1200}]));
        assert_ne!(building(s.doc().unwrap()).unwrap().inputs, first);
    }

    #[test]
    fn inputs_change_with_the_grid_axes() {
        let with_grid = |x: f64| {
            let s = session(json!([
                plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
                wall([0.0, 0.0]),
                {"op": "grid", "xs": [0, x], "ys": [0]},
            ]));
            building(s.doc().unwrap()).unwrap().inputs
        };
        assert_ne!(with_grid(8000.0), with_grid(7000.0));
        let far = session(json!([
            plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
            wall([0.0, 0.0]),
            {"op": "grid", "xs": [50000, 58000], "ys": [50000]},
        ]));
        let bare = session(json!([plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]), wall([0.0, 0.0])]));
        assert_eq!(building(far.doc().unwrap()).unwrap().inputs, building(bare.doc().unwrap()).unwrap().inputs, "an axis on no plan");
    }

    #[test]
    fn a_top_level_without_height() {
        let s = session(json!([plan_op("A-T1", "arch", "L1", 0.0, None, [0.0, 0.0]), wall([0.0, 0.0])]));
        let err = building(s.doc().unwrap()).err().expect("the wall has no height").to_string();
        assert!(err.contains("needs a `height`"), "{err}");
        assert!(err.contains("the top level `L1` needs a `height` for wall `w1`"), "{err}");
    }

    #[test]
    fn stairs_rise_from_their_level() {
        let s = session(json!([
            plan_op("A-T1", "arch", "L1", 0.0, Some(3600.0), [0.0, 0.0]),
            plan_op("A-T2", "arch", "L2", 3600.0, Some(3300.0), [20000.0, 0.0]),
            {"op": "stair", "start": [21000, 0], "angle": 90, "width": 1000, "show": "top"},
        ]));
        let b = building(s.doc().unwrap()).unwrap();
        assert_eq!(b.stairs.len(), 1);
        let run = b.stairs[0].layout.runs[0];
        assert!(run.start.near(Vec2::new(1000.0, 0.0), 1e-9), "{run:?}");
        assert_eq!(run.z.0, 3600.0);
        assert_eq!(b.stairs[0].waist, 120.0);
    }
}
