//! AIPICK: the points and regions the user picks to show the AI assistant what they mean, kept in
//! the session for the assistant panel to take as chips. It never changes the drawing.

use cadcraft_doc::Space;
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::{CommandSpec, bad, point_value, points_param};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

const CMD: &str = "aipick";
/// Picking in a layout would give paper coordinates the AI cannot place in the model.
pub const IN_LAYOUT: &str = "Chuyển sang Model để chỉ cho AI";
/// Upper bound on what one JSON call keeps.
const MAX_JSON_PICKS: usize = 100;
const MODES: [&str; 2] = ["Point", "Region"];

/// A place the user picked for the AI ([`Session::ai_picks`]).
#[derive(Clone, Debug, PartialEq)]
pub enum AiPick {
    Point(Vec2),
    /// Two opposite corners, as picked.
    Region(Vec2, Vec2),
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new(CMD, "Point for AI", run)
            .params(
                "{mode: \"point\", points: [[x,y]]} | {mode: \"region\", windows: [[[x,y],[x,y]]]} (typed: Point or Region, then the picks; \
                 Enter ends): what the user points the AI assistant at, kept in the session for the assistant panel; model space only; \
                 changes nothing",
            )
            .noundo()
            .interactive(|s| {
                model_only(s)?;
                Ok(Box::new(AiPickM::default()))
            }),
    ]
}

fn model_only(s: &Session) -> Result<()> {
    if s.state()?.space != Space::Model {
        return Err(EngineError::Other(IN_LAYOUT.into()));
    }
    Ok(())
}

fn window_value(v: &Value) -> Option<(Vec2, Vec2)> {
    match v.as_array()?.as_slice() {
        [a, b] => Some((point_value(a)?, point_value(b)?)),
        _ => None,
    }
}

/// JSON form: `{mode, points}` or `{mode, windows}`, appended to the session's picks.
fn run(s: &mut Session, p: &Value) -> Result<Value> {
    model_only(s)?;
    let picks: Vec<AiPick> = match p.get("mode").and_then(Value::as_str) {
        Some("point") => {
            points_param(p, "points").ok_or_else(|| bad(CMD, "`points` is an array of [x, y]"))?.into_iter().map(AiPick::Point).collect()
        }
        Some("region") => p
            .get("windows")
            .and_then(Value::as_array)
            .and_then(|ws| ws.iter().map(window_value).collect::<Option<Vec<_>>>())
            .ok_or_else(|| bad(CMD, "`windows` is an array of [[x, y], [x, y]]"))?
            .into_iter()
            .map(|(a, b)| AiPick::Region(a, b))
            .collect(),
        _ => return Err(bad(CMD, "`mode` must be \"point\" or \"region\"")),
    };
    if picks.len() > MAX_JSON_PICKS {
        return Err(bad(CMD, format!("at most {MAX_JSON_PICKS} picks")));
    }
    let picked = picks.len();
    s.ai_picks.extend(picks);
    Ok(json!({ "picked": picked }))
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Point,
    Region,
}

#[derive(Default)]
struct AiPickM {
    mode: Option<Mode>,
    /// A region's first corner, waiting for the opposite one.
    corner: Option<Vec2>,
}

impl Interactive for AiPickM {
    fn name(&self) -> &'static str {
        "AIPICK"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match (self.mode, self.corner) {
            (None, _) => Prompt::new("", Accept::TEXT).kw(&MODES),
            (Some(Mode::Point), _) => Prompt::new("Chọn điểm cho AI", Accept::POINT).default("Enter để xong"),
            (Some(Mode::Region), None) => Prompt::new("Chọn vùng cho AI", Accept::POINT).default("Enter để xong"),
            (Some(Mode::Region), Some(a)) => Prompt::new("Specify opposite corner", Accept::POINT).corner(a),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some(mode) = self.mode else {
            match &i {
                Input::Keyword(t) | Input::Text(t) => {
                    self.mode = match t.trim().to_ascii_lowercase().as_str() {
                        "point" | "p" => Some(Mode::Point),
                        "region" | "r" => Some(Mode::Region),
                        _ => None,
                    }
                }
                Input::Enter | Input::Cancel => return Ok(Step::Cancel),
                _ => {}
            }
            return Ok(Step::Continue);
        };
        match (mode, i) {
            (_, Input::Cancel) => Ok(Step::Cancel),
            (_, Input::Enter) => Ok(Step::Done),
            (Mode::Point, Input::Point(q)) => {
                s.ai_picks.push(AiPick::Point(q));
                Ok(Step::Continue)
            }
            (Mode::Region, Input::Point(q)) => {
                match self.corner.take() {
                    None => self.corner = Some(q),
                    Some(a) => s.ai_picks.push(AiPick::Region(a, q)),
                }
                Ok(Step::Continue)
            }
            _ => Ok(Step::Continue),
        }
    }
}
