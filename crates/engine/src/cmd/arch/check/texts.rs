//! TEXT_OVERLAP: every model-space text and dimension text in scope, tagged or not, against the
//! other texts and the tagged wall faces.

use std::collections::BTreeSet;

use cadcraft_doc::{Dimension, Drawing, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};

use super::super::joins::clip;
use super::super::wall::Face;
use super::grid::Grid;
use super::{Report, Rule, quote};

struct Label {
    handle: Handle,
    bounds: Bounds2,
    value: String,
}

/// The shared part of two boxes, when they overlap by more than a touch.
fn shared(a: &Bounds2, b: &Bounds2) -> Option<Bounds2> {
    let min = a.min.max(b.min);
    let max = a.max.min(b.max);
    let touch = 1e-9 * (1.0 + a.width().max(a.height()).max(b.width()).max(b.height()));
    (max.x - min.x > touch && max.y - min.y > touch).then_some(Bounds2 { min, max })
}

/// Where `a`–`b` runs through the inside of the box (not along an edge), as its middle point.
fn through(a: Vec2, b: Vec2, bx: &Bounds2) -> Option<Vec2> {
    let corners = bx.corners();
    let (t0, t1) = clip(a, b, &corners, 0.0)?;
    let m = a.lerp(b, (t0 + t1) / 2.0);
    (t1 > t0 && m.x > bx.min.x && m.x < bx.max.x && m.y > bx.min.y && m.y < bx.max.y).then_some(m)
}

/// A dimension's text and its box. Without strokes or glyphs (no font loaded) the box is
/// estimated: 0.7 of the text height per character.
fn dimension_text(doc: &Drawing, dm: &Dimension) -> (String, Bounds2) {
    let g = cadcraft_render::dimension_in(doc, dm);
    let drawn = Bounds2::from_points(g.text.iter().flatten().chain(g.text_glyphs.iter().flatten().flatten()).copied());
    if !drawn.is_empty() {
        return (g.value, drawn);
    }
    let half = Vec2::new(g.value.chars().count() as f64 * 0.7 * g.text_height, g.text_height) * 0.5;
    let corners = [Vec2::new(-half.x, -half.y), Vec2::new(half.x, -half.y), half, Vec2::new(-half.x, half.y)];
    let bounds = Bounds2::from_points(corners.into_iter().map(|c| g.text_pos + c.rotate(g.text_angle)));
    (g.value, bounds)
}

pub(super) fn overlaps(doc: &Drawing, faces: &[Face], report: &mut Report) {
    let labels: Vec<Label> = doc
        .model
        .iter()
        .filter(|e| doc.is_visible(e))
        .filter_map(|e| {
            let (value, bounds) = match &e.kind {
                EntityKind::Text(t) => (t.value.clone(), entity_bounds(doc, e, 0)),
                EntityKind::MText(m) => (cadcraft_fonts::plain_mtext(&m.contents), entity_bounds(doc, e, 0)),
                EntityKind::Dimension(dm) => dimension_text(doc, dm),
                _ => return None,
            };
            (!bounds.is_empty() && report.meets(&bounds)).then_some(Label { handle: e.handle, bounds, value })
        })
        .collect();
    for l in &labels {
        report.examine(l.handle, &l.bounds);
    }
    let boxes: Vec<Bounds2> = labels.iter().map(|l| l.bounds).collect();
    Grid::new(&boxes).pairs(&mut |i, j| {
        let (Some(a), Some(b)) = (labels.get(i), labels.get(j)) else { return };
        let Some(common) = shared(&a.bounds, &b.bounds) else { return };
        report.add(Rule::TextOverlap, common.center(), &[a.handle, b.handle], || {
            format!("texts \"{}\" and \"{}\" overlap; move one of them", quote(&a.value), quote(&b.value))
        });
    });
    let lines: Vec<Bounds2> = faces.iter().map(|f| Bounds2::new(f.a, f.b)).collect();
    let walls = Grid::new(&lines);
    for l in &labels {
        let mut crossed = BTreeSet::new();
        for k in walls.near(&l.bounds) {
            let Some(f) = faces.get(k) else { continue };
            if crossed.contains(&f.wall) {
                continue;
            }
            let Some(at) = through(f.a, f.b, &l.bounds) else { continue };
            crossed.insert(f.wall.clone());
            report.add(Rule::TextOverlap, at, &[l.handle, f.handle], || {
                format!("text \"{}\" crosses wall `{}`; move it off the wall", quote(&l.value), f.wall)
            });
        }
    }
}
