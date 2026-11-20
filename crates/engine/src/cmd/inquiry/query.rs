//! `drawing.query`: grep over a drawing's entities, counted or listed a page at a time.

use std::borrow::Cow;
use std::collections::BTreeMap;

use cadcraft_doc::{Drawing, Entity, EntityKind, Space};
use cadcraft_geom::{Bounds2, Vec2, Vec3};
use serde_json::{Value, json};

use super::budget::{Budget, READ_LIMIT};
use super::leaves::{Leaf, leaves};
use super::readable::{Readable, dimension_text, readable, readable_mtext};
use crate::cmd::arch::names::{TagRef, tag_ref};
use crate::cmd::qselect::wildcard;
use crate::cmd::{bad, point_value};
use crate::{Result, Session};

const CMD: &str = "drawing.query";
pub(super) const PARAMS: &str = "{type?: name | [names], layer?, block? (exact or */? wildcard), text? (case-insensitive contains), window?: [[x,y],[x,y]] (crossing), tag?: {kind?, id?, region?} (objects drawn by arch.apply whose tag has each given value), blocks?: bool (also the objects inside block references and loaded xrefs, each on its own layer, layer 0 taking the reference's), layout? (default Model), mode?: \"count\" (default) | \"list\", group_by?: layer|type|block (count mode), limit? (default 100, max 500), cursor? (the previous page's next)} → count: {total, groups}; list: {total, items: [{handle, type, layer, bbox, text?, block?, tag?: {kind, id, name?, region?}, in?: [insert handles, outermost first; the handle then selects nothing]}], next}; with blocks: also blocks: true, and truncated: true when 200,000 objects were visited. Never full geometry; a page ends early before 20,000 bytes";
/// How many objects `blocks: true` visits at most.
const VISIT_BUDGET: usize = 200_000;
const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 500;
const TEXT_CAP: usize = 1000;
/// Room for the keys around a list: `{"total":…,"items":…,"next":"…"}`.
const FRAME: usize = 100;

/// One readable string of an entity, with where it sits and how tall it is.
pub(super) struct TextPart {
    /// Decoded from a legacy Vietnamese encoding when its font reads one.
    pub value: String,
    /// As stored (MTEXT formatting removed).
    pub raw: String,
    pub legacy: Option<&'static str>,
    pub at: Vec3,
    pub height: f64,
}

impl TextPart {
    /// Whether the readable or the stored text holds `needle`, which is in lower case.
    fn contains(&self, needle: &str) -> bool {
        self.value.to_lowercase().contains(needle) || self.raw.to_lowercase().contains(needle)
    }
}

/// The readable texts of TEXT, MTEXT, multileaders and block attributes, as `texts` reads them.
pub(super) fn text_parts(d: &Drawing, e: &Entity) -> Vec<TextPart> {
    let mut v = Vec::new();
    let mut push = |r: Readable, raw: &str, at: Vec3, height: f64| {
        let value = r.text.trim().to_string();
        if !value.is_empty() {
            v.push(TextPart { value, raw: raw.trim().to_string(), legacy: r.legacy, at, height });
        }
    };
    match &e.kind {
        EntityKind::Text(t) => push(readable(d, &t.value, Some(&t.style)), &t.value, t.insert, t.height),
        EntityKind::MText(t) => {
            push(readable_mtext(d, &t.contents, Some(&t.style)), &cadcraft_fonts::plain_mtext(&t.contents), t.insert, t.height);
        }
        EntityKind::MLeader(m) => {
            if let Some(t) = &m.text {
                push(readable_mtext(d, &t.contents, Some(&t.style)), &cadcraft_fonts::plain_mtext(&t.contents), t.insert, t.height);
            }
        }
        EntityKind::Insert(i) => {
            for a in i.attribs.iter().filter(|a| !a.invisible) {
                push(readable(d, &a.text.value, Some(&a.text.style)), &a.text.value, a.text.insert, a.text.height);
            }
        }
        _ => {}
    }
    v
}

/// What `drawing.query` reads as text: [`text_parts`], and the value a dimension shows.
fn query_parts(d: &Drawing, e: &Entity) -> Vec<TextPart> {
    match &e.kind {
        EntityKind::Dimension(dm) => dimension_text(d, dm)
            .map(|value| TextPart { raw: value.clone(), value, legacy: None, at: dm.text_mid, height: 0.0 })
            .into_iter()
            .collect(),
        _ => text_parts(d, e),
    }
}

/// Coordinates to three decimals: enough for drawing units, and short.
pub(super) fn num(v: f64) -> Value {
    if v.is_finite() { json!((v * 1000.0).round() / 1000.0) } else { Value::Null }
}

pub(super) fn point_json(p: Vec2) -> Value {
    json!([num(p.x), num(p.y)])
}

fn bbox_json(b: &Bounds2) -> Value {
    if b.is_empty() { Value::Null } else { json!([point_json(b.min), point_json(b.max)]) }
}

pub(super) fn truncated(s: &str, cap: usize) -> String {
    if s.chars().count() <= cap { s.to_string() } else { format!("{}…", s.chars().take(cap).collect::<String>()) }
}

fn string_list(p: &Value, key: &str) -> Result<Vec<String>> {
    match p.get(key).filter(|v| !v.is_null()) {
        None => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(vec![s.to_lowercase()]),
        Some(Value::Array(a)) => {
            a.iter().map(|v| v.as_str().map(str::to_lowercase).ok_or_else(|| bad(CMD, format!("`{key}` must hold names")))).collect()
        }
        Some(_) => Err(bad(CMD, format!("`{key}` must be a name or a list of names"))),
    }
}

fn string_param(p: &Value, key: &str) -> Result<Option<String>> {
    p.get(key)
        .filter(|v| !v.is_null())
        .map(|v| v.as_str().map(str::to_string).ok_or_else(|| bad(CMD, format!("`{key}` must be a string"))))
        .transpose()
}

/// The `tag` filter: each given field equals that field of the object's arch tag.
#[derive(Default)]
struct TagFilter {
    kind: Option<String>,
    id: Option<String>,
    region: Option<String>,
}

impl TagFilter {
    fn parse(p: &Value) -> Result<Option<Self>> {
        let Some(v) = p.get("tag").filter(|v| !v.is_null()) else { return Ok(None) };
        let Value::Object(fields) = v else { return Err(bad(CMD, "`tag` must be an object {kind?, id?, region?}")) };
        let mut f = Self::default();
        for (key, value) in fields {
            let slot = match key.as_str() {
                "kind" => &mut f.kind,
                "id" => &mut f.id,
                "region" => &mut f.region,
                other => return Err(bad(CMD, format!("`tag` takes kind, id and region, not `{other}`"))),
            };
            *slot = Some(value.as_str().map(str::to_string).ok_or_else(|| bad(CMD, format!("`tag.{key}` must be a string")))?);
        }
        Ok(Some(f))
    }

    fn matches(&self, t: &TagRef) -> bool {
        self.kind.as_ref().is_none_or(|k| *k == t.kind)
            && self.id.as_ref().is_none_or(|id| *id == t.id)
            && self.region.as_ref().is_none_or(|r| t.region.as_ref() == Some(r))
    }
}

struct Filter {
    types: Vec<String>,
    layer: Option<String>,
    block: Option<String>,
    text: Option<String>,
    window: Option<Bounds2>,
    tag: Option<TagFilter>,
}

impl Filter {
    fn parse(p: &Value) -> Result<Self> {
        let window = p
            .get("window")
            .filter(|v| !v.is_null())
            .map(|w| {
                let corners: Option<Vec<Vec2>> = w.as_array().filter(|a| a.len() == 2).and_then(|a| a.iter().map(point_value).collect());
                match corners.as_deref() {
                    Some([a, b]) => Ok(Bounds2::new(*a, *b)),
                    _ => Err(bad(CMD, "`window` must be two corner points [[x0, y0], [x1, y1]]")),
                }
            })
            .transpose()?;
        Ok(Self {
            types: string_list(p, "type")?,
            layer: string_param(p, "layer")?,
            block: string_param(p, "block")?,
            text: string_param(p, "text")?.map(|t| t.to_lowercase()),
            window,
            tag: TagFilter::parse(p)?,
        })
    }

    fn matches(&self, d: &Drawing, e: &Entity, layer: &str, tol: f64) -> bool {
        if !self.types.is_empty() {
            let (n, x) = (e.kind.type_name().to_lowercase(), e.kind.dxf_name().to_lowercase());
            if !self.types.iter().any(|t| *t == n || *t == x) {
                return false;
            }
        }
        if self.layer.as_ref().is_some_and(|l| !wildcard(l, layer)) {
            return false;
        }
        if let Some(t) = &self.tag
            && !tag_ref(e).is_some_and(|r| t.matches(&r))
        {
            return false;
        }
        if let Some(b) = &self.block {
            match &e.kind {
                EntityKind::Insert(i) if wildcard(b, &i.block) => {}
                _ => return false,
            }
        }
        if let Some(t) = &self.text
            && !query_parts(d, e).iter().any(|p| p.contains(t))
        {
            return false;
        }
        self.window.as_ref().is_none_or(|w| crate::select::in_window(d, e, None, w, true, tol))
    }
}

fn space_of(d: &Drawing, p: &Value) -> Result<Space> {
    let Some(name) = string_param(p, "layout")? else { return Ok(Space::Model) };
    if name.eq_ignore_ascii_case("model") {
        return Ok(Space::Model);
    }
    d.layout(&name).map(|l| Space::Paper(l.name.clone())).ok_or_else(|| bad(CMD, format!("unknown layout `{name}`")))
}

fn blocks_of(p: &Value) -> Result<bool> {
    match p.get("blocks").filter(|v| !v.is_null()) {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| bad(CMD, "`blocks` must be true or false")),
    }
}

fn limit_of(p: &Value) -> Result<usize> {
    match p.get("limit").filter(|v| !v.is_null()) {
        None => Ok(DEFAULT_LIMIT),
        Some(v) => {
            v.as_u64().map(|n| usize::try_from(n).unwrap_or(MAX_LIMIT).clamp(1, MAX_LIMIT)).ok_or_else(|| bad(CMD, "`limit` must be a whole number"))
        }
    }
}

fn cursor_of(p: &Value) -> Result<usize> {
    match p.get("cursor").filter(|v| !v.is_null()) {
        None => Ok(0),
        Some(v) => v.as_str().and_then(|s| s.parse().ok()).ok_or_else(|| bad(CMD, "`cursor` must be the `next` of a previous page")),
    }
}

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let filter = Filter::parse(p)?;
    let list = match string_param(p, "mode")?.as_deref() {
        None | Some("count") => false,
        Some("list") => true,
        Some(other) => return Err(bad(CMD, format!("`mode` must be \"count\" or \"list\", not `{other}`"))),
    };
    let group_by = string_param(p, "group_by")?;
    if let Some(g) = &group_by
        && !matches!(g.as_str(), "layer" | "type" | "block")
    {
        return Err(bad(CMD, format!("`group_by` must be layer, type or block, not `{g}`")));
    }
    let (limit, cursor, blocks) = (limit_of(p)?, cursor_of(p)?, blocks_of(p)?);
    let st = s.state()?;
    let d = &st.doc;
    let space = space_of(d, p)?;
    let tol = filter.window.as_ref().map_or(0.0, crate::select::window_tol);
    let Some(store) = d.space(&space) else { return Err(bad(CMD, "no such layout")) };
    let mut found: Vec<Leaf> = Vec::new();
    let mut budget = VISIT_BUDGET;
    if blocks {
        leaves(d, store, &mut budget, &mut |leaf| {
            if filter.matches(d, &leaf.entity, &leaf.layer, tol) {
                found.push(leaf);
            }
        });
    } else {
        let top = store.iter().filter(|e| filter.matches(d, e, &e.common.layer, tol));
        found.extend(top.map(|e| Leaf { entity: Cow::Borrowed(&**e), path: Vec::new(), layer: e.common.layer.clone() }));
    }
    let mut out = if list { list_page(d, &found, limit, cursor) } else { count_groups(&found, group_by.as_deref()) };
    if blocks && let Some(o) = out.as_object_mut() {
        o.insert("blocks".into(), json!(true));
        if budget == 0 {
            o.insert("truncated".into(), json!(true));
        }
    }
    Ok(out)
}

fn count_groups(found: &[Leaf], group_by: Option<&str>) -> Value {
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    if let Some(by) = group_by {
        for leaf in found {
            let key = match (by, &leaf.entity.kind) {
                ("layer", _) => leaf.layer.clone(),
                ("type", k) => k.type_name().to_string(),
                (_, EntityKind::Insert(i)) => i.block.clone(),
                _ => "(none)".to_string(),
            };
            *groups.entry(key).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = groups.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let dropped = Budget::new(READ_LIMIT).fit(&mut ranked, FRAME);
    let map: serde_json::Map<String, Value> = ranked.into_iter().map(|(k, n)| (k, json!(n))).collect();
    let mut out = json!({ "total": found.len(), "groups": map });
    if dropped > 0
        && let Some(o) = out.as_object_mut()
    {
        o.insert("dropped".into(), json!(dropped));
    }
    out
}

fn item(d: &Drawing, leaf: &Leaf) -> Value {
    let e = &*leaf.entity;
    let mut v = json!({
        "handle": e.handle.hex(),
        "type": e.kind.type_name(),
        "layer": leaf.layer,
        "bbox": bbox_json(&cadcraft_doc::entity_bounds(d, e, 0)),
    });
    let parts = query_parts(d, e);
    let text = parts.iter().map(|t| t.value.as_str()).collect::<Vec<_>>().join(" | ");
    if let Some(o) = v.as_object_mut() {
        if !text.is_empty() {
            o.insert("text".into(), json!(truncated(&text, TEXT_CAP)));
        }
        if let Some(legacy) = parts.iter().find_map(|t| t.legacy) {
            o.insert("legacy".into(), json!(legacy));
        }
        if let EntityKind::Insert(i) = &e.kind {
            o.insert("block".into(), json!(i.block));
        }
        if let Some(t) = tag_ref(e) {
            o.insert("tag".into(), tag_json(&t));
        }
        if !leaf.path.is_empty() {
            o.insert("in".into(), json!(leaf.path.iter().map(|h| h.hex()).collect::<Vec<_>>()));
        }
    }
    v
}

fn tag_json(t: &TagRef) -> Value {
    let mut v = json!({ "kind": t.kind });
    // Wall fills carry no id.
    if !t.id.is_empty() {
        v["id"] = json!(t.id);
    }
    if let Some(name) = &t.name {
        v["name"] = json!(name);
    }
    if let Some(region) = &t.region {
        v["region"] = json!(region);
    }
    v
}

fn list_page(d: &Drawing, found: &[Leaf], limit: usize, cursor: usize) -> Value {
    let mut items: Vec<Value> = found.iter().skip(cursor).take(limit).map(|leaf| item(d, leaf)).collect();
    Budget::new(READ_LIMIT).fit(&mut items, FRAME);
    let end = cursor.saturating_add(items.len());
    let next = (end < found.len()).then(|| end.to_string());
    json!({ "total": found.len(), "items": items, "next": next })
}
