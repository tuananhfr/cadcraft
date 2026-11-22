//! Joins between a new wall and the tagged walls it touches. Two free ends that meet are mitred
//! into an L; an end that reaches into another wall within its own thickness is carried into it;
//! then every face running inside the other wall is cut away, which makes T and X joins.
//! An end still free then butts against a wall of the user's ahead of it, or inside it, with no
//! end line. Untagged objects are never edited; on the wall layer they raise `WALL_JOIN_SKIPPED`.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, Line, Space, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, shoelace};
use serde_json::Value;

use super::context::{Context, context};
use super::modify::coord;
use super::tag::{ADOPTED, FILL, read_tag, tag};
use super::wall::{self, KIND, Shape, meet};
use super::{Ctx, Role, column, detect, opening, room};
use crate::Result;

/// Geometric tolerance, as a part of the thinnest wall's thickness.
const TOL: f64 = 1e-4;
/// An L corner further than this many thicknesses from the path point is not mitred.
const MAX_MITRE: f64 = 10.0;
/// An end is carried into a wall it meets at 30° or more; a shallower one is an overlap.
const MIN_CROSSING_SIN: f64 = 0.5;
/// Past this cosine between the two directions an L doubles back over itself.
const MIN_TURN_COS: f64 = -0.98;
/// How far, in mm, a free end looks ahead for a wall of the user's to end against (at least its
/// own thickness).
const BUTT_REACH_MM: f64 = 300.0;

/// The area a wall segment covers: its two face lines and the corners joining them.
pub(crate) struct Band {
    pub corners: [Vec2; 4],
    /// The segment direction.
    pub dir: Vec2,
}

/// A wall line while the join is worked out: where it runs, the parts cut away (as parameters
/// along it) and whether it is to be removed.
struct Piece {
    handle: Option<Handle>,
    a: Vec2,
    b: Vec2,
    cuts: Vec<(f64, f64)>,
    gone: bool,
    changed: bool,
}

impl Piece {
    fn new(handle: Option<Handle>, (a, b): (Vec2, Vec2)) -> Piece {
        Piece { handle, a, b, cuts: Vec::new(), gone: false, changed: false }
    }
}

/// An existing tagged wall near the new one.
struct Other {
    shape: Shape,
    lines: Vec<Piece>,
    /// Face points replacing the square start and end, once mitred to the new wall.
    corners: [Option<[Vec2; 2]>; 2],
    moved: bool,
}

#[derive(Clone, Copy)]
enum Side {
    Start,
    End,
}

const ENDS: [Side; 2] = [Side::Start, Side::End];

/// A wall end: the path point, the direction pointing out of the wall, and the points of faces
/// `a` and `b` across it.
struct EndAt {
    at: Vec2,
    out: Vec2,
    faces: [Vec2; 2],
}

fn end_at(s: &Shape, side: Side) -> Option<EndAt> {
    let segments = s.segments();
    let (l, r) = s.offsets();
    let (at, u, out) = match side {
        Side::Start => {
            let (a, b) = *segments.first()?;
            let u = (b - a).normalized();
            (a, u, -u)
        }
        Side::End => {
            let (a, b) = *segments.last()?;
            let u = (b - a).normalized();
            (b, u, u)
        }
    };
    Some(EndAt { at, out, faces: [at + u.perp() * l, at + u.perp() * r] })
}

/// The face lines of `s` (face `a`, then face `b`), with mitred ends put in.
fn faces(s: &Shape, corners: &[Option<[Vec2; 2]>; 2]) -> [Vec<(Vec2, Vec2)>; 2] {
    let (l, r) = s.offsets();
    let mut f = [s.face(l), s.face(r)];
    for (k, face) in f.iter_mut().enumerate() {
        if let Some(c) = corners[0].and_then(|c| c.get(k).copied())
            && let Some(first) = face.first_mut()
        {
            first.0 = c;
        }
        if let Some(c) = corners[1].and_then(|c| c.get(k).copied())
            && let Some(last) = face.last_mut()
        {
            last.1 = c;
        }
    }
    f
}

pub(crate) fn bands(s: &Shape, corners: &[Option<[Vec2; 2]>; 2]) -> Vec<Band> {
    let [fa, fb] = faces(s, corners);
    s.segments().iter().zip(fa.iter().zip(&fb)).map(|((p, q), (a, b))| Band { corners: [a.0, a.1, b.1, b.0], dir: (*q - *p).normalized() }).collect()
}

fn bands_bounds(bands: &[Band]) -> Bounds2 {
    Bounds2::from_points(bands.iter().flat_map(|b| b.corners))
}

/// Where `s` reaches other walls: a join looks at every wall whose reach meets the new one's.
pub(crate) fn reach(s: &Shape) -> Bounds2 {
    bands_bounds(&bands(s, &[None, None])).expand(2.0 * s.thickness)
}

/// Draw `new`, join it to the tagged walls it touches and butt its free ends against the user's
/// walls. Returns the new wall's lines and the lines of other walls it changed or split off.
pub(crate) fn join(cx: &mut Ctx, new: Shape) -> Result<Vec<Handle>> {
    join_walls(cx, new, true)
}

/// [`join`] without the butt against the user's walls, for a wall drawn again where the user drew
/// it (`adopt`): its ends stay where they were.
pub(crate) fn join_in_place(cx: &mut Ctx, new: Shape) -> Result<Vec<Handle>> {
    join_walls(cx, new, false)
}

fn join_walls(cx: &mut Ctx, mut new: Shape, butt_users: bool) -> Result<Vec<Handle>> {
    let near = reach(&new);
    let mut by_wall: BTreeMap<String, Vec<Piece>> = BTreeMap::new();
    for f in wall::wall_faces(cx.doc) {
        by_wall.entry(f.wall).or_default().push(Piece::new(Some(f.handle), (f.a, f.b)));
    }
    let mut others: Vec<Other> = wall::shapes(cx.doc)
        .into_values()
        .filter(|s| reach(s).intersects(&near))
        .map(|shape| Other { lines: by_wall.remove(&shape.id).unwrap_or_default(), shape, corners: [None, None], moved: false })
        .collect();
    let eps = others.iter().map(|o| o.shape.thickness).fold(new.thickness, f64::min) * TOL;

    // The new wall's ends: an L with a free end, else into a wall it reaches, else a free end.
    let mut corners = [None, None];
    let mut caps = [!new.closed, !new.closed];
    let mut cap_keep = Vec::new();
    let mut users: Option<(Context, f64)> = None;
    let mut butts: Vec<Butted> = Vec::new();
    if !new.closed {
        for (k, side) in ENDS.into_iter().enumerate() {
            let Some(end) = end_at(&new, side) else { continue };
            if let Some(m) = mitre(&end, new.thickness, &mut others, eps) {
                corners[k] = Some(m.faces);
                caps[k] = false;
                cap_keep.extend(m.cap_keep);
                continue;
            }
            let other_bands: Vec<Band> = others.iter().flat_map(|o| bands(&o.shape, &o.corners)).collect();
            // Already inside a wall, carried into one, or ending on its face: no end line.
            if other_bands.iter().any(|b| inside(end.at, &b.corners, eps)) {
                caps[k] = false;
            } else if let Some(d) = carry(end.at, end.out, new.thickness, &other_bands, eps) {
                extend(&mut new.path, side, end.out * d);
                caps[k] = false;
            } else if other_bands.iter().any(|b| inside(end.at, &b.corners, -eps)) {
                caps[k] = false;
            } else if butt_users {
                let (user, reach) = users.get_or_insert_with(|| user_walls(cx, &new));
                if let Some(b) = butt(&new, side, &end, user, *reach, eps) {
                    extend(&mut new.path, side, end.out * b.by);
                    corners[k] = Some(b.faces);
                    caps[k] = false;
                    butts.push(b);
                }
            }
        }
    }
    for b in &butts {
        cx.warn(
            "WALL_BUTTED",
            format!(
                "wall `{}` ends against the existing wall on layer {} at [{}, {}], which was left as drawn; adopt that wall to join it",
                new.id,
                b.layer,
                coord(b.at.x),
                coord(b.at.y)
            ),
        );
    }
    let new_bands = bands(&new, &corners);

    // Free ends of the other walls that the new wall reaches.
    for o in others.iter_mut().filter(|o| !o.shape.closed) {
        for (k, side) in ENDS.into_iter().enumerate() {
            if o.corners.get(k).is_some_and(Option::is_some) {
                continue;
            }
            let Some(end) = end_at(&o.shape, side) else { continue };
            let Some(cap) = cap_of(&o.lines, &end, eps) else { continue };
            if new_bands.iter().any(|b| inside(end.at, &b.corners, eps)) {
                remove(&mut o.lines, cap);
            } else if let Some(d) = carry(end.at, end.out, o.shape.thickness, &new_bands, eps) {
                let by = end.out * d;
                for f in end.faces {
                    move_end(&mut o.lines, f, f + by, end.out, eps);
                }
                remove(&mut o.lines, cap);
                extend(&mut o.shape.path, side, by);
                o.moved = true;
            } else if new_bands.iter().any(|b| inside(end.at, &b.corners, -eps)) {
                remove(&mut o.lines, cap);
            }
        }
    }

    let [fa, fb] = faces(&new, &corners);
    let mut lines: Vec<Piece> = fa.iter().chain(&fb).map(|f| Piece::new(None, *f)).collect();
    if let (true, Some(a), Some(b)) = (caps[0], fa.first(), fb.first()) {
        lines.push(Piece::new(None, (a.0, b.0)));
    }
    if let (true, Some(a), Some(b)) = (caps[1], fa.last(), fb.last()) {
        lines.push(Piece::new(None, (a.1, b.1)));
    }
    lines.extend(cap_keep.into_iter().map(|c| Piece::new(None, c)));
    for o in &mut others {
        for b in bands(&o.shape, &o.corners) {
            cut_inside(&mut lines, &b, eps);
        }
        for b in &new_bands {
            cut_inside(&mut o.lines, b, eps);
        }
    }

    let met: HashSet<Handle> = butts.iter().map(|b| b.handle).collect();
    skipped(cx, &new, &new_bands, eps, &met);
    let data = new.data();
    let mut made = Vec::new();
    for p in &lines {
        for (a, b) in remaining(p, eps) {
            made.push(cx.add_tagged(Role::Wall, line(a, b), KIND, &data)?);
        }
    }
    for o in &others {
        let retag = o.moved.then(|| o.shape.data());
        for p in &o.lines {
            if let Some(h) = p.handle
                && (p.changed || retag.is_some())
            {
                let rest = if p.gone { Vec::new() } else { remaining(p, eps) };
                edit(cx.doc, h, rest, retag.as_ref(), &mut made)?;
            }
        }
    }
    // Edit, move, delete and adopt draw walls again through here: each stays cut by its columns.
    column::cut_reached(cx, &mut made)?;
    Ok(made)
}

/// The new wall's side of a mitre: its face points at the corner, and the parts of its end cap
/// to keep.
struct Mitred {
    faces: [Vec2; 2],
    cap_keep: Vec<(Vec2, Vec2)>,
}

/// Mitre the new wall's `end` with a free end of another wall at the same point, as one path
/// turning the corner.
fn mitre(end: &EndAt, thickness: f64, others: &mut [Other], eps: f64) -> Option<Mitred> {
    for o in others.iter_mut().filter(|o| !o.shape.closed) {
        for (k, side) in ENDS.into_iter().enumerate() {
            if o.corners.get(k).is_some_and(Option::is_some) {
                continue;
            }
            let Some(theirs) = end_at(&o.shape, side) else { continue };
            if !theirs.at.near(end.at, eps) {
                continue;
            }
            let Some(cap) = cap_of(&o.lines, &theirs, eps) else { continue };
            // Along the new wall into the corner, then along the other one away from it.
            let (into, away) = (end.out, -theirs.out);
            if into.dot(away) < MIN_TURN_COS {
                continue;
            }
            let ours = by_side(end, into);
            let them = by_side(&theirs, away);
            let mut mine = end.faces;
            let mut their = theirs.faces;
            let mut straight = true;
            for (i, j) in [(ours.0, them.0), (ours.1, them.1)] {
                let (Some(p), Some(q)) = (end.faces.get(i).copied(), theirs.faces.get(j).copied()) else { return None };
                // Parallel faces (a straight continuation) keep their own end points.
                if let Some(c) = meet(p, into, q, away)
                    && let (Some(m), Some(t)) = (mine.get_mut(i), their.get_mut(j))
                {
                    *m = c;
                    *t = c;
                    straight = false;
                }
            }
            let limit = MAX_MITRE * o.shape.thickness.max(thickness);
            if mine.iter().chain(&their).any(|c| c.dist(end.at) > limit) {
                continue;
            }
            for (f, c) in theirs.faces.iter().zip(their) {
                move_end(&mut o.lines, *f, c, theirs.out, eps);
            }
            let cap_keep = if straight {
                steps(end, &theirs, &mut o.lines, cap, eps)
            } else {
                remove(&mut o.lines, cap);
                Vec::new()
            };
            if let Some(slot) = o.corners.get_mut(k) {
                *slot = Some(their);
            }
            return Some(Mitred { faces: mine, cap_keep });
        }
    }
    None
}

/// A straight continuation between walls whose faces do not line up leaves a step across the
/// joint, so each wall keeps the part of its end cap that the other's cap does not cover. Cuts the
/// other wall's cap line `cap` down to its part and returns the new wall's part.
fn steps(end: &EndAt, theirs: &EndAt, lines: &mut [Piece], cap: usize, eps: f64) -> Vec<(Vec2, Vec2)> {
    let across = end.out.perp();
    let at = |p: Vec2| across.dot(p - end.at);
    let span = |[f, g]: [Vec2; 2]| (at(f).min(at(g)), at(f).max(at(g)));
    let (ours, them) = (span(end.faces), span(theirs.faces));
    if minus(them, ours, eps).is_empty() {
        remove(lines, cap);
    } else if let Some(p) = lines.get_mut(cap) {
        let (lo, hi) = (them.0.max(ours.0), them.1.min(ours.1));
        if hi - lo > eps {
            let (pa, pb) = (at(p.a), at(p.b));
            let t = |s: f64| ((s - pa) / (pb - pa)).clamp(0.0, 1.0);
            let (t0, t1) = (t(lo), t(hi));
            p.cuts.push((t0.min(t1), t0.max(t1)));
            p.changed = true;
        }
    }
    minus(ours, them, eps).into_iter().map(|(s0, s1)| (end.at + across * s0, end.at + across * s1)).collect()
}

/// The parts of interval `a` outside interval `b` that are longer than `eps`.
fn minus(a: (f64, f64), b: (f64, f64), eps: f64) -> Vec<(f64, f64)> {
    [(a.0, a.1.min(b.0)), (a.0.max(b.1), a.1)].into_iter().filter(|(s0, s1)| s1 - s0 > eps).collect()
}

/// The indices of the left and the right face of `end`, going along `dir`.
fn by_side(end: &EndAt, dir: Vec2) -> (usize, usize) {
    let side = |f: Vec2| dir.cross(f - end.at);
    if side(end.faces[0]) >= side(end.faces[1]) { (0, 1) } else { (1, 0) }
}

/// The line across a free end, if the end still has it.
fn cap_of(lines: &[Piece], end: &EndAt, eps: f64) -> Option<usize> {
    let [f, g] = end.faces;
    lines.iter().position(|p| !p.gone && ((p.a.near(f, eps) && p.b.near(g, eps)) || (p.a.near(g, eps) && p.b.near(f, eps))))
}

fn remove(lines: &mut [Piece], i: usize) {
    if let Some(p) = lines.get_mut(i) {
        p.gone = true;
        p.changed = true;
    }
}

/// Move the end at `from` of the face line running from there back along `-out` to `to`.
fn move_end(lines: &mut [Piece], from: Vec2, to: Vec2, out: Vec2, eps: f64) {
    for p in lines.iter_mut().filter(|p| !p.gone) {
        let along = |q: Vec2| out.cross(q - from).abs() <= eps;
        if p.a.near(from, eps) && along(p.b) && !p.b.near(from, eps) {
            p.a = to;
            p.changed = true;
        } else if p.b.near(from, eps) && along(p.a) && !p.a.near(from, eps) {
            p.b = to;
            p.changed = true;
        }
    }
}

fn extend(path: &mut [Vec2], side: Side, by: Vec2) {
    let end = match side {
        Side::Start => path.first_mut(),
        Side::End => path.last_mut(),
    };
    if let Some(p) = end {
        *p += by;
    }
}

/// How far from `at` along `out` the end goes to sit in the middle of the first wall it enters
/// within `reach`; `None` when it enters none, or only along one.
fn carry(at: Vec2, out: Vec2, reach: f64, bands: &[Band], eps: f64) -> Option<f64> {
    // Square bands leave the outer corner of an L out, so running along a band's edge counts as
    // entering it; but an end already touching a wall would only be pushed past that joint, into
    // the wall running on from it, and overlap that wall.
    let touching = bands.iter().any(|b| inside(at, &b.corners, -eps));
    bands
        .iter()
        .filter(|b| out.cross(b.dir).abs() >= MIN_CROSSING_SIN)
        .filter_map(|b| {
            let bb = Bounds2::from_points(b.corners);
            let length = reach + bb.width().hypot(bb.height());
            let (t0, t1) = clip(at, at + out * length, &b.corners, 0.0)?;
            let (enter, leave) = (t0 * length, t1 * length);
            let along_edge = !inside(at + out * ((enter + leave) / 2.0), &b.corners, eps);
            (enter <= reach && leave - enter > eps && !(touching && along_edge)).then_some((enter, (enter + leave) / 2.0))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, mid)| mid)
}

/// The user's walls around `new` on the wall layers (those `drawing.detect` reads and the batch's),
/// and how far ahead of an end they are looked for.
fn user_walls(cx: &Ctx, new: &Shape) -> (Context, f64) {
    let mut layers = detect::wall_layers(cx.doc, None);
    let own = cx.layers.name(Role::Wall);
    if !layers.iter().any(|l| l.eq_ignore_ascii_case(own)) {
        layers.push(own.to_string());
    }
    let ahead = (BUTT_REACH_MM * detect::units_per_mm(cx.doc)).max(new.thickness);
    (context(cx.doc, &layers, reach(new).expand(ahead)), ahead)
}

/// A free end put against a wall of the user's: how far it moves out of the wall (back when
/// negative), its face points there, and where and what it met.
struct Butted {
    by: f64,
    faces: [Vec2; 2],
    at: Vec2,
    layer: String,
    handle: Handle,
}

/// The user's face the free `end` of `new` ends against: the first one its centre line crosses
/// at 30° or more within `reach`, or, when the end lies inside a user's wall, the face it went in
/// through (only while the end segment stays longer than the wall is thick).
fn butt(new: &Shape, side: Side, end: &EndAt, user: &Context, reach: f64, eps: f64) -> Option<Butted> {
    if user.is_empty() {
        return None;
    }
    let (by, hit) = if user.holds(end.at, eps) {
        let segments = new.segments();
        let (p, q) = match side {
            Side::Start => *segments.first()?,
            Side::End => *segments.last()?,
        };
        let room = p.dist(q) - new.thickness;
        let hit = user.hit(end.at, -end.out, reach.min(room), MIN_CROSSING_SIN, eps)?;
        (-hit.distance, hit)
    } else {
        let hit = user.hit(end.at, end.out, reach, MIN_CROSSING_SIN, eps)?;
        (hit.distance, hit)
    };
    let along = (hit.face.b - hit.face.a).normalized();
    let faces = end.faces.map(|f| {
        let p = f + end.out * by;
        meet(p, end.out, hit.face.a, along).unwrap_or(p)
    });
    Some(Butted { by, faces, at: end.at + end.out * by, layer: hit.layer.to_string(), handle: hit.face.handle })
}

/// Cut away the parts of `lines` that run strictly inside `band`; a line along its edge stays.
fn cut_inside(lines: &mut [Piece], band: &Band, eps: f64) {
    for p in lines.iter_mut().filter(|p| !p.gone) {
        let len = p.a.dist(p.b);
        if let Some((t0, t1)) = clip(p.a, p.b, &band.corners, 0.0)
            && (t1 - t0) * len > eps
            && inside(p.a.lerp(p.b, (t0 + t1) / 2.0), &band.corners, eps)
        {
            p.cuts.push((t0, t1));
            p.changed = true;
        }
    }
}

/// What is left of a piece after its cuts.
fn remaining(p: &Piece, eps: f64) -> Vec<(Vec2, Vec2)> {
    let len = p.a.dist(p.b);
    let mut cuts = p.cuts.clone();
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out = Vec::new();
    let mut from = 0.0_f64;
    for (t0, t1) in cuts {
        if (t0 - from) * len > eps {
            out.push((p.a.lerp(p.b, from), p.a.lerp(p.b, t0)));
        }
        from = from.max(t1);
    }
    if (1.0 - from) * len > eps {
        out.push((p.a.lerp(p.b, from), p.b));
    }
    out
}

/// The part of the segment `a`–`b` (as parameters) inside the convex polygon `poly`, its edges
/// moved out by `tol`.
pub(crate) fn clip(a: Vec2, b: Vec2, poly: &[Vec2], tol: f64) -> Option<(f64, f64)> {
    let sign = if shoelace(poly) >= 0.0 { 1.0 } else { -1.0 };
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let edge = (*q - *p).normalized();
        if edge == Vec2::ZERO {
            continue;
        }
        let da = sign * edge.cross(a - *p) + tol;
        let db = sign * edge.cross(b - *p) + tol;
        if da < 0.0 && db < 0.0 {
            return None;
        }
        if da < 0.0 {
            t0 = t0.max(da / (da - db));
        } else if db < 0.0 {
            t1 = t1.min(da / (da - db));
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// Whether `p` is inside the convex polygon `poly` by more than `margin` (a negative margin
/// lets it lie that far outside).
pub(crate) fn inside(p: Vec2, poly: &[Vec2], margin: f64) -> bool {
    let sign = if shoelace(poly) >= 0.0 { 1.0 } else { -1.0 };
    poly.iter().zip(poly.iter().cycle().skip(1)).all(|(a, b)| {
        let edge = (*b - *a).normalized();
        edge == Vec2::ZERO || sign * edge.cross(p - *a) > margin
    })
}

pub(crate) fn line(a: Vec2, b: Vec2) -> EntityKind {
    EntityKind::Line(Line { a: a.to3(0.0), b: b.to3(0.0) })
}

/// Replace wall line `h` with the pieces `rest` (none removes it), keeping its properties. A line
/// that only takes a new tag keeps its handle. One that moves or splits becomes new lines, so
/// associative dimensions and hatches let go of it and stay where they were drawn instead of
/// following an end to a mitre or a jamb.
pub(crate) fn edit(doc: &mut Drawing, h: Handle, rest: Vec<(Vec2, Vec2)>, retag: Option<&Value>, made: &mut Vec<Handle>) -> Result<()> {
    let Some(e) = doc.entity(h) else { return Ok(()) };
    let mut common = e.common.clone();
    if let Some(data) = retag {
        // A wall adopt took back stays the user's and unfilled whatever its new shape.
        let mut data = data.clone();
        if let (Some((_, old)), Value::Object(fields)) = (read_tag(&common), &mut data) {
            for key in [ADOPTED, FILL] {
                if let Some(v) = old.get(key) {
                    fields.entry(key).or_insert_with(|| v.clone());
                }
            }
        }
        tag(&mut common, KIND, &data);
    }
    let unmoved = matches!((&e.kind, rest.as_slice()), (EntityKind::Line(l), [(a, b)]) if l.a.xy() == *a && l.b.xy() == *b);
    if unmoved {
        doc.modify_entity(h, |e| e.common = common)?;
        made.push(h);
        return Ok(());
    }
    doc.remove_entity(h);
    for (a, b) in rest {
        made.push(doc.add(&Space::Model, common.clone(), line(a, b))?);
    }
    Ok(())
}

/// Warn about untagged objects on the wall layer that the new wall touches, other than those it
/// butted against (`met`). An object whose tag no longer matches its place (a copy, say) counts as
/// untagged.
fn skipped(cx: &mut Ctx, new: &Shape, bands: &[Band], eps: f64, met: &HashSet<Handle>) {
    let walls = wall::shapes(cx.doc);
    let arch: HashSet<Handle> = wall::wall_faces(cx.doc)
        .into_iter()
        .map(|f| f.handle)
        .chain(opening::members(cx.doc, &walls).into_iter().map(|(h, _)| h))
        .chain(room::members(cx.doc).into_iter().map(|(h, _)| h))
        .collect();
    let layers = cx.layers;
    let layer = layers.name(Role::Wall);
    let area = bands_bounds(bands).expand(eps);
    let hit: Vec<String> = cx
        .doc
        .model
        .iter()
        .filter(|e| {
            e.common.layer.eq_ignore_ascii_case(layer)
                && !arch.contains(&e.handle)
                && !met.contains(&e.handle)
                && touches(cx.doc, e, bands, area, eps)
        })
        .map(|e| e.handle.hex())
        .collect();
    if hit.is_empty() {
        return;
    }
    let shown = hit.iter().take(10).cloned().collect::<Vec<_>>().join(", ");
    cx.warn(
        "WALL_JOIN_SKIPPED",
        format!(
            "wall `{}` touches {} object(s) on layer {layer} that arch.apply did not draw ({shown}{}); they were not joined or cut",
            new.id,
            hit.len(),
            if hit.len() > 10 { ", …" } else { "" }
        ),
    );
}

fn touches(doc: &Drawing, e: &Entity, bands: &[Band], area: Bounds2, eps: f64) -> bool {
    match &e.kind {
        EntityKind::Line(l) => bands.iter().any(|b| clip(l.a.xy(), l.b.xy(), &b.corners, eps).is_some()),
        _ => {
            let bb = entity_bounds(doc, e, 0);
            bb.intersects(&area) && bands.iter().any(|b| Bounds2::from_points(b.corners).expand(eps).intersects(&bb))
        }
    }
}
