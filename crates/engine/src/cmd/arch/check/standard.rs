//! LAYER_NONSTANDARD, LAYER_PROPS and ROOM_AREA_MIN: the drawing against the drafting standard
//! pi-core sends (contract S-C4). They run only when a standard is given.

use std::collections::BTreeMap;

use cadcraft_color::Color;
use cadcraft_doc::{Drawing, Handle, Layer, Lineweight};
use cadcraft_geom::Bounds2;
use serde::Deserialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use super::super::covers;
use super::{Report, Rule, num, quote, rooms};
use crate::Result;
use crate::cmd::bad;
use crate::cmd::standard::{layer_color, standard_lineweight};

const MAX_ID: usize = 120;

/// Layers every drawing has, so objects on them are never off the standard.
const BUILT_IN_LAYERS: [&str; 2] = ["0", "Defpoints"];

/// The standard `drawing.check` judges by. Unknown keys are ignored, so pi-core may send fields
/// a newer engine reads.
#[derive(Deserialize)]
pub(crate) struct CheckStandard {
    id: String,
    #[serde(default)]
    layers: Vec<StandardLayer>,
    #[serde(default)]
    room_min: Vec<RoomMin>,
    #[serde(default)]
    grid_skip: Option<Vec<String>>,
}

/// A layer as the standard defines it; a property it does not give, or gives in a form a layer
/// cannot take, is not compared.
#[derive(Deserialize)]
struct StandardLayer {
    name: String,
    #[serde(default)]
    color: Value,
    linetype: Option<String>,
    lineweight: Option<f64>,
    plot: Option<bool>,
}

/// The smallest area, in m², of the rooms whose name contains one of `names`.
#[derive(Deserialize)]
struct RoomMin {
    #[serde(default)]
    names: Vec<String>,
    min_m2: f64,
    #[serde(default)]
    source: String,
}

impl CheckStandard {
    /// Refuses, for command `cmd`, what no rule can judge by; `field` is where the caller sent it.
    pub(crate) fn validate(&self, cmd: &'static str, field: &str) -> Result<()> {
        if self.id.trim().is_empty() || self.id.chars().count() > MAX_ID {
            return Err(bad(cmd, format!("`{field}.id` must be 1 to 120 characters")));
        }
        if self.room_min.iter().any(|r| !(r.min_m2.is_finite() && r.min_m2 >= 0.0)) {
            return Err(bad(cmd, format!("`{field}.room_min`: `min_m2` must be zero or a positive number of m²")));
        }
        Ok(())
    }

    /// The letters grid labels leave out, when the standard names them.
    pub(crate) fn grid_skip(&self) -> Option<&[String]> {
        self.grid_skip.as_deref()
    }

    /// The standard's layer `name`, compared without ASCII case as the drawing looks layers up.
    fn layer(&self, name: &str) -> Option<&StandardLayer> {
        self.layers.iter().find(|l| l.name.trim().eq_ignore_ascii_case(name))
    }
}

/// LAYER_NONSTANDARD and LAYER_PROPS over the model-space objects in scope, one finding per layer.
pub(super) fn layers(doc: &Drawing, standard: &CheckStandard, nonstandard: bool, props: bool, report: &mut Report) {
    // Keyed as the drawing looks layers up; the value keeps the first spelling met.
    let mut used: BTreeMap<String, (String, Vec<Handle>, Bounds2)> = BTreeMap::new();
    for e in doc.model.iter() {
        // Before measuring: a batch's check looks at a few of many objects.
        if !report.has(e.handle) {
            continue;
        }
        let b = covers(doc, e);
        if !report.covers(&[e.handle], &b) {
            continue;
        }
        report.examine(e.handle, &b);
        let layer = if e.common.layer.is_empty() { "0" } else { e.common.layer.as_str() };
        let (_, handles, bounds) = used.entry(layer.to_ascii_lowercase()).or_insert_with(|| (layer.to_string(), Vec::new(), Bounds2::EMPTY));
        handles.push(e.handle);
        *bounds = bounds.union(&b);
    }
    for (name, handles, bounds) in used.into_values() {
        let at = report.anchor(&bounds);
        match standard.layer(&name) {
            Some(want) => {
                let Some(have) = doc.layer(&name).filter(|_| props) else { continue };
                let diffs = differences(have, want);
                if !diffs.is_empty() {
                    report.add(Rule::LayerProps, at, &handles, || {
                        format!("layer `{}` differs from the standard {}: {}", have.name, standard.id, diffs.join(", "))
                    });
                }
            }
            None if nonstandard && !BUILT_IN_LAYERS.iter().any(|l| l.eq_ignore_ascii_case(&name)) => {
                let spelled = doc.layer(&name).map_or(name.as_str(), |l| l.name.as_str());
                report.add(Rule::LayerNonstandard, at, &handles, || {
                    format!(
                        "{} objects are on layer `{spelled}`, which is not in the standard {}; move them to a layer of the standard",
                        handles.len(),
                        standard.id
                    )
                });
            }
            None => {}
        }
    }
}

/// `<property> <drawing> (standard <standard>)` for each property the standard gives that the
/// layer has otherwise.
fn differences(have: &Layer, want: &StandardLayer) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(lw) = want.lineweight.and_then(standard_lineweight)
        && have.lineweight != lw
    {
        out.push(format!("lineweight {} (standard {})", lineweight_text(have.lineweight), lineweight_text(lw)));
    }
    if let Some(color) = layer_color(&want.color)
        && have.color != color
    {
        out.push(format!("colour {} (standard {})", color_text(have.color), color_text(color)));
    }
    if let Some(linetype) = want.linetype.as_deref().map(str::trim).filter(|t| !t.is_empty())
        && !have.linetype.eq_ignore_ascii_case(linetype)
    {
        out.push(format!("linetype {} (standard {linetype})", have.linetype));
    }
    if let Some(plot) = want.plot
        && have.plot != plot
    {
        out.push(format!("plot {} (standard {})", on_off(have.plot), on_off(plot)));
    }
    out
}

fn lineweight_text(lw: Lineweight) -> String {
    match lw {
        Lineweight::Mm100(v) => (f64::from(v) / 100.0).to_string(),
        other => other.name(),
    }
}

fn color_text(c: Color) -> String {
    match c {
        Color::Index(i) => i.to_string(),
        other => other.name(),
    }
}

fn on_off(plot: bool) -> &'static str {
    if plot { "on" } else { "off" }
}

/// ROOM_AREA_MIN: a tagged room whose name contains one of a rule's names and whose tagged area
/// is under that rule's minimum; the first rule naming the room judges it.
pub(super) fn room_areas(doc: &Drawing, standard: &CheckStandard, report: &mut Report) {
    if standard.room_min.is_empty() {
        return;
    }
    let rules: Vec<(Vec<String>, &RoomMin)> =
        standard.room_min.iter().map(|r| (r.names.iter().map(|n| folded(n)).filter(|n| !n.is_empty()).collect(), r)).collect();
    for (id, room) in rooms::labelled(doc, report) {
        let Some(area) = room.area else { continue };
        let name = folded(&room.name);
        let Some((_, rule)) = rules.iter().find(|(names, _)| names.iter().any(|n| name.contains(n.as_str()))) else { continue };
        if area >= rule.min_m2 {
            continue;
        }
        report.add(Rule::RoomAreaMin, room.bounds.center(), &room.handles, || {
            format!("room \"{}\" (`{id}`) is {} m², under the {} m² of {}", quote(&room.name), num(area), num(rule.min_m2), rule.source.trim())
        });
    }
}

/// A name as rules compare it: one spelling of each accented letter, lower case.
fn folded(s: &str) -> String {
    s.trim().nfc().collect::<String>().to_lowercase()
}
