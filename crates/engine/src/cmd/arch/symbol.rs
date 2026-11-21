//! Drafting symbols (design §4.5): the standard's block for a kind of symbol, with its attributes
//! filled from the symbol's fields, when the drawing has that block; else a built-in drawing.
//! Every entity of a symbol is tagged `symbol`, so later batches and checks find it again.

use std::collections::BTreeSet;

use cadcraft_doc::{Drawing, EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::{Ctx, Role, tag};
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
            let factor = if entry.scaled.unwrap_or(true) { cx.scale.size(1.0) } else { 1.0 };
            let mut values = Map::new();
            for (field, value) in fields {
                if let Some(attribute) = entry.attributes.get(*field) {
                    values.insert(attribute.clone(), json!(value));
                }
            }
            let reference = blocks::reference(&blk, at, Vec2::new(factor, factor), rotation, None, &values);
            vec![cx.add(Role::Symbol, EntityKind::Insert(reference))?]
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
