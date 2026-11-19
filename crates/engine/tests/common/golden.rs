//! Golden tests: a canonical JSON snapshot and a rendered PNG of model space, compared with the
//! files in `tests/golden/`. `UBOTCAD_GOLDEN=update` rewrites the files instead of comparing.

use std::collections::BTreeSet;
use std::path::PathBuf;

use cadcraft_engine::Session;
use cadcraft_engine::doc::color::Rgb;
use cadcraft_engine::doc::{Drawing, Entity, EntityKind, Space, entity_bounds};
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_engine::render;
use cadcraft_engine::render::raster::{RasterOptions, View};
use serde_json::{Value, json};
use tiny_skia::Pixmap;

use super::arch::{apply, tag_json};

/// Canonical JSON of model space and the layers and styles it uses; handles never appear.
pub fn snapshot(d: &Drawing) -> Value {
    let mut layers = BTreeSet::new();
    let mut text_styles = BTreeSet::new();
    let mut dim_styles = BTreeSet::new();
    let mut entities: Vec<(String, &'static str, String, Value)> = Vec::new();
    for e in d.model.iter() {
        layers.insert(e.common.layer.clone());
        match &e.kind {
            EntityKind::Text(t) => {
                text_styles.insert(t.style.clone());
            }
            EntityKind::Dimension(dm) => {
                dim_styles.insert(dm.style.clone());
                let style = d.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
                text_styles.insert(style.text_style);
            }
            _ => {}
        }
        let geom = geom(d, e);
        let tag = tag_json(&e.common.xdata)
            .map(|t| json!({"kind": t.get("kind").cloned().unwrap_or(Value::Null), "id": t.get("id").cloned().unwrap_or(Value::Null)}))
            .unwrap_or(Value::Null);
        let ty = e.kind.type_name();
        entities.push((e.common.layer.clone(), ty, geom.to_string(), json!({"type": ty, "layer": e.common.layer, "tag": tag, "geom": geom})));
    }
    entities.sort_by(|a, b| (&a.0, a.1, &a.2).cmp(&(&b.0, b.1, &b.2)));
    let layers: Vec<Value> = layers
        .iter()
        .map(|name| match d.layer(name) {
            Some(l) => json!({"name": name, "color": l.color, "linetype": l.linetype, "lineweight": l.lineweight}),
            None => json!({"name": name, "color": null, "linetype": null, "lineweight": null}),
        })
        .collect();
    let text_styles: Vec<Value> = text_styles
        .iter()
        .map(|name| match d.text_style(name) {
            Some(t) => json!({"name": name, "font": t.font, "family": t.family}),
            None => json!({"name": name, "font": null, "family": null}),
        })
        .collect();
    let dim_styles: Vec<Value> = dim_styles
        .iter()
        .map(|name| match d.dim_style(name) {
            Some(s) => json!({
                "name": name,
                "DIMTXT": round(s.text_height),
                "DIMTSZ": round(s.tick_size),
                "DIMDEC": s.decimals,
                "DIMZIN": s.zero_suppression,
                "DIMTXSTY": s.text_style,
            }),
            None => json!({"name": name, "DIMTXT": null, "DIMTSZ": null, "DIMDEC": null, "DIMZIN": null, "DIMTXSTY": null}),
        })
        .collect();
    json!({
        "entities": entities.into_iter().map(|e| e.3).collect::<Vec<_>>(),
        "layers": layers,
        "text_styles": text_styles,
        "dim_styles": dim_styles,
    })
}

fn round(v: f64) -> f64 {
    let v = (v * 100.0).round() / 100.0;
    // -0.0 would print as "-0.0" and differ from a 0.0 golden.
    if v == 0.0 { 0.0 } else { v }
}

fn pt(p: Vec2) -> Value {
    json!([round(p.x), round(p.y)])
}

fn geom(d: &Drawing, e: &Entity) -> Value {
    match &e.kind {
        EntityKind::Line(l) => {
            let (a, b) = ([round(l.a.x), round(l.a.y)], [round(l.b.x), round(l.b.y)]);
            let (a, b) = if (b[0], b[1]) < (a[0], a[1]) { (b, a) } else { (a, b) };
            json!([a, b])
        }
        EntityKind::Circle(c) => json!({"c": pt(c.center.xy()), "r": round(c.radius)}),
        EntityKind::Arc(a) => {
            json!({"c": pt(a.center.xy()), "r": round(a.radius), "a0": round(a.start.to_degrees()), "a1": round(a.end.to_degrees())})
        }
        EntityKind::Text(t) => json!({
            "at": pt(t.insert.xy()),
            "h": round(t.height),
            "value": t.value,
            "style": t.style,
            "h_align": t.halign,
            "v_align": t.valign,
        }),
        EntityKind::Dimension(dm) => json!({
            "p1": pt(dm.p13.xy()),
            "p2": pt(dm.p14.xy()),
            "at": pt(dm.defpt.xy()),
            "style": dm.style,
            "value": render::dimension_in(d, dm).value,
        }),
        EntityKind::Hatch(h) => json!({
            "pattern": h.pattern,
            "solid": h.solid,
            "loops": h.loops.iter().map(|l| l.vertices.iter().map(|v| pt(v.p)).collect::<Vec<_>>()).collect::<Vec<_>>(),
        }),
        _ => {
            let b = entity_bounds(d, e, 0);
            if b.is_empty() { json!({"bbox": null}) } else { json!({"bbox": [pt(b.min), pt(b.max)]}) }
        }
    }
}

fn updating() -> bool {
    std::env::var("UBOTCAD_GOLDEN").is_ok_and(|v| v == "update")
}

fn golden_path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(file)
}

fn write_out(file: &str, bytes: &[u8]) -> PathBuf {
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    let dir = target.join("golden-out");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("cannot create {}: {e}", dir.display()));
    let path = dir.join(file);
    std::fs::write(&path, bytes).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    path
}

fn pretty(v: &Value) -> Vec<u8> {
    let mut text = serde_json::to_string_pretty(v).unwrap();
    text.push('\n');
    text.into_bytes()
}

/// Compares the snapshot of `d` with `tests/golden/<name>.json`.
#[track_caller]
pub fn assert_golden(name: &str, d: &Drawing) {
    let actual = snapshot(d);
    let path = golden_path(&format!("{name}.json"));
    if updating() {
        std::fs::write(&path, pretty(&actual)).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
        return;
    }
    let expected: Value = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| panic!("golden {name}: {} is not JSON: {e}", path.display())),
        Err(e) => {
            let out = write_out(&format!("{name}.json"), &pretty(&actual));
            panic!("golden {name}: cannot read {}: {e}; actual in {} (UBOTCAD_GOLDEN=update creates it)", path.display(), out.display());
        }
    };
    if let Some(difference) = first_difference(&expected, &actual) {
        write_out(&format!("{name}.json"), &pretty(&actual));
        panic!("golden {name}: {difference}");
    }
}

fn first_difference(expected: &Value, actual: &Value) -> Option<String> {
    let none = Value::Null;
    let list = |v: &Value| v.get("entities").and_then(Value::as_array).cloned().unwrap_or_default();
    let (e, a) = (list(expected), list(actual));
    for i in 0..e.len().max(a.len()) {
        let (x, y) = (e.get(i).unwrap_or(&none), a.get(i).unwrap_or(&none));
        if x != y {
            return Some(format!("entity {i} differs: expected {x}, got {y}"));
        }
    }
    let keys = |v: &Value| v.as_object().map(|m| m.keys().cloned().collect::<BTreeSet<_>>()).unwrap_or_default();
    for key in keys(expected).union(&keys(actual)).filter(|k| *k != "entities") {
        let (x, y) = (expected.get(key).unwrap_or(&none), actual.get(key).unwrap_or(&none));
        if x != y {
            return Some(format!("{key} differs: expected {x}, got {y}"));
        }
    }
    None
}

/// Model space drawn `width` pixels wide on white, fitted to its extents with a 5% margin.
pub fn render_png(d: &Drawing, width: u32) -> Vec<u8> {
    let list = render::build(d, &Space::Model, &Default::default());
    let b: Bounds2 = list.bounds;
    let b = b.expand(0.05 * b.width().max(b.height()));
    let height = if b.width() > 0.0 { ((f64::from(width) * b.height() / b.width()).round() as u32).max(1) } else { width };
    let view = View::fit(&b, width, height, 0.0);
    let options = RasterOptions { background: Rgb(255, 255, 255), hairline: 1.0, px_per_mm: 0.0, antialias: false };
    render::raster::render_png(&list, &view, &options).expect("model space renders")
}

/// Why two PNGs differ, with a picture of the differing pixels when they are the same size.
#[derive(Debug)]
pub struct PngMismatch {
    pub message: String,
    pub diff: Option<Vec<u8>>,
}

const CHANNEL_TOLERANCE: u8 = 32;

/// Passes when at most 0.2% of the pixels differ by more than 32 in any channel.
pub fn compare_png(expected: &[u8], actual: &[u8]) -> Result<(), PngMismatch> {
    let decode = |bytes: &[u8], what: &str| {
        Pixmap::decode_png(bytes).map_err(|e| PngMismatch { message: format!("the {what} PNG does not decode: {e}"), diff: None })
    };
    let (e, a) = (decode(expected, "expected")?, decode(actual, "actual")?);
    if (e.width(), e.height()) != (a.width(), a.height()) {
        return Err(PngMismatch {
            message: format!("size differs: expected {}x{}, got {}x{}", e.width(), e.height(), a.width(), a.height()),
            diff: None,
        });
    }
    let mut diff = Pixmap::new(e.width(), e.height()).expect("a decoded size is valid");
    diff.fill(tiny_skia::Color::WHITE);
    let mut differing = 0usize;
    for ((x, y), d) in e.data().as_chunks::<4>().0.iter().zip(a.data().as_chunks::<4>().0).zip(diff.data_mut().as_chunks_mut::<4>().0) {
        if x.iter().zip(y).any(|(p, q)| p.abs_diff(*q) > CHANNEL_TOLERANCE) {
            differing += 1;
            *d = [255, 0, 0, 255];
        }
    }
    let total = (e.width() as usize) * (e.height() as usize);
    if differing * 1000 <= total * 2 {
        return Ok(());
    }
    Err(PngMismatch {
        message: format!("{differing} of {total} pixels differ ({:.2}%, at most 0.2% may)", differing as f64 * 100.0 / total as f64),
        diff: diff.encode_png().ok(),
    })
}

/// Compares the picture of `d` with `tests/golden/<name>.png`.
#[track_caller]
pub fn assert_golden_png(name: &str, d: &Drawing, width: u32) {
    let actual = render_png(d, width);
    let path = golden_path(&format!("{name}.png"));
    if updating() {
        std::fs::write(&path, &actual).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
        return;
    }
    let expected = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            let out = write_out(&format!("{name}.png"), &actual);
            panic!("golden {name}: cannot read {}: {e}; actual in {} (UBOTCAD_GOLDEN=update creates it)", path.display(), out.display());
        }
    };
    if let Err(m) = compare_png(&expected, &actual) {
        let out = write_out(&format!("{name}.png"), &actual);
        if let Some(diff) = &m.diff {
            write_out(&format!("{name}.diff.png"), diff);
        }
        panic!("golden {name}.png: {}; actual in {}", m.message, out.display());
    }
}

/// A new metric drawing with the `arch.apply` params of `tests/golden/<name>.ops.json` applied.
pub fn run_case(name: &str) -> Session {
    let path = golden_path(&format!("{name}.ops.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let params: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is not JSON: {e}", path.display()));
    let mut s = Session::new();
    s.new_drawing(true);
    apply(&mut s, params);
    s
}
