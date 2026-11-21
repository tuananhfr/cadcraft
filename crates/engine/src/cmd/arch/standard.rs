//! The drafting standard pi-core sends with a batch (contract S-C2), and the annotation scale the
//! batch draws at (design §4.4): a default size is given in paper millimetres and drawn at
//! `paper_mm × k × u`.

use std::collections::BTreeMap;

use cadcraft_doc::Drawing;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::check::CheckStandard;
use super::{ID, invalid, units};
use crate::Result;
use crate::cmd::standard::parse_scale;

/// Plot scale when neither the batch nor the drawing's `CANNOSCALE` gives one.
const DEFAULT_SCALE: u32 = 100;

/// Longest format the standard may give for a value it writes.
const MAX_FORMAT: usize = 120;

/// Longest title or header cell of a schedule, as pi-core's profile allows.
const MAX_SCHEDULE_TEXT: usize = 255;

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
    #[serde(default)]
    pub schedules: Schedules,
    #[serde(default)]
    pub formats: Formats,
    /// What `drawing.check` judges the batch's objects by.
    #[serde(default, rename = "check")]
    pub check_standard: Option<CheckStandard>,
}

/// The title and header of each kind of schedule.
#[derive(Deserialize, Default)]
pub(crate) struct Schedules {
    #[serde(default)]
    pub door: Option<ScheduleEntry>,
    #[serde(default)]
    pub window: Option<ScheduleEntry>,
    #[serde(default)]
    pub all: Option<ScheduleEntry>,
}

#[derive(Deserialize)]
pub(crate) struct ScheduleEntry {
    pub title: String,
    /// Mark, size, count and spec columns.
    pub header: [String; 4],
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
    pub title: Option<f64>,
    #[serde(default)]
    pub tag: Option<f64>,
}

/// How the standard writes values in its symbols.
#[derive(Deserialize, Default)]
pub(crate) struct Formats {
    /// The scale line under a view title, `{n}` standing for N of "1:N" (`TỈ LỆ: 1/{n}`).
    #[serde(default)]
    pub view_title_scale: Option<String>,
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
        for (field, mm) in [("text", self.text_mm.text), ("room", self.text_mm.room), ("title", self.text_mm.title), ("tag", self.text_mm.tag)] {
            if mm.is_some_and(|v| !(v.is_finite() && v > 0.0 && v <= 1000.0)) {
                return Err(invalid(format!("`standard.text_mm.{field}` must be a paper height in mm above 0, at most 1000")));
            }
        }
        let schedules = [("door", &self.schedules.door), ("window", &self.schedules.window), ("all", &self.schedules.all)];
        for (kind, entry) in schedules {
            let Some(entry) = entry else { continue };
            let one_line = |t: &String| t.chars().count() <= MAX_SCHEDULE_TEXT && !t.chars().any(char::is_control);
            if !std::iter::once(&entry.title).chain(&entry.header).all(one_line) {
                return Err(invalid(format!(
                    "`standard.schedules.{kind}`: the title and each header must be up to {MAX_SCHEDULE_TEXT} characters on one line"
                )));
            }
        }
        if let Some(format) = &self.formats.view_title_scale
            && (format.trim().is_empty() || format.chars().count() > MAX_FORMAT || format.chars().any(char::is_control))
        {
            return Err(invalid(format!("`standard.formats.view_title_scale` must be 1 to {MAX_FORMAT} characters on one line")));
        }
        if let Some(check) = &self.check_standard {
            check.validate(ID, "standard.check")?;
        }
        Ok(())
    }

    /// The layer the standard names for `role`; an entry that is not a string counts as not given.
    pub(crate) fn layer(&self, role: &str) -> Option<&str> {
        self.layers.get(role).and_then(Value::as_str)
    }

    /// The letters grid labels leave out, when the standard's check names them.
    pub(crate) fn grid_skip(&self) -> Option<&[String]> {
        self.check_standard.as_ref().and_then(CheckStandard::grid_skip)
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

    /// N of "1:N" as a symbol writes it; a `CANNOSCALE` named otherwise gives its factor.
    pub(crate) fn n_text(&self) -> String {
        self.denominator().map_or_else(|| format!("{}", (self.k * 1000.0).round() / 1000.0), |n| n.to_string())
    }

    /// N when the scale is "1:N", so it can become the drawing's `CANNOSCALE`.
    pub(crate) fn denominator(&self) -> Option<u32> {
        parse_scale(&self.name)
    }
}
