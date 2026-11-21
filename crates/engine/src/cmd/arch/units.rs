//! Default sizes of `arch.apply`, given on paper and drawn at the plot scale in the drawing's units
//! (contract C-C1).

use cadcraft_doc::Drawing;
use cadcraft_render::paper::insunits_mm;

pub(crate) const GRID_EXTEND_MM: f64 = 15.0;
/// Bubble diameter.
pub(crate) const GRID_BUBBLE_MM: f64 = 8.0;
pub(crate) const ROOM_TEXT_MM: f64 = 3.0;
pub(crate) const TEXT_MM: f64 = 2.5;
pub(crate) const DIM_TEXT_MM: f64 = 2.5;
/// The text of a door or window tag, and the small texts of the other symbols.
pub(crate) const TAG_MM: f64 = 2.5;
/// A view title's name.
pub(crate) const TITLE_MM: f64 = 5.0;

/// Drawing units per paper millimetre at 1:`scale`. A unitless drawing counts as millimetres, as
/// `UNITS_ASSUMED` tells the caller.
pub(crate) fn model_per_paper_mm(d: &Drawing, scale: f64) -> f64 {
    let mm = insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    scale / mm
}

/// The linetype scale that draws a library pattern at its paper size at 1:`scale`. Patterns of a
/// drawing that is not metric are in inches (see `cadcraft_doc::library`).
pub(crate) fn linetype_scale(d: &Drawing, scale: f64) -> f64 {
    let per_mm = model_per_paper_mm(d, scale);
    if d.header.i64("MEASUREMENT", 0) == 1 { per_mm } else { per_mm * 25.4 }
}

/// `v` millimetres of the building in drawing units: a real size, drawn 1:1.
pub(crate) fn mm(d: &Drawing, v: f64) -> f64 {
    v * model_per_paper_mm(d, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mm_follows_insunits() {
        let mut d = Drawing::default();
        for (insunits, want) in [(4, 1000.0), (6, 1.0), (0, 1000.0)] {
            d.header.set_i64("INSUNITS", insunits);
            assert_eq!(mm(&d, 1000.0), want, "INSUNITS {insunits}");
        }
    }
}
