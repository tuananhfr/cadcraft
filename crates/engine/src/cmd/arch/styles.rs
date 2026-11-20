//! The text style `arch.apply` writes in: `PICORE-VN` (Arial, which draws every Vietnamese letter
//! in UbotCAD and in AutoCAD) unless the batch names one, and the legacy Vietnamese encoding that
//! style's font reads (contract C-C1).

use cadcraft_doc::{Drawing, TextStyle};
use cadcraft_fonts::LegacyVi;
use serde::Deserialize;

use super::invalid;
use crate::Result;

pub(crate) const VN_STYLE: &str = "PICORE-VN";

/// The `styles` parameter: the styles the batch writes in, by name.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct StyleNames {
    text: Option<String>,
    #[allow(dead_code, reason = "dimension styles (C-U14) use it")]
    dims: Option<String>,
}

pub(crate) struct Styles {
    pub text: String,
    /// The legacy encoding the text style's font reads; `None`: Unicode.
    encoding: Option<LegacyVi>,
    /// The given style that was set aside for `PICORE-VN` because its font is VNI.
    replaced: Option<String>,
}

/// The styles of a batch on `doc`, adding `PICORE-VN` when it is used and missing.
pub(crate) fn resolve(doc: &mut Drawing, names: &StyleNames) -> Result<Styles> {
    let Some(name) = names.text.as_deref() else {
        return Ok(Styles { text: ensure_vn(doc), encoding: None, replaced: None });
    };
    let style = doc.text_style(name).ok_or_else(|| invalid(format!("text style `{name}` is not in the drawing")))?;
    let encoding = LegacyVi::from_name(&style.family).or_else(|| LegacyVi::from_name(&style.font));
    let spelled = style.name.clone();
    // VNI writes its marks as separate characters, which this batch does not encode.
    if encoding == Some(LegacyVi::Vni) {
        return Ok(Styles { text: ensure_vn(doc), encoding: None, replaced: Some(spelled) });
    }
    Ok(Styles { text: spelled, encoding, replaced: None })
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
