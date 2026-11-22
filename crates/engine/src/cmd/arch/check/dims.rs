//! DIM_MISMATCH: every model-space dimension in scope whose text override names a length other
//! than the one it measures. DIM_OFF_GEOMETRY: every arch dimension in scope that measures from
//! a point where nothing is drawn.

use cadcraft_doc::{DimKind, Drawing, EntityKind};
use cadcraft_geom::{Bounds2, Vec2, angle_in_sweep};

use super::super::covers;
use super::super::tag::read_tag;
use super::grid::Grid;
use super::walls::{GAP_MIN_MM, closed_ring, near_segment};
use super::{Report, Rule, num, quote};

/// How far, in drawing units, the written value may be from the measured one.
const TOLERANCE: f64 = 1.0;

pub(super) fn mismatches(doc: &Drawing, report: &mut Report) {
    for e in doc.model.iter() {
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        let b = covers(doc, e);
        if !report.meets(&b) {
            continue;
        }
        report.examine(e.handle, &b);
        // An angle is not a length, and "<>" writes the measurement itself.
        if matches!(dm.kind, DimKind::Angular | DimKind::Angular3P) || dm.text.trim().is_empty() || dm.text.contains("<>") {
            continue;
        }
        let written = cadcraft_fonts::plain_mtext(&dm.text);
        let values = numbers(&written);
        if values.is_empty() {
            continue;
        }
        let style = doc.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
        let measured = cadcraft_render::dimension_geometry(dm, &style, 1.0).measurement * style.linear_factor;
        if !measured.is_finite() || values.iter().any(|v| (v - measured).abs() <= TOLERANCE) {
            continue;
        }
        report.add(Rule::DimMismatch, b.center(), &[e.handle], || {
            format!("the dimension reads \"{}\" but measures {}; clear its text override or move its points", quote(&written), num(measured))
        });
    }
}

/// Something drawn a measured point may sit on.
enum Mark {
    Segment(Vec2, Vec2),
    Circle { centre: Vec2, radius: f64 },
    Arc { centre: Vec2, radius: f64, start: f64, end: f64 },
    Point(Vec2),
}

impl Mark {
    fn bounds(&self) -> Bounds2 {
        match *self {
            Mark::Segment(a, b) => Bounds2::new(a, b),
            Mark::Circle { centre, radius } | Mark::Arc { centre, radius, .. } => Bounds2::new(centre, centre).expand(radius),
            Mark::Point(p) => Bounds2::new(p, p),
        }
    }

    fn holds(&self, p: Vec2, tol: f64) -> bool {
        match *self {
            Mark::Segment(a, b) => near_segment(p, a, b, tol),
            Mark::Circle { centre, radius } => p.dist(centre) <= tol || (p.dist(centre) - radius).abs() <= tol,
            Mark::Arc { centre, radius, start, end } => {
                let at_end = [start, end].into_iter().any(|a| p.dist(centre + Vec2::from_angle(a) * radius) <= tol);
                p.dist(centre) <= tol || at_end || ((p.dist(centre) - radius).abs() <= tol && angle_in_sweep((p - centre).angle(), start, end))
            }
            Mark::Point(q) => p.dist(q) <= tol,
        }
    }
}

/// The lines, polyline segments, arcs, circles and points of model space, on any layer.
fn marks(doc: &Drawing) -> Vec<Mark> {
    let mut out = Vec::new();
    let chain = |points: Vec<Vec2>, out: &mut Vec<Mark>| out.extend(points.windows(2).filter_map(|w| Some(Mark::Segment(*w.first()?, *w.get(1)?))));
    for e in doc.model.iter() {
        match &e.kind {
            EntityKind::Line(l) => out.push(Mark::Segment(l.a.xy(), l.b.xy())),
            EntityKind::LwPolyline(p) => chain(closed_ring(p.vertices.iter().map(|v| v.p).collect(), p.closed), &mut out),
            EntityKind::Polyline3d(p) => chain(closed_ring(p.points.iter().map(|q| q.xy()).collect(), p.closed), &mut out),
            EntityKind::Circle(c) => out.push(Mark::Circle { centre: c.center.xy(), radius: c.radius }),
            EntityKind::Arc(a) => out.push(Mark::Arc { centre: a.center.xy(), radius: a.radius, start: a.start, end: a.end }),
            EntityKind::Point(p) => out.push(Mark::Point(p.p.xy())),
            _ => {}
        }
    }
    out
}

/// A linear or aligned dimension `arch.apply` drew whose `p13` or `p14` is further than
/// [`GAP_MIN_MM`] from anything drawn; the user's own dimensions are theirs to place.
pub(super) fn off_geometry(doc: &Drawing, per_mm: f64, report: &mut Report) {
    let tol = GAP_MIN_MM * per_mm;
    let mut dims = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        // Any arch tag: a `dims` op's or a grid's, or `dim` from batches before objects had ids.
        if !matches!(dm.kind, DimKind::Linear { .. } | DimKind::Aligned) || read_tag(&e.common).is_none() {
            continue;
        }
        let b = covers(doc, e);
        if !report.meets(&b) {
            continue;
        }
        report.examine(e.handle, &b);
        dims.push((e.handle, dm));
    }
    if dims.is_empty() {
        return;
    }
    let marks = marks(doc);
    let boxes: Vec<Bounds2> = marks.iter().map(|m| m.bounds().expand(tol)).collect();
    let grid = Grid::new(&boxes);
    let drawn = |p: Vec2| grid.near(&Bounds2::new(p, p)).into_iter().any(|i| marks.get(i).is_some_and(|m| m.holds(p, tol)));
    for (handle, dm) in dims {
        let Some(at) = [dm.p13.xy(), dm.p14.xy()].into_iter().find(|p| !drawn(*p)) else { continue };
        report.add(Rule::DimOffGeometry, at, &[handle], || {
            let value = cadcraft_render::dimension_in(doc, dm).value;
            format!(
                "the dimension \"{}\" measures from [{}, {}] where nothing is drawn; put its points on the walls or axes it measures",
                quote(&value),
                num(at.x),
                num(at.y)
            )
        });
    }
}

/// The values the numbers in a text may stand for. A separator is read both as a decimal point
/// and as a thousands mark ("4.000" is 4 or 4000), so only a value matching neither is wrong.
pub(super) fn numbers(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let tail = rest.get(start..).unwrap_or_default();
        let len = tail.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(tail.len());
        let run = tail.get(..len).unwrap_or_default().trim_end_matches(['.', ',']);
        let plain: String = run.chars().filter(char::is_ascii_digit).collect();
        out.extend(plain.parse::<f64>().ok());
        if let Some(last) = run.rfind(['.', ',']) {
            let (whole, fraction) = run.split_at(last);
            let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
            let fraction: String = fraction.chars().filter(char::is_ascii_digit).collect();
            out.extend(format!("{whole}.{fraction}").parse::<f64>().ok());
        }
        rest = tail.get(len.max(1)..).unwrap_or_default();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::numbers;

    #[test]
    fn separators_read_both_ways() {
        assert_eq!(numbers("5000"), [5000.0]);
        assert_eq!(numbers("4.000"), [4000.0, 4.0]);
        assert_eq!(numbers("L = 1.234,5 mm"), [12345.0, 1234.5]);
        assert_eq!(numbers("2x1500"), [2.0, 1500.0]);
        assert!(numbers("TYP.").is_empty());
    }
}
