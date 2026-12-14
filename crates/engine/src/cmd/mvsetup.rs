//! Basic model sheet and paper viewport setup. Existing drawing objects are never rescaled.

use cadcraft_doc::HVal;
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Value, json};

use super::helpers::{lwpoly, rect_vertices};
use super::{CommandSpec, bad, find_command, point_param, size_param, str_param};
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("mvsetup", "Set Up Drawing Sheet", run)
        .params("{space?: model|paper, units?: metric|decimal|engineering|architectural|scientific, scale?: model units per paper unit (default 1), width?: 420, height?: 297, origin?: [0,0], name?: new paper layout name}; creates a scaled model border and limits or a paper layout with one viewport")
        .interactive(|_| Ok(Box::new(MvsetupM::default())))]
}

fn call(s: &mut Session, id: &str, p: &Value) -> Result<Value> {
    let spec = find_command(id).ok_or_else(|| bad("mvsetup", format!("Missing command {id}")))?;
    (spec.run)(s, p)
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let units = str_param(p, "units").unwrap_or("metric").to_ascii_lowercase();
    let lunits = match units.as_str() {
        "metric" | "decimal" => 2,
        "scientific" => 1,
        "engineering" => 3,
        "architectural" => 4,
        _ => return Err(bad("mvsetup", "Unsupported drawing units.")),
    };
    let width = size_param("mvsetup", p, "width", false)?.unwrap_or(420.0);
    let height = size_param("mvsetup", p, "height", false)?.unwrap_or(297.0);
    let scale = size_param("mvsetup", p, "scale", false)?.unwrap_or(1.0);
    let origin = match p.get("origin") {
        None | Some(Value::Null) => Vec2::ZERO,
        _ => point_param(p, "origin").ok_or_else(|| bad("mvsetup", "Invalid sheet origin."))?,
    };
    let size = Vec2::new(width * scale, height * scale);
    let end = origin + size;
    if !size.is_finite() || !end.is_finite() || size.x > 1e9 || size.y > 1e9 || size.x < 1e-8 || size.y < 1e-8 || width > 1e7 || height > 1e7 {
        return Err(bad("mvsetup", "Sheet dimensions or scale are out of range."));
    }
    let space = str_param(p, "space").unwrap_or("model").to_ascii_lowercase();
    if !matches!(space.as_str(), "model" | "paper") {
        return Err(bad("mvsetup", "Space must be model or paper."));
    }
    if space == "model" {
        call(s, "layout.set", &json!({"name": "Model"}))?;
        let h = s.add_entity(lwpoly(rect_vertices(origin, end), true))?;
        let header = &mut s.doc_mut()?.header;
        header.set("LIMMIN", HVal::Point(origin.to3(0.0)));
        header.set("LIMMAX", HVal::Point(end.to3(0.0)));
        header.set_i64("LUNITS", lunits);
        if units == "metric" {
            header.set_i64("MEASUREMENT", 1);
            header.set_i64("INSUNITS", 4);
        }
        s.fit(Bounds2::new(origin, end))?;
        return Ok(json!({"space":"model", "handle":h.hex(), "width":size.x, "height":size.y, "scale":scale}));
    }
    // Layout and viewport commands share the same outer command transaction.
    let created = call(s, "layout.new", &json!({"name":p.get("name"), "viewport":false}))?;
    let name = created.get("name").and_then(Value::as_str).ok_or_else(|| bad("mvsetup", "Could not create the sheet layout."))?;
    call(s, "pagesetup", &json!({"layout":name, "width":width, "height":height, "landscape":width >= height}))?;
    let vp = call(s, "mview", &json!({"layout":name}))?;
    if let Some(handle) = vp.get("viewports").and_then(Value::as_array).and_then(|a| a.first()) {
        call(s, "viewport.set", &json!({"handle":handle, "scale":1.0/scale}))?;
    }
    call(s, "layout.set", &json!({"name":name}))?;
    s.zoom_extents()?;
    Ok(json!({"space":"paper", "name":name, "viewports":vp, "scale":scale}))
}

#[derive(Default)]
struct MvsetupM {
    stage: u8,
    paper: bool,
    units: String,
    scale: f64,
    width: f64,
}

impl Interactive for MvsetupM {
    fn name(&self) -> &'static str {
        "MVSETUP"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.stage {
            0 => Prompt::new("Create a paper layout", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            1 => Prompt::new("Choose drawing units", Accept::TEXT)
                .kw(&["Metric", "Decimal", "Engineering", "Architectural", "Scientific"])
                .default("Metric"),
            2 => Prompt::new("Enter model units per paper unit", Accept::NUMBER).default("1"),
            3 => Prompt::new("Enter paper width", Accept::NUMBER).default("420"),
            _ => Prompt::new("Enter paper height", Accept::NUMBER).default("297"),
        }
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        let text = match input {
            Input::Enter => None,
            Input::Text(t) | Input::Keyword(t) => Some(t),
            _ => return Ok(Step::Continue),
        };
        match self.stage {
            0 => {
                self.paper = match text.as_deref().map(str::to_ascii_lowercase).as_deref() {
                    Some("yes" | "y") => true,
                    None | Some("no" | "n") => false,
                    _ => return Err(bad("mvsetup", "Choose Yes or No.")),
                }
            }
            1 => self.units = text.unwrap_or_else(|| "metric".into()).to_ascii_lowercase(),
            stage => {
                let default = match stage {
                    2 => 1.0,
                    3 => 420.0,
                    _ => 297.0,
                };
                let value = match text {
                    None => default,
                    Some(t) => super::machines::number(&t).filter(|n| *n > 0.0).ok_or_else(|| bad("mvsetup", "Value must be positive."))?,
                };
                match stage {
                    2 => self.scale = value,
                    3 => self.width = value,
                    _ => {
                        run(
                            s,
                            &json!({"space":if self.paper {"paper"} else {"model"}, "units":self.units, "scale":self.scale, "width":self.width, "height":value}),
                        )?;
                        return Ok(Step::Done);
                    }
                }
            }
        }
        self.stage += 1;
        Ok(Step::Continue)
    }
}
