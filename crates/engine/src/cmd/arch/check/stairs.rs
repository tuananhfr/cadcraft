//! STAIR_RISER: a stair too steep to climb comfortably: a riser over 175 mm, a going under 250 mm,
//! or a step (2R+G) outside 550 to 700 mm.

use cadcraft_doc::{Drawing, Handle};
use serde_json::Value;

use super::super::tag::read_tag;
use super::super::{covers, stair, units};
use super::{Report, Rule};

const MAX_RISER_MM: f64 = 175.0;
const MIN_GOING_MM: f64 = 250.0;
const STEP_MM: (f64, f64) = (550.0, 700.0);

/// Lengths within this many mm of a limit count as on it, so a riser of exactly 175 mm passes.
const SLACK_MM: f64 = 1e-6;

pub(super) fn steep(doc: &Drawing, report: &mut Report) {
    let per_mm = units::mm(doc, 1.0);
    for st in stair::stairs(doc) {
        let handles: Vec<Handle> = doc
            .model
            .iter()
            .filter(|e| read_tag(&e.common).is_some_and(|(k, d)| k == stair::KIND && d.get("id").and_then(Value::as_str) == Some(st.id.as_str())))
            .map(|e| e.handle)
            .collect();
        for h in &handles {
            if let Some(e) = doc.model.get(*h) {
                report.examine(*h, &covers(doc, e));
            }
        }
        let (riser, going) = (st.riser / per_mm, st.going / per_mm);
        let step = 2.0 * riser + going;
        let steep = riser > MAX_RISER_MM + SLACK_MM || going < MIN_GOING_MM - SLACK_MM || step < STEP_MM.0 - SLACK_MM || step > STEP_MM.1 + SLACK_MM;
        let Some(at) = st.layout.runs.first().map(|r| r.start).filter(|_| steep) else { continue };
        report.add(Rule::StairRiser, at, &handles, || {
            format!(
                "stair `{}`: riser {} mm, going {} mm, 2R+G {} mm; keep the riser at most 175, the going at least 250 and 2R+G between 550 and 700",
                st.id,
                riser.round(),
                going.round(),
                step.round()
            )
        });
    }
}
