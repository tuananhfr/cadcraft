//! The `grid` op: structural axes with labelled bubbles, and a chain of axis dimensions below
//! and to the left.

use cadcraft_doc::{Circle, EntityKind, HAlign, Handle, Line, VAlign};
use cadcraft_geom::Vec2;
use serde_json::json;

use super::ops::Grid;
use super::tag;
use super::text::{label, line};
use super::{Build, Ctx, LIMIT, Role, dims, invalid, non_negative, positive, units};
use crate::Result;

pub(crate) const GRID_KIND: &str = "grid";

/// Most axes one direction takes.
const MAX_AXES: usize = 200;
/// Bubble labels are this part of the bubble diameter high.
const LABEL_HEIGHT: f64 = 0.5;

impl Build for Grid {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let xs = axes("xs", &self.xs)?;
        let ys = axes("ys", &self.ys)?;
        let id = tag::new_id(self.id.as_deref(), "g", &tag::ids(cx.doc, GRID_KIND), GRID_KIND)?;
        let labels_x = labels("labels_x", self.labels_x.as_deref(), xs.len(), |i| (i + 1).to_string())?;
        let labels_y = labels("labels_y", self.labels_y.as_deref(), ys.len(), letters)?;
        let extend = non_negative("extend", self.extend.unwrap_or(units::GRID_EXTEND_MM * cx.paper))?;
        let bubble = positive("bubble", self.bubble.unwrap_or(units::GRID_BUBBLE_MM * cx.paper))?;
        let (x0, x1) = span(&xs);
        let (y0, y1) = span(&ys);
        let r = bubble / 2.0;
        let mut axis_lines = Vec::with_capacity(xs.len() + ys.len());
        let mut marks = Vec::with_capacity(xs.len() + ys.len());
        for (x, label) in xs.iter().zip(&labels_x) {
            axis_lines.push((Vec2::new(*x, y0 - extend), Vec2::new(*x, y1 + extend), label, "x", *x));
            marks.push((Vec2::new(*x, y0 - extend - r), label.as_str()));
        }
        for (y, label) in ys.iter().zip(&labels_y) {
            axis_lines.push((Vec2::new(x0 - extend, *y), Vec2::new(x1 + extend, *y), label, "y", *y));
            marks.push((Vec2::new(x0 - extend - r, *y), label.as_str()));
        }
        // The axis dash reads at its paper size once plotted at the batch's scale.
        let ltscale = units::linetype_scale(cx.doc, cx.scale);
        let mut out = Vec::with_capacity(axis_lines.len() * 3 + xs.len() + ys.len());
        for (a, b, label, dir, at) in axis_lines {
            let axis = EntityKind::Line(Line { a: a.to3(0.0), b: b.to3(0.0) });
            let data = json!({"id": id, "axis": label, "dir": dir, "at": at});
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
            let text_height = units::DIM_TEXT_MM * cx.paper;
            // Between the outer axes and the bubbles: measured from the axis ends, half way in.
            let mut sorted_x = xs.clone();
            sorted_x.sort_by(f64::total_cmp);
            if sorted_x.len() > 1 {
                let pts: Vec<Vec2> = sorted_x.iter().map(|x| Vec2::new(*x, y0 - extend)).collect();
                out.extend(dims::chain(cx, &pts, extend / 2.0, false, text_height)?);
            }
            let mut sorted_y = ys.clone();
            sorted_y.sort_by(f64::total_cmp);
            if sorted_y.len() > 1 {
                let pts: Vec<Vec2> = sorted_y.iter().map(|y| Vec2::new(x0 - extend, *y)).collect();
                // Going up the chain, its left is -x, away from the grid.
                out.extend(dims::chain(cx, &pts, -extend / 2.0, false, text_height)?);
            }
        }
        cx.id = Some(id);
        Ok(out)
    }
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

/// The caller's labels, one per axis, or `default(i)` for axis `i`.
fn labels(field: &str, given: Option<&[String]>, n: usize, default: impl Fn(usize) -> String) -> Result<Vec<String>> {
    match given {
        None => Ok((0..n).map(default).collect()),
        Some(l) if l.len() != n => Err(invalid(format!("`{field}` has {} labels for {n} axes", l.len()))),
        Some(l) => l.iter().map(|s| line(field, s).map(str::to_string)).collect(),
    }
}

/// Column-style letters: A…Z, then AA, AB…
fn letters(i: usize) -> String {
    let mut n = i + 1;
    let mut out = Vec::new();
    while n > 0 {
        let d = (n - 1) % 26;
        out.push(char::from(b'A' + d as u8));
        n = (n - 1) / 26;
    }
    out.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::letters;

    #[test]
    fn letters_go_past_z() {
        assert_eq!([0, 1, 25, 26, 27, 51, 52, 701, 702].map(letters), ["A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
    }
}
