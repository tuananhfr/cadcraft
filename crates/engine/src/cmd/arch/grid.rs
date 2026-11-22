//! The `grid` op: structural axes with labelled bubbles at one or both ends, and on each bubbled
//! side a chain of axis dimensions with an overall.

use cadcraft_doc::{Circle, EntityKind, HAlign, Handle, Line, VAlign};
use cadcraft_geom::Vec2;
use serde_json::json;

use super::check::axes::{DEFAULT_SKIP, skipped_letter};
use super::ops::{Bubbles, Grid};
use super::tag;
use super::text::{label, line};
use super::{Build, Ctx, LIMIT, Role, dims, invalid, non_negative, positive, units};
use crate::Result;

pub(crate) const GRID_KIND: &str = "grid";

/// Most axes one direction takes.
const MAX_AXES: usize = 200;
/// Bubble labels are this part of the bubble diameter high.
const LABEL_HEIGHT: f64 = 0.5;
/// Dimension text heights the axes reach past the outer ones with `dims`, so the chain, the overall
/// and their texts sit short of the bubbles; six is the default extend (15 mm on paper).
const DIM_ROOM_TEXTS: f64 = 6.0;

impl Build for Grid {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let xs = axes("xs", &self.xs)?;
        let ys = axes("ys", &self.ys)?;
        let id = tag::new_id(self.id.as_deref(), "g", &tag::ids(cx.doc, GRID_KIND), GRID_KIND)?;
        let (labels_x, labels_y) = self.labels(xs.len(), ys.len(), cx.standard.and_then(|st| st.grid_skip()))?;
        let asked = non_negative("extend", self.extend.unwrap_or(cx.scale.size(units::GRID_EXTEND_MM)))?;
        let bubble = positive("bubble", self.bubble.unwrap_or(cx.scale.size(units::GRID_BUBBLE_MM)))?;
        let dims_room = self.dims.then(|| cx.scale.size(DIM_ROOM_TEXTS * units::DIM_TEXT_MM));
        let (extend, raise) = clear_of_bubbles(asked, bubble, dims_room);
        match raise {
            Some(Raise::Corners) => {
                cx.warn("GRID_EXTEND_RAISED", format!("grid {id}: extend raised to {extend} so the bubbles at its corners do not touch"))
            }
            Some(Raise::Dims) => cx.warn("GRID_EXTEND_RAISED", format!("grid {id}: extend raised to {extend} so its dimensions clear the bubbles")),
            None => {}
        }
        let (x0, x1) = span(&xs);
        let (y0, y1) = span(&ys);
        let r = bubble / 2.0;
        let start = matches!(self.bubbles, Bubbles::Both | Bubbles::Start);
        let end = matches!(self.bubbles, Bubbles::Both | Bubbles::End);
        let axis_lines = axis_lines(&xs, &ys, &labels_x, &labels_y, extend);
        let mut marks = Vec::with_capacity(2 * axis_lines.len());
        for l in &axis_lines {
            let (before, after) = match l.dir {
                "x" => (Vec2::new(l.at, l.a.y - r), Vec2::new(l.at, l.b.y + r)),
                _ => (Vec2::new(l.a.x - r, l.at), Vec2::new(l.b.x + r, l.at)),
            };
            if start {
                marks.push((before, l.label.as_str()));
            }
            if end {
                marks.push((after, l.label.as_str()));
            }
        }
        // The axis dash reads at its paper size once plotted at the batch's scale.
        let ltscale = units::linetype_scale(cx.doc, cx.scale.k);
        let mut out = Vec::with_capacity(axis_lines.len() + marks.len() * 2 + 2 * (xs.len() + ys.len()));
        for l in &axis_lines {
            let axis = EntityKind::Line(Line { a: l.a.to3(0.0), b: l.b.to3(0.0) });
            let data = json!({"id": id, "axis": l.label, "dir": l.dir, "at": l.at});
            let h = cx.add_tagged(Role::Grid, axis, GRID_KIND, &data)?;
            cx.doc.modify_entity(h, |e| e.common.ltscale = ltscale)?;
            out.push(h);
        }
        for (center, text) in marks {
            out.push(cx.add(Role::Grid, EntityKind::Circle(Circle { center: center.to3(0.0), radius: r }))?);
            let t = label(cx, center, text, bubble * LABEL_HEIGHT, HAlign::Middle, VAlign::Baseline);
            out.push(cx.add(Role::Grid, EntityKind::Text(t))?);
        }
        if self.dims {
            let mut sorted_x = xs.clone();
            sorted_x.sort_by(f64::total_cmp);
            let mut sorted_y = ys.clone();
            sorted_y.sort_by(f64::total_cmp);
            // Per bubbled side: where the axes end there, and the sign that points an offset at the grid.
            let mut sides = Vec::with_capacity(2);
            if start {
                sides.push((y0 - extend, x0 - extend, 1.0));
            }
            if end {
                sides.push((y1 + extend, x1 + extend, -1.0));
            }
            for (axis_end_y, axis_end_x, toward_grid) in sides {
                if sorted_x.len() > 1 {
                    let pts: Vec<Vec2> = sorted_x.iter().map(|x| Vec2::new(*x, axis_end_y)).collect();
                    out.extend(axis_dims(cx, &pts, toward_grid * extend / 2.0)?);
                }
                if sorted_y.len() > 1 {
                    let pts: Vec<Vec2> = sorted_y.iter().map(|y| Vec2::new(axis_end_x, *y)).collect();
                    // Going up the chain, its left is -x.
                    out.extend(axis_dims(cx, &pts, -toward_grid * extend / 2.0)?);
                }
            }
        }
        cx.id = Some(id);
        Ok(out)
    }
}

/// An axis line of a grid op: from `a` to `b`, the line x = `at` (`dir` "x") or y = `at` (`dir` "y").
pub(crate) struct AxisLine {
    pub a: Vec2,
    pub b: Vec2,
    pub label: String,
    pub dir: &'static str,
    pub at: f64,
}

impl Grid {
    /// The axis lines the op draws at `paper` drawing units per paper mm, its letters leaving out
    /// `skip`, before it runs; none when the op is invalid, which its build reports.
    pub(crate) fn lines(&self, paper: f64, skip: Option<&[String]>) -> Vec<AxisLine> {
        let layout = || -> Result<Vec<AxisLine>> {
            let xs = axes("xs", &self.xs)?;
            let ys = axes("ys", &self.ys)?;
            let (labels_x, labels_y) = self.labels(xs.len(), ys.len(), skip)?;
            let extend = non_negative("extend", self.extend.unwrap_or(units::GRID_EXTEND_MM * paper))?;
            let bubble = positive("bubble", self.bubble.unwrap_or(units::GRID_BUBBLE_MM * paper))?;
            let dims_room = self.dims.then_some(DIM_ROOM_TEXTS * units::DIM_TEXT_MM * paper);
            Ok(axis_lines(&xs, &ys, &labels_x, &labels_y, clear_of_bubbles(extend, bubble, dims_room).0))
        };
        layout().unwrap_or_default()
    }

    /// The labels of `nx` upright and `ny` level axes: the caller's, else numbers and letters,
    /// the letters leaving out the standard's `skip` (else I and O).
    fn labels(&self, nx: usize, ny: usize, skip: Option<&[String]>) -> Result<(Vec<String>, Vec<String>)> {
        let by_number = || Ok((1..=nx).map(|i| i.to_string()).collect());
        let by_letter = || {
            let alphabet = alphabet(skip)?;
            Ok((0..ny).map(|i| letters(&alphabet, i)).collect())
        };
        Ok((labels("labels_x", self.labels_x.as_deref(), nx, by_number)?, labels("labels_y", self.labels_y.as_deref(), ny, by_letter)?))
    }
}

/// What raised a grid's `extend`.
enum Raise {
    Corners,
    Dims,
}

/// `extend`, raised to half the `bubble` diameter (shorter, the bubbles of the upright and level
/// axes at a corner touch) and, with dimensions, to `dims_room`; with the rule that raised it.
/// Every grid has bubbles on one side at least.
fn clear_of_bubbles(extend: f64, bubble: f64, dims_room: Option<f64>) -> (f64, Option<Raise>) {
    let corners = bubble / 2.0;
    match dims_room {
        Some(room) if room > extend && room >= corners => (room, Some(Raise::Dims)),
        _ if corners > extend => (corners, Some(Raise::Corners)),
        _ => (extend, None),
    }
}

/// The axes at `xs` (upright) and `ys` (level), each reaching `extend` past the outer axes across it.
fn axis_lines(xs: &[f64], ys: &[f64], labels_x: &[String], labels_y: &[String], extend: f64) -> Vec<AxisLine> {
    let (x0, x1) = span(xs);
    let (y0, y1) = span(ys);
    let upright = xs.iter().zip(labels_x).map(|(x, label)| AxisLine {
        a: Vec2::new(*x, y0 - extend),
        b: Vec2::new(*x, y1 + extend),
        label: label.clone(),
        dir: "x",
        at: *x,
    });
    let level = ys.iter().zip(labels_y).map(|(y, label)| AxisLine {
        a: Vec2::new(x0 - extend, *y),
        b: Vec2::new(x1 + extend, *y),
        label: label.clone(),
        dir: "y",
        at: *y,
    });
    upright.chain(level).collect()
}

/// The axis chain `offset` from the axis ends `pts` (half the extend in, between the outer axes
/// and the bubbles) and, with three or more axes, the overall half as far in: outside the chain
/// yet short of the bubbles. Two axes make the chain itself the overall.
fn axis_dims(cx: &mut Ctx, pts: &[Vec2], offset: f64) -> Result<Vec<Handle>> {
    let mut out = dims::chain(cx, pts, offset, false, None)?;
    if let (true, Some(&first), Some(&last)) = (pts.len() > 2, pts.first(), pts.last()) {
        out.extend(dims::chain(cx, &[first, last], offset / 2.0, false, None)?);
    }
    Ok(out)
}

/// Axis positions: one to [`MAX_AXES`] finite values, none repeated.
fn axes(field: &str, v: &[f64]) -> Result<Vec<f64>> {
    if v.is_empty() || v.len() > MAX_AXES {
        return Err(invalid(format!("`{field}` needs 1 to {MAX_AXES} axis positions")));
    }
    if v.iter().any(|x| !(x.is_finite() && x.abs() <= LIMIT)) {
        return Err(invalid(format!("`{field}` holds a position that is not a finite number")));
    }
    let mut sorted = v.to_vec();
    sorted.sort_by(f64::total_cmp);
    if sorted.windows(2).any(|w| matches!(w, [a, b] if b - a < 1e-9)) {
        return Err(invalid(format!("`{field}` holds the same axis twice")));
    }
    Ok(v.to_vec())
}

fn span(v: &[f64]) -> (f64, f64) {
    v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(*x), hi.max(*x)))
}

/// The caller's labels, one per axis, or the `default` ones.
fn labels(field: &str, given: Option<&[String]>, n: usize, default: impl FnOnce() -> Result<Vec<String>>) -> Result<Vec<String>> {
    match given {
        None => default(),
        Some(l) if l.len() != n => Err(invalid(format!("`{field}` has {} labels for {n} axes", l.len()))),
        Some(l) => l.iter().map(|s| line(field, s).map(str::to_string)).collect(),
    }
}

/// A to Z less the letters `skip` names, compared as `drawing.check` compares them so its
/// GRID_LABEL never flags a default label; without a skip list, less I and O (VN practice).
fn alphabet(skip: Option<&[String]>) -> Result<Vec<char>> {
    let kept = |c: &char| match skip {
        Some(skip) => skipped_letter(&c.to_string(), skip).is_none(),
        None => skipped_letter(&c.to_string(), &DEFAULT_SKIP).is_none(),
    };
    let out: Vec<char> = ('A'..='Z').filter(kept).collect();
    if out.is_empty() {
        return Err(invalid("`standard.check.grid_skip` skips every letter; give the grid `labels_y`"));
    }
    Ok(out)
}

/// Column-style letters from `alphabet`: A…Z, then AA, AB…
fn letters(alphabet: &[char], i: usize) -> String {
    let base = alphabet.len();
    let mut n = i + 1;
    let mut out = Vec::new();
    while n > 0 {
        out.push(alphabet[(n - 1) % base]);
        n = (n - 1) / base;
    }
    out.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::{alphabet, letters};

    #[test]
    fn letters_skip_i_and_o() {
        let alphabet = alphabet(None).unwrap();
        assert_eq!([0, 7, 8, 12, 13, 23, 24, 25].map(|i| letters(&alphabet, i)), ["A", "H", "J", "N", "P", "Z", "AA", "AB"]);
    }
}
