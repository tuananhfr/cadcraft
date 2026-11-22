//! Room loops that share walls: the parts of a closed `wall` op that run along walls already drawn,
//! by earlier ops of the batch or earlier batches, are left out, so a shared edge is drawn once and
//! the rest of the loop joins it as open walls.

use cadcraft_geom::Vec2;

use super::ops::Justify;
use super::wall::Shape;

/// Two centre lines whose directions differ by less than this sine run along each other.
const PARALLEL_SIN: f64 = 1e-3;

/// How far apart two centre lines may lie and still be one, as a part of the thinner wall.
const ALONG_TOL: f64 = 0.05;

/// Lengths below this part of the thickness count as zero.
const TOL: f64 = 1e-4;

/// The open paths that draw what of the closed `new` is not drawn by `others` yet, in the loop's
/// order; `None` when `new` shares no part with them.
pub(super) fn unshared(new: &Shape, others: &[&Shape]) -> Option<Vec<Vec<Vec2>>> {
    let segments = new.segments();
    let centres = centre_lines(new);
    let mut shared = false;
    let mut kept: Vec<Vec<(f64, f64)>> = Vec::with_capacity(segments.len());
    for (cp, cq) in &centres {
        let len = cp.dist(*cq);
        let u = (*cq - *cp).normalized();
        let mut covered: Vec<(f64, f64)> = others
            .iter()
            .flat_map(|o| {
                let tol = ALONG_TOL * o.thickness.min(new.thickness);
                centre_lines(o).into_iter().filter_map(move |(oa, ob)| {
                    let v = (ob - oa).normalized();
                    let on_line = u.cross(v).abs() <= PARALLEL_SIN && u.cross(oa - *cp).abs() <= tol && u.cross(ob - *cp).abs() <= tol;
                    let (s0, s1) = ((oa - *cp).dot(u), (ob - *cp).dot(u));
                    let (lo, hi) = (s0.min(s1).max(0.0), s0.max(s1).min(len));
                    (on_line && hi - lo > tol).then_some((lo, hi))
                })
            })
            .collect();
        shared |= !covered.is_empty();
        covered.sort_by(|a, b| a.0.total_cmp(&b.0));
        kept.push(minus(len, &covered, new.thickness * TOL));
    }
    if !shared {
        return None;
    }
    Some(chains(&segments, &kept, new.thickness * TOL))
}

/// The justification an open part of the closed `s` keeps its faces with.
pub(super) fn open_justify(s: &Shape) -> Justify {
    match (s.justify, s.is_ccw()) {
        (Justify::Inside, true) | (Justify::Outside, false) => Justify::Left,
        (Justify::Inside, false) | (Justify::Outside, true) => Justify::Right,
        (j, _) => j,
    }
}

/// Each segment of `s` moved onto the wall's centre line.
fn centre_lines(s: &Shape) -> Vec<(Vec2, Vec2)> {
    let c = s.centre();
    s.segments()
        .into_iter()
        .map(|(a, b)| {
            let n = (b - a).normalized().perp() * c;
            (a + n, b + n)
        })
        .collect()
}

/// The parts of `[0, len]` outside the sorted `covered` intervals, longer than `tol`.
fn minus(len: f64, covered: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut from = 0.0_f64;
    for (lo, hi) in covered {
        if *lo - from > tol {
            out.push((from, *lo));
        }
        from = from.max(*hi);
    }
    if len - from > tol {
        out.push((from, len));
    }
    out
}

/// The kept parts of the loop's segments joined into paths: a part reaching the end of its
/// segment runs on into the next segment's part that starts there.
fn chains(segments: &[(Vec2, Vec2)], kept: &[Vec<(f64, f64)>], tol: f64) -> Vec<Vec<Vec2>> {
    let n = segments.len();
    let at = |i: usize, t: f64| {
        let (a, b) = segments[i];
        a + (b - a).normalized() * t
    };
    let len = |i: usize| segments[i].0.dist(segments[i].1);
    let parts: Vec<(usize, f64, f64)> = kept.iter().enumerate().flat_map(|(i, ps)| ps.iter().map(move |(a, b)| (i, *a, *b))).collect();
    let runs_on = |p: &(usize, f64, f64), q: &(usize, f64, f64)| q.0 == (p.0 + 1) % n && len(p.0) - p.2 <= tol && q.1 <= tol;
    let m = parts.len();
    let Some(start) = (0..m).find(|&k| !runs_on(&parts[(k + m - 1) % m], &parts[k])) else { return Vec::new() };
    let mut out: Vec<Vec<Vec2>> = Vec::new();
    let mut path: Vec<Vec2> = Vec::new();
    for step in 0..m {
        let part = parts[(start + step) % m];
        if path.is_empty() {
            path.push(at(part.0, part.1));
        }
        path.push(if len(part.0) - part.2 <= tol { segments[part.0].1 } else { at(part.0, part.2) });
        let next = parts[(start + step + 1) % m];
        if step + 1 == m || !runs_on(&part, &next) {
            out.push(std::mem::take(&mut path));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(id: &str, x: f64) -> Shape {
        let path = vec![Vec2::new(x, 0.0), Vec2::new(x + 4000.0, 0.0), Vec2::new(x + 4000.0, 5000.0), Vec2::new(x, 5000.0)];
        Shape { id: id.into(), path, thickness: 200.0, justify: Justify::Center, closed: true, seq: 1, plan: None, base: 0.0, height: None }
    }

    #[test]
    fn a_loop_beside_another_leaves_out_their_common_edge() {
        let (a, b) = (rect("w1", 0.0), rect("w2", 4000.0));
        let paths = unshared(&b, &[&a]).expect("they share an edge");
        let want = vec![vec![Vec2::new(4000.0, 0.0), Vec2::new(8000.0, 0.0), Vec2::new(8000.0, 5000.0), Vec2::new(4000.0, 5000.0)]];
        assert_eq!(paths, want);
    }

    #[test]
    fn loops_apart_share_nothing() {
        assert!(unshared(&rect("w2", 4500.0), &[&rect("w1", 0.0)]).is_none());
    }

    #[test]
    fn a_partly_shared_edge_keeps_the_rest() {
        let a = rect("w1", 0.0);
        let path = vec![Vec2::new(4000.0, 2000.0), Vec2::new(7000.0, 2000.0), Vec2::new(7000.0, 7000.0), Vec2::new(4000.0, 7000.0)];
        let b = Shape { path, ..rect("w2", 0.0) };
        let paths = unshared(&b, &[&a]).expect("they share part of an edge");
        let want =
            [Vec2::new(4000.0, 2000.0), Vec2::new(7000.0, 2000.0), Vec2::new(7000.0, 7000.0), Vec2::new(4000.0, 7000.0), Vec2::new(4000.0, 5000.0)];
        assert_eq!(paths.len(), 1, "{paths:?}");
        for (got, want) in paths[0].iter().zip(&want) {
            assert!(got.near(*want, 1e-9), "{paths:?}");
        }
        assert_eq!(paths[0].len(), 5, "{paths:?}");
    }
}
