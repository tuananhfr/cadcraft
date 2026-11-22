//! The text and dimension styles `arch.apply` writes in: the batch's own, else the standard's
//! (contract S-C2), else `PICORE-VN` (Arial, which draws every Vietnamese letter in UbotCAD and in
//! AutoCAD; dimensions with ticks and no trailing zeros), and the legacy Vietnamese encoding the
//! text style's font reads (contract C-C1).

use cadcraft_doc::{DimStyle, Drawing, TextStyle};
use cadcraft_fonts::LegacyVi;
use serde::Deserialize;

use super::invalid;
use super::standard::Standard;
use crate::Result;

pub(crate) const VN_STYLE: &str = "PICORE-VN";

/// The `styles` parameter: the styles the batch writes in, by name.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct StyleNames {
    text: Option<String>,
    dims: Option<String>,
}

pub(crate) struct Styles {
    pub text: String,
    pub dims: String,
    pub dim_size: DimSize,
    /// The legacy encoding the text style's font reads; `None`: Unicode.
    encoding: Option<LegacyVi>,
    /// The given style that was set aside for `PICORE-VN` because its font is VNI.
    replaced: Option<String>,
    /// Standard styles the drawing lacks: (code, message) for the batch's warnings.
    pub notes: Vec<(&'static str, String)>,
}

/// What sizes a dimension when its op gives no text height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DimSize {
    /// A DIMSCALE override that makes the text its default paper height (contract F-C1).
    Text,
    /// The standard's style of the batch's scale: its own DIMSCALE, no override.
    Style,
    /// The standard's style of the nearest scale, with DIMSCALE overridden to the batch's.
    Scaled(f64),
}

/// The styles of a batch at 1:`k` on `doc`, adding the `PICORE-VN` styles when they are used and missing.
pub(crate) fn resolve(doc: &mut Drawing, names: &StyleNames, standard: Option<&Standard>, k: f64) -> Result<Styles> {
    let mut notes = Vec::new();
    let wanted = match (names.text.as_deref(), standard.and_then(|s| s.text_style.as_deref())) {
        (Some(name), _) => Some(name),
        (None, Some(name)) if doc.text_style(name).is_some() => Some(name),
        (None, Some(name)) => {
            notes.push(("STANDARD_STYLE_MISSING", format!("text style `{name}` of the standard is not in the drawing; the text uses {VN_STYLE}")));
            None
        }
        (None, None) => None,
    };
    let (text, encoding, replaced) = text_style(doc, wanted)?;
    let (dims, dim_size) = if let Some(name) = names.dims.as_deref() {
        let given = doc.dim_style(name).map(|s| s.name.clone());
        (given.ok_or_else(|| invalid(format!("dimension style `{name}` is not in the drawing")))?, DimSize::Text)
    } else if let Some(picked) = standard.and_then(|s| standard_dims(doc, s, k, &mut notes)) {
        picked
    } else {
        (ensure_vn_dims(doc, &text), DimSize::Text)
    };
    Ok(Styles { text, dims, dim_size, encoding, replaced, notes })
}

/// The standard's dimension style for 1:`k`: the entry of exactly `k`, else the one of the
/// nearest scale. Entries naming a style the drawing lacks are skipped with a note.
fn standard_dims(doc: &Drawing, standard: &Standard, k: f64, notes: &mut Vec<(&'static str, String)>) -> Option<(String, DimSize)> {
    let mut usable = Vec::new();
    for (n, name) in standard.dim_entries() {
        match doc.dim_style(name) {
            Some(style) => usable.push((f64::from(n), style.name.clone())),
            None => notes.push(("STANDARD_STYLE_MISSING", format!("dimension style `{name}` of the standard is not in the drawing"))),
        }
    }
    // The first entry wins a tie, as the standard lists them.
    let (n, name) = usable.into_iter().fold(None::<(f64, String)>, |best, (n, name)| match best {
        Some(b) if (b.0 - k).abs() <= (n - k).abs() => Some(b),
        _ => Some((n, name)),
    })?;
    let size = if (n - k).abs() < 1e-9 { DimSize::Style } else { DimSize::Scaled(k) };
    Some((name, size))
}

/// The text style, its legacy encoding, and the given style set aside for `PICORE-VN`.
fn text_style(doc: &mut Drawing, name: Option<&str>) -> Result<(String, Option<LegacyVi>, Option<String>)> {
    let Some(name) = name else {
        return Ok((ensure_vn(doc), None, None));
    };
    let style = doc.text_style(name).ok_or_else(|| invalid(format!("text style `{name}` is not in the drawing")))?;
    let encoding = LegacyVi::from_name(&style.family).or_else(|| LegacyVi::from_name(&style.font));
    let spelled = style.name.clone();
    // VNI writes its marks as separate characters, which this batch does not encode.
    if encoding == Some(LegacyVi::Vni) {
        return Ok((ensure_vn(doc), None, Some(spelled)));
    }
    Ok((spelled, encoding, None))
}

impl Styles {
    /// The style `value` is written in and the text stored for it: TCVN3 bytes for a TCVN3 font,
    /// or `value` in `PICORE-VN` when that font has no code for one of its letters.
    pub(crate) fn text(&self, value: &str) -> (String, String) {
        let upper = match self.encoding {
            None => return (self.text.clone(), value.to_string()),
            Some(LegacyVi::Tcvn3 { upper } | LegacyVi::Guess { upper }) => upper,
            Some(LegacyVi::Vni) => return (VN_STYLE.to_string(), value.to_string()),
        };
        match value.chars().map(|c| LegacyVi::unicode_to_tcvn3(c, upper)).collect::<Option<String>>() {
            Some(stored) => (self.text.clone(), stored),
            None => (VN_STYLE.to_string(), value.to_string()),
        }
    }

    /// The batch's one `TEXT_STYLE_FALLBACK` message when the given style could not be used at all.
    pub(crate) fn replaced_warning(&self) -> Option<String> {
        self.replaced.as_ref().map(|n| format!("text style `{n}` uses a VNI font, which arch.apply cannot write; its text uses {VN_STYLE}"))
    }
}

/// The table's spelling of `PICORE-VN`, added as Arial when missing; an existing one is used as it is.
pub(crate) fn ensure_vn(doc: &mut Drawing) -> String {
    if let Some(s) = doc.text_style(VN_STYLE) {
        return s.name.clone();
    }
    doc.text_styles.push(TextStyle { name: VN_STYLE.into(), font: "arial.ttf".into(), family: "Arial".into(), ..TextStyle::default() });
    VN_STYLE.to_string()
}

/// The table's spelling of the `PICORE-VN` dimension style, added when missing as ISO-25 with
/// architectural ticks, its text in `text_style`; an existing one is used as it is.
fn ensure_vn_dims(doc: &mut Drawing, text_style: &str) -> String {
    if let Some(s) = doc.dim_style(VN_STYLE) {
        return s.name.clone();
    }
    doc.dim_styles.push(DimStyle {
        name: VN_STYLE.into(),
        tick_size: 1.0,
        dim_line_extend: 1.0,
        ext_offset: 1.0,
        ext_extend: 1.5,
        decimals: decimals_for(doc.header.i64("INSUNITS", 0)),
        // Bit 8 drops trailing zeros: 3000, not 3000.00.
        zero_suppression: 8,
        text_style: text_style.to_string(),
        ..DimStyle::iso25()
    });
    VN_STYLE.to_string()
}

/// DIMDEC for the drawing's units: whole millimetres, centimetres to 1 mm, metres to 1 mm.
fn decimals_for(insunits: i64) -> u8 {
    match insunits {
        4 => 0,
        5 => 1,
        6 => 3,
        _ => 2,
    }
}
