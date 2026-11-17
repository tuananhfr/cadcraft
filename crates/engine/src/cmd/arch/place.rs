//! Where a new label goes: the nearest spot from where it was asked for whose box clears the
//! texts already in the drawing.

use cadcraft_doc::{Common, Drawing, Entity, EntityKind, Handle, Text, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};

/// Rings of candidate spots tried around the wanted one, each half a text height further out.
const RINGS: u32 = 40;

/// Up and down first: a label shifted by a line reads as belonging to the same place.
const DIRECTIONS: [(f64, f64); 8] = [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];

/// The box `t` takes, measured as the drawing measures text.
pub(crate) fn text_box(d: &Drawing, t: &Text) -> Bounds2 {
    entity_bounds(d, &Entity { handle: Handle(0), common: Common::default(), kind: EntityKind::Text(t.clone()) }, 0)
}

/// Boxes of the model-space texts (TEXT and MTEXT) that meet `near`.
pub(crate) fn text_boxes(d: &Drawing, near: Bounds2) -> Vec<Bounds2> {
    d.model
        .iter()
        .filter(|e| matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_)) && d.is_visible(e))
        .map(|e| entity_bounds(d, e, 0))
        .filter(|b| b.intersects(&near))
        .collect()
}

/// How far `want`, the box of a text of `height`, has to move to keep a fifth of the height
/// clear of every box in `taken` while `fits` accepts the moved box: zero when it already does,
/// `None` when no spot within [`RINGS`] half-heights does.
pub(crate) fn free_offset(want: Bounds2, taken: &[Bounds2], height: f64, fits: &dyn Fn(&Bounds2) -> bool) -> Option<Vec2> {
    if want.is_empty() || !(height.is_finite() && height > 0.0) {
        return None;
    }
    let gap = height * 0.2;
    let clear = |off: Vec2| {
        let b = Bounds2 { min: want.min + off, max: want.max + off };
        fits(&b) && !taken.iter().any(|t| b.expand(gap).intersects(t))
    };
    if clear(Vec2::ZERO) {
        return Some(Vec2::ZERO);
    }
    let step = height * 0.5;
    (1..=RINGS).flat_map(|k| DIRECTIONS.map(|(x, y)| Vec2::new(x, y) * (step * f64::from(k)))).find(|off| clear(*off))
}

/// How far [`free_offset`] may look from the wanted box, to collect the boxes in the way.
pub(crate) fn search_margin(height: f64) -> f64 {
    height * 0.5 * f64::from(RINGS) * std::f64::consts::SQRT_2 + height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_box_stays_and_a_covered_one_moves_up_first() {
        let want = Bounds2::new(Vec2::new(0.0, 0.0), Vec2::new(10.0, 2.0));
        assert_eq!(free_offset(want, &[], 2.0, &|_| true), Some(Vec2::ZERO));
        let off = free_offset(want, &[want], 2.0, &|_| true).unwrap();
        assert!(off.x == 0.0 && off.y > 2.0, "{off:?}");
        assert_eq!(free_offset(want, &[want], 2.0, &|_| false), None);
    }
}
