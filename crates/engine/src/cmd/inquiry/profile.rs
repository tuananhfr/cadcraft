//! `drawing.profile`: a drawing in a few kilobytes, so an agent need not dump it.

use std::collections::{BTreeMap, HashMap};

use cadcraft_doc::{Drawing, Entity, EntityKind, Space};
use serde::Serialize;
use serde_json::{Value, json};

use super::budget::{Budget, READ_LIMIT};
use super::query::{num, point_json, text_parts, truncated};
use crate::cmd::arch::{agent_section, building_section};
use crate::ucs;
use crate::{Result, Session};

const LABELS: usize = 50;
const LABEL_TEXT_CAP: usize = 120;
/// Room for the keys of the six lists and the `dropped` object.
const FRAME: usize = 400;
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
    linetype: String,
    lineweight: String,
}

#[derive(Serialize)]
struct BlockRow {
    name: String,
    inserts: usize,
}

struct Label {
    text: String,
    legacy: Option<&'static str>,
    at: cadcraft_geom::Vec2,
    height: f64,
    count: usize,
}

#[derive(Serialize)]
struct LabelRow {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    legacy: Option<&'static str>,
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
    let (name, inferred) = named_units(insunits, longest_side);
    json!({ "insunits": insunits, "measurement": measurement, "name": name, "inferred": inferred })
}

/// The unit name and whether it was inferred: a unitless drawing reads as millimetres when empty or large enough.
fn named_units(insunits: i64, longest_side: Option<f64>) -> (&'static str, bool) {
    if insunits != 0 {
        return (unit_name(insunits), false);
    }
    match longest_side {
        None => ("mm", true),
        Some(side) if side >= MM_EXTENT => ("mm", true),
        Some(_) => ("unknown", false),
    }
}

/// The drawing's unit name as `drawing.profile` reports it.
pub(crate) fn units_name(d: &Drawing) -> &'static str {
    let ext = d.extents(&Space::Model);
    let longest = (!ext.is_empty()).then(|| ext.width().max(ext.height()));
    named_units(d.header.i64("INSUNITS", 0), longest).0
}

/// The model-space UCS, or `None` in the World.
fn ucs_row(d: &Drawing) -> Option<Value> {
    let f = ucs::current(d, &Space::Model);
    if f.is_world() {
        return None;
    }
    let name = ucs::current_name(d, &Space::Model);
    Some(json!({
        "name": if name.is_empty() { Value::Null } else { json!(name) },
        "origin": point_json(f.origin),
        "angle": num(f.angle.to_degrees()),
    }))
}

/// The xrefs attached to the drawing, with their references in model space and the layouts.
fn xref_rows(d: &Drawing) -> Vec<Value> {
    let mut refs: BTreeMap<&str, usize> = d.blocks.values().filter(|b| b.xref_path.is_some()).map(|b| (b.name.as_str(), 0)).collect();
    if refs.is_empty() {
        return Vec::new();
    }
    let spaces = std::iter::once(d.model.iter()).chain(d.layouts.iter().map(|l| l.entities.iter()));
    for e in spaces.flatten() {
        if let EntityKind::Insert(i) = &e.kind
            && let Some(n) = refs.get_mut(i.block.as_str())
        {
            *n += 1;
        }
    }
    refs.into_iter()
        .filter_map(|(name, references)| {
            let b = d.blocks.get(name)?;
            let mut row = json!({ "name": name, "status": b.xref_status.label(), "references": references });
            // Loaded from a file of the same name, not the saved path: the agent must not take it as the project's sheet.
            if let (Some(found), Some(o)) = (&b.xref_found_at, row.as_object_mut()) {
                o.insert("foundByName".into(), json!(found));
            }
            Some(row)
        })
        .collect()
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
        for t in text_parts(d, e) {
            let label = labels.entry(t.value.clone()).or_insert_with(|| Label {
                text: truncated(&t.value, LABEL_TEXT_CAP),
                legacy: t.legacy,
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
            linetype: l.linetype.clone(),
            lineweight: l.lineweight.name(),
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
    let labels: Vec<LabelRow> = ranked
        .into_iter()
        .map(|l| LabelRow { text: l.text, legacy: l.legacy, at: point_json(l.at), height: num(l.height), count: l.count })
        .collect();

    let layouts: Vec<Value> = std::iter::once(json!({ "name": "Model", "entityCount": d.model.len() }))
        .chain(d.layouts.iter().map(|l| json!({ "name": l.name, "entityCount": l.entities.len() })))
        .collect();
    let mut out = json!({
        "title": st.title,
        "units": units(d, longest),
        "extents": if ext.is_empty() { Value::Null } else { json!([point_json(ext.min), point_json(ext.max)]) },
        "entityCount": d.entity_count(),
        "counts": counts,
    });
    // Before the size of the fixed part is taken, so the lists shrink to leave it room.
    if let (Some(agent), Some(o)) = (agent_section(d), out.as_object_mut()) {
        o.insert("agent".into(), agent);
    }
    if let (Some(building), Some(o)) = (building_section(d), out.as_object_mut()) {
        o.insert("building".into(), building);
    }
    if let (Some(ucs), Some(o)) = (ucs_row(d), out.as_object_mut()) {
        o.insert("ucs".into(), ucs);
    }
    let mut xrefs = xref_rows(d);
    let has_xrefs = !xrefs.is_empty();
    // Capped like the style lists, since the fixed part never shrinks.
    let xrefs_dropped = Budget::new(NAMES_SHARE).fit(&mut xrefs, 0);
    if let (true, Some(o)) = (has_xrefs, out.as_object_mut()) {
        o.insert("xrefs".into(), Value::Array(xrefs));
    }
    let fixed = serde_json::to_string(&out).map_or(0, |t| t.len()).saturating_add(FRAME);
    let mut lists = [
        ("labels", labels.iter().map(|r| json!(r)).collect::<Vec<_>>()),
        ("blocks", blocks.iter().map(|r| json!(r)).collect()),
        ("layouts", layouts),
        ("textStyles", d.text_styles.iter().map(|t| json!(t.name)).collect()),
        ("dimStyles", d.dim_styles.iter().map(|t| json!(t.name)).collect()),
        ("layers", layers.iter().map(|r| json!(r)).collect()),
    ];
    let mut dropped = [0usize; 6];
    for (k, cap) in SHRINK {
        let total = fixed.saturating_add(lists.iter().map(|(_, l)| Budget::size_of(l)).fold(0, usize::saturating_add));
        let (Some((_, list)), Some(n)) = (lists.get_mut(k), dropped.get_mut(k)) else { continue };
        let others = total.saturating_sub(Budget::size_of(list.as_slice()));
        if total > READ_LIMIT {
            *n += match cap {
                Some(share) => Budget::new(share).fit(list, 0),
                None => Budget::new(READ_LIMIT).fit(list, others),
            };
        }
    }
    if let Some(o) = out.as_object_mut() {
        let mut counts = serde_json::Map::new();
        for ((key, list), n) in lists.into_iter().zip(dropped) {
            o.insert(key.into(), Value::Array(list));
            counts.insert(key.into(), json!(n));
        }
        if has_xrefs {
            counts.insert("xrefs".into(), json!(xrefs_dropped));
        }
        o.insert("dropped".into(), Value::Object(counts));
    }
    Ok(out)
}

/// The most of [`READ_LIMIT`] a layout or style list keeps before the layers shrink: a drawing
/// with hundreds of xref-bound styles still lists its layers.
const NAMES_SHARE: usize = READ_LIMIT / 10;

/// The order lists shrink in while the output is too long, by index into the output lists, each
/// to a share of the limit or (`None`) as far as needed: labels, then blocks, then the layout
/// and style lists to a share, then layers, then the layout and style lists again.
const SHRINK: [(usize, Option<usize>); 9] =
    [(0, None), (1, None), (2, Some(NAMES_SHARE)), (3, Some(NAMES_SHARE)), (4, Some(NAMES_SHARE)), (5, None), (2, None), (3, None), (4, None)];
