//! Drafting symbols (design §4.5): the standard's block for a kind of symbol, with its attributes
//! filled from the symbol's fields, when the drawing has that block; else a built-in drawing. The
//! `block` op inserts any block the drawing has the same way. Every entity of a symbol is tagged
//! `symbol`, so later batches and checks find it again.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{Block, Drawing, EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::{Build, Ctx, LIMIT, Role, invalid, layers, ops, tag};
use crate::Result;
use crate::cmd::blocks;

pub(crate) const KIND: &str = "symbol";

/// The tag field naming the opening a door or window tag belongs to.
pub(crate) const OF: &str = "of";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SymbolKind {
    DoorTag,
    WindowTag,
    Level,
    North,
    ViewTitle,
    /// One head of a section mark; the whole mark is tagged `section`.
    SectionHead,
    Elevation,
    Detail,
    /// A door or window schedule: a TABLE, never a block.
    Schedule,
    /// A block the `block` op inserts by name; never built in.
    Block,
}

impl SymbolKind {
    /// The kind's value in the tag's `symbol` field.
    pub(crate) fn name(self) -> &'static str {
        match self {
            SymbolKind::DoorTag => "door_tag",
            SymbolKind::WindowTag => "window_tag",
            SymbolKind::Level => "level",
            SymbolKind::North => "north",
            SymbolKind::ViewTitle => "view_title",
            SymbolKind::SectionHead => "section",
            SymbolKind::Elevation => "elevation",
            SymbolKind::Detail => "detail",
            SymbolKind::Schedule => "schedule",
            SymbolKind::Block => "block",
        }
    }

    /// The kind's key in the standard's `symbols`.
    fn key(self) -> &'static str {
        match self {
            SymbolKind::SectionHead => "section_head",
            kind => kind.name(),
        }
    }
}

/// Draw a symbol of `kind` at `at`, turned by `rotation` (radians), as [`draw`] does. The symbol
/// takes the caller's `id` as [`claim`] gives it; returns that id and the symbol's objects.
pub(crate) fn place(
    cx: &mut Ctx,
    kind: SymbolKind,
    at: Vec2,
    rotation: f64,
    fields: &[(&str, String)],
    id: Option<&str>,
    builtin: impl FnOnce(&mut Ctx) -> Result<Vec<Handle>>,
) -> Result<(String, Vec<Handle>)> {
    let id = claim(cx, id)?;
    let made = draw(cx, kind, at, rotation, fields, builtin)?;
    mark(cx, kind, &id, &made)?;
    Ok((id, made))
}

/// The id of a new symbol: the caller's, refused when another symbol has it, else the first free
/// `s<n>`.
pub(crate) fn claim(cx: &Ctx, id: Option<&str>) -> Result<String> {
    tag::new_id(id, "s", &tag::ids(cx.doc, KIND), KIND)
}

/// Draw one part of a symbol of `kind` at `at`, turned by `rotation` (radians): an INSERT of the
/// standard's block on the symbol layer, scaled to the plot scale unless its entry says
/// `scaled: false`, whose attributes take `fields` through the entry's `attributes` map; else
/// what `builtin` draws, with `SYMBOL_BUILTIN` when the standard named a block the drawing lacks.
pub(crate) fn draw(
    cx: &mut Ctx,
    kind: SymbolKind,
    at: Vec2,
    rotation: f64,
    fields: &[(&str, String)],
    builtin: impl FnOnce(&mut Ctx) -> Result<Vec<Handle>>,
) -> Result<Vec<Handle>> {
    let entry = cx.standard.and_then(|s| s.symbols.get(kind.key()));
    let block = entry.and_then(|e| cx.doc.block(&e.block).cloned());
    let made = match (entry, block) {
        (Some(entry), Some(blk)) => {
            let mut values = Map::new();
            for (field, value) in fields {
                if let Some(attribute) = entry.attributes.get(*field) {
                    values.insert(attribute.clone(), json!(value));
                }
            }
            vec![insert(cx, &blk, at, entry.scaled.unwrap_or(true), rotation, &values)?]
        }
        (Some(entry), None) => {
            let message = format!("block `{}` the standard names for {} is not in the drawing; a built-in one was drawn", entry.block, kind.key());
            // A symbol drawn in parts (a section's two heads) says it once.
            if !cx.warnings.iter().any(|w| w.op == cx.op && w.code == "SYMBOL_BUILTIN" && w.message == message) {
                cx.warn("SYMBOL_BUILTIN", message);
            }
            builtin(cx)?
        }
        (None, _) => builtin(cx)?,
    };
    Ok(made)
}

/// An INSERT of `blk` at `at` on the symbol layer, at the plot scale when `scaled` (else at 1),
/// turned by `rotation` (radians), its attributes taking `values` by tag.
fn insert(cx: &mut Ctx, blk: &Block, at: Vec2, scaled: bool, rotation: f64, values: &Map<String, Value>) -> Result<Handle> {
    let factor = if scaled { cx.scale.size(1.0) } else { 1.0 };
    let reference = blocks::reference(blk, at, Vec2::new(factor, factor), rotation, None, values);
    cx.add(Role::Symbol, EntityKind::Insert(reference))
}

impl Build for ops::Block {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let degrees = self.rotation.unwrap_or(0.0);
        if !(degrees.is_finite() && degrees.abs() <= LIMIT) {
            return Err(invalid("`rotation` must be a finite number of degrees"));
        }
        // pi-core's `standard.apply` copies the standard's blocks into the drawing before the batch.
        let name = self.name.trim();
        let blk = cx.doc.block(name).cloned().ok_or_else(|| invalid(format!("there is no block `{name}` in the drawing or the standard")))?;
        let layer = match self.layer.as_deref() {
            Some(l) if layers::valid_name(l) => Some(cx.layers.with(Role::Symbol, l.trim())),
            Some(l) => return Err(invalid(format!("`layer`: {l:?} is not a valid layer name"))),
            None => None,
        };
        let id = claim(cx, self.id.as_deref())?;
        let values: Map<String, Value> = self.attributes.iter().map(|(t, v)| (t.clone(), json!(v))).collect();
        let (scaled, rotation) = (self.scaled.unwrap_or(true), degrees.to_radians());
        let h = match &layer {
            Some(on) => insert(&mut cx.on_layers(on), &blk, at, scaled, rotation, &values)?,
            None => insert(cx, &blk, at, scaled, rotation, &values)?,
        };
        mark(cx, SymbolKind::Block, &id, &[h])?;
        cx.doc.modify_entity(h, |e| tag::set_field(&mut e.common, "block", json!(blk.name)))?;
        let unknown = unknown_tags(&blk, &self.attributes);
        if !unknown.is_empty() {
            let (noun, what) = if unknown.len() == 1 { ("attribute", "its value was") } else { ("attributes", "their values were") };
            let list = unknown.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ");
            cx.warn("UNKNOWN_ATTRIBUTE", format!("block `{}` has no {noun} {list}; {what} not set", blk.name));
        }
        cx.id = Some(id);
        Ok(vec![h])
    }
}

/// The tags of `values` that no attribute of `blk` takes, as INSERT matches them: without case,
/// constant attributes left out.
fn unknown_tags<'a>(blk: &Block, values: &'a BTreeMap<String, String>) -> Vec<&'a str> {
    let tags: Vec<&str> = blk
        .entities
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::AttDef(ad) if !ad.constant => Some(ad.tag.as_str()),
            _ => None,
        })
        .collect();
    values.keys().map(String::as_str).filter(|k| !tags.iter().any(|t| t.eq_ignore_ascii_case(k))).collect()
}

/// Tag `made` as the symbol `id` of `kind`.
pub(crate) fn mark(cx: &mut Ctx, kind: SymbolKind, id: &str, made: &[Handle]) -> Result<()> {
    let data = json!({"id": id, "symbol": kind.name()});
    for h in made {
        cx.doc.modify_entity(*h, |e| tag::tag(&mut e.common, KIND, &data))?;
    }
    Ok(())
}

/// The ids of the openings the symbols belong to.
pub(crate) fn owners(d: &Drawing) -> BTreeSet<String> {
    d.model
        .iter()
        .filter_map(|e| tag::read_tag(&e.common))
        .filter(|(kind, _)| kind == KIND)
        .filter_map(|(_, data)| Some(data.get(OF)?.as_str()?.to_string()))
        .collect()
}

/// The entities of the symbols that belong to opening `id`.
pub(crate) fn of_opening(d: &Drawing, id: &str) -> Vec<Handle> {
    d.model
        .iter()
        .filter(|e| tag::read_tag(&e.common).is_some_and(|(kind, data)| kind == KIND && data.get(OF).and_then(Value::as_str) == Some(id)))
        .map(|e| e.handle)
        .collect()
}

/// Take away the symbols of opening `id`; returns the id they had, so a redrawn tag keeps it.
pub(crate) fn remove_of_opening(d: &mut Drawing, id: &str) -> Option<String> {
    let handles = of_opening(d, id);
    let kept = handles.first().and_then(|h| tag::read_tag(&d.entity(*h)?.common)).and_then(|(_, data)| Some(data.get("id")?.as_str()?.to_string()));
    for h in handles {
        d.remove_entity(h);
    }
    kept
}
