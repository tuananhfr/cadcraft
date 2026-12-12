//! PDFIMPORT: the vector paths and the text of a PDF page (a plan exported from CAD) as lines,
//! polylines and text on their own layer, placed and scaled, then calibrated with two points of a
//! known length.

use std::sync::Arc as Shared;

use cadcraft_color::{Color, Rgb};
use cadcraft_doc::{Arc, Circle, Common, EntityKind, HAlign, Handle, Line, Linetype, Lineweight, LwPolyline, VAlign};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

use super::calibrate::{CalibrateSteps, Calibration};
use super::file::{PdfPaths, pdf_paths};
use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub const PDF_IMPORT_LAYER: &str = "PDF-IMPORT";

const MM_PER_PT: f64 = 25.4 / 72.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("pdfimport", "PDF Import", run_pdfimport)
            .params(
                "{data: base64 (a PDF file), page? (1-based, default 1), at?: [x,y] (where the page's lower-left corner goes; default 0,0), \
                 scale? (drawing units per PDF millimetre; default 1)} → {handles, page, pages, paths, circles, arcs, texts, skipped: {text, images}}",
            )
            .interactive(|_| Ok(Box::new(PdfImportM::default()))),
    ]
}

/// The paths of page `page` of a PDF, through the reader the app installed.
pub(crate) fn read_page(bytes: &[u8], page: u32) -> Result<PdfPaths> {
    let Some(read) = pdf_paths() else {
        return Err(EngineError::Other("PDF import is not available in this build.".into()));
    };
    read(bytes, page).map_err(|e| bad("pdfimport", e))
}

/// Why a page with no lines and no text gives nothing to import.
fn nothing_to_import(page: &PdfPaths) -> EngineError {
    if page.skipped_images > 0 {
        EngineError::Other("This page has no vector lines (a scanned PDF); place a picture of it as an underlay instead.".into())
    } else if page.skipped_text > 0 {
        EngineError::Other("This page has no vector lines, and its text is in a font that can't be read back; nothing was imported.".into())
    } else {
        EngineError::Other("This page is blank: it has no lines, text or pictures to import.".into())
    }
}

/// Draw `page`'s paths and text with the page's lower-left corner at `at`, `scale` drawing units
/// per PDF millimetre: circles and arcs as CIRCLE and ARC, other paths as lines and polylines
/// (arcs as bulges), each in its PDF layer (else [`PDF_IMPORT_LAYER`]; a layer made here has
/// colour 7) with its colour (black is ByLayer), its line width as the nearest lineweight and its
/// dashes as a linetype.
fn draw(s: &mut Session, page: &PdfPaths, at: Vec2, scale: f64) -> Result<Vec<Handle>> {
    if page.paths.is_empty() && page.texts.is_empty() {
        return Err(nothing_to_import(page));
    }
    let k = MM_PER_PT * scale;
    let place = |p: &Vec2| at + *p * k;
    let texts: Vec<(EntityKind, Common)> = page
        .texts
        .iter()
        .map(|t| {
            let kind = super::draw::make_text(s, place(&t.at), &t.value, t.height * k, t.rotation, (HAlign::Left, VAlign::Baseline));
            (kind, Common { layer: layer_name(t.layer.as_deref()), color: color(t.color), ..Common::default() })
        })
        .collect();
    let space = s.space();
    let base = s.current_common();
    let d = s.doc_mut()?;
    let mut handles = Vec::with_capacity(page.paths.len() + texts.len());
    for shape in &page.paths {
        let kind = if let Some((c, r)) = shape.circle {
            EntityKind::Circle(Circle { center: place(&c).to3(0.0), radius: r * k })
        } else if let Some((c, r, start, end)) = shape.arc {
            EntityKind::Arc(Arc { center: place(&c).to3(0.0), radius: r * k, start, end })
        } else {
            match (shape.points.as_slice(), shape.closed, shape.bulges.first().copied().unwrap_or(0.0)) {
                ([a, b], false, 0.0) => EntityKind::Line(Line { a: place(a).to3(0.0), b: place(b).to3(0.0) }),
                _ => EntityKind::LwPolyline(LwPolyline {
                    vertices: shape
                        .points
                        .iter()
                        .enumerate()
                        .map(|(i, p)| PolyVertex::with_bulge(place(p), shape.bulges.get(i).copied().filter(|b| b.is_finite()).unwrap_or(0.0)))
                        .collect(),
                    closed: shape.closed,
                    const_width: 0.0,
                    elevation: 0.0,
                    plinegen: false,
                }),
            }
        };
        let common = Common {
            layer: layer_name(shape.layer.as_deref()),
            color: color(shape.color),
            lineweight: lineweight(shape.width),
            linetype: linetype(d, &shape.dash, k).unwrap_or_else(|| base.linetype.clone()),
            ..base.clone()
        };
        ensure_layer(d, &common.layer);
        handles.push(d.add(&space, common, kind)?);
    }
    for (kind, c) in texts {
        let common = Common { layer: c.layer, color: c.color, ..base.clone() };
        ensure_layer(d, &common.layer);
        handles.push(d.add(&space, common, kind)?);
    }
    Ok(handles)
}

/// The layer for a PDF layer's name: the name with the characters a layer name can't have as
/// `_`, else [`PDF_IMPORT_LAYER`].
fn layer_name(pdf: Option<&str>) -> String {
    let name: String = pdf.unwrap_or("").chars().map(|c| if "<>/\\\":;?*|,=`".contains(c) || c.is_control() { '_' } else { c }).take(255).collect();
    let name = name.trim();
    if name.is_empty() { PDF_IMPORT_LAYER.to_string() } else { name.to_string() }
}

/// Make layer `name` (colour 7) when the drawing lacks it.
fn ensure_layer(d: &mut cadcraft_doc::Drawing, name: &str) {
    if d.ensure_layer(name)
        && let Some(l) = d.layer_mut(name)
    {
        l.color = Color::Index(7);
    }
}

/// A PDF colour as an object's: black is ByLayer (colour 7 on a layer made here, black on paper
/// as a plot shows it), an index colour's RGB that index, any other a true colour.
fn color(rgb: [u8; 3]) -> Color {
    let [r, g, b] = rgb;
    if rgb == [0, 0, 0] {
        return Color::ByLayer;
    }
    let i = cadcraft_color::nearest_aci(Rgb(r, g, b));
    if cadcraft_color::aci_rgb(i) == Rgb(r, g, b) { Color::Index(i) } else { Color::True(Rgb(r, g, b)) }
}

/// The standard lineweight nearest a PDF line width (points); ByLayer for the thinnest line.
fn lineweight(width_pt: f64) -> Lineweight {
    if !(width_pt.is_finite() && width_pt > 0.0) {
        return Lineweight::ByLayer;
    }
    let mm100 = width_pt * MM_PER_PT * 100.0;
    let nearest = Lineweight::STANDARD.iter().copied().min_by(|a, b| (f64::from(*a) - mm100).abs().total_cmp(&(f64::from(*b) - mm100).abs()));
    nearest.map_or(Lineweight::ByLayer, Lineweight::Mm100)
}

/// The linetype for a PDF dash pattern (points), `k` drawing units per point: `PDF-DASH-` and
/// its lengths on paper in millimetres, made when missing (a dash array of odd length repeats
/// once, as PDF reads it). `None` for a solid line.
fn linetype(d: &mut cadcraft_doc::Drawing, dash: &[f64], k: f64) -> Option<String> {
    if dash.is_empty() || dash.iter().all(|x| *x <= 0.0) || !dash.iter().all(|x| x.is_finite()) {
        return None;
    }
    let mut lengths: Vec<f64> = dash.to_vec();
    if lengths.len() % 2 == 1 {
        lengths.extend_from_within(..);
    }
    let paper: Vec<String> =
        lengths.iter().map(|x| format!("{:.2}", x * MM_PER_PT).trim_end_matches('0').trim_end_matches('.').to_string()).collect();
    let pattern: Vec<f64> = lengths.iter().enumerate().map(|(i, x)| if i % 2 == 0 { x * k } else { -x * k }).collect();
    let stem = format!("PDF-DASH-{}", paper.join("-"));
    // The same name at another scale is another pattern: a number after it tells them apart.
    for n in 1..=99 {
        let name = if n == 1 { stem.clone() } else { format!("{stem}-{n}") };
        match d.linetype(&name) {
            Some(t)
                if t.pattern.len() == pattern.len()
                    && t.pattern.iter().zip(&pattern).all(|(e, p)| (e.length - p).abs() <= 1e-9 * (1.0 + p.abs())) =>
            {
                return Some(t.name.clone());
            }
            Some(_) => {}
            None => {
                d.linetypes.push(Linetype::simple(&name, "Dashes of an imported PDF", &pattern));
                return Some(name);
            }
        }
    }
    None
}

fn status(s: &mut Session, page: &PdfPaths) {
    let (n, x, t, i) = (page.paths.len(), page.texts.len(), page.skipped_text, page.skipped_images);
    s.echo(format!("PDF: {n} paths and {x} texts imported; {t} text blocks and {i} images skipped."));
}

fn run_pdfimport(s: &mut Session, p: &Value) -> Result<Value> {
    let data = str_param(p, "data").ok_or_else(|| bad("pdfimport", "`data` (a base64 PDF) is required"))?;
    let bytes = super::file::base64_decode(data).ok_or_else(|| bad("pdfimport", "invalid base64"))?;
    let page = match p.get("page") {
        None | Some(Value::Null) => 1,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n >= 1)
            .ok_or_else(|| bad("pdfimport", "`page` must be a page number from 1"))?,
    };
    let at = point_param(p, "at").unwrap_or(Vec2::ZERO);
    let scale = match p.get("scale") {
        None | Some(Value::Null) => 1.0,
        Some(v) => v.as_f64().filter(|x| x.is_finite() && *x > 0.0).ok_or_else(|| bad("pdfimport", "`scale` must be positive"))?,
    };
    let read = read_page(&bytes, page)?;
    let handles = draw(s, &read, at, scale)?;
    Ok(json!({
        "handles": handles.iter().map(|h| h.hex()).collect::<Vec<_>>(),
        "page": page,
        "pages": read.pages,
        "paths": read.paths.len(),
        "circles": read.paths.iter().filter(|p| p.circle.is_some()).count(),
        "arcs": read.paths.iter().filter(|p| p.circle.is_none() && p.arc.is_some()).count(),
        "texts": read.texts.len(),
        "skipped": { "text": read.skipped_text, "images": read.skipped_images },
    }))
}

/// A PDF given to PDFIMPORT: its bytes and the page read so far.
struct PdfFile {
    bytes: Shared<Vec<u8>>,
    /// The page number and its paths, once a page is chosen.
    page: Option<(u32, PdfPaths)>,
    /// Page 1's paths, read when the file came in (it tells the page count).
    first: PdfPaths,
}

/// PDFIMPORT with the prompts: the file (picked or typed), the page when there are several, the
/// insertion point, then the calibration. Esc during the calibration keeps the lines.
#[derive(Default)]
struct PdfImportM {
    file: Option<PdfFile>,
    steps: Option<CalibrateSteps>,
}

impl PdfImportM {
    fn take_file(&mut self, bytes: Shared<Vec<u8>>, first: PdfPaths) {
        let page = (first.pages <= 1).then(|| (1, first.clone()));
        self.file = Some(PdfFile { bytes, page, first });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_typed(s: &mut Session, typed: &str) -> Option<(Shared<Vec<u8>>, PdfPaths)> {
    let path = typed.trim().trim_matches('"');
    match std::fs::read(path) {
        Ok(b) => match read_page(&b, 1) {
            Ok(first) => Some((Shared::new(b), first)),
            Err(e) => {
                s.echo(e.to_string());
                None
            }
        },
        Err(error) => {
            s.echo(format!("Cannot read {path}: {error}"));
            None
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn read_typed(s: &mut Session, typed: &str) -> Option<(Shared<Vec<u8>>, PdfPaths)> {
    let path = typed.trim().trim_matches('"');
    s.echo(format!("Cannot read {path}: pick the file with Insert > PDF Import..."));
    None
}

impl Interactive for PdfImportM {
    fn name(&self) -> &'static str {
        "PDFIMPORT"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        match (&self.file, &self.steps) {
            (None, _) => Prompt::new("Enter PDF file name", Accept::TEXT),
            (Some(_), Some(steps)) => steps.prompt(s),
            (Some(PdfFile { page: None, .. }), None) => Prompt::new("Page number", Accept::NUMBER).default("1"),
            (Some(_), None) => Prompt::new("Specify insertion point", Accept::POINT),
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        self.steps.as_ref().map_or_else(Vec::new, |st| st.preview(cursor))
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        if let Some((bytes, first)) = s.pdf_picked.take() {
            self.take_file(bytes, first);
        }
        Ok(Step::Continue)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some(file) = self.file.as_mut() else {
            let (Input::Text(t) | Input::Keyword(t)) = i else { return Ok(Step::Done) };
            if let Some((bytes, first)) = read_typed(s, &t) {
                self.take_file(bytes, first);
            }
            return Ok(Step::Continue);
        };
        if let Some(steps) = self.steps.as_mut() {
            return Ok(match steps.input(s, i)? {
                Calibration::Pending => Step::Continue,
                Calibration::Applied | Calibration::Skipped => Step::Done,
            });
        }
        if file.page.is_none() {
            let pages = file.first.pages;
            let n = match i {
                Input::Enter => 1,
                Input::Text(t) | Input::Keyword(t) => match t.trim().parse::<u32>() {
                    Ok(n) if (1..=pages).contains(&n) => n,
                    _ => return Err(EngineError::Other(format!("Enter a page number from 1 to {pages}."))),
                },
                _ => return Ok(Step::Continue),
            };
            let read = if n == 1 { file.first.clone() } else { read_page(&file.bytes, n)? };
            file.page = Some((n, read));
            return Ok(Step::Continue);
        }
        let Input::Point(at) = i else {
            return Ok(if matches!(i, Input::Enter) { Step::Done } else { Step::Continue });
        };
        let Some((_, page)) = file.page.clone() else { return Ok(Step::Done) };
        let handles = match draw(s, &page, at, 1.0) {
            Ok(h) => h,
            Err(e) => {
                s.echo(e.to_string());
                return Ok(Step::Done);
            }
        };
        status(s, &page);
        self.steps = Some(CalibrateSteps::new(handles));
        Ok(Step::Continue)
    }
}
