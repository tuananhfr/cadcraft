//! `takeoff.selection`: what a set of objects measures, layer by layer — the lengths of their
//! curves, the areas of what is closed, the blocks by the name a user knows them by (a dynamic
//! block's own name, not its anonymous copy) — in drawing units with the factor to metres, so a
//! cost estimate can check a quantity against the drawing. No cap on the number of objects.

use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, dynblock};
use serde::Serialize;
use serde_json::{Value, json};

use super::kind_area;
use crate::cmd::bad;
use crate::cmd::curves::Chain;
use crate::{Result, Session};

const CMD: &str = "takeoff.selection";
pub(super) const PARAMS: &str = "{handles?: [hex]} | {layer, space?: current (default) | model | <layout>} | {} (the current selection), objects?: bool (default false: \
                                 also `handles`, every object measured) → \
                                 {units, factor (metres per drawing unit; null when the unit is unknown), objects, layers: [{layer, objects, \
                                 length, area, closed}], total: {objects, length, area, closed}, blocks: [{name, count}] (dynamic blocks by \
                                 their own name; arrays count each copy), unmeasured: [{type, count}], missing: [hex]}: lengths and areas in \
                                 drawing units; hatches and regions give an area, closed curves a length and an area, open curves a length";

#[derive(Default, Serialize)]
struct Row {
    layer: String,
    objects: usize,
    length: f64,
    area: f64,
    /// Objects that gave an area.
    closed: usize,
}

/// Metres in one drawing unit, for the unit names `drawing.profile` reports.
pub(crate) fn metres_per_unit(name: &str) -> Option<f64> {
    Some(match name {
        "mm" => 0.001,
        "cm" => 0.01,
        "dm" => 0.1,
        "m" => 1.0,
        "dam" => 10.0,
        "hm" => 100.0,
        "km" => 1000.0,
        "in" => 0.0254,
        "ft" => 0.3048,
        "yd" => 0.9144,
        "mi" => 1609.344,
        _ => return None,
    })
}

/// `(length, area)` of one object: `None` when it is neither a curve nor a closed shape.
fn measure(e: &Entity) -> Option<(f64, Option<f64>)> {
    match &e.kind {
        EntityKind::Hatch(_) | EntityKind::Region(_) => kind_area(&e.kind).map(|(a, _)| (0.0, Some(a.abs()))),
        EntityKind::Circle(_) => kind_area(&e.kind).map(|(a, p)| (p, Some(a))),
        EntityKind::LwPolyline(pl) => {
            let len = Chain::of(&e.kind).map_or(0.0, |c| c.len());
            let area = if pl.closed { kind_area(&e.kind).map(|(a, _)| a) } else { None };
            Some((len, area))
        }
        EntityKind::Ellipse(_) => {
            let len = Chain::of(&e.kind)?.len();
            Some((len, kind_area(&e.kind).map(|(a, _)| a)))
        }
        k => Chain::of(k).map(|c| (c.len(), None)),
    }
}

fn space_named(d: &Drawing, name: &str, current: cadcraft_doc::Space) -> Result<cadcraft_doc::Space> {
    if name.eq_ignore_ascii_case("current") {
        return Ok(current);
    }
    if name.eq_ignore_ascii_case("model") {
        return Ok(cadcraft_doc::Space::Model);
    }
    d.layout(name).map(|l| cadcraft_doc::Space::Paper(l.name.clone())).ok_or_else(|| bad(CMD, format!("no layout `{name}`")))
}

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let given = |k: &str| p.get(k).filter(|v| !v.is_null());
    let text = |k: &str| -> Result<Option<String>> {
        given(k).map(|v| v.as_str().map(str::to_owned).ok_or_else(|| bad(CMD, format!("`{k}` must be a string")))).transpose()
    };
    let layer = text("layer")?;
    let space = text("space")?;
    let listed = given("objects").map_or(Ok(false), |v| v.as_bool().ok_or_else(|| bad(CMD, "`objects` must be true or false")))?;
    if layer.is_some() && given("handles").is_some() {
        return Err(bad(CMD, "give `handles` or `layer`, not both"));
    }
    let current = s.space();
    let d = s.doc()?;
    let mut missing: Vec<String> = Vec::new();
    let objects: Vec<&Entity> = match &layer {
        Some(layer) => {
            let sp = space.as_deref().map_or(Ok(current.clone()), |n| space_named(d, n, current.clone()))?;
            d.space(&sp).map(|st| st.iter().filter(|e| e.common.layer.eq_ignore_ascii_case(layer)).map(|e| &**e).collect()).unwrap_or_default()
        }
        None => {
            let hs: Vec<Handle> = crate::cmd::targets(s, p)?;
            let mut seen = std::collections::HashSet::new();
            hs.into_iter()
                .filter(|h| seen.insert(*h))
                .filter_map(|h| {
                    let e = d.entity(h).map(|a| &**a);
                    if e.is_none() {
                        missing.push(h.hex());
                    }
                    e
                })
                .collect()
        }
    };
    let mut layers: BTreeMap<String, Row> = BTreeMap::new();
    let mut blocks: BTreeMap<String, u64> = BTreeMap::new();
    let mut unmeasured: BTreeMap<&'static str, usize> = BTreeMap::new();
    for e in &objects {
        let row = layers.entry(e.common.layer.clone()).or_insert_with(|| Row { layer: e.common.layer.clone(), ..Row::default() });
        row.objects += 1;
        if let EntityKind::Insert(ins) = &e.kind {
            let name = dynblock::effective_name(d, e.handle).unwrap_or_else(|| ins.block.clone());
            let copies = u64::from(ins.cols.max(1)) * u64::from(ins.rows.max(1));
            *blocks.entry(name).or_default() += copies;
            continue;
        }
        match measure(e) {
            Some((len, area)) => {
                row.length += len;
                if let Some(a) = area.filter(|a| a.is_finite()) {
                    row.area += a;
                    row.closed += 1;
                }
            }
            None => *unmeasured.entry(e.kind.type_name()).or_default() += 1,
        }
    }
    let layers: Vec<Row> = layers.into_values().collect();
    let total = layers.iter().fold(Row::default(), |mut t, r| {
        t.objects += r.objects;
        t.length += r.length;
        t.area += r.area;
        t.closed += r.closed;
        t
    });
    let mut blocks: Vec<(String, u64)> = blocks.into_iter().collect();
    blocks.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let units = super::profile::units_name(d);
    let mut reply = json!({
        "units": units,
        "factor": metres_per_unit(units),
        "objects": total.objects,
        "layers": layers,
        "total": { "objects": total.objects, "length": total.length, "area": total.area, "closed": total.closed },
        "blocks": blocks.into_iter().map(|(name, count)| json!({ "name": name, "count": count })).collect::<Vec<_>>(),
        "unmeasured": unmeasured.into_iter().map(|(ty, count)| json!({ "type": ty, "count": count })).collect::<Vec<_>>(),
        "missing": missing,
    });
    if listed {
        // The objects measured, for a quantity line's evidence: which ones this figure is.
        reply["handles"] = json!(objects.iter().map(|e| e.handle.hex()).collect::<Vec<_>>());
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn measures_lengths_areas_and_blocks_by_layer() {
        let mut s = Session::new();
        s.execute("layer.new", &json!({ "name": "TUONG", "current": true })).unwrap();
        s.execute("line", &json!({ "points": [[0, 0], [3000, 0]] })).unwrap();
        s.execute("pline", &json!({ "vertices": [[0, 0], [2000, 0], [2000, 1000], [0, 1000]], "closed": true })).unwrap();
        s.execute("layer.new", &json!({ "name": "COT", "current": true })).unwrap();
        s.execute("line", &json!({ "points": [[0, 0], [10, 10]] })).unwrap();
        s.execute("selectall", &json!({})).unwrap();
        let all = s.selection();
        s.execute("select", &json!({ "clear": true })).unwrap();
        let r = s.execute("takeoff.selection", &json!({ "layer": "tuong" })).unwrap();
        assert_eq!(r["objects"], 2);
        let tuong = &r["layers"][0];
        assert_eq!(tuong["layer"], "TUONG");
        assert!((tuong["length"].as_f64().unwrap() - 9000.0).abs() < 1e-6, "{r}");
        assert!((tuong["area"].as_f64().unwrap() - 2_000_000.0).abs() < 1e-6, "{r}");
        assert_eq!(tuong["closed"], 1);
        let hex: Vec<String> = all.iter().map(|h| h.hex()).chain(["FFFFF".to_owned()]).collect();
        let r = s.execute("takeoff.selection", &json!({ "handles": hex })).unwrap();
        assert_eq!(r["objects"], 3);
        assert_eq!(r["missing"], json!(["FFFFF"]));
        assert!(r.get("handles").is_none());
        let r = s.execute("takeoff.selection", &json!({ "layer": "tuong", "objects": true })).unwrap();
        assert_eq!(r["handles"].as_array().map(Vec::len), Some(2), "{r}");
        // A new drawing is in inches until INSUNITS says otherwise.
        assert_eq!(r["units"], "in");
        assert_eq!(r["factor"], 0.0254);
    }
}
