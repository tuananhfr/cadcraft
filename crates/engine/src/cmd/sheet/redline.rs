//! The layers a sheet's viewports freeze: revision clouds and markup are notes to the drafter, not
//! part of the issued drawing.

use cadcraft_doc::Drawing;

/// The layer pi-core's redlines go on, frozen even before it exists so a later redline stays off
/// the sheet.
pub(super) const REDLINE_LAYER: &str = "PICORE-REDLINE";

/// Words of a layer name, any case, that mark it as a markup layer.
const MARKUP_WORDS: [&str; 4] = ["REDLINE", "MARKUP", "REVCLOUD", "REVISION"];

/// [`REDLINE_LAYER`] and the drawing's layers named for markup.
pub(super) fn frozen(d: &Drawing) -> Vec<String> {
    let mut out = vec![REDLINE_LAYER.to_string()];
    for layer in &d.layers {
        let name = layer.name.to_ascii_uppercase();
        if MARKUP_WORDS.iter().any(|w| name.contains(w)) && !out.iter().any(|n| n.eq_ignore_ascii_case(&layer.name)) {
            out.push(layer.name.clone());
        }
    }
    out
}
