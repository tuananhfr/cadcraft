//! Stairs in a section (design §4.3 step 4): a flight the cut runs along shows its steps over its
//! waist, one it crosses shows the band it cuts, landings are slabs as thick as the waist. Beyond
//! the cut they show the same outlines, but hide nothing behind them.

use cadcraft_geom::Vec2;

use super::super::stair_layout::Run;
use super::hidden::Rect;
use super::model::{Building, Material, StairPrism};
use super::project::{CutRect, Frame, intervals, rect, seen};

/// A flight turned at most this far from the cut is seen side on, as its steps.
const ALONG_DEG: f64 = 30.0;

/// A stair's outline beyond the cut and how near its nearest point stands.
#[derive(Clone, Debug)]
pub(crate) struct StairBeyond {
    pub edges: Vec<(Vec2, Vec2)>,
    pub d: f64,
}

/// What the stairs add to a projection: the cut flights' step outlines, the bands and landings the
/// cut crosses, and what lies beyond.
#[derive(Default)]
pub(crate) struct StairView {
    pub outlines: Vec<Vec<Vec2>>,
    pub cut: Vec<CutRect>,
    pub beyond: Vec<StairBeyond>,
}

pub(crate) fn project(b: &Building, f: &Frame) -> StairView {
    let mut out = StairView::default();
    let end = f.origin + f.along * f.length;
    let side_on = ALONG_DEG.to_radians().cos();
    for st in &b.stairs {
        let width = st.layout.width;
        for run in &st.layout.runs {
            let ring = run.ring(width);
            let along = run.u.dot(f.along).abs() >= side_on;
            let crossed = intervals(f.origin, end, &ring, &[]);
            if along && !crossed.is_empty() {
                out.outlines.push(steps(run, st, f));
            } else {
                for (s0, s1) in crossed {
                    let t = (f.origin + f.along * ((s0 + s1) / 2.0) - run.start).dot(run.u).clamp(0.0, run.length);
                    let z = (run.z.0 + st.riser * (1.0 + t / st.going)).min(run.z.1);
                    out.cut.extend(concrete(rect(s0, s1, z - st.waist, z), st));
                }
            }
            let Some((d, s0, s1)) = seen(&ring, f) else { continue };
            let edges = if along { closed_edges(&steps(run, st, f)) } else { rect_edges(s0, s1, run.z.0, run.z.1) };
            out.beyond.push(StairBeyond { edges, d });
        }
        for pad in &st.layout.pads {
            let (z0, z1) = (pad.z - st.waist, pad.z);
            for (s0, s1) in intervals(f.origin, end, &pad.ring, &[]) {
                out.cut.extend(concrete(rect(s0, s1, z0, z1), st));
            }
            if let Some((d, s0, s1)) = seen(&pad.ring, f) {
                out.beyond.push(StairBeyond { edges: rect_edges(s0, s1, z0, z1), d });
            }
        }
    }
    out
}

fn concrete(r: Option<Rect>, st: &StairPrism) -> Option<CutRect> {
    r.map(|rect| CutRect { rect, material: Material::Concrete, source: st.source.clone() })
}

/// A flight seen side on, in (s, z): from the foot of its first riser, up each riser and along
/// each tread to its top nosing, then down to its underside, `waist` below the nosings, and along
/// it to the floor; `2 × risers + 2` corners.
fn steps(run: &Run, st: &StairPrism, f: &Frame) -> Vec<Vec2> {
    let (r, g, n) = (st.riser, st.going, run.risers);
    let (s0, k, z0) = (f.s(run.start), run.u.dot(f.along), run.z.0);
    let s = |t: f64| s0 + k * t;
    let mut out = vec![Vec2::new(s0, z0)];
    for i in 0..n {
        let z = z0 + f64::from(i + 1) * r;
        out.push(Vec2::new(s(f64::from(i) * g), z));
        if i + 1 < n {
            out.push(Vec2::new(s(f64::from(i + 1) * g), z));
        }
    }
    // The waist is square to the pitch, so it lies deeper than that below the nosings.
    let dz = st.waist * g.hypot(r) / g;
    out.push(Vec2::new(s(f64::from(n.saturating_sub(1)) * g), z0 + f64::from(n) * r - dz));
    out.push(Vec2::new(s((dz - r) * g / r), z0));
    out
}

fn closed_edges(ring: &[Vec2]) -> Vec<(Vec2, Vec2)> {
    ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect()
}

fn rect_edges(s0: f64, s1: f64, z0: f64, z1: f64) -> Vec<(Vec2, Vec2)> {
    closed_edges(&[Vec2::new(s0, z0), Vec2::new(s1, z0), Vec2::new(s1, z1), Vec2::new(s0, z1)])
}
