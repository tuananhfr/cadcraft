//! After a command, the objects `arch.apply` drew that it moved, rotated or mirrored whole stay AI
//! objects: their tags are rewritten to the new place. A whole copy becomes a new object with a
//! new id; a copied part of one is plain geometry. Only tags change, never geometry, inside the
//! command's own undo step.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use cadcraft_doc::{Drawing, EntityKind, Handle};
use cadcraft_geom::{Mat3, Vec2};
use serde_json::{Value, json};

use super::grid::GRID_KIND;
use super::tag::{self, read_tag};
use super::{dims, opening, room, symbol, wall};
use crate::Session;
use crate::ai_turn::model_diff;

/// An object: its tag kind and id.
type Key = (String, String);

/// The kinds whose tag says where the object lies; only their entities still there count.
const JUDGED: [&str; 4] = [wall::KIND, opening::KIND, room::KIND, dims::KIND];

/// How far two points may be apart and still match, as a part of the largest coordinate: the
/// scale 1 ± 1e-9 a rigid move keeps.
const REL_TOL: f64 = 1e-9;

enum Retag {
    Set(String, Value),
    Drop,
}

/// Rewrite the tags of the arch objects the command that started from `before` moved or copied
/// whole, and drop the tag of a part copied alone. `arch.apply` writes its own tags and skips this.
pub(crate) fn after_command(s: &mut Session, before: &Drawing) {
    let Ok(st) = s.state_mut() else { return };
    if std::ptr::eq(before, &*st.doc) {
        return;
    }
    let edits = plan(before, &st.doc);
    if edits.is_empty() {
        return;
    }
    let d = Arc::make_mut(&mut st.doc);
    for (h, edit) in edits {
        let _ = d.modify_entity(h, |e| match edit {
            Retag::Set(kind, data) => tag::tag(&mut e.common, &kind, &data),
            Retag::Drop => tag::untag(&mut e.common.xdata),
        });
    }
}

/// A whole copy of an object: the transform, its entities and its new id.
struct Copy {
    key: Key,
    m: Mat3,
    handles: Vec<Handle>,
    id: String,
}

fn plan(before: &Drawing, after: &Drawing) -> Vec<(Handle, Retag)> {
    let diff = model_diff(before, after);
    // Changed entities whose tag the command left as it was: a MOVE, ROTATE or MIRROR.
    let mut moved: BTreeMap<Key, HashSet<Handle>> = BTreeMap::new();
    for h in &diff.changed {
        let (Some((key, data)), Some((was, old))) = (key_of(after, *h), key_of(before, *h)) else { continue };
        if key == was && data == old {
            moved.entry(key).or_default().insert(*h);
        }
    }
    let mut added: BTreeMap<Key, Vec<Handle>> = BTreeMap::new();
    for h in &diff.added {
        if let Some((key, _)) = key_of(after, *h) {
            added.entry(key).or_default().push(*h);
        }
    }
    if moved.is_empty() && added.is_empty() {
        return Vec::new();
    }
    let kinds: BTreeSet<String> = moved.keys().chain(added.keys()).map(|(k, _)| k.clone()).collect();
    let was = placed(before, &kinds);
    let mut motions: BTreeMap<Key, Mat3> = BTreeMap::new();
    for (key, changed) in &moved {
        let Some(members) = was.get(key) else { continue };
        if members.iter().all(|h| changed.contains(h))
            && let Some(m) = motion(before, after, members)
        {
            motions.insert(key.clone(), m);
        }
    }
    let mut edits = retag_moves(after, &motions);
    if !added.is_empty() {
        let changed: HashSet<Handle> = diff.changed.iter().copied().collect();
        edits.extend(retag_copies(before, after, &was, &added, &changed));
    }
    edits
}

/// The new tags of every entity of the objects moved whole.
fn retag_moves(after: &Drawing, motions: &BTreeMap<Key, Mat3>) -> Vec<(Handle, Retag)> {
    if motions.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in after.model.iter() {
        let Some((key, data)) = key_of(after, e.handle) else { continue };
        let Some(m) = motions.get(&key) else { continue };
        // A chain keeps a point's reference only to what moved with it.
        let with_it = |kind: &str, id: &str| motions.get(&(kind.to_string(), id.to_string())).filter(|o| same(o, m)).map(|_| id.to_string());
        out.push((e.handle, Retag::Set(key.0.clone(), transformed(&key.0, &data, m, &with_it, false))));
    }
    out
}

/// New ids for the objects copied whole, and no tag for a part copied alone. `was` holds the
/// objects in place before the command, `added` its new tagged entities.
fn retag_copies(
    before: &Drawing,
    after: &Drawing,
    was: &HashMap<Key, Vec<Handle>>,
    added: &BTreeMap<Key, Vec<Handle>>,
    changed: &HashSet<Handle>,
) -> Vec<(Handle, Retag)> {
    let kinds: BTreeSet<String> = added.keys().map(|(k, _)| k.clone()).collect();
    let now = placed(after, &kinds);
    let mut taken: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut copies: Vec<Copy> = Vec::new();
    let mut plain: Vec<Handle> = Vec::new();
    let mut order: Vec<(&Key, &Vec<Handle>)> = added.iter().collect();
    order.sort_by_key(|((kind, id), _)| (rank(kind), kind.clone(), id.clone()));
    for (key, new) in order {
        // Without the original still in place this is a redraw or an undo, not a copy.
        let Some(originals) = was.get(key) else { continue };
        if originals.iter().any(|h| after.model.get(*h).is_none() || changed.contains(h)) {
            continue;
        }
        let mut left = new.clone();
        while let Some((m, used)) = whole_copy(before, after, originals, &left) {
            left.retain(|h| !used.contains(h));
            let ids = taken.entry(key.0.clone()).or_insert_with(|| tag::ids(after, &key.0));
            let prefix = key.1.trim_end_matches(|c: char| c.is_ascii_digit());
            let prefix = if prefix.is_empty() { key.0.get(..1).unwrap_or("x") } else { prefix };
            let Ok(id) = tag::new_id(None, prefix, ids, &key.0) else { break };
            ids.insert(id.clone());
            copies.push(Copy { key: key.clone(), m, handles: used, id });
        }
        let in_place = now.get(key);
        plain.extend(left.into_iter().filter(|h| !in_place.is_some_and(|p| p.contains(h))));
    }
    let first_seq = tag::next_seq(after);
    let mut out = Vec::new();
    for (n, c) in copies.iter().enumerate() {
        let link = |kind: &str, id: &str| copies.iter().find(|o| o.key.0 == kind && o.key.1 == id && same(&o.m, &c.m)).map(|o| o.id.clone());
        for h in &c.handles {
            let Some((kind, data)) = after.model.get(*h).and_then(|e| read_tag(&e.common)) else { continue };
            let mut data = transformed(&kind, &data, &c.m, &link, true);
            data["id"] = json!(c.id);
            if data.get("seq").is_some() {
                data["seq"] = json!(first_seq + n as u64);
            }
            out.push((*h, Retag::Set(kind, data)));
        }
    }
    out.extend(plain.into_iter().map(|h| (h, Retag::Drop)));
    out
}

/// The kind and id of an entity's arch tag, and its other fields.
fn key_of(d: &Drawing, h: Handle) -> Option<(Key, Value)> {
    let (kind, data) = read_tag(&d.model.get(h)?.common)?;
    let id = data.get("id")?.as_str()?.to_string();
    Some(((kind, id), data))
}

/// Walls first, so the openings and chains copied with them can name the copies.
fn rank(kind: &str) -> u8 {
    match kind {
        wall::KIND => 0,
        opening::KIND => 1,
        dims::KIND => 3,
        _ => 2,
    }
}

/// The entities of each object of `kinds` that lie where their tags put them, by object; every
/// tagged entity for a kind that has no place to judge.
fn placed(d: &Drawing, kinds: &BTreeSet<String>) -> HashMap<Key, Vec<Handle>> {
    let has = |k: &str| kinds.contains(k);
    let mut ok: HashSet<Handle> = HashSet::new();
    if has(wall::KIND) || has(opening::KIND) {
        let shapes = wall::shapes(d);
        if has(wall::KIND) {
            ok.extend(wall::wall_faces(d).into_iter().map(|f| f.handle));
        }
        if has(opening::KIND) {
            ok.extend(opening::members(d, &shapes).into_iter().map(|(h, _)| h));
        }
    }
    if has(room::KIND) {
        ok.extend(room::members(d).into_iter().map(|(h, _)| h));
    }
    if has(dims::KIND) {
        ok.extend(dims::members(d).into_iter().map(|(h, _)| h));
    }
    let mut out: HashMap<Key, Vec<Handle>> = HashMap::new();
    for e in d.model.iter() {
        let Some((key, _)) = key_of(d, e.handle) else { continue };
        if has(&key.0) && (!JUDGED.contains(&key.0.as_str()) || ok.contains(&e.handle)) {
            out.entry(key).or_default().push(e.handle);
        }
    }
    out
}

/// The one rigid transform that took every one of `members` from `before` to `after`, unless it
/// left them where they were.
fn motion(before: &Drawing, after: &Drawing, members: &[Handle]) -> Option<Mat3> {
    let mut pairs = Vec::new();
    for h in members {
        pairs.extend(pairs_of(&before.model.get(*h)?.kind, &after.model.get(*h)?.kind)?);
    }
    let m = rigid(&pairs)?;
    let tol = tolerance(&pairs);
    let fits = members.iter().all(|h| match (before.model.get(*h), after.model.get(*h)) {
        (Some(b), Some(a)) => fits(&b.kind, &a.kind, &m, tol),
        _ => false,
    });
    (fits && !still(&pairs, tol)).then_some(m)
}

/// A copy of every one of `originals` among `candidates` under one rigid transform that moves
/// them: the transform and the copies.
fn whole_copy(before: &Drawing, after: &Drawing, originals: &[Handle], candidates: &[Handle]) -> Option<(Mat3, Vec<Handle>)> {
    if candidates.len() < originals.len() {
        return None;
    }
    // Candidates by where their first point lies, so an ARRAY of many copies is matched in
    // linear time per copy.
    let anchor = |k: &EntityKind| pairs_of(k, k).and_then(|p| p.first().map(|(a, _)| *a));
    let placed: Vec<(Handle, Vec2)> = candidates.iter().filter_map(|h| Some((*h, anchor(&after.model.get(*h)?.kind)?))).collect();
    let size = placed.iter().fold(0.0_f64, |s, (_, p)| s.max(p.x.abs()).max(p.y.abs()));
    let cell = (4.0 * REL_TOL * (1.0 + size)).max(1.0);
    let at = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<Handle>> = HashMap::new();
    for (h, p) in &placed {
        grid.entry(at(*p)).or_default().push(*h);
    }
    let near = |p: Vec2| {
        let (x, y) = at(p);
        (x - 1..=x + 1).flat_map(move |i| (y - 1..=y + 1).map(move |j| (i, j))).filter_map(|c| grid.get(&c)).flatten().copied().collect::<Vec<_>>()
    };
    let first = &before.model.get(*originals.first()?)?.kind;
    for c in candidates {
        let Some(pairs) = after.model.get(*c).and_then(|e| pairs_of(first, &e.kind)) else { continue };
        if still(&pairs, tolerance(&pairs)) {
            continue;
        }
        for m in [solve(&pairs, false), solve(&pairs, true)].into_iter().flatten() {
            let mut used: HashSet<Handle> = HashSet::with_capacity(originals.len());
            let mut order: Vec<Handle> = Vec::with_capacity(originals.len());
            let all = originals.iter().all(|o| {
                let Some(b) = before.model.get(*o) else { return false };
                let Some(p) = anchor(&b.kind) else { return false };
                let found = near(m.apply(p))
                    .into_iter()
                    .find(|h| !used.contains(h) && after.model.get(*h).is_some_and(|a| fits(&b.kind, &a.kind, &m, tolerance_of(&b.kind, &a.kind))));
                found
                    .map(|h| {
                        used.insert(h);
                        order.push(h);
                    })
                    .is_some()
            });
            if all {
                return Some((m, order));
            }
        }
    }
    None
}

/// Rotation and translation, mirrored or not, at scale 1 ± 1e-9, that maps the first point of
/// each pair onto the second; `None` when no such transform does.
fn rigid(pairs: &[(Vec2, Vec2)]) -> Option<Mat3> {
    let tol = tolerance(pairs);
    [solve(pairs, false), solve(pairs, true)].into_iter().flatten().find(|m| pairs.iter().all(|(p, q)| m.apply(*p).dist(*q) <= tol))
}

/// The best rigid fit of `pairs`, mirrored or not.
fn solve(pairs: &[(Vec2, Vec2)], mirror: bool) -> Option<Mat3> {
    if pairs.is_empty() {
        return None;
    }
    let n = pairs.len() as f64;
    let (cp, cq) = pairs.iter().fold((Vec2::ZERO, Vec2::ZERO), |(a, b), (p, q)| (a + *p, b + *q));
    let (cp, cq) = (cp * (1.0 / n), cq * (1.0 / n));
    let flip = if mirror { Mat3::scale(1.0, -1.0) } else { Mat3::IDENTITY };
    let (mut dot, mut cross) = (0.0, 0.0);
    for (p, q) in pairs {
        let (u, v) = (flip.apply_vec(*p - cp), *q - cq);
        dot += u.dot(v);
        cross += u.cross(v);
    }
    let angle = if dot == 0.0 && cross == 0.0 { 0.0 } else { cross.atan2(dot) };
    // Quarter turns exact, and the move taken from one point rather than the centroids, so a MOVE
    // by [1000, 500] gives back whole numbers.
    let snap = |v: f64| {
        if v.abs() <= 1e-12 {
            0.0
        } else if (v.abs() - 1.0).abs() <= 1e-12 {
            v.signum()
        } else {
            v
        }
    };
    let (sin, cos) = angle.sin_cos();
    let turn = Mat3 { a: snap(cos), b: snap(sin), c: -snap(sin), d: snap(cos), e: 0.0, f: 0.0 }.then_before(flip);
    let (p, q) = pairs[0];
    let m = Mat3::translate(q - turn.apply(p)).then_before(turn);
    [m.a, m.b, m.c, m.d, m.e, m.f].iter().all(|v| v.is_finite()).then_some(m)
}

fn tolerance(pairs: &[(Vec2, Vec2)]) -> f64 {
    let size = pairs.iter().flat_map(|(p, q)| [p.x, p.y, q.x, q.y]).fold(0.0_f64, |s, v| s.max(v.abs()));
    REL_TOL * (1.0 + size)
}

fn tolerance_of(a: &EntityKind, b: &EntityKind) -> f64 {
    pairs_of(a, b).map_or(REL_TOL, |p| tolerance(&p))
}

/// Whether no point moved: the command changed something else (a colour, a layer).
fn still(pairs: &[(Vec2, Vec2)], tol: f64) -> bool {
    pairs.iter().all(|(p, q)| p.dist(*q) <= tol)
}

/// Whether `m` takes entity `b` onto entity `a`.
fn fits(b: &EntityKind, a: &EntityKind, m: &Mat3, tol: f64) -> bool {
    let Some(pairs) = pairs_of(b, a) else { return false };
    if !pairs.iter().all(|(p, q)| m.apply(*p).dist(*q) <= tol) {
        return false;
    }
    match (b, a) {
        // A mirror swaps an arc's ends, so they are compared as a pair either way round.
        (EntityKind::Arc(x), EntityKind::Arc(y)) => {
            let ends = |c: Vec2, r: f64, s: f64, e: f64| [c + Vec2::from_angle(s) * r, c + Vec2::from_angle(e) * r];
            let [p, q] = ends(x.center.xy(), x.radius, x.start, x.end).map(|p| m.apply(p));
            let [u, v] = ends(y.center.xy(), y.radius, y.start, y.end);
            (x.radius - y.radius).abs() <= tol && ((p.dist(u) <= tol && q.dist(v) <= tol) || (p.dist(v) <= tol && q.dist(u) <= tol))
        }
        (EntityKind::Circle(x), EntityKind::Circle(y)) => (x.radius - y.radius).abs() <= tol,
        _ => true,
    }
}

/// The points of `b` and where they are in `a`, for entities of one type; `None` for a type that
/// cannot be followed.
fn pairs_of(b: &EntityKind, a: &EntityKind) -> Option<Vec<(Vec2, Vec2)>> {
    let baseline = |at: Vec2, rotation: f64, height: f64| at + Vec2::from_angle(rotation) * height.abs().max(1.0);
    Some(match (b, a) {
        (EntityKind::Line(x), EntityKind::Line(y)) => vec![(x.a.xy(), y.a.xy()), (x.b.xy(), y.b.xy())],
        (EntityKind::Arc(x), EntityKind::Arc(y)) => vec![(x.center.xy(), y.center.xy())],
        (EntityKind::Circle(x), EntityKind::Circle(y)) => vec![(x.center.xy(), y.center.xy())],
        (EntityKind::Point(x), EntityKind::Point(y)) => vec![(x.p.xy(), y.p.xy())],
        (EntityKind::Text(x), EntityKind::Text(y)) => {
            vec![(x.insert.xy(), y.insert.xy()), (baseline(x.insert.xy(), x.rotation, x.height), baseline(y.insert.xy(), y.rotation, x.height))]
        }
        (EntityKind::MText(x), EntityKind::MText(y)) => {
            vec![(x.insert.xy(), y.insert.xy()), (baseline(x.insert.xy(), x.rotation, x.height), baseline(y.insert.xy(), y.rotation, x.height))]
        }
        (EntityKind::Dimension(x), EntityKind::Dimension(y)) => {
            vec![(x.p13.xy(), y.p13.xy()), (x.p14.xy(), y.p14.xy()), (x.defpt.xy(), y.defpt.xy())]
        }
        (EntityKind::LwPolyline(x), EntityKind::LwPolyline(y)) if x.vertices.len() == y.vertices.len() => {
            x.vertices.iter().zip(&y.vertices).map(|(p, q)| (p.p, q.p)).collect()
        }
        _ => return None,
    })
}

/// Whether two transforms are the same, to the precision points are compared at.
fn same(m: &Mat3, n: &Mat3) -> bool {
    let scale = 1.0 + m.e.abs().max(m.f.abs());
    [(m.a, n.a), (m.b, n.b), (m.c, n.c), (m.d, n.d)].iter().all(|(x, y)| (x - y).abs() <= REL_TOL)
        && (m.e - n.e).abs() <= REL_TOL * scale
        && (m.f - n.f).abs() <= REL_TOL * scale
}

/// Tag `data` of `kind` with `m` applied to its places. `link` gives the id a reference to
/// another object becomes (`None`: it no longer sits on it); `copy` keeps an opening's wall when
/// the wall was not copied with it.
fn transformed(kind: &str, data: &Value, m: &Mat3, link: &dyn Fn(&str, &str) -> Option<String>, copy: bool) -> Value {
    let mirror = m.is_mirroring();
    let mut data = data.clone();
    let swap = |v: Option<&mut Value>, a: &str, b: &str| {
        if let Some(v) = v
            && mirror
        {
            match v.as_str() {
                Some(s) if s == a => *v = json!(b),
                Some(s) if s == b => *v = json!(a),
                _ => {}
            }
        }
    };
    match kind {
        wall::KIND => {
            map_points(data.get_mut("path"), m);
            // The face on the path's left lies on its right once mirrored.
            swap(data.get_mut("justify"), "left", "right");
        }
        opening::KIND => {
            map_points(data.get_mut("at"), m);
            swap(data.get_mut("side"), "left", "right");
            if copy && let Some(new) = data.get("wall").and_then(Value::as_str).and_then(|w| link(wall::KIND, w)) {
                data["wall"] = json!(new);
            }
        }
        room::KIND => {
            for field in ["boundary", "holes", "pick", "close"] {
                map_points(data.get_mut(field), m);
            }
        }
        dims::KIND => {
            map_points(data.get_mut("points"), m);
            // The offset runs along the chain's left normal, which a mirror turns over.
            if mirror && let Some(offset) = data.get("offset").and_then(Value::as_f64) {
                data["offset"] = json!(-offset);
            }
            if let Some(Value::Array(refs)) = data.get_mut("refs") {
                for r in refs.iter_mut() {
                    *r = moved_ref(r, link, mirror);
                }
            }
        }
        GRID_KIND => axis(&mut data, m),
        // A tag copied with its opening belongs to the copy; copied alone, to no opening.
        symbol::KIND if copy => {
            if let Some(of) = data.get(symbol::OF).and_then(Value::as_str).map(str::to_string)
                && let Value::Object(fields) = &mut data
            {
                match link(opening::KIND, &of) {
                    Some(new) => fields.insert(symbol::OF.into(), json!(new)),
                    None => fields.remove(symbol::OF),
                };
            }
        }
        _ => {}
    }
    data
}

/// A dimension chain's reference to a wall corner or an opening jamb after its chain moved.
fn moved_ref(r: &Value, link: &dyn Fn(&str, &str) -> Option<String>, mirror: bool) -> Value {
    let target =
        [(wall::KIND, "wall"), (opening::KIND, "opening")].into_iter().find_map(|(kind, field)| Some((kind, field, r.get(field)?.as_str()?)));
    let Some((kind, field, id)) = target else { return Value::Null };
    let Some(new) = link(kind, id) else { return Value::Null };
    let mut r = r.clone();
    r[field] = json!(new);
    if mirror {
        let side = match r.get("side").and_then(Value::as_str) {
            Some("left") => Some("right"),
            Some("right") => Some("left"),
            _ => None,
        };
        if let Some(side) = side {
            r["side"] = json!(side);
        }
    }
    r
}

/// A grid axis line's `dir` and `at` after `m`, while it still runs along x or y.
fn axis(data: &mut Value, m: &Mat3) {
    let (Some(dir), Some(at)) = (data.get("dir").and_then(Value::as_str), data.get("at").and_then(Value::as_f64)) else { return };
    let (p, u) = match dir {
        "x" => (Vec2::new(at, 0.0), Vec2::new(0.0, 1.0)),
        "y" => (Vec2::new(0.0, at), Vec2::new(1.0, 0.0)),
        _ => return,
    };
    let (p, u) = (m.apply(p), m.apply_vec(u));
    if u.x.abs() <= REL_TOL {
        data["dir"] = json!("x");
        data["at"] = json!(p.x);
    } else if u.y.abs() <= REL_TOL {
        data["dir"] = json!("y");
        data["at"] = json!(p.y);
    }
}

/// Apply `m` to every `[x, y]` in `v`, however deep in lists.
fn map_points(v: Option<&mut Value>, m: &Mat3) {
    let Some(Value::Array(items)) = v else { return };
    if let [Value::Number(x), Value::Number(y)] = items.as_slice()
        && let (Some(x), Some(y)) = (x.as_f64(), y.as_f64())
    {
        let p = m.apply(Vec2::new(x, y));
        *items = vec![json!(p.x), json!(p.y)];
        return;
    }
    for item in items.iter_mut() {
        map_points(Some(item), m);
    }
}
