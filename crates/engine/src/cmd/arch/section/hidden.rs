//! Exact hidden-line removal for a section's axis-aligned rectangles in (s, z): the cut first,
//! then what lies beyond in increasing distance, each edge kept only where no nearer rectangle
//! covers it.

use cadcraft_geom::{Bounds2, Vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub lo: Vec2,
    pub hi: Vec2,
}

impl Rect {
    /// Without width or height it has no inside, so it hides nothing.
    fn degenerate(&self) -> bool {
        !(self.hi.x > self.lo.x && self.hi.y > self.lo.y)
    }

    /// Its four edges, each from its lower or left end.
    fn edges(&self) -> [(Vec2, Vec2); 4] {
        let (lo, hi) = (self.lo, self.hi);
        [(lo, Vec2::new(hi.x, lo.y)), (Vec2::new(hi.x, lo.y), hi), (Vec2::new(lo.x, hi.y), hi), (lo, Vec2::new(lo.x, hi.y))]
    }
}

/// The rectangles placed so far, nearest first; each new one shows only what they leave free.
pub(crate) struct Occlusion {
    placed: Vec<Rect>,
}

impl Occlusion {
    pub(crate) fn new(first: &[Rect]) -> Self {
        Occlusion { placed: first.to_vec() }
    }

    /// The visible parts of the edges of `r` and of `inner` (its openings), then `r` hides what
    /// lies behind it, openings included: glass counts as opaque.
    pub(crate) fn add(&mut self, r: Rect, inner: &[Rect]) -> Vec<(Vec2, Vec2)> {
        let mut out = Vec::new();
        for rect in std::iter::once(&r).chain(inner) {
            for (a, b) in rect.edges() {
                if a != b {
                    out.extend(visible(a, b, &self.placed));
                }
            }
        }
        self.placed.push(r);
        out
    }

    /// The visible parts of `a`-`b`, which hides nothing behind it: a stair is only ever hidden.
    pub(crate) fn show(&self, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2)> {
        if a == b { Vec::new() } else { visible(a, b, &self.placed) }
    }
}

/// The parts of `a`-`b` that lie strictly inside none of `occluders`; a part on an occluder's
/// boundary stays.
pub(crate) fn visible(a: Vec2, b: Vec2, occluders: &[Rect]) -> Vec<(Vec2, Vec2)> {
    let tol = tolerance(occluders.iter().copied().chain(std::iter::once(Rect { lo: a, hi: b })));
    let mut hidden: Vec<(f64, f64)> = occluders.iter().filter(|r| !r.degenerate()).filter_map(|r| inside(a, b, r, tol)).collect();
    hidden.sort_by(|p, q| p.0.total_cmp(&q.0));
    let len = a.dist(b);
    let mut out = Vec::new();
    let mut from = 0.0;
    for (t0, t1) in hidden {
        if t0 > from && (t0 - from) * len > tol {
            out.push((point(a, b, from), point(a, b, t0)));
        }
        from = f64::max(from, t1);
    }
    if from < 1.0 && (1.0 - from) * len > tol {
        out.push((point(a, b, from), b));
    }
    out.into_iter().map(|(p, q)| (snap(p, occluders, tol), snap(q, occluders, tol))).collect()
}

/// The part of `a`-`b`, as parameters along it, strictly inside `r`: a chord of a rectangle lies
/// in its open inside unless it runs along a side, which its midpoint tells.
fn inside(a: Vec2, b: Vec2, r: &Rect, tol: f64) -> Option<(f64, f64)> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, dp, lo, hi) in [(a.x, d.x, r.lo.x, r.hi.x), (a.y, d.y, r.lo.y, r.hi.y)] {
        if dp == 0.0 {
            if p < lo || p > hi {
                return None;
            }
        } else {
            let (u, v) = ((lo - p) / dp, (hi - p) / dp);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
        }
    }
    if (t1 - t0) * a.dist(b) <= tol {
        return None;
    }
    let m = point(a, b, (t0 + t1) / 2.0);
    let strictly = m.x > r.lo.x + tol && m.x < r.hi.x - tol && m.y > r.lo.y + tol && m.y < r.hi.y - tol;
    strictly.then_some((t0, t1))
}

/// `a + (b − a) t`: exactly `a`'s coordinate where the segment runs along an axis.
fn point(a: Vec2, b: Vec2, t: f64) -> Vec2 {
    a + (b - a) * t
}

/// `p` put exactly on an occluder's side it lies on within `tol`, so split points are exact.
fn snap(mut p: Vec2, occluders: &[Rect], tol: f64) -> Vec2 {
    for r in occluders {
        for x in [r.lo.x, r.hi.x] {
            if (p.x - x).abs() <= tol {
                p.x = x;
            }
        }
        for y in [r.lo.y, r.hi.y] {
            if (p.y - y).abs() <= tol {
                p.y = y;
            }
        }
    }
    p
}

/// 1e-9 of the extent of `rects`.
fn tolerance(rects: impl Iterator<Item = Rect>) -> f64 {
    let b = rects.fold(Bounds2::EMPTY, |b, r| b.union(&Bounds2::new(r.lo, r.hi)));
    if b.is_empty() { 0.0 } else { 1e-9 * b.width().max(b.height()) }
}

/// The boundary of the union of `rects`, collinear pieces merged, each from its lower or left end.
pub(crate) fn union_outline(rects: &[Rect]) -> Vec<(Vec2, Vec2)> {
    let rects: Vec<Rect> = rects.iter().copied().filter(|r| !r.degenerate()).collect();
    let tol = tolerance(rects.iter().copied());
    if rects.is_empty() {
        return Vec::new();
    }
    let mut xs: Vec<f64> = rects.iter().flat_map(|r| [r.lo.x, r.hi.x]).collect();
    let mut ys: Vec<f64> = rects.iter().flat_map(|r| [r.lo.y, r.hi.y]).collect();
    for v in [&mut xs, &mut ys] {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() <= tol);
    }
    // Probe just off each elementary piece on both sides; it is boundary when one side is covered.
    let eps = tol.max(f64::MIN_POSITIVE) * 1e3;
    let covered = |p: Vec2| rects.iter().any(|r| p.x > r.lo.x && p.x < r.hi.x && p.y > r.lo.y && p.y < r.hi.y);
    // (horizontal, the line's coordinate, from, to)
    let mut pieces: Vec<(bool, f64, f64, f64)> = Vec::new();
    for r in &rects {
        for (horizontal, at, from, to) in
            [(true, r.lo.y, r.lo.x, r.hi.x), (true, r.hi.y, r.lo.x, r.hi.x), (false, r.lo.x, r.lo.y, r.hi.y), (false, r.hi.x, r.lo.y, r.hi.y)]
        {
            let cuts = if horizontal { &xs } else { &ys };
            let mut stops: Vec<f64> = vec![from];
            stops.extend(cuts.iter().copied().filter(|c| *c > from + tol && *c < to - tol));
            stops.push(to);
            for w in stops.windows(2) {
                let mid = (w[0] + w[1]) / 2.0;
                let (p, q) = if horizontal {
                    (Vec2::new(mid, at - eps), Vec2::new(mid, at + eps))
                } else {
                    (Vec2::new(at - eps, mid), Vec2::new(at + eps, mid))
                };
                if covered(p) != covered(q) {
                    pieces.push((horizontal, at, w[0], w[1]));
                }
            }
        }
    }
    pieces.sort_by(|p, q| p.0.cmp(&q.0).then(p.1.total_cmp(&q.1)).then(p.2.total_cmp(&q.2)));
    pieces.dedup_by(|a, b| a.0 == b.0 && (a.1 - b.1).abs() <= tol && (a.2 - b.2).abs() <= tol && (a.3 - b.3).abs() <= tol);
    let mut merged: Vec<(bool, f64, f64, f64)> = Vec::new();
    for piece in pieces {
        match merged.last_mut() {
            Some(last) if last.0 == piece.0 && (last.1 - piece.1).abs() <= tol && piece.2 <= last.3 + tol => last.3 = last.3.max(piece.3),
            _ => merged.push(piece),
        }
    }
    merged
        .into_iter()
        .map(
            |(horizontal, at, from, to)| if horizontal { (Vec2::new(from, at), Vec2::new(to, at)) } else { (Vec2::new(at, from), Vec2::new(at, to)) },
        )
        .collect()
}

/// What is left of `r` once `cut` is taken out: the part below the cut, the part above, then the
/// parts left and right of it, at most four rectangles.
pub(crate) fn subtract(r: Rect, cut: Rect) -> Vec<Rect> {
    let lo = Vec2::new(cut.lo.x.max(r.lo.x), cut.lo.y.max(r.lo.y));
    let hi = Vec2::new(cut.hi.x.min(r.hi.x), cut.hi.y.min(r.hi.y));
    if r.degenerate() || cut.degenerate() || !(hi.x > lo.x && hi.y > lo.y) {
        return vec![r];
    }
    let pieces = [
        Rect { lo: r.lo, hi: Vec2::new(r.hi.x, lo.y) },
        Rect { lo: Vec2::new(r.lo.x, hi.y), hi: r.hi },
        Rect { lo: Vec2::new(r.lo.x, lo.y), hi: Vec2::new(lo.x, hi.y) },
        Rect { lo: Vec2::new(hi.x, lo.y), hi: Vec2::new(r.hi.x, hi.y) },
    ];
    pieces.into_iter().filter(|p| !p.degenerate()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(lo: [f64; 2], hi: [f64; 2]) -> Rect {
        Rect { lo: Vec2::new(lo[0], lo[1]), hi: Vec2::new(hi[0], hi[1]) }
    }

    fn seg(a: [f64; 2], b: [f64; 2]) -> (Vec2, Vec2) {
        (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]))
    }

    fn v(p: [f64; 2]) -> Vec2 {
        Vec2::new(p[0], p[1])
    }

    fn sorted(mut s: Vec<(Vec2, Vec2)>) -> Vec<(Vec2, Vec2)> {
        let key = |(a, b): &(Vec2, Vec2)| [a.x, a.y, b.x, b.y];
        s.sort_by(|p, q| key(p).partial_cmp(&key(q)).unwrap());
        s
    }

    #[test]
    fn a_segment_behind_a_rect_is_split() {
        assert_eq!(
            visible(v([0.0, 5.0]), v([10.0, 5.0]), &[r([3.0, 0.0], [6.0, 10.0])]),
            [seg([0.0, 5.0], [3.0, 5.0]), seg([6.0, 5.0], [10.0, 5.0])]
        );
    }

    #[test]
    fn an_edge_on_the_boundary_stays() {
        assert_eq!(visible(v([3.0, 0.0]), v([3.0, 10.0]), &[r([3.0, 0.0], [6.0, 10.0])]), [seg([3.0, 0.0], [3.0, 10.0])]);
    }

    #[test]
    fn overlapping_occluders_merge() {
        let occluders = [r([2.0, 0.0], [5.0, 10.0]), r([4.0, 0.0], [8.0, 10.0])];
        assert_eq!(visible(v([0.0, 5.0]), v([10.0, 5.0]), &occluders), [seg([0.0, 5.0], [2.0, 5.0]), seg([8.0, 5.0], [10.0, 5.0])]);
    }

    #[test]
    fn a_far_rect_shows_only_its_free_edges() {
        let mut o = Occlusion::new(&[]);
        assert_eq!(o.add(r([0.0, 0.0], [4.0, 4.0]), &[]).len(), 4);
        let far = sorted(o.add(r([2.0, 2.0], [6.0, 6.0]), &[]));
        assert_eq!(far, [seg([2.0, 4.0], [2.0, 6.0]), seg([2.0, 6.0], [6.0, 6.0]), seg([4.0, 2.0], [6.0, 2.0]), seg([6.0, 2.0], [6.0, 6.0])]);
    }

    #[test]
    fn inner_rects_show_but_do_not_hide() {
        let mut o = Occlusion::new(&[]);
        let near = o.add(r([0.0, 0.0], [10.0, 10.0]), &[r([4.0, 4.0], [6.0, 6.0])]);
        assert_eq!(near.len(), 8);
        assert!(o.add(r([4.5, 4.5], [5.5, 5.5]), &[]).is_empty(), "the opening's glass is opaque");
    }

    #[test]
    fn union_of_two_touching_rects_is_one_outline() {
        let outline = union_outline(&[r([0.0, 0.0], [2.0, 1.0]), r([2.0, 0.0], [4.0, 1.0])]);
        let undirected = |(a, b): (Vec2, Vec2)| if [a.x, a.y] <= [b.x, b.y] { (a, b) } else { (b, a) };
        let got = sorted(outline.into_iter().map(undirected).collect());
        let want = sorted(
            [seg([0.0, 0.0], [4.0, 0.0]), seg([4.0, 0.0], [4.0, 1.0]), seg([4.0, 1.0], [0.0, 1.0]), seg([0.0, 1.0], [0.0, 0.0])]
                .into_iter()
                .map(undirected)
                .collect(),
        );
        assert_eq!(got, want);
    }

    #[test]
    fn subtract_a_band() {
        assert_eq!(subtract(r([0.0, 0.0], [10.0, 10.0]), r([-1.0, 4.0], [11.0, 6.0])), [r([0.0, 0.0], [10.0, 4.0]), r([0.0, 6.0], [10.0, 10.0])]);
    }

    #[test]
    fn degenerate_rects_occlude_nothing() {
        let flat = [r([3.0, 5.0], [6.0, 5.0]), r([3.0, 0.0], [3.0, 10.0])];
        assert_eq!(visible(v([0.0, 5.0]), v([10.0, 5.0]), &flat), [seg([0.0, 5.0], [10.0, 5.0])]);
        let mut o = Occlusion::new(&flat);
        assert_eq!(o.add(r([0.0, 0.0], [10.0, 10.0]), &[]).len(), 4);
        assert_eq!(subtract(r([0.0, 0.0], [10.0, 10.0]), flat[0]), [r([0.0, 0.0], [10.0, 10.0])]);
    }
}
