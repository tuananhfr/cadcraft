//! The `adopt` op: the user's walls, found as `drawing.detect` finds them, are redrawn in place as
//! arch.apply walls on their own layer and look, so they join, cut and check like the AI's. Each
//! doorway becomes an opening that keeps the user's door block or window lines, and an opening
//! of an AI wall edited by hand moves to the wall that takes it back. It replaces the user's
//! objects with lines where they were, so the erase guard lets it through. The user's axes and
//! room names are only tagged, where they are.

mod axes;
mod rooms;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use cadcraft_doc::{Common, Drawing, Entity, EntityKind, Handle, Space, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Value, json};

use super::detect::{self, Axis, Found, Gap, Hint, Mass, Room};
use super::joins::{self, line};
use super::modify::coord;
use super::ops::{self, Adopt, AdoptKind, Justify, Loc, OpeningKind};
use super::rebuild::{self, Old};
use super::tag::{self, has_tag, read_tag};
use super::wall::{self, Shape};
use super::{Build, Ctx, Role, invalid, opening, point};
use crate::Result;
use crate::cmd::modify::explode_kind;

/// How far, in mm, `at` reaches for the object to adopt.
const REACH_MM: f64 = 1000.0;

/// How far, in mm, a user's line may lie from a line the adopted wall draws and still be that line.
const TOL_MM: f64 = 2.0;

/// Two walls whose centre lines cross at 30° or more can meet in an L.
const MIN_CROSSING_SIN: f64 = 0.5;

const NOT_STRAIGHT: &str = "not a straight wall outline";
const IN_BLOCK: &str = "inside a block";
const CURVED: &str = "a curved wall";
const MLINE: &str = "an MLINE wall";

const ALL_KINDS: [AdoptKind; 3] = [AdoptKind::Wall, AdoptKind::Axis, AdoptKind::Room];

enum Target {
    At(Vec2),
    Window(Bounds2),
}

/// What `at` measures its distance to.
#[derive(Clone, Copy)]
enum Spot {
    Box(Bounds2),
    Line(Vec2, Vec2),
}

impl Spot {
    fn distance(&self, p: Vec2) -> f64 {
        match *self {
            Spot::Box(b) => box_distance(&b, p),
            Spot::Line(a, b) => segment_distance(p, a, b),
        }
    }
}

/// Something at the target: a wall to redraw, an axis or room name to tag, or one left as drawn,
/// with the reason. `area` is what a window must cross; a room is reached by its name.
enum Candidate {
    Wall(Found),
    Axis(Axis),
    Room { room: Room, name: Bounds2, area: Bounds2 },
    Skip { handles: Vec<Handle>, why: &'static str, area: Bounds2, near: Spot },
}

impl Candidate {
    fn area(&self) -> Bounds2 {
        match self {
            Candidate::Wall(w) => band(w),
            Candidate::Axis(a) => Bounds2::new(a.a, a.b),
            Candidate::Room { area, .. } | Candidate::Skip { area, .. } => *area,
        }
    }

    fn distance(&self, p: Vec2) -> f64 {
        match self {
            Candidate::Wall(w) => (segment_distance(p, w.path[0], w.path[1]) - w.thickness / 2.0).max(0.0),
            Candidate::Axis(a) => segment_distance(p, a.a, a.b),
            Candidate::Room { name, .. } => box_distance(name, p),
            Candidate::Skip { near, .. } => near.distance(p),
        }
    }
}

impl Build for Adopt {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let target = match (&self.at, self.window) {
            (Some(at), None) => Target::At(at.point("at")?),
            (None, Some([a, b])) => Target::Window(Bounds2::new(point("window", a)?, point("window", b)?)),
            (Some(_), Some(_)) => return Err(invalid("give `at` or `window`, not both")),
            (None, None) => return Err(invalid("`adopt` needs `at` or `window`")),
        };
        let kinds = self.kinds.as_deref().unwrap_or(&ALL_KINDS);
        let wanted = |k: AdoptKind| kinds.contains(&k);
        let mm = detect::units_per_mm(cx.doc);
        let layers = self.wall_layers(cx);
        // Rooms close across the gaps of the walls found, so both are read before any is redrawn.
        let (found, masses) = if (wanted(AdoptKind::Wall) || wanted(AdoptKind::Room)) && !layers.is_empty() {
            let (pieces, masses) = detect::pieces(cx.doc, &layers, None, true);
            (detect::walls(pieces, cx.doc), masses)
        } else {
            (Vec::new(), Vec::new())
        };
        let room_names = if wanted(AdoptKind::Room) { rooms::candidates(cx.doc, &found, &layers) } else { Vec::new() };
        // In this order, so a wall wins a tie with the axis along its centre line.
        let mut candidates = if wanted(AdoptKind::Wall) { candidates(cx.doc, found, masses, &layers) } else { Vec::new() };
        if wanted(AdoptKind::Axis) {
            candidates.extend(axes::candidates(cx.doc));
        }
        candidates.extend(room_names);
        let picked: Vec<Candidate> = match target {
            Target::At(at) => {
                let reach = REACH_MM * mm;
                let nearest = candidates.into_iter().map(|c| (c.distance(at), c)).filter(|(d, _)| *d <= reach).min_by(|p, q| p.0.total_cmp(&q.0));
                let Some((_, found)) = nearest else {
                    return Err(invalid(format!(
                        "nothing to adopt at [{}, {}]: no wall, axis or room name was recognised within {}",
                        coord(at.x),
                        coord(at.y),
                        coord(reach)
                    )));
                };
                vec![found]
            }
            Target::Window(w) => candidates.into_iter().filter(|c| c.area().intersects(&w)).collect(),
        };
        let (mut walls, mut axis_lines, mut room_names) = (Vec::new(), Vec::new(), Vec::new());
        let mut skipped = Vec::new();
        for c in picked {
            match c {
                Candidate::Wall(w) => walls.push(w),
                Candidate::Axis(a) => axis_lines.push(a),
                Candidate::Room { room, .. } => room_names.push(room),
                Candidate::Skip { handles, why, .. } => skipped.push(json!({"handles": hexes(&handles), "why": why})),
            }
        }
        walls.sort_by(|p, q| p.layer.cmp(&q.layer).then(by_place(p.path[0], q.path[0])).then(by_place(p.path[1], q.path[1])));
        let (mut adopted, mut made) = if walls.is_empty() { (Vec::new(), Vec::new()) } else { redraw(cx, walls, &layers, mm)? };
        let (axes_adopted, axes_skipped, axes_made) = axes::adopt(cx, axis_lines)?;
        adopted.extend(axes_adopted);
        skipped.extend(axes_skipped);
        made.extend(axes_made);
        let (rooms_adopted, rooms_made) = rooms::adopt(cx, room_names)?;
        adopted.extend(rooms_adopted);
        made.extend(rooms_made);
        cx.facts.insert("adopted".into(), json!(adopted));
        cx.facts.insert("skipped".into(), json!(skipped));
        Ok(made)
    }
}

impl Adopt {
    /// The layers given, else the wall layers `drawing.detect` reads and the batch's wall layer.
    fn wall_layers(&self, cx: &Ctx) -> Vec<String> {
        let mut layers = detect::wall_layers(cx.doc, self.layers.as_deref());
        if self.layers.is_none()
            && let Some(l) = cx.doc.layer(cx.layers.name(Role::Wall))
            && !layers.iter().any(|n| n.eq_ignore_ascii_case(&l.name))
        {
            layers.push(l.name.clone());
        }
        layers
    }
}

/// The walls `found` on `layers`, the `masses` and MLINEs there left as drawn.
fn candidates(d: &Drawing, found: Vec<Found>, masses: Vec<Mass>, layers: &[String]) -> Vec<Candidate> {
    if layers.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Candidate> = found
        .into_iter()
        .map(|w| {
            if w.pieces.iter().any(|p| p.nested) {
                let area = band(&w);
                Candidate::Skip { handles: piece_handles(&w), why: IN_BLOCK, area, near: Spot::Box(area) }
            } else {
                Candidate::Wall(w)
            }
        })
        .collect();
    out.extend(masses.into_iter().map(|m| mass(d, m)));
    let wanted = lower(layers);
    out.extend(d.model.iter().filter(|e| matches!(e.kind, EntityKind::MLine(_)) && wanted.contains(&e.common.layer.to_ascii_lowercase())).map(|e| {
        let area = entity_bounds(d, e, 0);
        Candidate::Skip { handles: vec![e.handle], why: MLINE, area, near: Spot::Box(area) }
    }));
    out
}

fn mass(d: &Drawing, m: Mass) -> Candidate {
    // A mass inside a block reference carries its definition's handles.
    let why = match m.handles.first().and_then(|h| d.model.get(*h)) {
        None => IN_BLOCK,
        Some(e) if matches!(&e.kind, EntityKind::LwPolyline(pl) if pl.vertices.iter().any(|v| v.bulge != 0.0)) => CURVED,
        Some(_) => NOT_STRAIGHT,
    };
    Candidate::Skip { handles: m.handles, why, area: m.bbox, near: Spot::Box(m.bbox) }
}

/// A wall's centre line as a frame: `u` along it, `n` across, the line at `offset` along `n`.
#[derive(Clone, Copy)]
struct Frame {
    u: Vec2,
    n: Vec2,
    offset: f64,
    half: f64,
}

impl Frame {
    fn of(w: &Found) -> Frame {
        let u = (w.path[1] - w.path[0]).normalized();
        let n = u.perp();
        Frame { u, n, offset: w.path[0].dot(n), half: w.thickness / 2.0 }
    }

    fn along(&self, p: Vec2) -> f64 {
        p.dot(self.u)
    }

    fn across(&self, p: Vec2) -> f64 {
        p.dot(self.n) - self.offset
    }
}

/// A straight line of the user's on a wall layer: a LINE or a span of a polyline.
struct Seg {
    a: Vec2,
    b: Vec2,
    handle: Handle,
}

/// A wall to adopt: its centre line (its ends moved onto an L corner), whether the user drew a
/// line across each end, its gaps with which of the two faces is broken there, the openings of
/// the hand-edited AI wall it takes back by the gap they stand in, the user's objects it replaces
/// and its new id.
struct Plan {
    found: Found,
    frame: Frame,
    path: [Vec2; 2],
    capped: [bool; 2],
    gaps: Vec<(Gap, [bool; 2])>,
    openings: BTreeMap<usize, (String, Old)>,
    from: Vec<Handle>,
    id: String,
}

/// Redraw `walls` as tagged walls, then their openings. Returns the adopted list and what was drawn.
fn redraw(cx: &mut Ctx, walls: Vec<Found>, layers: &[String], mm: f64) -> Result<(Vec<Value>, Vec<Handle>)> {
    let tol = TOL_MM * mm;
    let segs = user_segments(cx.doc, layers);
    let edited = detect::edited_walls(cx.doc);
    let shapes = wall::shapes(cx.doc);
    // Ids are taken before the user's objects go, so a hand-edited wall's id is not given again.
    let mut taken = tag::ids(cx.doc, wall::KIND);
    let mut claimed: HashSet<Handle> = HashSet::new();
    let mut plans = Vec::with_capacity(walls.len());
    for found in walls {
        let frame = Frame::of(&found);
        let mut from: Vec<Handle> = found.pieces.iter().flat_map(|p| p.handles.iter().copied()).filter(|h| claimed.insert(*h)).collect();
        let ends = [frame.along(found.path[0]), frame.along(found.path[1])];
        let mut capped = [false; 2];
        for (cap, s) in capped.iter_mut().zip(ends) {
            let across = crossing(&segs, &frame, s, tol);
            *cap = !across.is_empty();
            from.extend(across.into_iter().filter(|h| claimed.insert(*h)));
        }
        let mut gaps = Vec::with_capacity(found.gaps.len());
        for g in &found.gaps {
            let s = frame.along(g.at);
            for edge in [s - g.width / 2.0, s + g.width / 2.0] {
                from.extend(crossing(&segs, &frame, edge, tol).into_iter().filter(|h| claimed.insert(*h)));
            }
            let broken = [-frame.half, frame.half].map(|off| !segs.iter().any(|seg| on_face(seg, &frame, off, s, tol)));
            gaps.push((g.clone(), broken));
        }
        // A wall edited by hand goes whole, its lines the pieces left out too.
        let stale: BTreeSet<String> = from.iter().filter(|h| edited.contains(h)).filter_map(|h| wall_id(cx.doc, *h)).collect();
        if !stale.is_empty() {
            let rest: Vec<Handle> = cx
                .doc
                .model
                .iter()
                .filter(|e| edited.contains(&e.handle) && wall_id(cx.doc, e.handle).is_some_and(|id| stale.contains(&id)))
                .map(|e| e.handle)
                .collect();
            from.extend(rest.into_iter().filter(|h| claimed.insert(*h)));
        }
        let mut openings = BTreeMap::new();
        for (name, old) in rebuild::openings_on(cx.doc, &shapes, |w| stale.contains(w)) {
            let Some((_, at, _)) = opening::placed(&old.data, &shapes) else { continue };
            let s = frame.along(at);
            let gap = gaps.iter().position(|(g, _)| (frame.along(g.at) - s).abs() <= g.width / 2.0 && frame.across(at).abs() <= frame.half + tol);
            if let Some(g) = gap {
                openings.entry(g).or_insert((name, old));
            }
        }
        let id = tag::new_id(None, "w", &taken, wall::KIND)?;
        taken.insert(id.clone());
        plans.push(Plan { path: found.path, frame, capped, gaps, openings, from, id, found });
    }
    snap_corners(&mut plans, tol);

    let looks: Vec<Common> =
        plans.iter().map(|p| p.from.first().and_then(|h| cx.doc.entity(*h)).map(|e| e.common.clone()).unwrap_or_default()).collect();
    let erased: Vec<Entity> = plans.iter().flat_map(|p| p.from.iter()).filter_map(|h| cx.doc.entity(*h).map(|e| (**e).clone())).collect();
    for e in &erased {
        cx.doc.remove_entity(e.handle);
    }
    for h in plans.iter().flat_map(|p| p.openings.values()).flat_map(|(_, old)| &old.drawn) {
        cx.doc.remove_entity(*h);
    }

    let mut made = Vec::new();
    for (p, look) in plans.iter().zip(&looks) {
        let op = ops::Wall {
            path: p.path.iter().map(|v| Loc::At([v.x, v.y])).collect(),
            thickness: p.found.thickness,
            fill: None,
            closed: false,
            justify: Justify::Center,
            id: None,
            plan: None,
            base: None,
            height: None,
        };
        let shape = Shape::from_op(&op, p.id.clone(), tag::next_seq(cx.doc))?;
        let layers = cx.layers.with(Role::Wall, &look.layer);
        made.extend(joins::join_in_place(&mut cx.on_layers(&layers), shape)?);
    }
    for p in &plans {
        uncap(cx.doc, p);
    }
    let mut jambs: Vec<(Handle, usize)> = Vec::new();
    let mut moved_over: Vec<Handle> = Vec::new();
    for (i, (p, look)) in plans.iter().zip(&looks).enumerate() {
        let layers = cx.layers.with(Role::Wall, &look.layer);
        for (g, (gap, broken)) in p.gaps.iter().enumerate() {
            if let Some((name, old)) = p.openings.get(&g) {
                let mut data = old.data.clone();
                data["wall"] = json!(p.id);
                let handles = rebuild::recut(cx, name, &data, old, None, false)?;
                moved_over.extend(handles.iter().filter(|h| !old.kept.contains(h)));
                made.extend(handles);
            } else if broken.iter().all(|b| *b) {
                let (kind, keep) = opening_of(cx.doc, gap);
                let (_, handles) = opening::adopt(&mut cx.on_layers(&layers), &p.id, gap.at, gap.width, kind, &keep)?;
                jambs.extend(handles.iter().filter(|h| !keep.contains(h)).map(|h| (*h, i)));
                made.extend(handles);
            } else {
                for (off, open) in [-p.frame.half, p.frame.half].into_iter().zip(broken) {
                    if *open {
                        open_face(cx.doc, p, off, gap, &mut made)?;
                    }
                }
            }
        }
    }

    let mut drawn: Vec<(Vec2, Vec2)> = Vec::new();
    for f in wall::wall_faces(cx.doc) {
        if let Some(i) = plans.iter().position(|p| p.id == f.wall) {
            restyle(cx.doc, f.handle, &looks[i])?;
            cx.doc.modify_entity(f.handle, |e| {
                tag::set_field(&mut e.common, tag::ADOPTED, json!(true));
                tag::set_field(&mut e.common, tag::FILL, json!(false));
            })?;
            drawn.push((f.a, f.b));
        }
    }
    for (h, i) in jambs {
        restyle(cx.doc, h, &looks[i])?;
        if let Some(EntityKind::Line(l)) = cx.doc.entity(h).map(|e| &e.kind) {
            drawn.push((l.a.xy(), l.b.xy()));
        }
    }
    for h in moved_over {
        if let Some(EntityKind::Line(l)) = cx.doc.entity(h).map(|e| &e.kind) {
            drawn.push((l.a.xy(), l.b.xy()));
        }
    }
    put_back(cx.doc, &erased, &drawn, tol)?;

    let mut seen = HashSet::new();
    made.retain(|h| seen.insert(*h) && cx.doc.entity(*h).is_some());
    let adopted = plans.iter().map(|p| json!({"kind": wall::KIND, "id": p.id, "from": hexes(&p.from)})).collect();
    Ok((adopted, made))
}

/// The user's straight lines on `layers`: untagged, or of a wall edited by hand.
fn user_segments(d: &Drawing, layers: &[String]) -> Vec<Seg> {
    let wanted = lower(layers);
    let edited = detect::edited_walls(d);
    d.model
        .iter()
        .filter(|e| wanted.contains(&e.common.layer.to_ascii_lowercase()) && (!has_tag(&e.common) || edited.contains(&e.handle)))
        .flat_map(|e| straight(e).into_iter().map(|(a, b)| Seg { a, b, handle: e.handle }))
        .collect()
}

/// The straight lines of a LINE or a polyline.
fn straight(e: &Entity) -> Vec<(Vec2, Vec2)> {
    match &e.kind {
        EntityKind::Line(l) => vec![(l.a.xy(), l.b.xy())],
        EntityKind::LwPolyline(pl) => {
            let n = pl.vertices.len();
            let spans = if pl.closed { n } else { n.saturating_sub(1) };
            (0..spans).filter(|i| pl.vertices[*i].bulge == 0.0).map(|i| (pl.vertices[i].p, pl.vertices[(i + 1) % n].p)).collect()
        }
        EntityKind::Polyline3d(pl) => {
            let pts: Vec<Vec2> = pl.points.iter().map(|p| p.xy()).collect();
            let mut out: Vec<(Vec2, Vec2)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
            if let (true, Some(first), Some(last)) = (pl.closed && pts.len() > 2, pts.first(), pts.last()) {
                out.push((*last, *first));
            }
            out
        }
        _ => Vec::new(),
    }
}

/// The user's lines across the wall at `s` along it: an end line or a jamb.
fn crossing(segs: &[Seg], f: &Frame, s: f64, tol: f64) -> Vec<Handle> {
    let mut out = Vec::new();
    for seg in segs {
        let at_s = [seg.a, seg.b].iter().all(|p| (f.along(*p) - s).abs() <= tol && f.across(*p).abs() <= f.half + tol);
        if at_s && (f.across(seg.a) - f.across(seg.b)).abs() >= f.half && !out.contains(&seg.handle) {
            out.push(seg.handle);
        }
    }
    out
}

/// Whether `seg` runs along the face at `off` across the wall, over the point `s` along it.
fn on_face(seg: &Seg, f: &Frame, off: f64, s: f64, tol: f64) -> bool {
    let (sa, sb) = (f.along(seg.a), f.along(seg.b));
    (f.across(seg.a) - off).abs() <= tol && (f.across(seg.b) - off).abs() <= tol && sa.min(sb) <= s && s <= sa.max(sb)
}

/// Two adopted walls whose ends both lie within the other's thickness of where their centre lines
/// cross meet in an L there, so the join mitres them as the user drew the corner.
fn snap_corners(plans: &mut [Plan], tol: f64) {
    let mut snapped = vec![[false; 2]; plans.len()];
    for i in 0..plans.len() {
        for j in i + 1..plans.len() {
            let (fi, fj) = (plans[i].frame, plans[j].frame);
            if fi.u.cross(fj.u).abs() < MIN_CROSSING_SIN {
                continue;
            }
            let Some(x) = wall::meet(plans[i].path[0], fi.u, plans[j].path[0], fj.u) else { continue };
            let end = |p: &Plan, done: [bool; 2], reach: f64| {
                (0..2).find(|&k| !done[k] && p.path[k].dist(x) <= reach + tol && p.path[1 - k].dist(x) > p.found.thickness)
            };
            let (ki, kj) = (end(&plans[i], snapped[i], plans[j].found.thickness), end(&plans[j], snapped[j], plans[i].found.thickness));
            if let (Some(ki), Some(kj)) = (ki, kj) {
                plans[i].path[ki] = x;
                plans[j].path[kj] = x;
                snapped[i][ki] = true;
                snapped[j][kj] = true;
            }
        }
    }
}

/// Take the end line off each free end of `p` the user drew open.
fn uncap(d: &mut Drawing, p: &Plan) {
    let shapes = wall::shapes(d);
    let Some(shape) = shapes.get(&p.id) else { return };
    let faces = wall::wall_faces(d);
    let tol = (shape.thickness * 0.05).min(wall::VALID_TOL);
    let mut open = Vec::new();
    for (k, (a, b, _)) in wall::free_ends(shape).into_iter().enumerate() {
        if !p.capped.get(k).copied().unwrap_or(true) {
            open.extend(wall::end_caps(shape, &faces, a, b, tol).into_iter().map(|f| f.handle));
        }
    }
    for h in open {
        d.remove_entity(h);
    }
}

/// The opening a gap becomes: the user's door block or swing, or window lines, kept as its own;
/// a gap with nothing of the user's in it (or only arch.apply objects) has its jambs only.
fn opening_of(d: &Drawing, gap: &Gap) -> (OpeningKind, Vec<Handle>) {
    let theirs = !gap.handles.is_empty() && gap.handles.iter().all(|h| d.model.get(*h).is_some_and(|e| !has_tag(&e.common)));
    match gap.hint {
        Hint::Door if theirs => (OpeningKind::Door, gap.handles.clone()),
        Hint::Window if theirs => (OpeningKind::Window, gap.handles.clone()),
        _ => (OpeningKind::Gap, Vec::new()),
    }
}

/// Break the face of `p` at `off` across over `gap`: the user drew that face open where another
/// wall meets it, and the other face through.
fn open_face(d: &mut Drawing, p: &Plan, off: f64, gap: &Gap, made: &mut Vec<Handle>) -> Result<()> {
    let f = &p.frame;
    let eps = p.found.thickness * opening::TOL;
    let s = f.along(gap.at);
    let (from, to) = (s - gap.width / 2.0, s + gap.width / 2.0);
    let lines: Vec<wall::Face> = wall::wall_faces(d)
        .into_iter()
        .filter(|l| l.wall == p.id && (f.across(l.a) - off).abs() <= eps && (f.across(l.b) - off).abs() <= eps)
        .collect();
    for l in lines {
        let (lo, hi) = if f.along(l.a) <= f.along(l.b) { (l.a, l.b) } else { (l.b, l.a) };
        let (slo, shi) = (f.along(lo), f.along(hi));
        if shi <= from + eps || slo >= to - eps {
            continue;
        }
        let mut rest = Vec::with_capacity(2);
        if from - slo > eps {
            rest.push((lo, lo + f.u * (from - slo)));
        }
        if shi - to > eps {
            rest.push((hi - f.u * (shi - to), hi));
        }
        joins::edit(d, l.handle, rest, None, made)?;
    }
    Ok(())
}

/// Give `h` the layer, colour, linetype, linetype scale and lineweight of the user's wall.
fn restyle(d: &mut Drawing, h: Handle, look: &Common) -> Result<()> {
    if d.entity(h).is_none() {
        return Ok(());
    }
    d.modify_entity(h, |e| {
        let c = &mut e.common;
        c.layer.clone_from(&look.layer);
        c.color = look.color;
        c.linetype.clone_from(&look.linetype);
        c.ltscale = look.ltscale;
        c.lineweight = look.lineweight;
    })?;
    Ok(())
}

/// Draw again, untagged, the parts of the user's objects the adopted walls do not draw: what ran
/// past them, a polyline's curves. A part along a drawn line, or inside a wall, is not drawn again.
fn put_back(d: &mut Drawing, erased: &[Entity], drawn: &[(Vec2, Vec2)], tol: f64) -> Result<()> {
    let bands: Vec<[Vec2; 4]> = wall::shapes(d).values().flat_map(|s| joins::bands(s, &[None, None])).map(|b| b.corners).collect();
    for e in erased {
        let mut common = e.common.clone();
        tag::untag(&mut common.xdata);
        let mut parts: Vec<EntityKind> =
            straight(e).into_iter().flat_map(|(a, b)| uncovered(a, b, drawn, &bands, tol)).map(|(a, b)| line(a, b)).collect();
        if matches!(e.kind, EntityKind::LwPolyline(_)) {
            parts.extend(explode_kind(d, e).into_iter().flatten().filter(|x| matches!(x.kind, EntityKind::Arc(_))).map(|x| x.kind));
        }
        for kind in parts {
            d.add(&Space::Model, common.clone(), kind)?;
        }
    }
    Ok(())
}

/// The parts of `a`–`b` longer than `tol` that no line of `drawn` runs along and no band holds.
fn uncovered(a: Vec2, b: Vec2, drawn: &[(Vec2, Vec2)], bands: &[[Vec2; 4]], tol: f64) -> Vec<(Vec2, Vec2)> {
    let len = a.dist(b);
    if len <= tol {
        return Vec::new();
    }
    let u = (b - a).normalized();
    let mut cuts: Vec<(f64, f64)> = Vec::new();
    for (c, d) in drawn {
        if u.cross(*c - a).abs() <= tol && u.cross(*d - a).abs() <= tol {
            let (s, t) = ((*c - a).dot(u), (*d - a).dot(u));
            cuts.push((s.min(t) - tol, s.max(t) + tol));
        }
    }
    for corners in bands {
        if let Some((t0, t1)) = joins::clip(a, b, corners, -tol) {
            cuts.push((t0 * len, t1 * len));
        }
    }
    cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut out = Vec::new();
    let mut from = 0.0_f64;
    for (s, t) in cuts {
        let s = s.min(len);
        if s - from > tol {
            out.push((a + u * from, a + u * s));
        }
        from = from.max(t);
    }
    if len - from > tol {
        out.push((a + u * from, b));
    }
    out
}

fn wall_id(d: &Drawing, h: Handle) -> Option<String> {
    let (kind, data) = read_tag(&d.entity(h)?.common)?;
    if kind != wall::KIND {
        return None;
    }
    data.get("id")?.as_str().map(str::to_string)
}

/// What a wall covers: its centre line grown by half its thickness.
fn band(w: &Found) -> Bounds2 {
    Bounds2::from_points(w.path).expand(w.thickness / 2.0)
}

fn piece_handles(w: &Found) -> Vec<Handle> {
    let mut out: Vec<Handle> = Vec::new();
    for h in w.pieces.iter().flat_map(|p| &p.handles) {
        if !out.contains(h) {
            out.push(*h);
        }
    }
    out
}

fn box_distance(b: &Bounds2, p: Vec2) -> f64 {
    let dx = (b.min.x - p.x).max(p.x - b.max.x).max(0.0);
    let dy = (b.min.y - p.y).max(p.y - b.max.y).max(0.0);
    dx.hypot(dy)
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let t = if d.len2() > 0.0 { ((p - a).dot(d) / d.len2()).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

fn by_place(p: Vec2, q: Vec2) -> std::cmp::Ordering {
    p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y))
}

fn lower(layers: &[String]) -> HashSet<String> {
    layers.iter().map(|l| l.to_ascii_lowercase()).collect()
}

fn hexes(handles: &[Handle]) -> Vec<String> {
    handles.iter().map(|h| h.hex()).collect()
}
