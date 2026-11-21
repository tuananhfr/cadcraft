//! UNDERLAY: a picture placed behind the drawing to draw over — faded, on a layer that does not
//! plot, sent to the back — then calibrated with two points of a known length.

use std::sync::Arc;

use cadcraft_doc::{EntityKind, Handle, raster_info};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::calibrate::{CalibrateSteps, Calibration, calibrate};
use super::image::{attach, default_width, image, read_picture};
use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub const UNDERLAY_LAYER: &str = "UNDERLAY";

/// What the last UNDERLAY placed, for the assistant panel to describe in the user's message.
#[derive(Clone, Debug, PartialEq)]
pub struct UnderlayDone {
    pub handle: String,
    pub name: String,
    /// The picture's lower-left corner.
    pub insert: Vec2,
    pub width: f64,
    pub height: f64,
    pub units_per_pixel: f64,
    pub rotation_deg: f64,
    pub calibrated: bool,
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("underlay", "Underlay", run_underlay)
            .params(
                "{data: base64 (a PNG or JPEG file), name? (default image.png), at?: [x,y] (default 0,0), width? (drawing units; default the \
                 image's width in pixels), p1?: [x,y], p2?: [x,y], distance? (all three: scale about p1 so p1 and p2 are distance apart)} → \
                 {handle, path, insert, width, height, unitsPerPixel, rotation (degrees), calibrated}",
            )
            .interactive(|_| Ok(Box::new(UnderlayM::default()))),
    ]
}

/// Move the attached picture `h` to [`UNDERLAY_LAYER`] (made when missing: colour 8, not
/// plotted), fade it and send it to the back.
fn make_underlay(s: &mut Session, h: Handle) -> Result<()> {
    let space = s.space();
    let d = s.doc_mut()?;
    if d.ensure_layer(UNDERLAY_LAYER)
        && let Some(l) = d.layer_mut(UNDERLAY_LAYER)
    {
        l.color = cadcraft_color::Color::Index(8);
        l.plot = false;
    }
    d.modify_entity(h, |e| {
        e.common.layer = UNDERLAY_LAYER.to_string();
        if let EntityKind::Image(i) = &mut e.kind {
            i.fade = 50;
        }
    })?;
    if let Some(st) = d.space_mut(&space) {
        st.send_to_back(h);
    }
    Ok(())
}

/// The record of picture `h` as it lies now.
fn done_of(s: &Session, h: Handle, name: &str, calibrated: bool) -> Result<UnderlayDone> {
    let Some(EntityKind::Image(i)) = s.doc()?.entity(h).map(|e| e.kind.clone()) else {
        return Err(EngineError::Other("the underlay picture is missing".into()));
    };
    let px = i.u.xy().len();
    Ok(UnderlayDone {
        handle: h.hex(),
        name: name.to_string(),
        insert: i.insert.xy(),
        width: px * i.size.x,
        height: i.v.xy().len() * i.size.y,
        units_per_pixel: px,
        rotation_deg: i.u.xy().angle().to_degrees(),
        calibrated,
    })
}

fn place(s: &mut Session, name: &str, bytes: Arc<Vec<u8>>, at: Vec2, width: Option<f64>) -> Result<(Handle, String)> {
    let rotation = s.ucs().angle;
    let r = attach(s, name, bytes, at, width, rotation)?;
    let h = r["handle"].as_str().and_then(Handle::parse_hex).ok_or_else(|| EngineError::Internal("underlay".into(), "no handle".into()))?;
    make_underlay(s, h)?;
    Ok((h, r["path"].as_str().unwrap_or_default().to_string()))
}

fn run_underlay(s: &mut Session, p: &Value) -> Result<Value> {
    let data = str_param(p, "data").ok_or_else(|| bad("underlay", "`data` (a base64 PNG or JPEG) is required"))?;
    let bytes = super::file::base64_decode(data).ok_or_else(|| bad("underlay", "invalid base64"))?;
    let calibration = match (point_param(p, "p1"), point_param(p, "p2"), p.get("distance").and_then(Value::as_f64)) {
        (Some(a), Some(b), Some(d)) => Some((a, b, d)),
        (None, None, None) => None,
        _ => return Err(bad("underlay", "`p1`, `p2` and `distance` are given together")),
    };
    let name = str_param(p, "name").unwrap_or("image.png");
    let at = point_param(p, "at").unwrap_or(Vec2::ZERO);
    let (h, path) = place(s, name, Arc::new(bytes), at, p.get("width").and_then(Value::as_f64))?;
    if let Some((a, b, d)) = calibration {
        calibrate(s, &[h], a, b, d)?;
    }
    let done = done_of(s, h, name, calibration.is_some())?;
    s.underlay_done = Some(done.clone());
    Ok(json!({
        "handle": done.handle,
        "path": path,
        "insert": [done.insert.x, done.insert.y],
        "width": done.width,
        "height": done.height,
        "unitsPerPixel": done.units_per_pixel,
        "rotation": done.rotation_deg,
        "calibrated": done.calibrated,
    }))
}

/// UNDERLAY with the prompts: the picture (picked, pasted or typed), its insertion point, then
/// the calibration. Esc during the calibration keeps the picture as placed.
#[derive(Default)]
struct UnderlayM {
    file: Option<(String, Arc<Vec<u8>>, (u32, u32))>,
    placed: Option<(Handle, String)>,
    steps: Option<CalibrateSteps>,
}

impl Interactive for UnderlayM {
    fn name(&self) -> &'static str {
        "UNDERLAY"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        match (&self.file, &self.steps) {
            (None, _) => Prompt::new("Enter image file name (PNG or JPEG)", Accept::TEXT),
            (Some(_), None) => Prompt::new("Specify insertion point", Accept::POINT),
            (Some(_), Some(steps)) => steps.prompt(s),
        }
    }
    fn preview(&self, s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        match (&self.file, &self.steps) {
            (Some((_, _, size)), None) => vec![EntityKind::Image(image(cursor, *size, default_width(s), s.ucs().angle, ""))],
            (_, Some(steps)) => steps.preview(cursor),
            _ => Vec::new(),
        }
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        if let Some((name, bytes)) = s.image_picked.take()
            && let Some((_, w, h)) = raster_info(&bytes)
        {
            self.file = Some((name, bytes, (w, h)));
        }
        Ok(Step::Continue)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some((name, bytes, _)) = self.file.clone() else {
            let (Input::Text(t) | Input::Keyword(t)) = i else { return Ok(Step::Done) };
            self.file = read_picture(s, &t);
            return Ok(Step::Continue);
        };
        let Some(steps) = self.steps.as_mut() else {
            let Input::Point(at) = i else {
                return Ok(if matches!(i, Input::Enter) { Step::Done } else { Step::Continue });
            };
            let width = default_width(s);
            let (h, _) = place(s, &name, bytes, at, Some(width))?;
            // Recorded now: Esc never reaches the command, and the picture stays when it is pressed.
            s.underlay_done = Some(done_of(s, h, &name, false)?);
            self.placed = Some((h, name));
            self.steps = Some(CalibrateSteps::new(vec![h]));
            return Ok(Step::Continue);
        };
        match steps.input(s, i)? {
            Calibration::Pending => Ok(Step::Continue),
            Calibration::Skipped => Ok(Step::Done),
            Calibration::Applied => {
                if let Some((h, name)) = &self.placed {
                    s.underlay_done = Some(done_of(s, *h, name, true)?);
                }
                Ok(Step::Done)
            }
        }
    }
}
