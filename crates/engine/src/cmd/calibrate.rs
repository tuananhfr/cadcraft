//! CALIBRATE: scale objects about a first point so that two points on them end up a known length
//! apart, which brings a placed picture or an imported PDF to the drawing's real size.

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::{Mat3, Vec2};
use serde_json::{Value, json};

use super::helpers::line;
use super::modify::transform_entities;
use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("calibrate", "Calibrate", run_calibrate)
            .params("{handles: [hex], p1: [x,y], p2: [x,y], distance: number (the real length from p1 to p2; the objects scale about p1)} → {handles, factor}")
            .interactive(|_| Ok(Box::new(CalibrateM::default()))),
    ]
}

/// Scale `hs` about `p1` so that `p1` and `p2` end up `distance` apart; returns the objects
/// scaled (those on locked layers stay) and the factor.
pub(crate) fn calibrate(s: &mut Session, hs: &[Handle], p1: Vec2, p2: Vec2, distance: f64) -> Result<(Vec<Handle>, f64)> {
    let measured = p1.dist(p2);
    if measured.is_nan() || measured < 1e-9 {
        return Err(bad("calibrate", "`p1` and `p2` must differ"));
    }
    if !(distance.is_finite() && distance > 0.0) {
        return Err(bad("calibrate", "`distance` must be positive"));
    }
    if hs.is_empty() {
        return Err(bad("calibrate", "`handles` must name at least one object"));
    }
    let factor = distance / measured;
    let scaled = transform_entities(s, hs, &Mat3::scale_about(p1, factor), false)?;
    Ok((scaled, factor))
}

fn run_calibrate(s: &mut Session, p: &Value) -> Result<Value> {
    // No fallback to the selection: a script must say what it scales.
    let hs = if p.get("handles").is_some_and(Value::is_array) { targets(s, p)? } else { Vec::new() };
    let p1 = point_req("calibrate", p, "p1")?;
    let p2 = point_req("calibrate", p, "p2")?;
    let distance = p.get("distance").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let (scaled, factor) = calibrate(s, &hs, p1, p2, distance)?;
    Ok(json!({ "handles": scaled.iter().map(|h| h.hex()).collect::<Vec<_>>(), "factor": factor }))
}

/// How a [`CalibrateSteps`] input ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Calibration {
    /// More points or the length are still to come.
    Pending,
    /// The objects were scaled.
    Applied,
    /// Enter at a point prompt: the objects stay as they are.
    Skipped,
}

/// The interactive steps of a calibration: first point, second point, real length. CALIBRATE,
/// UNDERLAY and PDFIMPORT run them on the objects they were given.
pub(crate) struct CalibrateSteps {
    handles: Vec<Handle>,
    p1: Option<Vec2>,
    p2: Option<Vec2>,
}

impl CalibrateSteps {
    pub(crate) fn new(handles: Vec<Handle>) -> Self {
        CalibrateSteps { handles, p1: None, p2: None }
    }

    pub(crate) fn prompt(&self, s: &Session) -> Prompt {
        match (self.p1, self.p2) {
            (None, _) => Prompt::new("Pick the first point of a known length", Accept::POINT),
            (Some(a), None) => Prompt::new("Pick the second point", Accept::POINT).base(a),
            (Some(a), Some(b)) => {
                let (lunits, luprec) = s.doc().map(|d| (d.header.i64("LUNITS", 2), d.header.i64("LUPREC", 4))).unwrap_or((2, 4));
                Prompt::new("Real length", Accept::NUMBER).default(crate::units::format_distance(a.dist(b), lunits, luprec))
            }
        }
    }

    pub(crate) fn preview(&self, cursor: Vec2) -> Vec<EntityKind> {
        match (self.p1, self.p2) {
            (Some(a), None) => vec![line(a, cursor)],
            (Some(a), Some(b)) => vec![line(a, b)],
            _ => Vec::new(),
        }
    }

    pub(crate) fn input(&mut self, s: &mut Session, i: Input) -> Result<Calibration> {
        let Some(a) = self.p1 else {
            return Ok(match i {
                Input::Point(p) => {
                    self.p1 = Some(p);
                    Calibration::Pending
                }
                Input::Enter => Calibration::Skipped,
                _ => Calibration::Pending,
            });
        };
        let Some(b) = self.p2 else {
            return match i {
                Input::Point(p) if a.dist(p) < 1e-9 => Err(EngineError::Other("The two points must differ.".into())),
                Input::Point(p) => {
                    self.p2 = Some(p);
                    Ok(Calibration::Pending)
                }
                Input::Enter => Ok(Calibration::Skipped),
                _ => Ok(Calibration::Pending),
            };
        };
        let distance = match i {
            // Enter keeps the measured length: the picture was already to size.
            Input::Enter => a.dist(b),
            Input::Text(t) | Input::Keyword(t) => crate::units::parse_distance(&t)
                .filter(|d| d.is_finite() && *d > 0.0)
                .ok_or_else(|| EngineError::Other("Value must be positive.".into()))?,
            _ => return Ok(Calibration::Pending),
        };
        calibrate(s, &self.handles, a, b, distance)?;
        Ok(Calibration::Applied)
    }
}

/// CALIBRATE typed at the command line: the pickfirst selection, then the calibration steps.
#[derive(Default)]
struct CalibrateM {
    steps: Option<CalibrateSteps>,
}

impl Interactive for CalibrateM {
    fn name(&self) -> &'static str {
        "CALIBRATE"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        self.steps.as_ref().map_or_else(|| Prompt::new("Pick the first point of a known length", Accept::POINT), |st| st.prompt(s))
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        self.steps.as_ref().map_or_else(Vec::new, |st| st.preview(cursor))
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        let selected = s.selection();
        if selected.is_empty() {
            s.echo("Select the objects to calibrate first.");
            return Ok(Step::Done);
        }
        self.steps = Some(CalibrateSteps::new(selected));
        Ok(Step::Continue)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some(steps) = self.steps.as_mut() else { return Ok(Step::Done) };
        match steps.input(s, i)? {
            Calibration::Pending => Ok(Step::Continue),
            Calibration::Applied | Calibration::Skipped => {
                s.set_selection(Vec::new());
                Ok(Step::Done)
            }
        }
    }
}
