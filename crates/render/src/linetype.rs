//! Lay a linetype's dash pattern along a run (a line, an arc, a polyline…) as AutoCAD does.
//!
//! Measured on AutoCAD 2025 plots (linetypes with A alignment, the only kind AutoCAD writes:
//! the pattern starts with a dash or a dot):
//! - An open run (line, arc, elliptical arc, spline, a polyline segment, a whole polyline with
//!   PLINEGEN) shorter than one pattern is drawn continuous. A longer one holds `n` whole
//!   patterns and a rest `r`; it starts and ends with the first dash grown to `(L + r) / 2`
//!   (`L` = that dash), with the rest of the pattern and `n - 1` whole patterns between: both
//!   ends look the same and the pattern is centred on the run.
//! - A closed run (circle, whole ellipse, closed polyline with PLINEGEN) shorter than one pattern
//!   is drawn continuous; a longer one is stretched or shrunk to hold `max(2, round(len / P))`
//!   whole patterns, the first starting with its first dash where the run starts.
//!
//! A pattern that starts with a gap (no A alignment) is laid from the start of the run as is.

use cadcraft_doc::Linetype;
use cadcraft_geom::Vec2;

/// Whether a run is open or goes round to where it started (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Open,
    Closed,
}

/// One element of the pattern laid along a run: its index in the pattern and where it starts and
/// ends (distances along the run). A dot has `start == end`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub start: f64,
    pub end: f64,
    /// A dash or a dot (a gap otherwise).
    pub on: bool,
}

/// Whether `lt` has no gap (no negative element): its dashes and dots abut, so the line looks
/// continuous whatever the scale.
pub fn gapless(lt: &Linetype) -> bool {
    lt.pattern.iter().all(|d| d.length >= 0.0)
}

/// Upper bound on the elements laid along one run.
const MAX_ELEMENTS: usize = 2_000_000;

/// The pattern of `lt` at `scale` laid along a run of length `len` (see the module docs). `None`
/// when the run is drawn continuous: shorter than the pattern, a scaled pattern shorter than
/// `min_pattern` (sub-pixel) or one repeating too often. (A [`gapless`] pattern is laid out too,
/// for its texts and shapes; its dashes draw a continuous line.)
pub fn layout(len: f64, lt: &Linetype, scale: f64, min_pattern: f64, run: Run) -> Option<Vec<Placed>> {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let total = lt.pattern_length() * scale;
    if !(len.is_finite() && len > 0.0) || !total.is_finite() || total <= 1e-12 || total < min_pattern || len / total > 50_000.0 {
        return None;
    }
    let pattern: Vec<f64> = lt.pattern.iter().map(|d| d.length * scale).collect();
    if pattern.len().saturating_mul((len / total) as usize + 2) > MAX_ELEMENTS {
        return None;
    }
    let mut out = Vec::new();
    let mut pos = 0.0;
    let mut push = |out: &mut Vec<Placed>, index: usize, d: f64| {
        out.push(Placed { index, start: pos, end: pos + d.abs(), on: d >= 0.0 });
        pos += d.abs();
        pos
    };
    let first = pattern.first().copied().unwrap_or(0.0);
    if first < 0.0 {
        // No A alignment: from the start of the run, as far as it goes.
        let mut at = 0.0;
        while at < len {
            for (i, d) in pattern.iter().enumerate() {
                at = push(&mut out, i, *d);
                if at >= len {
                    break;
                }
            }
        }
        return Some(out);
    }
    // Rounding: a run as long as the pattern holds it (`0.75 * 4` must count as 4 repeats).
    let repeats = len / total * (1.0 + 1e-9);
    if repeats < 1.0 {
        return None;
    }
    match run {
        Run::Open => {
            let n = repeats.floor() as usize;
            let end = (first + (len - n as f64 * total).max(0.0)) / 2.0;
            push(&mut out, 0, end);
            for (i, d) in pattern.iter().enumerate().skip(1) {
                push(&mut out, i, *d);
            }
            for _ in 1..n {
                for (i, d) in pattern.iter().enumerate() {
                    push(&mut out, i, *d);
                }
            }
            out.push(Placed { index: 0, start: len - end, end: len, on: true });
        }
        Run::Closed => {
            let n = repeats.round().max(2.0) as usize;
            let k = len / (n as f64 * total);
            for _ in 0..n {
                for (i, d) in pattern.iter().enumerate() {
                    push(&mut out, i, d * k);
                }
            }
        }
    }
    Some(out)
}

/// Split `pts` (an open run) into dashes. Dots come back as single-point runs. When the run is
/// drawn continuous (see [`layout`]) the polyline is returned whole.
pub fn apply(pts: &[Vec2], lt: &Linetype, scale: f64, min_pattern: f64) -> Vec<Vec<Vec2>> {
    apply_run(pts, lt, scale, min_pattern, Run::Open)
}

/// [`apply`] for an open or a closed run (a closed run's points end where they start).
pub fn apply_run(pts: &[Vec2], lt: &Linetype, scale: f64, min_pattern: f64, run: Run) -> Vec<Vec<Vec2>> {
    if pts.len() < 2 {
        return vec![pts.to_vec()];
    }
    let len = run_length(pts);
    let Some(placed) = layout(len, lt, scale, min_pattern, run).filter(|_| !gapless(lt)) else { return vec![pts.to_vec()] };
    let mut walk = Walk::new(pts);
    let mut out = Vec::new();
    for p in placed.iter().filter(|p| p.on && p.start <= len) {
        if p.end <= p.start {
            out.push(vec![walk.point(p.start)]);
        } else {
            out.push(walk.piece(p.start, p.end.min(len)));
        }
    }
    out
}

/// The length of the polyline `pts`.
pub fn run_length(pts: &[Vec2]) -> f64 {
    pts.windows(2).map(|w| w.first().zip(w.get(1)).map(|(a, b)| a.dist(*b)).unwrap_or(0.0)).sum()
}

/// Walks a polyline (two points or more) by increasing distance along it.
pub(crate) struct Walk<'a> {
    pts: &'a [Vec2],
    /// The current segment, `pts[i]..pts[i + 1]`, starts at distance `at`.
    i: usize,
    at: f64,
}

impl<'a> Walk<'a> {
    pub(crate) fn new(pts: &'a [Vec2]) -> Self {
        Walk { pts, i: 0, at: 0.0 }
    }
    fn seg(&self) -> (Vec2, Vec2) {
        (self.pts[self.i], self.pts[self.i + 1])
    }
    /// Move on to the segment holding distance `s` (never back).
    fn seek(&mut self, s: f64) {
        while self.i + 2 < self.pts.len() {
            let (a, b) = self.seg();
            let l = a.dist(b);
            if self.at + l >= s {
                break;
            }
            self.at += l;
            self.i += 1;
        }
    }
    /// The point at distance `s` and the direction of the segment it is on.
    pub(crate) fn at(&mut self, s: f64) -> (Vec2, Vec2) {
        self.seek(s);
        let (a, b) = self.seg();
        let l = a.dist(b);
        if l <= 1e-15 {
            return (a, Vec2::new(1.0, 0.0));
        }
        let dir = (b - a) / l;
        (a + dir * (s - self.at).clamp(0.0, l), dir)
    }
    fn point(&mut self, s: f64) -> Vec2 {
        self.at(s).0
    }
    /// The polyline from distance `s` to `e` (`e >= s`), with the vertices between.
    fn piece(&mut self, s: f64, e: f64) -> Vec<Vec2> {
        let mut out = vec![self.point(s)];
        while self.i + 2 < self.pts.len() {
            let (a, b) = self.seg();
            let l = a.dist(b);
            if self.at + l >= e {
                break;
            }
            self.at += l;
            self.i += 1;
            out.push(b);
        }
        out.push(self.point(e));
        out
    }
}

/// The dashes of the pattern along a run of length `len`, as (start, end) distances; a dot has
/// start == end. Laid out like [`apply_run`]. `None` when the run is drawn continuous.
pub fn ranges(len: f64, lt: &Linetype, scale: f64, min_pattern: f64, run: Run) -> Option<Vec<(f64, f64)>> {
    let placed = layout(len, lt, scale, min_pattern, run).filter(|_| !gapless(lt))?;
    Some(placed.into_iter().filter(|p| p.on && p.start <= len).map(|p| (p.start, p.end.min(len))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_split_line() {
        let lt = Linetype::simple("DASHED", "", &[0.5, -0.25]);
        let d = apply(&[Vec2::ZERO, Vec2::new(3.0, 0.0)], &lt, 1.0, 0.0);
        // 3.0 / 0.75 = 4 patterns: half a dash at each end, 3 whole dashes between.
        assert_eq!(d.len(), 5);
        assert!((d[0][1].x - 0.25).abs() < 1e-9);
        assert!((d[1][0].x - 0.5).abs() < 1e-9);
        assert!((d[4][0].x - 2.75).abs() < 1e-9);
    }

    fn dashes(len: f64, lt: &Linetype, run: Run) -> Vec<(f64, f64)> {
        ranges(len, lt, 1.0, 0.0, run).unwrap_or_default()
    }

    #[track_caller]
    fn near(got: &[(f64, f64)], want: &[(f64, f64)]) {
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!((g.0 - w.0).abs() < 0.01 && (g.1 - w.1).abs() < 0.01, "{got:?} vs {want:?}");
        }
    }

    /// AutoCAD 2025 plots of lines with acadiso.lin CENTER (31.75, -6.35, 6.35, -6.35) and an
    /// asymmetric 10, -2, 3, -5: the first and last dash are (L + r) / 2, shorter lines solid.
    #[test]
    fn open_runs_are_centred_like_autocad() {
        let center = Linetype::simple("CENTER", "", &[31.75, -6.35, 6.35, -6.35]);
        assert_eq!(ranges(40.0, &center, 1.0, 0.0, Run::Open), None);
        near(&dashes(50.8, &center, Run::Open), &[(0.0, 15.875), (22.225, 28.575), (34.925, 50.8)]);
        // 180 = 3 × 50.8 + 27.6: ends of (31.75 + 27.6) / 2 = 29.68 (measured 29.83).
        let d = dashes(180.0, &center, Run::Open);
        near(&d[..1], &[(0.0, 29.675)]);
        near(&d[2..3], &[(48.725, 80.475)]);
        near(&d[d.len() - 1..], &[(150.325, 180.0)]);
        // A rest longer than the first dash still grows the end dashes (measured 40.69).
        near(&dashes(100.0, &center, Run::Open)[..1], &[(0.0, 40.475)]);
        let asym = Linetype::simple("ASYM", "", &[10.0, -2.0, 3.0, -5.0]);
        near(&dashes(47.0, &asym, Run::Open), &[(0.0, 8.5), (10.5, 13.5), (18.5, 28.5), (30.5, 33.5), (38.5, 47.0)]);
        near(&dashes(26.0, &asym, Run::Open), &[(0.0, 8.0), (10.0, 13.0), (18.0, 26.0)]);
        assert_eq!(ranges(13.0, &asym, 1.0, 0.0, Run::Open), None);
    }

    /// Circles in AutoCAD: from angle 0, stretched to max(2, round(len / P)) whole patterns.
    #[test]
    fn closed_runs_hold_whole_patterns_like_autocad() {
        let center = Linetype::simple("CENTER", "", &[31.75, -6.35, 6.35, -6.35]);
        let count = |len: f64| dashes(len, &center, Run::Closed).len() / 2;
        assert_eq!(ranges(48.3, &center, 1.0, 0.0, Run::Closed), None);
        for (q, n) in [(1.05, 2), (1.49, 2), (1.51, 2), (2.49, 2), (2.51, 3), (3.49, 3), (3.51, 4), (4.3, 4), (4.6, 5)] {
            assert_eq!(count(q * 50.8), n, "{q}");
        }
        // 218.47 (4.3 patterns): 4 patterns of 54.62, the long dash 34.14 from the start.
        let d = dashes(218.47, &center, Run::Closed);
        near(&d[..1], &[(0.0, 34.136)]);
        assert!((d[2].0 - 54.618).abs() < 0.01, "{d:?}");
    }

    #[test]
    fn dots_are_single_points() {
        let lt = Linetype::simple("DOT", "", &[0.0, -0.25]);
        let d = apply(&[Vec2::ZERO, Vec2::new(1.0, 0.0)], &lt, 1.0, 0.0);
        assert!(d.iter().all(|r| r.len() == 1));
        assert!(d.len() >= 4);
    }

    #[test]
    fn tiny_pattern_is_continuous() {
        let lt = Linetype::simple("DASHED", "", &[0.5, -0.25]);
        let d = apply(&[Vec2::ZERO, Vec2::new(3.0, 0.0)], &lt, 1.0, 10.0);
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn gapless_pattern_is_one_run() {
        let line = [Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(3.0, 2.0)];
        for dashes in [&[1.0, 1.0][..], &[0.5, 0.0, 0.25], &[0.0, 0.3]] {
            let lt = Linetype::simple("KETCAU", "", dashes);
            assert_eq!(apply(&line, &lt, 0.01, 0.0), vec![line.to_vec()], "{dashes:?}");
            assert_eq!(ranges(5.0, &lt, 0.01, 0.0, Run::Open), None, "{dashes:?}");
        }
    }

    #[test]
    fn dashed_pattern_still_splits() {
        let lt = Linetype::simple("DASHED", "", &[0.5, -0.25]);
        assert_eq!(apply(&[Vec2::ZERO, Vec2::new(3.0, 0.0)], &lt, 1.0, 0.0).len(), 5);
        assert_eq!(ranges(3.0, &lt, 1.0, 0.0, Run::Open).map(|r| r.len()), Some(5));
    }

    #[test]
    fn dash_continues_across_vertices() {
        let lt = Linetype::simple("DASHED", "", &[0.5, -0.25]);
        let d = apply(&[Vec2::ZERO, Vec2::new(0.3, 0.0), Vec2::new(0.3, 1.0)], &lt, 1.0, 0.0);
        assert_eq!(d[0].len(), 3); // the first dash turns the corner
    }
}
