//! The building seen on a section plane (design §4.3 steps 2–4): what the cut line crosses, as
//! rectangles in (s, z), and what lies beyond it toward the viewer's look, each prism as the
//! rectangle it covers and how near it stands.

use cadcraft_geom::Vec2;

use super::hidden::{self, Rect};
use super::model::{Building, Material, Prism};
use super::stairs::{self, StairBeyond};

/// The section plane in building coordinates: the cut runs from `origin` along unit `along` for
/// `length`; the viewer looks toward unit `look` and sees `depth` beyond the cut.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub origin: Vec2,
    pub along: Vec2,
    pub look: Vec2,
    pub depth: f64,
    pub length: f64,
}

impl Frame {
    pub(super) fn s(&self, p: Vec2) -> f64 {
        (p - self.origin).dot(self.along)
    }

    pub(super) fn d(&self, p: Vec2) -> f64 {
        (p - self.origin).dot(self.look)
    }
}

/// A part of an element the cut crosses.
#[derive(Clone, Debug)]
pub(crate) struct CutRect {
    pub rect: Rect,
    pub material: Material,
    pub source: String,
}

/// An element beyond the cut: the rectangle it covers, its openings seen face on, and the
/// distance of its nearest point.
#[derive(Clone, Debug)]
pub(crate) struct Beyond {
    pub rect: Rect,
    pub inner: Vec<Rect>,
    pub d: f64,
    #[allow(dead_code, reason = "names the element in debug output; nothing reads it yet")]
    pub source: String,
}

/// The cut rectangles (concrete first, masonry less the concrete), the frame lines of the
/// openings the cut passes through, and what lies beyond, nearest first; the flights the cut runs
/// along as closed outlines of their steps, and the stairs beyond, which hide nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Projection {
    pub cut: Vec<CutRect>,
    pub frames: Vec<(Vec2, Vec2)>,
    pub beyond: Vec<Beyond>,
    pub stair_cut: Vec<Vec<Vec2>>,
    pub stair_beyond: Vec<StairBeyond>,
}

/// The parts of `a`-`b` inside `ring` and outside every hole, as distances from `a`.
pub(crate) fn intervals(a: Vec2, b: Vec2, ring: &[Vec2], holes: &[Vec<Vec2>]) -> Vec<(f64, f64)> {
    let len = a.dist(b);
    if len == 0.0 || ring.len() < 3 {
        return Vec::new();
    }
    let u = (b - a) * (1.0 / len);
    let mut stops = vec![0.0, len];
    for r in std::iter::once(ring).chain(holes.iter().map(Vec::as_slice)) {
        for (i, &p) in r.iter().enumerate() {
            let e = r[(i + 1) % r.len()] - p;
            let den = u.cross(e);
            if den == 0.0 {
                continue;
            }
            let (s, t) = ((p - a).cross(e) / den, (p - a).cross(u) / den);
            if (0.0..=1.0).contains(&t) && s > 0.0 && s < len {
                stops.push(s);
            }
        }
    }
    stops.sort_by(f64::total_cmp);
    stops.dedup();
    let mut out: Vec<(f64, f64)> = Vec::new();
    for w in stops.windows(2) {
        let m = a + u * ((w[0] + w[1]) / 2.0);
        if !contains(ring, m) || holes.iter().any(|h| contains(h, m)) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == w[0] => last.1 = w[1],
            _ => out.push((w[0], w[1])),
        }
    }
    out
}

/// Even-odd test of `p` against `ring`.
fn contains(ring: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

pub(crate) fn project(b: &Building, f: &Frame) -> Projection {
    let mut out = Projection::default();
    let mut masonry = Vec::new();
    for prism in &b.prisms {
        let (rects, frames) = cut(prism, f);
        out.frames.extend(frames);
        for rect in rects {
            let piece = CutRect { rect, material: prism.material, source: prism.source.clone() };
            match prism.material {
                Material::Concrete => out.cut.push(piece),
                Material::Masonry => masonry.push(piece),
            }
        }
        out.beyond.extend(beyond(prism, f));
    }
    let stair = stairs::project(b, f);
    out.cut.extend(stair.cut);
    out.stair_cut = stair.outlines;
    out.stair_beyond = stair.beyond;
    let concrete: Vec<Rect> = out.cut.iter().map(|c| c.rect).collect();
    for m in masonry {
        let mut pieces = vec![m.rect];
        for c in &concrete {
            pieces = pieces.into_iter().flat_map(|p| hidden::subtract(p, *c)).collect();
        }
        out.cut.extend(pieces.into_iter().map(|rect| CutRect { rect, material: m.material, source: m.source.clone() }));
    }
    out.beyond.sort_by(|p, q| p.d.total_cmp(&q.d));
    out
}

pub(super) fn rect(s0: f64, s1: f64, z0: f64, z1: f64) -> Option<Rect> {
    (s1 > s0 && z1 > z0).then_some(Rect { lo: Vec2::new(s0, z0), hi: Vec2::new(s1, z1) })
}

/// The rectangles where the cut crosses `prism`, split around an opening it passes through, and
/// that opening's frame lines: sill and head for a window, the head for a door.
fn cut(prism: &Prism, f: &Frame) -> (Vec<Rect>, Vec<(Vec2, Vec2)>) {
    let (mut rects, mut frames) = (Vec::new(), Vec::new());
    let end = f.origin + f.along * f.length;
    for (s0, s1) in intervals(f.origin, end, &prism.footprint, &prism.holes) {
        let crossed = prism.axis.and_then(|(a, b)| {
            let t = (f.origin + f.along * ((s0 + s1) / 2.0) - a).dot((b - a).normalized());
            prism.openings.iter().find(|o| o.t0 < t && t < o.t1)
        });
        let Some(o) = crossed else {
            rects.extend(rect(s0, s1, prism.z0, prism.z1));
            continue;
        };
        let (sill, head) = (prism.z0 + o.sill, prism.z0 + o.head);
        rects.extend(rect(s0, s1, prism.z0, sill));
        rects.extend(rect(s0, s1, head, prism.z1));
        if !o.door {
            frames.push((Vec2::new(s0, sill), Vec2::new(s1, sill)));
        }
        frames.push((Vec2::new(s0, head), Vec2::new(s1, head)));
    }
    (rects, frames)
}

/// `prism` as seen beyond the cut: its footprint within `0 < d ≤ depth` spans `[min s, max s]`;
/// a wall turned within 45° of the cut also shows its openings.
fn beyond(prism: &Prism, f: &Frame) -> Option<Beyond> {
    let (d, s0, s1) = seen(&prism.footprint, f)?;
    let r = rect(s0, s1, prism.z0, prism.z1)?;
    let mut inner = Vec::new();
    if let Some((a, b)) = prism.axis {
        let u = (b - a).normalized();
        if u.dot(f.along).abs() >= std::f64::consts::FRAC_1_SQRT_2 {
            for o in &prism.openings {
                let (p, q) = (f.s(a + u * o.t0), f.s(a + u * o.t1));
                inner.extend(rect(p.min(q).max(s0), p.max(q).min(s1), prism.z0 + o.sill, prism.z0 + o.head));
            }
        }
    }
    Some(Beyond { rect: r, inner, d, source: prism.source.clone() })
}

/// How near the part of `ring` within `0 < d ≤ depth` comes, and the `s` it spans; `None` when
/// none of it lies there.
pub(super) fn seen(ring: &[Vec2], f: &Frame) -> Option<(f64, f64, f64)> {
    let mut ring = clip(ring, |p| f.d(p));
    if f.depth.is_finite() {
        ring = clip(&ring, |p| f.depth - f.d(p));
    }
    if ring.is_empty() {
        return None;
    }
    let d = ring.iter().map(|p| f.d(*p)).fold(f64::INFINITY, f64::min);
    let (s0, s1) = ring.iter().map(|p| f.s(*p)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s), hi.max(s)));
    Some((d, s0, s1))
}

/// The part of `ring` where `side` is positive (Sutherland–Hodgman against one line).
fn clip(ring: &[Vec2], side: impl Fn(Vec2) -> f64) -> Vec<Vec2> {
    let mut out = Vec::new();
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let (da, db) = (side(a), side(b));
        if da > 0.0 {
            out.push(a);
        }
        if (da > 0.0) != (db > 0.0) && da != db {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::model::{PrismKind, WallOpening};
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn r(lo: [f64; 2], hi: [f64; 2]) -> Rect {
        Rect { lo: v(lo[0], lo[1]), hi: v(hi[0], hi[1]) }
    }

    fn near(a: Rect, b: Rect) -> bool {
        a.lo.near(b.lo, 1e-9) && a.hi.near(b.hi, 1e-9)
    }

    fn square(lo: f64, hi: f64) -> Vec<Vec2> {
        vec![v(lo, lo), v(hi, lo), v(hi, hi), v(lo, hi)]
    }

    fn the_wall() -> Prism {
        Prism {
            source: "w1".into(),
            kind: PrismKind::Wall,
            footprint: vec![v(0.0, -110.0), v(8000.0, -110.0), v(8000.0, 110.0), v(0.0, 110.0)],
            holes: Vec::new(),
            z0: 0.0,
            z1: 3600.0,
            material: Material::Masonry,
            axis: Some((v(0.0, 0.0), v(8000.0, 0.0))),
            openings: vec![WallOpening { t0: 3400.0, t1: 4600.0, sill: 900.0, head: 2200.0, door: false }],
        }
    }

    fn building(prisms: Vec<Prism>) -> Building {
        Building { prisms, stairs: Vec::new(), unplaced: 0, inputs: 0 }
    }

    fn frame(origin: Vec2, along: Vec2, look: Vec2) -> Frame {
        Frame { origin, along, look, depth: f64::INFINITY, length: 20000.0 }
    }

    #[test]
    fn a_line_through_a_square_gives_one_interval() {
        assert_eq!(intervals(v(-5.0, 5.0), v(15.0, 5.0), &square(0.0, 10.0), &[]), [(5.0, 15.0)]);
    }

    #[test]
    fn a_hole_splits_the_interval() {
        assert_eq!(intervals(v(-5.0, 5.0), v(15.0, 5.0), &square(0.0, 10.0), &[square(4.0, 6.0)]), [(5.0, 9.0), (11.0, 15.0)]);
    }

    #[test]
    fn a_cut_through_a_window_splits_the_wall() {
        let p = project(&building(vec![the_wall()]), &frame(v(4000.0, -5000.0), v(0.0, 1.0), v(-1.0, 0.0)));
        let cut: Vec<Rect> = p.cut.iter().map(|c| c.rect).collect();
        assert_eq!(cut.len(), 2, "{cut:?}");
        assert!(near(cut[0], r([4890.0, 0.0], [5110.0, 900.0])), "{cut:?}");
        assert!(near(cut[1], r([4890.0, 2200.0], [5110.0, 3600.0])), "{cut:?}");
        assert!(p.cut.iter().all(|c| c.material == Material::Masonry && c.source == "w1"));
        assert_eq!(p.frames, [(v(4890.0, 900.0), v(5110.0, 900.0)), (v(4890.0, 2200.0), v(5110.0, 2200.0))]);
    }

    #[test]
    fn a_wall_beyond_shows_its_window() {
        let p = project(&building(vec![the_wall()]), &frame(v(0.0, -3000.0), v(1.0, 0.0), v(0.0, 1.0)));
        assert!(p.cut.is_empty());
        assert_eq!(p.beyond.len(), 1);
        let b = &p.beyond[0];
        assert!(near(b.rect, r([0.0, 0.0], [8000.0, 3600.0])), "{b:?}");
        assert!((b.d - 2890.0).abs() < 1e-9, "{b:?}");
        assert_eq!(b.inner.len(), 1);
        assert!(near(b.inner[0], r([3400.0, 900.0], [4600.0, 2200.0])), "{b:?}");
    }

    #[test]
    fn depth_limits_the_view() {
        let mut f = frame(v(0.0, -3000.0), v(1.0, 0.0), v(0.0, 1.0));
        f.depth = 2000.0;
        assert!(project(&building(vec![the_wall()]), &f).beyond.is_empty());
    }

    #[test]
    fn looking_away_sees_nothing() {
        let p = project(&building(vec![the_wall()]), &frame(v(0.0, -3000.0), v(1.0, 0.0), v(0.0, -1.0)));
        assert!(p.beyond.is_empty());
    }

    #[test]
    fn concrete_trims_masonry() {
        let slab = Prism {
            source: "s1".into(),
            kind: PrismKind::Slab,
            footprint: vec![v(-500.0, -500.0), v(8500.0, -500.0), v(8500.0, 500.0), v(-500.0, 500.0)],
            holes: Vec::new(),
            z0: 3480.0,
            z1: 3600.0,
            material: Material::Concrete,
            axis: None,
            openings: Vec::new(),
        };
        let p = project(&building(vec![the_wall(), slab]), &frame(v(1000.0, -5000.0), v(0.0, 1.0), v(-1.0, 0.0)));
        assert_eq!(p.cut[0].material, Material::Concrete);
        assert!(near(p.cut[0].rect, r([4500.0, 3480.0], [5500.0, 3600.0])));
        let masonry: Vec<Rect> = p.cut.iter().filter(|c| c.material == Material::Masonry).map(|c| c.rect).collect();
        assert_eq!(masonry.len(), 1);
        assert!(near(masonry[0], r([4890.0, 0.0], [5110.0, 3480.0])), "{masonry:?}");
    }
}
