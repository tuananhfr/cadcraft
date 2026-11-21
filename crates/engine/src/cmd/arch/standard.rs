//! The drafting standard pi-core sends with a batch (contract S-C2), and the annotation scale the
//! batch draws at (design §4.4): a default size is given in paper millimetres and drawn at
//! `paper_mm × k × u`.

use std::collections::BTreeMap;

use cadcraft_doc::Drawing;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{invalid, units};
use crate::Result;
use crate::cmd::standard::parse_scale;

/// Plot scale when neither the batch nor the drawing's `CANNOSCALE` gives one.
const DEFAULT_SCALE: u32 = 100;

/// The standard's part `arch.apply` reads. Unknown keys are ignored, so pi-core may send roles
/// and sections a newer engine knows.
#[derive(Deserialize)]
pub(crate) struct Standard {
    pub id: String,
    #[serde(default)]
    layers: Map<String, Value>,
    #[serde(default)]
    pub text_style: Option<String>,
    #[serde(default)]
    pub dim_styles: Vec<DimEntry>,
    #[serde(default)]
    pub text_mm: TextMm,
    /// By symbol kind (`door_tag`, …); kinds this engine does not draw are never read.
    #[serde(default)]
    pub symbols: BTreeMap<String, SymbolEntry>,
}

/// The block the standard draws a kind of symbol with: its name, the attribute tag each field of
/// the symbol fills, and whether it is inserted at the plot scale (the default) or at 1.
#[derive(Deserialize)]
pub(crate) struct SymbolEntry {
    pub block: String,
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
    #[serde(default)]
    pub scaled: Option<bool>,
}

#[derive(Deserialize)]
pub(crate) struct DimEntry {
    pub scale: String,
    pub name: String,
}

/// Paper heights the standard sets, in mm.
#[derive(Deserialize, Default)]
pub(crate) struct TextMm {
    #[serde(default)]
    pub text: Option<f64>,
    #[serde(default)]
    pub room: Option<f64>,
    #[serde(default)]
    pub tag: Option<f64>,
}

impl Standard {
    pub(crate) fn check(&self) -> Result<()> {
        if self.id.trim().is_empty() || self.id.chars().count() > 120 {
            return Err(invalid("`standard.id` must be 1 to 120 characters"));
        }
        for e in &self.dim_styles {
            if parse_scale(&e.scale).is_none() {
                return Err(invalid(format!("`standard.dim_styles`: scale {:?} must be \"1:N\"", e.scale)));
            }
        }
        for (field, mm) in [("text", self.text_mm.text), ("room", self.text_mm.room), ("tag", self.text_mm.tag)] {
            if mm.is_some_and(|v| !(v.is_finite() && v > 0.0 && v <= 1000.0)) {
                return Err(invalid(format!("`standard.text_mm.{field}` must be a paper height in mm above 0, at most 1000")));
            }
        }
        Ok(())
    }

    /// The layer the standard names for `role`; an entry that is not a string counts as not given.
    pub(crate) fn layer(&self, role: &str) -> Option<&str> {
        self.layers.get(role).and_then(Value::as_str)
    }

    /// The scale of each dim style entry, in the order given.
    pub(crate) fn dim_entries(&self) -> impl Iterator<Item = (u32, &str)> {
        self.dim_styles.iter().filter_map(|e| Some((parse_scale(&e.scale)?, e.name.as_str())))
    }
}

/// The batch's plot scale `name` ("1:N"): `k` drawing units of the plan per unit of paper, and
/// `u` drawing units per millimetre.
#[derive(Clone, Debug)]
pub(crate) struct Scale {
    pub name: String,
    pub k: f64,
    pub u: f64,
}

impl Scale {
    /// The batch's `given` scale, else the drawing's `CANNOSCALE` when it is not 1:1, else 1:100.
    pub(crate) fn pick(d: &Drawing, given: Option<u32>) -> Scale {
        let current = d.current_anno_scale();
        let (name, k) = match given {
            Some(n) => (format!("1:{n}"), f64::from(n)),
            None if !current.has_factor(1.0) => (current.name.clone(), current.factor()),
            None => (format!("1:{DEFAULT_SCALE}"), f64::from(DEFAULT_SCALE)),
        };
        Scale { name, k, u: units::model_per_paper_mm(d, 1.0) }
    }

    /// The same scale on `d`, whose units a raw op may have changed.
    pub(crate) fn on(&self, d: &Drawing) -> Scale {
        Scale { u: units::model_per_paper_mm(d, 1.0), ..self.clone() }
    }

    /// A size of `paper_mm` on paper, in drawing units.
    pub(crate) fn size(&self, paper_mm: f64) -> f64 {
        paper_mm * self.k * self.u
    }

    /// N when the scale is "1:N", so it can become the drawing's `CANNOSCALE`.
    pub(crate) fn denominator(&self) -> Option<u32> {
        parse_scale(&self.name)
    }
}
