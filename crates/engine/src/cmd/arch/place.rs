//! Where a new label goes: the nearest spot from where it was asked for whose box clears the
//! texts already in the drawing.

use std::collections::HashMap;
use std::sync::Arc;

use cadcraft_doc::{Common, Drawing, Entity, EntityKind, Handle, Text, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};

/// Rings of candidate spots a `text` op tries, each half a text height further out: a note
/// moved further than 3 heights reads as belonging somewhere else.
pub(crate) const TEXT_RINGS: u32 = 6;

/// Rings a room's labels try; the room's outline bounds them.
pub(crate) const LABEL_RINGS: u32 = 40;

/// Up and down first: a label shifted by a line reads as belonging to the same place.
const DIRECTIONS: [(f64, f64); 8] = [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];

/// The box `t` takes, measured as the drawing measures text.
pub(crate) fn text_box(d: &Drawing, t: &Text) -> Bounds2 {
    entity_bounds(d, &Entity { handle: Handle(0), common: Common::default(), kind: EntityKind::Text(t.clone()) }, 0)
}

/// The boxes of the model-space texts, each measured once per batch: measuring lays the text out
/// in its font, and a batch of labels on a drawing of thousands of texts asks again for every one.
#[derive(Default)]
pub(crate) struct TextBoxes {
    /// By handle, with the entity measured: a text edited since has another one.
    measured: HashMap<Handle, (Arc<Entity>, Bounds2)>,
}

impl TextBoxes {
    /// Boxes of the visible model-space texts (TEXT and MTEXT) that meet `near`.
    pub(crate) fn near(&mut self, d: &Drawing, near: Bounds2) -> Vec<Bounds2> {
        let mut out = Vec::new();
        for e in d.model.iter().filter(|e| matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_)) && d.is_visible(e)) {
            let b = match self.measured.get(&e.handle) {
                Some((was, b)) if Arc::ptr_eq(was, e) => *b,
                _ => {
                    let b = entity_bounds(d, e, 0);
                    self.measured.insert(e.handle, (e.clone(), b));
                    b
                }
            };
            if b.intersects(&near) {
                out.push(b);
            }
        }
        out
    }
}

/// How far `want`, the box of a text of `height`, has to move to keep a fifth of the height
/// clear of every box in `taken` while `fits` accepts the moved box: zero when it already does,
/// `None` when no spot within `rings` half-heights does.
pub(crate) fn free_offset(want: Bounds2, taken: &[Bounds2], height: f64, fits: &dyn Fn(&Bounds2) -> bool, rings: u32) -> Option<Vec2> {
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
    (1..=rings).flat_map(|k| DIRECTIONS.map(|(x, y)| Vec2::new(x, y) * (step * f64::from(k)))).find(|off| clear(*off))
}

/// How far [`free_offset`] may look from the wanted box within `rings`, to collect the boxes in the way.
pub(crate) fn search_margin(height: f64, rings: u32) -> f64 {
    height * 0.5 * f64::from(rings) * std::f64::consts::SQRT_2 + height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_boxes_follow_texts_added_and_edited_after_they_were_measured() {
        let mut d = Drawing::default();
        let text = |at: f64| Text {
            insert: Vec2::new(at, 0.0).to3(0.0),
            align_pt: None,
            height: 10.0,
            value: "AB".into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadcraft_doc::HAlign::Left,
            valign: cadcraft_doc::VAlign::Baseline,
        };
        let a = d.add(&cadcraft_doc::Space::Model, Common::default(), EntityKind::Text(text(0.0))).unwrap();
        let everywhere = Bounds2::new(Vec2::new(-1e6, -1e6), Vec2::new(1e6, 1e6));
        let mut boxes = TextBoxes::default();
        assert_eq!(boxes.near(&d, everywhere).len(), 1);
        d.add(&cadcraft_doc::Space::Model, Common::default(), EntityKind::Text(text(500.0))).unwrap();
        assert_eq!(boxes.near(&d, everywhere).len(), 2, "a text added later");
        d.modify_entity(a, |e| e.kind = EntityKind::Text(text(1000.0))).unwrap();
        let near_origin = Bounds2::new(Vec2::new(-1.0, -1.0), Vec2::new(1.0, 1.0));
        assert!(boxes.near(&d, near_origin).is_empty(), "the moved text is measured again");
    }

    #[test]
    fn a_clear_box_stays_and_a_covered_one_moves_up_first() {
        let want = Bounds2::new(Vec2::new(0.0, 0.0), Vec2::new(10.0, 2.0));
        assert_eq!(free_offset(want, &[], 2.0, &|_| true, TEXT_RINGS), Some(Vec2::ZERO));
        let off = free_offset(want, &[want], 2.0, &|_| true, TEXT_RINGS).unwrap();
        assert!(off.x == 0.0 && off.y > 2.0, "{off:?}");
        assert_eq!(free_offset(want, &[want], 2.0, &|_| false, TEXT_RINGS), None);
    }
}
