//! A uniform grid over boxes, so collisions among thousands of texts cost about the number of
//! boxes near each other rather than every pair in the drawing.

use std::collections::BTreeMap;

use cadcraft_geom::Bounds2;

/// A box covering more cells than this is tested against every box instead.
const MAX_CELLS: i64 = 64;

/// Pair tests [`Grid::pairs`] makes at most: a pile of texts all on one spot has a pair for each
/// two of them, and the check must still end.
pub(super) const MAX_PAIR_TESTS: usize = 20_000_000;

#[derive(Clone, Copy, PartialEq)]
struct Span {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Span {
    fn cells(&self) -> i64 {
        self.x1.saturating_sub(self.x0).saturating_add(1).saturating_mul(self.y1.saturating_sub(self.y0).saturating_add(1))
    }
}

pub(super) struct Grid {
    cell: f64,
    len: usize,
    spans: Vec<Option<Span>>,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
    /// Boxes too big for the cells, and boxes that are empty or not finite (never in a pair).
    big: Vec<usize>,
}

fn usable(b: &Bounds2) -> bool {
    !b.is_empty() && b.min.is_finite() && b.max.is_finite()
}

impl Grid {
    pub(super) fn new(boxes: &[Bounds2]) -> Grid {
        let mut sizes: Vec<f64> = boxes.iter().filter(|b| usable(b)).map(|b| b.width().max(b.height())).collect();
        sizes.sort_by(f64::total_cmp);
        let median = sizes.get(sizes.len() / 2).copied().unwrap_or(1.0);
        let cell = if median.is_finite() && median > 0.0 { median * 2.0 } else { 1.0 };
        let mut grid = Grid { cell, len: boxes.len(), spans: Vec::with_capacity(boxes.len()), cells: BTreeMap::new(), big: Vec::new() };
        for (i, b) in boxes.iter().enumerate() {
            let span = usable(b).then(|| grid.span(b)).filter(|s| (1..=MAX_CELLS).contains(&s.cells()));
            if let Some(s) = span {
                for x in s.x0..=s.x1 {
                    for y in s.y0..=s.y1 {
                        grid.cells.entry((x, y)).or_default().push(i);
                    }
                }
            } else if usable(b) {
                grid.big.push(i);
            }
            grid.spans.push(span);
        }
        grid
    }

    fn span(&self, b: &Bounds2) -> Span {
        // `as` saturates: a far-off box lands in an edge cell, which only costs speed.
        let at = |v: f64| (v / self.cell).floor() as i64;
        Span { x0: at(b.min.x), y0: at(b.min.y), x1: at(b.max.x), y1: at(b.max.y) }
    }

    /// Each two boxes that share a cell, once, for the caller to test; stops after
    /// [`MAX_PAIR_TESTS`].
    pub(super) fn pairs(&self, f: &mut dyn FnMut(usize, usize)) {
        let mut tests = 0usize;
        for (&cell, list) in &self.cells {
            for (k, &i) in list.iter().enumerate() {
                for &j in list.iter().skip(k + 1) {
                    let (Some(Some(a)), Some(Some(b))) = (self.spans.get(i), self.spans.get(j)) else { continue };
                    // A pair sharing several cells is visited in the first of them only.
                    if (a.x0.max(b.x0), a.y0.max(b.y0)) != cell {
                        continue;
                    }
                    tests += 1;
                    if tests > MAX_PAIR_TESTS {
                        return;
                    }
                    f(i, j);
                }
            }
        }
        let mut big = vec![false; self.len];
        for &i in &self.big {
            if let Some(b) = big.get_mut(i) {
                *b = true;
            }
        }
        for &i in &self.big {
            for j in (0..self.len).filter(|j| *j != i && !(big.get(*j).copied().unwrap_or(false) && *j < i)) {
                tests += 1;
                if tests > MAX_PAIR_TESTS {
                    return;
                }
                f(i, j);
            }
        }
    }

    /// The boxes that may meet `b`, each once.
    pub(super) fn near(&self, b: &Bounds2) -> Vec<usize> {
        if !usable(b) {
            return Vec::new();
        }
        let s = self.span(b);
        let mut out = self.big.clone();
        if s.cells() > MAX_CELLS * MAX_CELLS {
            out.extend(self.cells.values().flatten());
        } else {
            for x in s.x0..=s.x1 {
                for y in s.y0..=s.y1 {
                    out.extend(self.cells.get(&(x, y)).into_iter().flatten());
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}
