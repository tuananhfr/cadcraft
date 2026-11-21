//! The `opening` op: a door or a window in a tagged wall. It snaps onto the wall's centre line,
//! cuts a gap in both faces with a jamb line at each side, and draws a door leaf with its 90°
//! swing, or a window's three lines. A gap (from `adopt`) has its jambs only. An opening that
//! `adopt` made of the user's door block or window lines keeps them (`keep` in its tag): they
//! move with it and stand for its leaf or glass.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Drawing, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Mat3, Vec2};
use serde_json::{Value, json};

use super::joins::{edit, line};
use super::ops::{Hinge, Kind, Opening, OpeningKind, Side};
use super::tag::{self, read_tag};
use super::wall::{self, Shape, VALID_TOL};
use super::{Build, Ctx, LIMIT, Role, invalid, modify, point, positive};
use crate::cmd::modify::transform_kind;
use crate::{EngineError, Result};

pub(crate) const KIND: &str = "opening";

/// Geometric tolerance, as a part of the wall thickness.
pub(crate) const TOL: f64 = 1e-4;

/// A place on a wall's centre line: a segment of the wall and how far along it.
pub(crate) struct Spot<'a> {
    wall: &'a Shape,
    start: Vec2,
    pub(crate) dir: Vec2,
    pub(crate) along: f64,
    /// How far the point looked for is from it.
    off: f64,
}

impl Spot<'_> {
    /// The point `t` along the segment and `off` to its left, from the path.
    pub(crate) fn at(&self, t: f64, off: f64) -> Vec2 {
        self.start + self.dir * t + self.dir.perp() * off
    }
}

/// The place on the centre lines of `walls` nearest to `at`.
pub(crate) fn nearest<'a>(walls: impl Iterator<Item = &'a Shape>, at: Vec2) -> Option<Spot<'a>> {
    let mut best: Option<Spot<'a>> = None;
    for wall in walls {
        let centre = wall.centre();
        for (a, b) in wall.segments() {
            let dir = (b - a).normalized();
            let along = (at - a).dot(dir).clamp(0.0, a.dist(b));
            let off = at.dist(a + dir * along + dir.perp() * centre);
            if best.as_ref().is_none_or(|s| off < s.off) {
                best = Some(Spot { wall, start: a, dir, along, off });
            }
        }
    }
    best
}

/// A face line of the wall that holds the whole gap, as its ends ordered along the segment.
struct Held {
    handle: Handle,
    lo: (f64, Vec2),
    hi: (f64, Vec2),
}

/// An opening to cut: as an `opening` op asks for it, or as a stored tag gives it back.
struct Cut<'a> {
    id: &'a str,
    wall: Option<&'a str>,
    at: Vec2,
    width: f64,
    kind: OpeningKind,
    hinge: Option<Hinge>,
    side: Option<Side>,
    into: Option<Vec2>,
    hinge_toward: Option<Vec2>,
    /// The tag of an opening drawn again, kept with every field it had.
    stored: Option<&'a Value>,
    /// The user's door block or window lines, tagged as the opening instead of drawing its own.
    keep: &'a [Handle],
    /// Where `keep` stood: the point on the centre line and the wall's direction there.
    kept_at: Option<(Vec2, Vec2)>,
}

impl Build for Opening {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let width = positive("width", self.width)?;
        if self.kind == OpeningKind::Window && (self.into.is_some() || self.hinge_toward.is_some()) {
            return Err(invalid("`into` and `hinge_toward` are for doors"));
        }
        if self.into.is_some() && self.side.is_some() {
            return Err(invalid("give `into` or `side`, not both"));
        }
        if self.hinge_toward.is_some() && self.hinge.is_some() {
            return Err(invalid("give `hinge_toward` or `hinge`, not both"));
        }
        let into = self.into.as_ref().map(|p| p.point("into")).transpose()?;
        let hinge_toward = self.hinge_toward.as_ref().map(|p| p.point("hinge_toward")).transpose()?;
        let id = tag::new_id(self.id.as_deref(), "o", &tag::ids(cx.doc, KIND), KIND)?;
        let wanted = Cut {
            id: &id,
            wall: self.wall.as_deref(),
            at,
            width,
            kind: self.kind,
            hinge: self.hinge,
            side: self.side,
            into,
            hinge_toward,
            stored: None,
            keep: &[],
            kept_at: None,
        };
        let made = cut(cx, &wanted)?;
        cx.id = Some(id);
        Ok(made)
    }
}

/// Cut a tagged opening again from its tag `data`, which it keeps (id, `seq` and all); `at` is
/// put back on the wall's centre line. A tag without `hinge` or `side` reads as `start`/`left`.
/// `keep`, the user's objects of an opening whose tag says `keep`, move rigidly from `kept_at`
/// (see [`place`]) to its new place and stand for its leaf or glass. It fails, naming the
/// opening, when its wall no longer has room for it.
pub(crate) fn redraw(cx: &mut Ctx, data: &Value, keep: &[Handle], kept_at: Option<(Vec2, Vec2)>) -> Result<Vec<Handle>> {
    let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
    let unreadable = || invalid(format!("opening `{id}` cannot be drawn again from its tag"));
    let wall = data.get("wall").and_then(Value::as_str).ok_or_else(unreadable)?;
    let at = data.get("at").and_then(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?])).ok_or_else(unreadable)?;
    let width = data.get("width").and_then(Value::as_f64).ok_or_else(unreadable)?;
    let kind: OpeningKind = data.get("type").and_then(|t| serde_json::from_value(t.clone()).ok()).ok_or_else(unreadable)?;
    let hinge: Hinge = data.get("hinge").map_or(Some(Hinge::Start), |h| serde_json::from_value(h.clone()).ok()).ok_or_else(unreadable)?;
    let side: Side = data.get("side").map_or(Some(Side::Left), |v| serde_json::from_value(v.clone()).ok()).ok_or_else(unreadable)?;
    let stored = Cut {
        id,
        wall: Some(wall),
        at: point("at", at)?,
        width: positive("width", width)?,
        kind,
        hinge: Some(hinge),
        side: Some(side),
        into: None,
        hinge_toward: None,
        stored: Some(data),
        keep,
        kept_at,
    };
    cut(cx, &stored)
}

/// Cut an opening of `kind` for `adopt` in wall `wall` at `at`, tagging `keep` (the user's door
/// block or window lines there, left as drawn) as its door or window. Returns its id and objects.
pub(crate) fn adopt(cx: &mut Ctx, wall: &str, at: Vec2, width: f64, kind: OpeningKind, keep: &[Handle]) -> Result<(String, Vec<Handle>)> {
    let id = tag::new_id(None, "o", &tag::ids(cx.doc, KIND), KIND)?;
    let wanted = Cut {
        id: &id,
        wall: Some(wall),
        at,
        width,
        kind,
        hinge: None,
        side: None,
        into: None,
        hinge_toward: None,
        stored: None,
        keep,
        kept_at: None,
    };
    let made = cut(cx, &wanted)?;
    let ours = |d: &Drawing, h: Handle| {
        d.entity(h).and_then(|e| read_tag(&e.common)).is_some_and(|(k, data)| k == KIND && data.get("id").and_then(Value::as_str) == Some(&id))
    };
    for h in made.iter().copied().filter(|h| ours(cx.doc, *h)).collect::<Vec<_>>() {
        cx.doc.modify_entity(h, |e| tag::set_field(&mut e.common, tag::ADOPTED, json!(true)))?;
    }
    Ok((id, made))
}

/// Cut the gap of `c` in both faces of its wall, with a jamb at each side, and draw its leaf or
/// window lines.
fn cut(cx: &mut Ctx, c: &Cut) -> Result<Vec<Handle>> {
    let (at, width, id) = (c.at, c.width, c.id);
    let shapes = wall::shapes(cx.doc);
    let found = match c.wall {
        Some(w) => {
            if c.stored.is_none() {
                modify::fresh(cx.doc, Kind::Wall, w)?;
            }
            let wall = shapes.get(w).ok_or_else(|| invalid(format!("there is no wall `{w}` drawn by arch.apply in the drawing")))?;
            nearest(std::iter::once(wall), at)
        }
        None => nearest(shapes.values(), at),
    };
    let where_ = format!("[{}, {}]", num(at.x), num(at.y));
    let spot =
        found.ok_or_else(|| invalid(format!("no wall within its thickness of `at` {where_}: the drawing has no walls drawn by arch.apply")))?;
    let thickness = spot.wall.thickness;
    if spot.off > thickness && c.stored.is_some() {
        return Err(no_longer_fits(id, width, &spot.wall.id));
    }
    if spot.off > thickness {
        return Err(invalid(format!(
            "no wall within its thickness of `at` {where_}: the centre line of the nearest, `{}`, is {} away",
            spot.wall.id,
            num(spot.off)
        )));
    }
    let eps = thickness * TOL;
    let (l, r) = spot.wall.offsets();
    let centre = spot.at(spot.along, spot.wall.centre());
    if spot.off > eps {
        cx.warn(
            "OPENING_SNAPPED",
            format!(
                "`at` {where_} was moved {} onto the centre line of wall `{}`, to [{}, {}]",
                num(spot.off),
                spot.wall.id,
                num(centre.x),
                num(centre.y)
            ),
        );
    }
    let (t0, t1) = (spot.along - width / 2.0, spot.along + width / 2.0);
    let faces = wall::wall_faces(cx.doc);
    let mut held = Vec::with_capacity(2);
    for off in [l, r] {
        let base = spot.at(0.0, off);
        let on = |p: Vec2| spot.dir.cross(p - base).abs() <= eps;
        let pieces: Vec<Held> = faces
            .iter()
            .filter(|f| f.wall == spot.wall.id && on(f.a) && on(f.b))
            .map(|f| {
                let (sa, sb) = ((f.a - base).dot(spot.dir), (f.b - base).dot(spot.dir));
                let (lo, hi) = if sa <= sb { ((sa, f.a), (sb, f.b)) } else { ((sb, f.b), (sa, f.a)) };
                Held { handle: f.handle, lo, hi }
            })
            .collect();
        let room = pieces.iter().filter(|p| p.lo.0 <= spot.along && spot.along <= p.hi.0).map(|p| p.hi.0 - p.lo.0).fold(0.0, f64::max);
        let Some(piece) = pieces.into_iter().find(|p| p.lo.0 <= t0 + eps && t1 <= p.hi.0 + eps) else {
            if c.stored.is_some() {
                return Err(no_longer_fits(id, width, &spot.wall.id));
            }
            return Err(invalid(format!(
                "a {} wide opening does not fit on wall `{}` at {where_}: the face there runs {} between corners, joins and other openings",
                num(width),
                spot.wall.id,
                num(room)
            )));
        };
        held.push((piece, off));
    }

    let mut made = Vec::new();
    for (piece, off) in held {
        let mut rest = Vec::with_capacity(2);
        if t0 - piece.lo.0 > eps {
            rest.push((piece.lo.1, spot.at(t0, off)));
        }
        if piece.hi.0 - t1 > eps {
            rest.push((spot.at(t1, off), piece.hi.1));
        }
        edit(cx.doc, piece.handle, rest, None, &mut made)?;
    }
    let kind = match c.kind {
        OpeningKind::Door => "door",
        OpeningKind::Window => "window",
        OpeningKind::Gap => "gap",
    };
    let (jamb, side) = match c.kind {
        OpeningKind::Door => {
            let jamb = match (c.hinge_toward, c.hinge) {
                (Some(p), _) if (p - centre).dot(spot.dir) < 0.0 => Hinge::Start,
                (Some(_), _) => Hinge::End,
                (None, Some(h)) => h,
                (None, None) => Hinge::Start,
            };
            let side = match (c.into, c.side) {
                (Some(p), _) if spot.dir.cross(p - centre) > 0.0 => Side::Left,
                (Some(_), _) => Side::Right,
                (None, Some(side)) => side,
                // Inside the loop, so an outer door opens inward whichever way the loop was drawn.
                (None, None) if spot.wall.closed && !spot.wall.is_ccw() => Side::Right,
                (None, None) => Side::Left,
            };
            (jamb, side)
        }
        OpeningKind::Window | OpeningKind::Gap => (c.hinge.unwrap_or(Hinge::Start), c.side.unwrap_or(Side::Left)),
    };
    let hinge_name = match jamb {
        Hinge::Start => "start",
        Hinge::End => "end",
    };
    let side_name = match side {
        Side::Left => "left",
        Side::Right => "right",
    };
    let data = match c.stored {
        Some(stored) => {
            let mut data = stored.clone();
            if at.dist(centre) > eps {
                data["at"] = json!([centre.x, centre.y]);
            }
            data
        }
        None => {
            let mut data = json!({
                "id": id,
                "type": kind,
                "wall": spot.wall.id,
                "at": [centre.x, centre.y],
                "width": width,
                "hinge": hinge_name,
                "side": side_name,
                "seq": tag::next_seq(cx.doc),
            });
            if !c.keep.is_empty() {
                data["keep"] = json!(true);
            }
            data
        }
    };
    for t in [t0, t1] {
        made.push(cx.add_tagged(Role::Wall, line(spot.at(t, l), spot.at(t, r)), KIND, &data)?);
    }
    if !c.keep.is_empty() {
        let moved = c.kept_at.map(|(from, dir)| {
            let turn = dir.cross(spot.dir).atan2(dir.dot(spot.dir));
            Mat3::translate(centre).then_before(Mat3::rotate(turn)).then_before(Mat3::translate(-from))
        });
        for h in c.keep {
            cx.doc.modify_entity(*h, |e| {
                if let Some(m) = &moved {
                    transform_kind(&mut e.kind, m);
                }
                tag::tag(&mut e.common, KIND, &data);
            })?;
            made.push(*h);
        }
        return Ok(made);
    }
    match c.kind {
        OpeningKind::Door => {
            let (hinge_at, shut) = match jamb {
                Hinge::Start => (t0, spot.dir),
                Hinge::End => (t1, -spot.dir),
            };
            let (face, open) = match side {
                Side::Left => (l, spot.dir.perp()),
                Side::Right => (r, -spot.dir.perp()),
            };
            let hinge = spot.at(hinge_at, face);
            made.push(cx.add_tagged(Role::Door, line(hinge, hinge + open * width), KIND, &data)?);
            // Arcs run counter-clockwise from start to end.
            let (start, end) = if shut.cross(open) > 0.0 { (shut.angle(), open.angle()) } else { (open.angle(), shut.angle()) };
            let swing = cadcraft_doc::Arc { center: hinge.to3(0.0), radius: width, start, end };
            made.push(cx.add_tagged(Role::Door, EntityKind::Arc(swing), KIND, &data)?);
        }
        OpeningKind::Window => {
            for off in [l, (l + r) / 2.0, r] {
                made.push(cx.add_tagged(Role::Window, line(spot.at(t0, off), spot.at(t1, off)), KIND, &data)?);
            }
        }
        OpeningKind::Gap => {}
    }
    Ok(made)
}

/// An opening drawn again after an edit that its wall has no room for any more.
fn no_longer_fits(id: &str, width: f64, wall: &str) -> EngineError {
    invalid(format!("after this op, opening `{id}` ({width:.0} wide) no longer fits on wall `{wall}`; move, resize or delete it first"))
}

/// The point of `wall`'s centre line nearest `at`, and how far `at` is from it.
pub(crate) fn on_centre(wall: &Shape, at: Vec2) -> Option<(Vec2, f64)> {
    let spot = nearest(std::iter::once(wall), at)?;
    Some((spot.at(spot.along, wall.centre()), spot.off))
}

/// The point of `wall`'s centre line nearest `at`, and the wall's direction there: where the
/// objects an opening keeps stand, so they can follow it.
pub(crate) fn place(wall: &Shape, at: Vec2) -> Option<(Vec2, Vec2)> {
    let spot = nearest(std::iter::once(wall), at)?;
    Some((spot.at(spot.along, wall.centre()), spot.dir))
}

/// Whether the opening tagged `data` keeps the user's door block or window lines.
pub(crate) fn keeps(data: &Value) -> bool {
    data.get("keep").and_then(Value::as_bool) == Some(true)
}

/// The ends of `h`, a member of the opening tagged `data`, when it is one of its jambs: a line
/// across its wall at a side of the gap.
pub(crate) fn jamb(doc: &Drawing, h: Handle, data: &Value, walls: &BTreeMap<String, Shape>) -> Option<(Vec2, Vec2)> {
    let Some(EntityKind::Line(l)) = doc.entity(h).map(|e| &e.kind) else { return None };
    let (wall, at, width) = placed(data, walls)?;
    let spot = nearest(std::iter::once(wall), at)?;
    let (left, right) = wall.offsets();
    let tol = (wall.thickness * 0.05).min(VALID_TOL);
    let (a, b) = (l.a.xy(), l.b.xy());
    let across = |t: f64| {
        let (p, q) = (spot.at(t, left), spot.at(t, right));
        (a.near(p, tol) && b.near(q, tol)) || (a.near(q, tol) && b.near(p, tol))
    };
    (across(spot.along - width / 2.0) || across(spot.along + width / 2.0)).then_some((a, b))
}

/// The entities of the tagged openings, with their tags, that are still where the tag puts them:
/// `at` on the centre line of a tagged wall, and the entity around `at`. A COPY or MOVE of one
/// keeps the tag but not the place, and is treated as untagged.
pub(crate) fn members(doc: &Drawing, walls: &BTreeMap<String, Shape>) -> Vec<(Handle, Value)> {
    doc.model
        .iter()
        .filter_map(|e| {
            let (kind, data) = read_tag(&e.common)?;
            if kind != KIND {
                return None;
            }
            let (wall, at, width) = placed(&data, walls)?;
            let tol = (wall.thickness * 0.05).min(VALID_TOL);
            let spot = nearest(std::iter::once(wall), at)?;
            // A door leaf reaches a width from its hinge, half a width from `at`.
            let reach = 1.5 * width + wall.thickness + tol;
            let fits = entity_bounds(doc, e, 0).corners().iter().all(|c| c.dist(at) <= reach);
            (spot.off <= tol && fits).then(|| (e.handle, data))
        })
        .collect()
}

pub(crate) fn placed<'a>(data: &Value, walls: &'a BTreeMap<String, Shape>) -> Option<(&'a Shape, Vec2, f64)> {
    let wall = data.get("wall").and_then(Value::as_str).and_then(|w| walls.get(w))?;
    let at = data.get("at").and_then(|p| Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?)))?;
    let width = data.get("width").and_then(Value::as_f64).filter(|w| *w > 0.0 && *w <= LIMIT)?;
    Some((wall, at, width))
}

/// The gaps the tagged openings cut in their walls' faces, so a room loop runs across a doorway.
pub(crate) fn gaps(doc: &Drawing, walls: &BTreeMap<String, Shape>) -> Vec<(Vec2, Vec2)> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (_, data) in members(doc, walls) {
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let Some((wall, at, width)) = placed(&data, walls) else { continue };
        let Some(spot) = nearest(std::iter::once(wall), at) else { continue };
        let (l, r) = wall.offsets();
        for off in [l, r] {
            out.push((spot.at(spot.along - width / 2.0, off), spot.at(spot.along + width / 2.0, off)));
        }
    }
    out
}

/// A length for a message, to a thousandth.
fn num(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
