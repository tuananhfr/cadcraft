//! IMAGEATTACH (UbotCAD V5.8.1 #40 "copy a picture in from outside"): put a PNG or JPEG into the
//! drawing as a raster image, from a file or pasted from the clipboard. The file's bytes are kept
//! in the drawing ([`cadcraft_doc::Drawing::images`]), so the image shows wherever the drawing is
//! opened; a DXF/DWG also names the file (`path`), which AutoCAD looks for beside the drawing.

use std::sync::Arc;

use cadcraft_doc::{Drawing, EntityKind, Image, raster_info};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("imageattach", "Attach Image", run_imageattach)
            .menu(&["Insert", "Raster Image Reference..."])
            .alias(&["IAT"])
            .params(
                "{data: base64 (a PNG or JPEG file), name? (its file name, default image.png), at?: [x,y] (default 0,0), \
                 width? (drawing units; default the image's width in pixels), rotation? (degrees; default the UCS's)} → {handle, path}",
            )
            .interactive(|_| Ok(Box::new(AttachM::default()))),
    ]
}

/// The path to keep `bytes` under in `d`: `name` (with the file kind's extension), or the same
/// name numbered when another image already uses it.
fn unique_path(d: &Drawing, name: &str, bytes: &[u8], ext: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s).trim();
    let stem = if stem.is_empty() { "image" } else { stem };
    let used = |p: &str| {
        let other_data = d.images.get(p).is_some_and(|b| b.as_slice() != bytes);
        let other_image = !d.images.contains_key(p)
            && std::iter::once(&d.model)
                .chain(d.layouts.iter().map(|l| &l.entities))
                .flat_map(|s| s.iter())
                .any(|e| matches!(&e.kind, EntityKind::Image(i) if i.path.eq_ignore_ascii_case(p)));
        other_data || other_image
    };
    let mut path = format!("{stem}.{ext}");
    let mut n = 2;
    while used(&path) && n < 100_000 {
        path = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    path
}

/// An image of `w` × `h` pixels at `at`, `width` drawing units wide, turned by `rotation`.
pub(crate) fn image(at: Vec2, (w, h): (u32, u32), width: f64, rotation: f64, path: &str) -> Image {
    let px = width / f64::from(w.max(1));
    let dir = Vec2::from_angle(rotation);
    Image {
        insert: at.to3(0.0),
        u: (dir * px).to3(0.0),
        v: (dir.perp() * px).to3(0.0),
        size: Vec2::new(f64::from(w), f64::from(h)),
        path: path.to_string(),
        name: path.rsplit_once('.').map_or(path, |(s, _)| s).to_string(),
        ..Image::default()
    }
}

/// Put image file `bytes` (PNG or JPEG, named `name`) into the drawing at `at`.
pub(crate) fn attach(s: &mut Session, name: &str, bytes: Arc<Vec<u8>>, at: Vec2, width: Option<f64>, rotation: f64) -> Result<Value> {
    let Some((kind, w, h)) = raster_info(&bytes) else {
        return Err(EngineError::Other("Not a PNG or JPEG image.".into()));
    };
    let width = width.unwrap_or(f64::from(w));
    if !(width.is_finite() && width > 0.0 && at.is_finite() && rotation.is_finite()) {
        return Err(bad("imageattach", "`width` must be a positive number and `at` a point"));
    }
    let path = unique_path(s.doc()?, name, &bytes, kind.extension());
    s.doc_mut()?.images.entry(path.clone()).or_insert(bytes);
    let handle = s.add_entity(EntityKind::Image(image(at, (w, h), width, rotation, &path)))?;
    Ok(json!({ "handle": handle.hex(), "handles": [handle.hex()], "path": path, "pixels": [w, h] }))
}

fn run_imageattach(s: &mut Session, p: &Value) -> Result<Value> {
    let data = str_param(p, "data").ok_or_else(|| bad("imageattach", "`data` (a base64 PNG or JPEG) is required"))?;
    let bytes = super::file::base64_decode(data).ok_or_else(|| bad("imageattach", "invalid base64"))?;
    let at = point_param(p, "at").unwrap_or(Vec2::ZERO);
    let width = p.get("width").and_then(Value::as_f64);
    let rotation = p.get("rotation").and_then(Value::as_f64).map_or_else(|| s.ucs().angle, f64::to_radians);
    attach(s, str_param(p, "name").unwrap_or("image.png"), Arc::new(bytes), at, width, rotation)
}

impl Session {
    /// Start IMAGEATTACH with image file `name` (its bytes, picked by the user or pasted from the
    /// clipboard): the prompts ask where it goes and how wide it is.
    pub fn start_imageattach_from_bytes(&mut self, name: &str, bytes: Vec<u8>) -> Result<()> {
        if raster_info(&bytes).is_none() {
            return Err(EngineError::Other(format!("{name}: not a PNG or JPEG image.")));
        }
        self.image_picked = Some((name.to_string(), Arc::new(bytes)));
        let r = self.start("imageattach");
        self.image_picked = None;
        r
    }
}

#[derive(Default)]
struct AttachM {
    file: Option<(String, Arc<Vec<u8>>, (u32, u32))>,
    at: Option<Vec2>,
}

/// The default width of a placed picture: four tenths of the view's width, so it shows whole.
pub(crate) fn default_width(s: &Session) -> f64 {
    let v = s.state().map(|st| st.view()).ok();
    let (w, h) = s.viewport_px;
    let aspect = if w > 0.0 && h > 0.0 { w / h } else { 1.5 };
    v.map_or(100.0, |v| v.height * aspect * 0.4).max(1e-6)
}

/// Read the picture file typed at a file name prompt; a file that cannot be read or is not a
/// PNG or JPEG is reported and gives `None`.
pub(crate) fn read_picture(s: &mut Session, typed: &str) -> Option<(String, Arc<Vec<u8>>, (u32, u32))> {
    let path = typed.trim().trim_matches('"');
    #[cfg(not(target_arch = "wasm32"))]
    match std::fs::read(path) {
        Ok(b) => match raster_info(&b) {
            Some((_, w, h)) => return Some((path.to_string(), Arc::new(b), (w, h))),
            None => s.echo("Not a PNG or JPEG image."),
        },
        Err(e) => s.echo(format!("Cannot read {path}: {e}")),
    }
    #[cfg(target_arch = "wasm32")]
    s.echo(format!("Cannot read {path}: pick the file with Insert > Raster Image Reference, or paste the picture."));
    None
}

impl AttachM {
    fn preview_image(&self, s: &Session, at: Vec2, width: f64) -> Vec<EntityKind> {
        let Some((_, _, size)) = &self.file else { return Vec::new() };
        vec![EntityKind::Image(image(at, *size, width, s.ucs().angle, ""))]
    }
    fn take_picked(&mut self, s: &mut Session) {
        if self.file.is_none()
            && let Some((name, bytes)) = s.image_picked.take()
            && let Some((_, w, h)) = raster_info(&bytes)
        {
            self.file = Some((name, bytes, (w, h)));
        }
    }
}

impl Interactive for AttachM {
    fn name(&self) -> &'static str {
        "IMAGEATTACH"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        match (&self.file, self.at) {
            (None, _) => Prompt::new("Enter image file name (PNG or JPEG)", Accept::TEXT),
            (Some(_), None) => Prompt::new("Specify insertion point", Accept::POINT),
            (Some(_), Some(at)) => {
                let d = s.doc().map(|d| (d.header.i64("LUNITS", 2), d.header.i64("LUPREC", 4))).unwrap_or((2, 4));
                Prompt::new("Specify width", Accept::POINT_OR_NUMBER)
                    .default(crate::units::format_distance(default_width(s), d.0, d.1))
                    .base(at)
            }
        }
    }
    fn preview(&self, s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        match self.at {
            None => self.preview_image(s, cursor, default_width(s)),
            Some(at) => {
                let w = s.ucs().to_local(cursor).x - s.ucs().to_local(at).x;
                self.preview_image(s, at, if w > 1e-9 { w } else { at.dist(cursor).max(1e-9) })
            }
        }
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        self.take_picked(s);
        Ok(Step::Continue)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Done);
        }
        let Some((name, bytes, _)) = self.file.clone() else {
            let (Input::Text(t) | Input::Keyword(t)) = i else { return Ok(Step::Done) };
            self.file = read_picture(s, &t);
            return Ok(Step::Continue);
        };
        let Some(at) = self.at else {
            match i {
                Input::Point(p) => self.at = Some(p),
                Input::Enter => return Ok(Step::Done),
                _ => {}
            }
            return Ok(Step::Continue);
        };
        let width = match i {
            Input::Enter => Some(default_width(s)),
            Input::Point(p) => {
                let w = s.ucs().to_local(p).x - s.ucs().to_local(at).x;
                Some(if w > 1e-9 { w } else { at.dist(p) })
            }
            Input::Text(t) | Input::Keyword(t) => crate::units::parse_distance(&t),
            _ => return Ok(Step::Continue),
        };
        let Some(width) = width.filter(|w| w.is_finite() && *w > 1e-9) else {
            s.echo("Requires a positive number or a point.");
            return Ok(Step::Continue);
        };
        let rotation = s.ucs().angle;
        attach(s, &name, bytes, at, Some(width), rotation)?;
        Ok(Step::Done)
    }
}
