//! What a batch leaves for pi-core's assistant to find its work by: the region it drew in, in the
//! drawing's registry, and on every object its ops drew a tag with the op's kind and an id.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use cadcraft_doc::{AgentRegion, Drawing, Handle};
use serde::Deserialize;
use serde_json::{Value, json};

use super::ops::Op;
use super::{LIMIT, Made, invalid, tag};
use crate::Result;

const MAX_NAME: usize = 40;
const MAX_LABEL: usize = 80;

/// Region names an [`AgentSummary`] carries at most.
const SUMMARY_REGIONS: usize = 20;

/// The `region` parameter as the caller sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RegionSpec {
    name: String,
    #[serde(default)]
    label: String,
    origin: [f64; 2],
    size: [f64; 2],
}

impl RegionSpec {
    pub(super) fn check(self) -> Result<AgentRegion> {
        let name_ok = !self.name.trim().is_empty() && self.name.chars().count() <= MAX_NAME && !self.name.chars().any(char::is_control);
        if !name_ok {
            return Err(invalid(format!("`region.name` must be 1 to {MAX_NAME} characters on one line")));
        }
        if self.label.chars().count() > MAX_LABEL {
            return Err(invalid(format!("`region.label` must be at most {MAX_LABEL} characters")));
        }
        let in_range = self.origin.iter().chain(&self.size).all(|v| v.is_finite() && v.abs() <= LIMIT);
        if !in_range || self.size.iter().any(|v| *v <= 0.0) {
            return Err(invalid("`region.size` must be two positive numbers"));
        }
        Ok(AgentRegion { name: self.name, label: self.label, origin: self.origin, size: self.size })
    }
}

/// How much of a drawing pi-core's assistant drew.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentSummary {
    pub objects: usize,
    pub regions: Vec<String>,
}

/// Entities carrying PICORE_ARCH xdata (app-name check only, no JSON parse) and the registry's first 20 region names.
pub fn agent_summary(doc: &Drawing) -> AgentSummary {
    AgentSummary {
        objects: doc.model.iter().filter(|e| tag::has_tag(&e.common)).count(),
        regions: doc.agent.regions.iter().take(SUMMARY_REGIONS).map(|r| r.name.clone()).collect(),
    }
}

/// Put `region` in the registry, tag what the batch's non-raw ops drew and give each op's result
/// its object's id. `made` holds one entry per op of `ops`.
pub(super) fn record(doc: &mut Drawing, region: Option<&AgentRegion>, ops: &[Op], made: &mut [Made]) -> Result<()> {
    if let Some(r) = region {
        match doc.agent.regions.iter_mut().find(|known| known.name == r.name) {
            Some(known) => *known = r.clone(),
            None => doc.agent.regions.push(r.clone()),
        }
    }
    let name = region.map(|r| r.name.as_str());
    let mut taken: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut objects: HashSet<(String, String)> = HashSet::new();
    for (op, m) in ops.iter().zip(made.iter_mut()) {
        if matches!(op, Op::Raw(_)) {
            continue;
        }
        let kind = op.name();
        let id = match m.result.get("id").and_then(Value::as_str) {
            Some(id) => id.to_string(),
            None => {
                let ids = taken.entry(kind).or_insert_with(|| tag::ids(doc, kind));
                // Ids are the kind's first letter and a number: `d1`, `t1`, as walls have `w1`.
                let id = tag::new_id(None, kind.get(..1).unwrap_or(kind), ids, kind)?;
                ids.insert(id.clone());
                m.result["id"] = json!(id);
                id
            }
        };
        let mut data = json!({"id": id});
        if let Some(name) = name {
            data["region"] = json!(name);
        }
        let untagged: Vec<Handle> =
            m.handles.iter().copied().filter(|h| doc.entity(*h).is_some_and(|e| tag::read_tag(&e.common).is_none())).collect();
        for h in untagged {
            doc.modify_entity(h, |e| tag::tag(&mut e.common, kind, &data))?;
        }
        objects.insert((kind.to_string(), id));
    }
    let Some(name) = name else { return Ok(()) };
    // By object rather than by the ops' handles: a later op of the batch may have split a wall
    // into new lines, and a wall op also reports the lines it rebuilt of walls drawn before.
    let in_region: Vec<Handle> = doc
        .model
        .iter()
        .filter(|e| {
            tag::read_tag(&e.common)
                .is_some_and(|(kind, data)| data.get("id").and_then(Value::as_str).is_some_and(|id| objects.contains(&(kind, id.to_string()))))
        })
        .map(|e| e.handle)
        .collect();
    for h in in_region {
        doc.modify_entity(h, |e| tag::set_field(&mut e.common, "region", json!(name)))?;
    }
    Ok(())
}
