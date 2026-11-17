//! `drawing.profile`: a drawing in a few kilobytes, so an agent need not dump it.

use std::collections::{BTreeMap, HashMap};

use cadcraft_doc::{Drawing, Entity, EntityKind, Space};
use serde::Serialize;
use serde_json::{Value, json};

use super::budget::{Budget, READ_LIMIT};
use super::query::{num, point_json, text_parts, truncated};
use crate::{Result, Session};

const LABELS: usize = 50;
const LABEL_TEXT_CAP: usize = 120;
/// Room for the keys of the three lists and the `dropped` object.
const FRAME: usize = 200;
/// A unitless drawing whose larger side reaches this is taken to be in millimetres.
const MM_EXTENT: f64 = 1000.0;

#[derive(Serialize)]
struct LayerRow {
    name: String,
    count: usize,
    color: String,
    on: bool,
    frozen: bool,
    locked: bool,
}

#[derive(Serialize)]
struct BlockRow {
    name: String,
    inserts: usize,
}

struct Label {
    text: String,
    at: cadcraft_geom::Vec2,
    height: f64,
    count: usize,
}

#[derive(Serialize)]
struct LabelRow {
    text: String,
    at: Value,
    height: Value,
    count: usize,
}

fn unit_name(insunits: i64) -> &'static str {
    match insunits {
        1 => "in",
        2 => "ft",
        3 => "mi",
        4 => "mm",
        5 => "cm",
        6 => "m",
        7 => "km",
        8 => "microinch",
        9 => "mil",
        10 => "yd",
        11 => "angstrom",
        12 => "nm",
        13 => "micron",
        14 => "dm",
        15 => "dam",
        16 => "hm",
        17 => "gm",
        18 => "au",
        19 => "ly",
        20 => "pc",
        _ => "unknown",
    }
}

fn units(d: &Drawing, longest_side: Option<f64>) -> Value {
    let insunits = d.header.i64("INSUNITS", 0);
    let measurement = d.header.i64("MEASUREMENT", 1);
    let (name, inferred) = if insunits == 0 {
        match longest_side {
            None => ("mm", true),
            Some(side) if side >= MM_EXTENT => ("mm", true),
            Some(_) => ("unknown", false),
        }
    } else {
        (unit_name(insunits), false)
    };
    json!({ "insunits": insunits, "measurement": measurement, "name": name, "inferred": inferred })
}

fn color_name(c: cadcraft_color::Color) -> String {
    match c {
        cadcraft_color::Color::Index(i) => i.to_string(),
        other => other.name(),
    }
}

pub(super) fn run(s: &mut Session, _p: &Value) -> Result<Value> {
    let st = s.state()?;
    let d = &st.doc;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_layer: HashMap<String, usize> = HashMap::new();
    let mut inserts: HashMap<String, usize> = HashMap::new();
    let mut labels: HashMap<String, Label> = HashMap::new();
    let mut scan = |e: &Entity, in_model: bool| {
        if in_model {
            *counts.entry(e.kind.type_name()).or_default() += 1;
        }
        *by_layer.entry(e.common.layer.clone()).or_default() += 1;
        if let EntityKind::Insert(i) = &e.kind {
            *inserts.entry(i.block.clone()).or_default() += 1;
        }
        for t in text_parts(e) {
            let label = labels.entry(t.value.clone()).or_insert_with(|| Label {
                text: truncated(&t.value, LABEL_TEXT_CAP),
                at: t.at.xy(),
                height: t.height,
                count: 0,
            });
            label.count += 1;
            if t.height > label.height {
                label.height = t.height;
                label.at = t.at.xy();
            }
        }
    };
    d.model.iter().for_each(|e| scan(e, true));
    d.layouts.iter().for_each(|l| l.entities.iter().for_each(|e| scan(e, false)));

    let ext = d.extents(&Space::Model);
    let longest = (!ext.is_empty()).then(|| ext.width().max(ext.height()));

    let mut layers: Vec<LayerRow> = d
        .layers
        .iter()
        .map(|l| LayerRow {
            name: l.name.clone(),
            count: by_layer.get(l.name.as_str()).copied().unwrap_or(0),
            color: color_name(l.color),
            on: l.on,
            frozen: l.frozen,
            locked: l.locked,
        })
        .collect();
    layers.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    let mut blocks: Vec<BlockRow> = d
        .blocks
        .keys()
        .filter(|k| !k.starts_with('*'))
        .map(|k| BlockRow { name: k.clone(), inserts: inserts.get(k.as_str()).copied().unwrap_or(0) })
        .collect();
    blocks.sort_by(|a, b| b.inserts.cmp(&a.inserts).then_with(|| a.name.cmp(&b.name)));
    let mut ranked: Vec<Label> = labels.into_values().collect();
    ranked.sort_by(|a, b| b.height.total_cmp(&a.height).then_with(|| a.text.cmp(&b.text)));
    ranked.truncate(LABELS);
    let mut labels: Vec<LabelRow> =
        ranked.into_iter().map(|l| LabelRow { text: l.text, at: point_json(l.at), height: num(l.height), count: l.count }).collect();

    let layouts: Vec<Value> = std::iter::once(json!({ "name": "Model", "entityCount": d.model.len() }))
        .chain(d.layouts.iter().map(|l| json!({ "name": l.name, "entityCount": l.entities.len() })))
        .collect();
    let mut out = json!({
        "title": st.title,
        "units": units(d, longest),
        "extents": if ext.is_empty() { Value::Null } else { json!([point_json(ext.min), point_json(ext.max)]) },
        "entityCount": d.entity_count(),
        "counts": counts,
        "layouts": layouts,
        "textStyles": d.text_styles.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        "dimStyles": d.dim_styles.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
    });
    let fixed = serde_json::to_string(&out).map_or(0, |t| t.len()).saturating_add(FRAME);

    // Labels shrink first, then blocks, then layers.
    let budget = Budget::new(READ_LIMIT);
    let dropped_labels = budget.fit(&mut labels, fixed + Budget::size_of(&blocks) + Budget::size_of(&layers));
    let dropped_blocks = budget.fit(&mut blocks, fixed + Budget::size_of(&labels) + Budget::size_of(&layers));
    let dropped_layers = budget.fit(&mut layers, fixed + Budget::size_of(&labels) + Budget::size_of(&blocks));
    if let Some(o) = out.as_object_mut() {
        o.insert("layers".into(), json!(layers));
        o.insert("blocks".into(), json!(blocks));
        o.insert("labels".into(), json!(labels));
        o.insert("dropped".into(), json!({ "layers": dropped_layers, "blocks": dropped_blocks, "labels": dropped_labels }));
    }
    Ok(out)
}
