//! STANDARD.APPLY: brings a drafting standard's layers, linetypes, text and dimension styles and
//! annotation scale into the drawing (contract S-C1), and the named blocks it lacks from library
//! files sent as bytes. What the drawing already has stays as it is: a customer's drawing is never
//! restyled silently, so a layer that differs is only reported.

use std::collections::HashSet;
use std::sync::Arc;

use cadcraft_color::Color;
use cadcraft_doc::library::standard_linetypes_for;
use cadcraft_doc::{AnnoScale, DIMVARS, DimStyle, Drawing, Layer, Lineweight, MAX_SCALES, TextStyle};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::exchange::copy_blocks;
use super::file::{base64_decode, io};
use super::{CommandSpec, bad};
use crate::{Result, Session};

const ID: &str = "standard.apply";

const PARAMS: &str = "{id, layers?: [{name, color, linetype?, lineweight? (mm), plot?, description?}], \
                      text_styles?: [{name, font, big_font?, width_factor?, height?}], dim_styles?: [{name, variables}], blocks?: [name], \
                      library?: [{name, data: base64}], scale?: \"1:N\"} → {standard, changed, added, differs, missing_blocks, scale, warnings}";

const MAX_ID: usize = 120;
const MAX_LAYERS: usize = 500;
const MAX_TEXT_STYLES: usize = 100;
const MAX_DIM_STYLES: usize = 100;
const MAX_BLOCKS: usize = 500;
const MAX_SCALE: u32 = 100_000;
const MAX_LIBRARY_FILES: usize = 4;
const MAX_LIBRARY_BYTES: usize = 16 * 1024 * 1024;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(ID, "Apply Drafting Standard", run).params(PARAMS)]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    id: String,
    #[serde(default)]
    layers: Vec<RawLayer>,
    #[serde(default)]
    text_styles: Vec<RawTextStyle>,
    #[serde(default)]
    dim_styles: Vec<RawDimStyle>,
    #[serde(default)]
    blocks: Vec<String>,
    #[serde(default)]
    library: Vec<RawLibraryFile>,
    scale: Option<String>,
}

#[derive(Deserialize)]
struct RawLibraryFile {
    name: String,
    data: String,
}

#[derive(Deserialize)]
struct RawLayer {
    name: String,
    color: Value,
    linetype: Option<String>,
    lineweight: Option<f64>,
    plot: Option<bool>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct RawTextStyle {
    name: String,
    font: String,
    big_font: Option<String>,
    width_factor: Option<f64>,
    height: Option<f64>,
}

#[derive(Deserialize)]
struct RawDimStyle {
    name: String,
    variables: Map<String, Value>,
}

/// A checked standard: everything in it can be added without failing.
pub(crate) struct Params {
    pub id: String,
    layers: Vec<LayerSpec>,
    text_styles: Vec<TextStyle>,
    dim_styles: Vec<DimSpec>,
    pub blocks: Vec<String>,
    library: Vec<LibraryFile>,
    scale: Option<u32>,
}

/// A DWG or DXF file the standard's blocks are copied from, decoded.
struct LibraryFile {
    name: String,
    bytes: Vec<u8>,
}

struct LayerSpec {
    name: String,
    color: Color,
    linetype: Option<String>,
    lineweight: Option<Lineweight>,
    plot: Option<bool>,
    description: Option<String>,
}

struct DimSpec {
    name: String,
    variables: Map<String, Value>,
}

#[derive(Default)]
pub(crate) struct Added {
    pub layers: Vec<String>,
    pub linetypes: Vec<String>,
    pub text_styles: Vec<String>,
    pub dim_styles: Vec<String>,
    pub blocks: Vec<String>,
}

pub(crate) struct Warning {
    pub code: &'static str,
    pub message: String,
}

/// What applying a standard did to the drawing, and what it left as the drawing has it.
#[derive(Default)]
pub(crate) struct Applied {
    pub changed: bool,
    pub added: Added,
    pub differs: Vec<Value>,
    pub missing_blocks: Vec<String>,
    /// The drawing's `CANNOSCALE` afterwards.
    pub scale: String,
    pub warnings: Vec<Warning>,
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let params = parse(p)?;
    let mut doc = s.doc()?.clone();
    let mut applied = apply_tables(&mut doc, &params);
    copy_library_blocks(&mut doc, &params.library, &mut applied)?;
    // The tab keeps its drawing when nothing changed, so `execute` records no undo step.
    if applied.changed {
        s.state_mut()?.doc = Arc::new(doc);
    }
    Ok(applied.json(&params.id))
}

pub(crate) fn parse(p: &Value) -> Result<Params> {
    let raw = Raw::deserialize(p).map_err(|e| bad(ID, e.to_string()))?;
    if raw.id.trim().is_empty() || raw.id.chars().count() > MAX_ID {
        return Err(bad(ID, format!("`id` must be 1 to {MAX_ID} characters")));
    }
    for (field, len, max) in [
        ("layers", raw.layers.len(), MAX_LAYERS),
        ("text_styles", raw.text_styles.len(), MAX_TEXT_STYLES),
        ("dim_styles", raw.dim_styles.len(), MAX_DIM_STYLES),
        ("blocks", raw.blocks.len(), MAX_BLOCKS),
    ] {
        if len > max {
            return Err(bad(ID, format!("`{field}` holds more than {max} entries")));
        }
    }
    if raw.library.len() > MAX_LIBRARY_FILES {
        return Err(bad(ID, format!("`library` holds more than {MAX_LIBRARY_FILES} files")));
    }
    let library = raw.library.into_iter().map(library_file).collect::<Result<_>>()?;
    let scale = raw.scale.as_deref().map(|t| parse_scale(t).ok_or_else(|| bad(ID, "`scale` must be \"1:N\" with N from 1 to 100000"))).transpose()?;
    Ok(Params {
        id: raw.id,
        layers: raw.layers.into_iter().map(layer_spec).collect::<Result<_>>()?,
        text_styles: raw.text_styles.into_iter().map(text_style).collect::<Result<_>>()?,
        dim_styles: raw.dim_styles.into_iter().map(dim_spec).collect::<Result<_>>()?,
        blocks: raw.blocks.into_iter().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect(),
        library,
        scale,
    })
}

/// The N of a scale written `1:N`.
pub(crate) fn parse_scale(text: &str) -> Option<u32> {
    let (paper, drawing) = text.split_once(':')?;
    let n = drawing.trim().parse::<u32>().ok()?;
    (paper.trim() == "1" && (1..=MAX_SCALE).contains(&n)).then_some(n)
}

fn library_file(f: RawLibraryFile) -> Result<LibraryFile> {
    let name = f.name.trim().to_string();
    let bytes = base64_decode(&f.data).ok_or_else(|| bad(ID, format!("`library` file {name}: invalid base64")))?;
    if bytes.len() > MAX_LIBRARY_BYTES {
        return Err(bad(ID, format!("`library` file {name} is larger than 16 MiB")));
    }
    Ok(LibraryFile { name, bytes })
}

fn layer_spec(l: RawLayer) -> Result<LayerSpec> {
    let name = l.name.trim().to_string();
    if !valid_name(&name) {
        return Err(bad(ID, format!("`{name}` is not a valid layer name")));
    }
    let color = layer_color(&l.color).ok_or_else(|| bad(ID, format!("layer `{name}`: `color` must be 1 to 255, \"r,g,b\" or a colour name")))?;
    let lineweight = l
        .lineweight
        .map(|mm| {
            standard_lineweight(mm)
                .ok_or_else(|| bad(ID, format!("layer `{name}`: `lineweight` must be a standard lineweight in mm, such as 0.13, 0.18, 0.25 or 0.35")))
        })
        .transpose()?;
    let linetype = l.linetype.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    Ok(LayerSpec { name, color, linetype, lineweight, plot: l.plot, description: l.description })
}

/// A layer colour as `layer.new` takes it: an index, a colour name or `r,g,b`; never ByLayer or ByBlock.
pub(crate) fn layer_color(v: &Value) -> Option<Color> {
    let c = match v {
        Value::String(t) => Color::parse(t)?,
        _ => v.as_u64().and_then(|i| u8::try_from(i).ok()).filter(|i| *i > 0).map(Color::Index)?,
    };
    (!matches!(c, Color::ByLayer | Color::ByBlock | Color::Index(0))).then_some(c)
}

/// `mm` when it is one of the lineweights a drawing can hold (a DWG stores only these).
pub(crate) fn standard_lineweight(mm: f64) -> Option<Lineweight> {
    let hundredths = (mm * 100.0).round();
    let exact = mm.is_finite() && (mm * 100.0 - hundredths).abs() < 1e-6;
    let value = u16::try_from(hundredths as i64).ok().filter(|v| exact && Lineweight::STANDARD.contains(v))?;
    Some(Lineweight::Mm100(value))
}

fn text_style(t: RawTextStyle) -> Result<TextStyle> {
    let name = t.name.trim().to_string();
    if !valid_name(&name) {
        return Err(bad(ID, format!("`{name}` is not a valid text style name")));
    }
    let font = t.font.trim().to_string();
    if font.is_empty() {
        return Err(bad(ID, format!("text style `{name}` needs a `font`")));
    }
    let mut style = TextStyle { name, font, big_font: t.big_font.unwrap_or_default(), ..TextStyle::default() };
    if let Some(w) = t.width_factor {
        if !(w > 0.0 && w <= 100.0) {
            return Err(bad(ID, format!("text style `{}`: `width_factor` must be above 0 and at most 100", style.name)));
        }
        style.width_factor = w;
    }
    if let Some(h) = t.height {
        if !(h.is_finite() && h >= 0.0) {
            return Err(bad(ID, format!("text style `{}`: `height` must be 0 or more", style.name)));
        }
        style.height = h;
    }
    Ok(style)
}

fn dim_spec(s: RawDimStyle) -> Result<DimSpec> {
    let name = s.name.trim().to_string();
    if !valid_name(&name) {
        return Err(bad(ID, format!("`{name}` is not a valid dimension style name")));
    }
    if let Some(key) = s.variables.keys().find(|k| !DIMVARS.iter().any(|(var, _)| var.eq_ignore_ascii_case(k))) {
        return Err(bad(ID, format!("dimension style `{name}`: `{key}` is not a DIM* variable")));
    }
    // Tried on a scratch style, so applying it later cannot fail halfway.
    let rejected = DimStyle::default().apply_fields(&s.variables);
    if !rejected.is_empty() {
        return Err(bad(ID, format!("dimension style `{name}`: unusable values for {}", rejected.join(", "))));
    }
    Ok(DimSpec { name, variables: s.variables })
}

/// The rule LAYER applies to new names.
fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && !n.chars().any(|c| c.is_control() || "<>/\\\":;?*|,=`".contains(c))
}

/// Adds what `d` lacks of `p`; names compare without case, and what `d` has is kept.
pub(crate) fn apply_tables(d: &mut Drawing, p: &Params) -> Applied {
    let mut a = Applied::default();
    let mut seen = HashSet::new();
    for l in p.layers.iter().filter(|l| seen.insert(l.name.to_lowercase())) {
        add_layer(d, l, &mut a);
    }
    for t in &p.text_styles {
        if d.text_style(&t.name).is_none() {
            d.text_styles.push(t.clone());
            a.added.text_styles.push(t.name.clone());
        }
    }
    for spec in &p.dim_styles {
        if d.dim_style(&spec.name).is_none() {
            // As DIMSTYLE makes a new style: the current one with the given variables.
            let base = d.dim_style(&d.header.str("DIMSTYLE", "Standard")).cloned().unwrap_or_default();
            let mut style = DimStyle { name: spec.name.clone(), ..base };
            style.apply_fields(&spec.variables);
            d.dim_styles.push(style);
            a.added.dim_styles.push(spec.name.clone());
        }
    }
    for name in &p.blocks {
        if d.block(name).is_none() && !a.missing_blocks.iter().any(|m| m.eq_ignore_ascii_case(name)) {
            a.missing_blocks.push(name.clone());
        }
    }
    let scaled = p.scale.is_some_and(|n| set_scale(d, n));
    let added = &a.added;
    a.changed = scaled
        || !(added.layers.is_empty()
            && added.linetypes.is_empty()
            && added.text_styles.is_empty()
            && added.dim_styles.is_empty()
            && added.blocks.is_empty());
    a.scale = d.header.str("CANNOSCALE", "1:1");
    a
}

fn add_layer(d: &mut Drawing, spec: &LayerSpec, a: &mut Applied) {
    if let Some(have) = d.layer(&spec.name) {
        if let Some(diff) = differences(have, spec) {
            a.differs.push(diff);
        }
        return;
    }
    let linetype = match spec.linetype.as_deref() {
        None => Layer::default().linetype,
        Some(name) => load_linetype(d, name, a).unwrap_or_else(|| {
            a.warnings.push(Warning {
                code: "LINETYPE_UNKNOWN",
                message: format!("linetype `{name}` of layer `{}` is not a known linetype; the layer is Continuous", spec.name),
            });
            Layer::default().linetype
        }),
    };
    d.layers.push(Layer {
        name: spec.name.clone(),
        color: spec.color,
        linetype,
        lineweight: spec.lineweight.unwrap_or(Lineweight::Default),
        plot: spec.plot.unwrap_or(true),
        description: spec.description.clone().unwrap_or_default(),
        ..Layer::default()
    });
    a.added.layers.push(spec.name.clone());
}

/// The table's spelling of linetype `name`, loaded from the built-in list when the drawing lacks it.
fn load_linetype(d: &mut Drawing, name: &str, a: &mut Applied) -> Option<String> {
    if name.eq_ignore_ascii_case("ByLayer") || name.eq_ignore_ascii_case("ByBlock") {
        return None;
    }
    if let Some(lt) = d.linetype(name) {
        return Some(lt.name.clone());
    }
    let lt = standard_linetypes_for(d).into_iter().find(|l| l.name.eq_ignore_ascii_case(name))?;
    let spelled = lt.name.clone();
    d.linetypes.push(lt);
    a.added.linetypes.push(spelled.clone());
    Some(spelled)
}

/// `{layer, color?, linetype?, lineweight?, plot?}` with `[drawing, standard]` for each property the
/// standard gives that the layer has otherwise.
fn differences(have: &Layer, want: &LayerSpec) -> Option<Value> {
    let mut diff = Map::new();
    if have.color != want.color {
        diff.insert("color".into(), json!([color_json(have.color), color_json(want.color)]));
    }
    if let Some(lt) = &want.linetype
        && !have.linetype.eq_ignore_ascii_case(lt)
    {
        diff.insert("linetype".into(), json!([have.linetype, lt]));
    }
    if let Some(lw) = want.lineweight
        && have.lineweight != lw
    {
        diff.insert("lineweight".into(), json!([lineweight_json(have.lineweight), lineweight_json(lw)]));
    }
    if let Some(plot) = want.plot
        && have.plot != plot
    {
        diff.insert("plot".into(), json!([have.plot, plot]));
    }
    if diff.is_empty() {
        return None;
    }
    diff.insert("layer".into(), json!(have.name));
    Some(Value::Object(diff))
}

fn color_json(c: Color) -> Value {
    match c {
        Color::Index(i) => json!(i),
        other => json!(other.name()),
    }
}

fn lineweight_json(lw: Lineweight) -> Value {
    match lw {
        Lineweight::Mm100(v) => json!(f64::from(v) / 100.0),
        other => json!(other.name()),
    }
}

/// Copies each block still missing from the first library file that has it, reading the files in
/// order only while something is missing.
fn copy_library_blocks(d: &mut Drawing, library: &[LibraryFile], a: &mut Applied) -> Result<()> {
    for file in library {
        if a.missing_blocks.is_empty() {
            break;
        }
        let src = read_library(file)?;
        let (layers, linetypes, text_styles) = (d.layers.len(), d.linetypes.len(), d.text_styles.len());
        let copied = copy_blocks(d, &src, &a.missing_blocks);
        if copied.is_empty() {
            continue;
        }
        a.missing_blocks.retain(|name| d.block(name).is_none());
        a.added.blocks.extend(copied);
        a.added.layers.extend(d.layers[layers..].iter().map(|l| l.name.clone()));
        a.added.linetypes.extend(d.linetypes[linetypes..].iter().map(|l| l.name.clone()));
        a.added.text_styles.extend(d.text_styles[text_styles..].iter().map(|t| t.name.clone()));
        a.changed = true;
    }
    Ok(())
}

/// A library file read as `open {data}` reads a drawing.
fn read_library(file: &LibraryFile) -> Result<Drawing> {
    let hooks = io().ok_or_else(|| bad(ID, "file formats are not available in this build"))?;
    // A damaged file must fail this call, not the session.
    match std::panic::catch_unwind(|| (hooks.read)(&file.bytes, &file.name)) {
        Ok(read) => read.map_err(|e| bad(ID, format!("`library` file {}: {e}", file.name))),
        Err(_) => Err(bad(ID, format!("`library` file {}: the file could not be read", file.name))),
    }
}

/// Makes `1:n` the current annotation scale when the drawing is still at 1:1; whether it changed.
fn set_scale(d: &mut Drawing, n: u32) -> bool {
    d.current_anno_scale().has_factor(1.0) && make_current(d, n)
}

/// Makes `1:n` the current annotation scale, adding it to the scale list when missing; whether it changed.
pub(crate) fn make_current(d: &mut Drawing, n: u32) -> bool {
    let name = format!("1:{n}");
    let spelled = match d.anno_scale(&name) {
        Some(sc) => sc.name.clone(),
        None if d.scales.len() < MAX_SCALES => {
            d.scales.push(AnnoScale::new(&name, 1.0, f64::from(n)));
            name
        }
        // A list a hostile file filled keeps the drawing at 1:1.
        None => return false,
    };
    if d.header.str("CANNOSCALE", "1:1") == spelled {
        return false;
    }
    d.header.set_str("CANNOSCALE", &spelled);
    true
}

impl Applied {
    fn json(&self, id: &str) -> Value {
        let added = &self.added;
        json!({
            "standard": id,
            "changed": self.changed,
            "added": {
                "layers": added.layers,
                "linetypes": added.linetypes,
                "text_styles": added.text_styles,
                "dim_styles": added.dim_styles,
                "blocks": added.blocks,
            },
            "differs": self.differs,
            "missing_blocks": self.missing_blocks,
            "scale": self.scale,
            "warnings": self.warnings.iter().map(|w| json!({"code": w.code, "message": w.message})).collect::<Vec<_>>(),
        })
    }
}
