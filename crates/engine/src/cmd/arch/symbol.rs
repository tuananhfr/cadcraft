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
}

impl SymbolKind {
    /// The kind's key in the standard's `symbols` and in the tag's `symbol` field.
    pub(crate) fn name(self) -> &'static str {
        match self {
            SymbolKind::DoorTag => "door_tag",
            SymbolKind::WindowTag => "window_tag",
            SymbolKind::Level => "level",
            SymbolKind::North => "north",
            SymbolKind::ViewTitle => "view_title",
        }
    }
}

/// Draw a symbol of `kind` at `at`, turned by `rotation` (radians): an INSERT of the standard's
/// block on the symbol layer, scaled to the plot scale unless its entry says `scaled: false`,
/// whose attributes take `fields` through the entry's `attributes` map; else what `builtin`
/// draws, with `SYMBOL_BUILTIN` when the standard named a block the drawing lacks. The symbol
/// takes the caller's `id`, refused when another symbol has it, else the first free `s<n>`;
/// returns that id and the symbol's objects.
pub(crate) fn place(
    cx: &mut Ctx,
    kind: SymbolKind,
    at: Vec2,
    rotation: f64,
    fields: &[(&str, String)],
    id: Option<&str>,
    builtin: impl FnOnce(&mut Ctx) -> Result<Vec<Handle>>,
) -> Result<(String, Vec<Handle>)> {
    let id = tag::new_id(id, "s", &tag::ids(cx.doc, KIND), KIND)?;
    let entry = cx.standard.and_then(|s| s.symbols.get(kind.name()));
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
            let message = format!("block `{}` the standard names for {} is not in the drawing; a built-in one was drawn", entry.block, kind.name());
            cx.warn("SYMBOL_BUILTIN", message);
            builtin(cx)?
        }
        (None, _) => builtin(cx)?,
    };
    let data = json!({"id": id, "symbol": kind.name()});
    for h in &made {
        cx.doc.modify_entity(*h, |e| tag::tag(&mut e.common, KIND, &data))?;
    }
    Ok((id, made))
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
