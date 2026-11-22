//! The `fixture` op: one INSERT of a sanitary, water or electrical symbol on the fixture layer. A
//! block of that name in the drawing (the org's library, copied in before the batch) wins over the
//! built-in symbol.

use std::collections::BTreeSet;
use std::sync::Arc;

use cadcraft_doc::{Block, Drawing, EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Map, Value, json};

use super::fixture_symbols::{self, NAMES};
use super::ops::Fixture;
use super::tag::{self, read_tag};
use super::wall::VALID_TOL;
use super::{Build, Ctx, LIMIT, Role, invalid, plan, units};
use crate::Result;
use crate::cmd::blocks;

pub(crate) const KIND: &str = "fixture";

impl Build for Fixture {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let angle = self.angle.unwrap_or(0.0);
        if !(angle.is_finite() && angle.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a number of degrees"));
        }
        let symbol = self.symbol.trim();
        let (blk, scale) = symbol_block(cx, symbol)?;
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), at)?;
        let id = tag::new_id(self.id.as_deref(), "f", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "symbol": symbol,
            "at": [at.x, at.y],
            "angle": angle,
        });
        let reference = blocks::reference(&blk, at, Vec2::new(scale, scale), angle.to_radians(), None, &Map::new());
        let h = cx.add_tagged(Role::Fixture, EntityKind::Insert(reference), KIND, &data)?;
        cx.id = Some(id);
        Ok(vec![h])
    }
}

/// The block `symbol` names, the drawing's own first, else the built-in one defined now, and the
/// scale it is inserted at.
pub(crate) fn symbol_block(cx: &mut Ctx, symbol: &str) -> Result<(Arc<Block>, f64)> {
    // Built-in geometry is in mm; a drawing's own block is already in its units.
    if let Some(blk) = cx.doc.block(symbol) {
        return Ok((blk.clone(), 1.0));
    }
    let s =
        fixture_symbols::find(symbol).ok_or_else(|| invalid(format!("no block or built-in symbol `{symbol}`; the built-in symbols are {NAMES}")))?;
    let name = fixture_symbols::ensure_block(cx.doc, s);
    let blk = cx.doc.block(&name).cloned().ok_or_else(|| invalid(format!("block `{name}` could not be defined")))?;
    Ok((blk, units::mm(cx.doc, 1.0)))
}

/// A fixture whose INSERT stands where its tag puts it.
pub(crate) struct FixtureRec {
    pub plan: Option<String>,
    pub at: Vec2,
    pub symbol: String,
}

/// The fixtures whose INSERT stands where their tag puts it; the first of a repeated id wins.
pub(crate) fn fixtures(doc: &Drawing) -> Vec<FixtureRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Insert(i) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND {
            continue;
        }
        let (Some(id), Some(at), Some(symbol)) =
            (data.get("id").and_then(Value::as_str), tag_point(&data, "at"), data.get("symbol").and_then(Value::as_str))
        else {
            continue;
        };
        if i.insert.xy().near(at, VALID_TOL) && seen.insert(id.to_string()) {
            out.push(FixtureRec { plan: data.get("plan").and_then(Value::as_str).map(str::to_string), at, symbol: symbol.to_string() });
        }
    }
    out
}

/// Point `field` `[x, y]` of a tag.
pub(crate) fn tag_point(data: &Value, field: &str) -> Option<Vec2> {
    let p = data.get(field)?;
    Some(Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))
}
