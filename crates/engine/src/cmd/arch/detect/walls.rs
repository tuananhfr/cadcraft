//! Whole walls: the pieces of one wall, broken by doorways and windows, merged into one centre
//! line with its gaps, each gap hinted by what is drawn in it; and the walls `arch.apply` drew.

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle};
use cadcraft_geom::{Bounds2, Vec2};
use cadcraft_render::paper::insunits_mm;

use super::super::check::stale::stale;
use super::super::wall;
use super::Piece;
use crate::cmd::inquiry::leaves::leaves;

/// Pieces of one wall differ by drawing slop only: in thickness and off the centre line, in mm.
const THICKNESS_TOL_MM: f64 = 1.0;
const LINE_TOL_MM: f64 = 1.0;
const ANGLE_TOL_DEG: f64 = 0.5;

/// Wider than any doorway or window, in mm: past it, two pieces are two walls.
const MAX_GAP_MM: f64 = 3000.0;

/// A door leaf is about as long as its opening is wide; its swing arc has that radius.
const SWING_MIN: f64 = 0.8;
const SWING_MAX: f64 = 1.2;

/// How far, in mm, a swing or a window line may stray outside its gap and still be drawn for it.
const SLOP_MM: f64 = 10.0;

/// Fewest lines along a gap that draw a window (its frame or glass).
const WINDOW_LINES: usize = 2;

/// Points of a swing arc tried for one inside the gap.
const ARC_SAMPLES: usize = 16;

/// Objects the hint search visits at most, as `drawing.query` with `blocks: true`.
const VISIT_BUDGET: usize = 200_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    Door,
    Window,
    Open,
}

impl Hint {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Hint::Door => "door",
            Hint::Window => "window",
            Hint::Open => "open",
        }
    }
}

/// A break in a wall, on its centre line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gap {
    pub at: Vec2,
    pub width: f64,
    pub hint: Hint,
    /// The door block or swing arc, or the window lines (their outermost block reference when
    /// nested); `adopt` makes them the gap's opening.
    #[allow(dead_code)]
    pub handles: Vec<Handle>,
}

/// One straight wall of the user's: its pieces in order along `path`, its centre line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub pieces: Vec<Piece>,
    pub path: [Vec2; 2],
    pub thickness: f64,
    pub layer: String,
    pub gaps: Vec<Gap>,
}

/// A wall `arch.apply` drew that still lies where its tag puts it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tagged {
    pub id: String,
    pub layer: String,
    pub thickness: f64,
    /// The centre line through every corner; a closed wall ends where it starts.
    pub path: Vec<Vec2>,
    pub handles: Vec<Handle>,
}

/// Drawing units per mm, by `INSUNITS` (mm when unset).
fn units_per_mm(d: &Drawing) -> f64 {
    1.0 / insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0)
}

/// The walls `pieces` make: pieces of one layer with the same thickness on one centre line merge
/// across gaps up to [`MAX_GAP_MM`].
pub(crate) fn walls(pieces: Vec<Piece>, d: &Drawing) -> Vec<Found> {
    let mm = units_per_mm(d);
    let mut lines: Vec<Line> = Vec::new();
    for p in pieces {
        if p.a.dist(p.b) <= LINE_TOL_MM * mm {
            continue;
        }
        match lines.iter_mut().find(|l| l.takes(&p, mm)) {
            Some(l) => l.pieces.push(p),
            None => lines.push(Line::new(p)),
        }
    }
    let mut found: Vec<Found> = lines.into_iter().flat_map(|l| l.runs(mm)).collect();
    hint(d, &mut found, mm);
    found
}

/// Pieces that lie on the centre line of the first one.
struct Line {
    u: Vec2,
    n: Vec2,
    origin: Vec2,
    thickness: f64,
    pieces: Vec<Piece>,
}

impl Line {
    fn new(p: Piece) -> Line {
        let u = (p.b - p.a).normalized();
        Line { u, n: u.perp(), origin: p.a, thickness: p.thickness, pieces: vec![p] }
    }

    fn takes(&self, p: &Piece, mm: f64) -> bool {
        let first = &self.pieces[0];
        p.layer == first.layer
            && p.nested == first.nested
            && (p.thickness - self.thickness).abs() <= THICKNESS_TOL_MM * mm
            && self.u.cross((p.b - p.a).normalized()).abs() <= ANGLE_TOL_DEG.to_radians().sin()
            && [p.a, p.b].iter().all(|q| (*q - self.origin).dot(self.n).abs() <= LINE_TOL_MM * mm)
    }

    /// The walls along this line: pieces in order, a new wall after each gap too wide for one.
    fn runs(self, mm: f64) -> Vec<Found> {
        let Line { u, n, pieces, .. } = self;
        let mut placed: Vec<Placed> = pieces
            .into_iter()
            .map(|p| {
                let (s, t) = (p.a.dot(u), p.b.dot(u));
                Placed { from: s.min(t), to: s.max(t), piece: p }
            })
            .collect();
        placed.sort_by(|p, q| p.from.total_cmp(&q.from).then(p.to.total_cmp(&q.to)));
        let mut out = Vec::new();
        let mut run: Vec<Placed> = Vec::new();
        let mut reach = f64::NEG_INFINITY;
        for p in placed {
            if !run.is_empty() && p.from - reach > MAX_GAP_MM * mm {
                out.push(merge(u, n, std::mem::take(&mut run), mm));
            }
            reach = if run.is_empty() { p.to } else { reach.max(p.to) };
            run.push(p);
        }
        if !run.is_empty() {
            out.push(merge(u, n, run, mm));
        }
        out
    }
}

/// A piece measured along its line.
struct Placed {
    from: f64,
    to: f64,
    piece: Piece,
}

/// One wall from pieces in order along `u`, gaps where one piece ends before the next starts.
fn merge(u: Vec2, n: Vec2, run: Vec<Placed>, mm: f64) -> Found {
    let count = run.len() as f64;
    let offset = run.iter().map(|p| p.piece.a.mid(p.piece.b).dot(n)).sum::<f64>() / count;
    let thickness = run.iter().map(|p| p.piece.thickness).sum::<f64>() / count;
    let on_line = |s: f64| n * offset + u * s;
    let mut gaps = Vec::new();
    let mut reach = run[0].to;
    for p in &run[1..] {
        if p.from - reach > LINE_TOL_MM * mm {
            gaps.push(Gap { at: on_line((reach + p.from) / 2.0), width: p.from - reach, hint: Hint::Open, handles: Vec::new() });
        }
        reach = reach.max(p.to);
    }
    let path = [on_line(run[0].from), on_line(reach)];
    let layer = run[0].piece.layer.clone();
    Found { pieces: run.into_iter().map(|p| p.piece).collect(), path, thickness, layer, gaps }
}

/// A gap in its wall's frame: `u` along the wall, `n` across.
struct Opening {
    wall: usize,
    gap: usize,
    u: Vec2,
    n: Vec2,
    from: f64,
    to: f64,
    centre: f64,
    thickness: f64,
    /// World bounds of everything that can count for it.
    reach: Bounds2,
}

impl Opening {
    fn width(&self) -> f64 {
        self.to - self.from
    }

    /// `p` inside the gap grown by `along` and `across`.
    fn holds(&self, p: Vec2, along: f64, across: f64) -> bool {
        let (s, c) = (p.dot(self.u), p.dot(self.n) - self.centre);
        (self.from - along..=self.to + along).contains(&s) && c.abs() <= self.thickness / 2.0 + across
    }
}

/// What each gap's door or window is drawn with.
#[derive(Default)]
struct Evidence {
    door: Option<Handle>,
    window: Vec<Handle>,
    lines: usize,
}

/// Hints each gap by what lies in it: a swing arc of about its width (loose or in a block) is a
/// door, two or more lines along it a window, else an open gap.
fn hint(d: &Drawing, walls: &mut [Found], mm: f64) {
    let slop = SLOP_MM * mm;
    let mut openings: Vec<Opening> = Vec::new();
    for (w, wall) in walls.iter().enumerate() {
        let u = (wall.path[1] - wall.path[0]).normalized();
        let n = u.perp();
        for (g, gap) in wall.gaps.iter().enumerate() {
            let (s, half) = (gap.at.dot(u), gap.width / 2.0);
            let (from, to) = (s - half, s + half);
            let across = n * (wall.thickness / 2.0 + slop);
            // A window frame may run into the jambs by up to a wall thickness.
            let ends = [gap.at - u * (half + wall.thickness + slop), gap.at + u * (half + wall.thickness + slop)];
            let reach = Bounds2::from_points(ends.iter().flat_map(|e| [*e + across, *e - across]));
            openings.push(Opening { wall: w, gap: g, u, n, from, to, centre: gap.at.dot(n), thickness: wall.thickness, reach });
        }
    }
    if openings.is_empty() {
        return;
    }
    let mut evidence: Vec<Evidence> = openings.iter().map(|_| Evidence::default()).collect();
    let mut budget = VISIT_BUDGET;
    leaves(d, &d.model, &mut budget, &mut |leaf| {
        let owner = leaf.path.first().copied().unwrap_or(leaf.entity.handle);
        for (o, ev) in openings.iter().zip(evidence.iter_mut()) {
            look(&leaf.entity, owner, o, ev, slop);
        }
    });
    for (o, ev) in openings.iter().zip(evidence) {
        let gap = &mut walls[o.wall].gaps[o.gap];
        if let Some(h) = ev.door {
            gap.hint = Hint::Door;
            gap.handles = vec![h];
        } else if ev.lines >= WINDOW_LINES {
            gap.hint = Hint::Window;
            gap.handles = ev.window;
        }
    }
}

fn look(e: &Entity, owner: Handle, o: &Opening, ev: &mut Evidence, slop: f64) {
    match &e.kind {
        EntityKind::Arc(arc) if ev.door.is_none() => {
            let (c, r) = (arc.center.xy(), arc.radius);
            if !Bounds2::new(c, c).expand(r).intersects(&o.reach) || !(SWING_MIN * o.width()..=SWING_MAX * o.width()).contains(&r) {
                return;
            }
            let sweep = (arc.end - arc.start).rem_euclid(std::f64::consts::TAU);
            let mut points = (0..=ARC_SAMPLES).map(|k| c + Vec2::from_angle(arc.start + sweep * k as f64 / ARC_SAMPLES as f64) * r);
            if o.holds(c, slop, slop) || points.any(|p| o.holds(p, slop, slop)) {
                ev.door = Some(owner);
            }
        }
        EntityKind::Line(l) => along(l.a.xy(), l.b.xy(), owner, o, ev, slop),
        EntityKind::LwPolyline(pl) => {
            let n = pl.vertices.len();
            let spans = if pl.closed { n } else { n.saturating_sub(1) };
            for i in 0..spans {
                if pl.vertices[i].bulge == 0.0 {
                    along(pl.vertices[i].p, pl.vertices[(i + 1) % n].p, owner, o, ev, slop);
                }
            }
        }
        _ => {}
    }
}

/// Counts a line lying along the gap, inside the wall's band, over at least half its width.
fn along(a: Vec2, b: Vec2, owner: Handle, o: &Opening, ev: &mut Evidence, slop: f64) {
    if !(a.is_finite() && b.is_finite()) || !Bounds2::new(a, b).intersects(&o.reach) || a.dist(b) <= slop {
        return;
    }
    if o.u.cross((b - a).normalized()).abs() > ANGLE_TOL_DEG.to_radians().sin() {
        return;
    }
    let jamb = o.thickness + slop;
    if !(o.holds(a, jamb, slop) && o.holds(b, jamb, slop)) {
        return;
    }
    let (s, t) = (a.dot(o.u), b.dot(o.u));
    if s.max(t).min(o.to) - s.min(t).max(o.from) < o.width() / 2.0 {
        return;
    }
    ev.lines += 1;
    if !ev.window.contains(&owner) {
        ev.window.push(owner);
    }
}

/// The walls `arch.apply` drew on `layers` whose band meets `window`; one edited by hand is the
/// user's again and left to the pieces.
pub(crate) fn tagged(d: &Drawing, layers: &[String], window: Option<Bounds2>) -> Vec<Tagged> {
    let wanted: HashSet<String> = layers.iter().map(|l| l.to_ascii_lowercase()).collect();
    let edited = stale(d, wall::KIND);
    let mut lines: BTreeMap<String, Vec<Handle>> = BTreeMap::new();
    for f in wall::wall_faces(d) {
        lines.entry(f.wall).or_default().push(f.handle);
    }
    wall::shapes(d)
        .into_values()
        .filter(|s| !edited.contains_key(&s.id))
        .filter_map(|s| {
            let handles = lines.remove(&s.id)?;
            let layer = d.model.get(*handles.first()?)?.common.layer.clone();
            if !wanted.contains(&layer.to_ascii_lowercase()) {
                return None;
            }
            let faces = s.face(s.centre());
            let path: Vec<Vec2> = faces.iter().map(|f| f.0).chain(faces.last().map(|f| f.1)).collect();
            let band = Bounds2::from_points(path.iter().copied()).expand(s.thickness / 2.0);
            if window.is_some_and(|w| !band.intersects(&w)) {
                return None;
            }
            Some(Tagged { id: s.id, layer, thickness: s.thickness, path, handles })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::pieces::Source;
    use super::*;

    fn piece(a: [f64; 2], b: [f64; 2], thickness: f64, h: u64) -> Piece {
        Piece {
            layer: "A-WALL".into(),
            a: Vec2::new(a[0], a[1]),
            b: Vec2::new(b[0], b[1]),
            thickness,
            handles: vec![Handle(h)],
            source: Source::Rect,
            nested: false,
        }
    }

    #[test]
    fn overlapping_pieces_merge_without_a_gap() {
        let d = Drawing::default();
        let found = walls(vec![piece([2000.0, 0.0], [5000.0, 0.0], 200.0, 2), piece([0.0, 0.0], [2500.0, 0.0], 200.0, 1)], &d);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, [Vec2::new(0.0, 0.0), Vec2::new(5000.0, 0.0)]);
        assert!(found[0].gaps.is_empty());
        assert_eq!(found[0].pieces[0].handles, vec![Handle(1)]);
    }

    #[test]
    fn a_parallel_wall_beside_is_another_wall() {
        let d = Drawing::default();
        let found = walls(vec![piece([0.0, 0.0], [2000.0, 0.0], 200.0, 1), piece([2500.0, 5.0], [5000.0, 5.0], 200.0, 2)], &d);
        assert_eq!(found.len(), 2, "{found:?}");
    }
}
