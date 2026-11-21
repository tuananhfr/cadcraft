//! The `fixture` op: one INSERT of a sanitary, water or electrical symbol on the fixture layer. A
//! block of that name in the drawing (the org's library, copied in before the batch) wins over the
//! built-in symbol.

use std::sync::Arc;

use cadcraft_doc::{Block, EntityKind, Handle};
use cadcraft_geom::Vec2;
use serde_json::{Map, json};

use super::fixture_symbols::{self, NAMES};
use super::ops::Fixture;
use super::tag;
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
    let s = fixture_symbols::find(symbol).ok_or_else(|| invalid(format!("no block or built-in symbol `{symbol}`; the built-in symbols are {NAMES}")))?;
    let name = fixture_symbols::ensure_block(cx.doc, s);
    let blk = cx.doc.block(&name).cloned().ok_or_else(|| invalid(format!("block `{name}` could not be defined")))?;
    Ok((blk, units::mm(cx.doc, 1.0)))
}
