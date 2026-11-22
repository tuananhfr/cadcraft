//! The `legend` op (design §6.2): the symbols a plan's fixtures and MEP points use and the run
//! systems it has, each drawn beside its Vietnamese name, under the title CHÚ THÍCH.

use cadcraft_doc::{EntityKind, HAlign, Handle, VAlign, entity_bounds};
use cadcraft_geom::{Bounds2, Mat3, Vec2};
use serde_json::{Map, json};

use super::fixture::{self, symbol_block};
use super::fixture_symbols;
use super::joins::line;
use super::mep;
use super::ops::{Legend, MepSystem};
use super::plan::{self, PlanRec};
use super::text::label;
use super::{Build, Ctx, Role, invalid, units};
use crate::Result;
use crate::cmd::blocks;
use crate::cmd::modify::transform_kind;

pub(crate) const KIND: &str = "legend";

const TEXT_MM: f64 = 250.0;
const ROW_MM: f64 = 600.0;
const SAMPLE_MM: f64 = 1000.0;
/// The gap between a row's symbol or sample and its name.
const NAME_GAP_MM: f64 = 300.0;
/// The least space between the symbols of two rows.
const SYMBOL_GAP_MM: f64 = 200.0;

fn system_name(system: MepSystem) -> &'static str {
    match system {
        MepSystem::Cold => "Ống cấp nước lạnh",
        MepSystem::Hot => "Ống cấp nước nóng",
        MepSystem::Drain => "Ống thoát nước",
        MepSystem::Vent => "Ống thông hơi",
        MepSystem::Lighting => "Dây chiếu sáng",
        MepSystem::Power => "Dây ổ cắm, động lực",
    }
}

impl Build for Legend {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), at)?.ok_or_else(|| invalid("give the `plan` whose symbols to list"))?;
        let plans = plan::ordered(cx.doc);
        let here = |given: Option<&str>, first: Vec2| plan_of(&plans, given, first).is_some_and(|p| p.id == on.id);
        // Fixtures first, then MEP points, each in drawing order; a symbol is listed once.
        let mut symbols: Vec<(String, Role)> = Vec::new();
        let used = fixture::fixtures(cx.doc)
            .into_iter()
            .filter(|f| here(f.plan.as_deref(), f.at))
            .map(|f| (f.symbol, Role::Fixture))
            .chain(mep::points(cx.doc).into_iter().filter(|p| here(p.plan.as_deref(), p.at)).map(|p| (p.symbol, p.system.role())));
        for (symbol, role) in used {
            if !symbols.iter().any(|(s, _)| *s == symbol) {
                symbols.push((symbol, role));
            }
        }
        let runs = mep::runs(cx.doc);
        let systems: Vec<MepSystem> =
            MepSystem::ALL.into_iter().filter(|s| runs.iter().any(|r| r.system == *s && here(r.plan.as_deref(), r.first))).collect();
        if symbols.is_empty() && systems.is_empty() {
            return Err(invalid(format!("nothing on plan `{}` to list", on.id)));
        }

        let data = json!({"plan": on.id});
        let mm = |cx: &Ctx, v: f64| units::mm(cx.doc, v);
        let (height, row, sample) = (mm(cx, TEXT_MM), mm(cx, ROW_MM), mm(cx, SAMPLE_MM));
        let mut made = Vec::with_capacity(1 + 2 * (symbols.len() + systems.len()));
        let title = label(cx, at, "CHÚ THÍCH", height, HAlign::Left, VAlign::Middle);
        made.push(cx.add_tagged(Role::Table, EntityKind::Text(title), KIND, &data)?);
        // Symbols stay at real size: each is drawn first and measured, then moved onto its row.
        let mut placed = Vec::with_capacity(symbols.len());
        for (symbol, role) in &symbols {
            let (blk, scale) = symbol_block(cx, symbol)?;
            let insert = blocks::reference(&blk, Vec2::ZERO, Vec2::new(scale, scale), 0.0, None, &Map::new());
            let h = cx.add_tagged(*role, EntityKind::Insert(insert), KIND, &data)?;
            let extent =
                cx.doc.entity(h).map(|e| entity_bounds(cx.doc, e, 0)).filter(|b| !b.is_empty()).unwrap_or(Bounds2::new(Vec2::ZERO, Vec2::ZERO));
            made.push(h);
            placed.push((symbol, h, extent));
        }
        let column = placed.iter().fold(sample, |w, (_, _, b)| w.max(b.width()));
        let name_x = at.x + column + mm(cx, NAME_GAP_MM);
        let symbol_gap = mm(cx, SYMBOL_GAP_MM);
        let mut top = at.y - row / 2.0;
        for (symbol, h, extent) in placed {
            let pitch = row.max(extent.height() + symbol_gap);
            let centre = Vec2::new(at.x + column / 2.0, top - pitch / 2.0);
            let shift = Mat3::translate(centre - extent.center());
            cx.doc.modify_entity(h, |e| transform_kind(&mut e.kind, &shift))?;
            let name = fixture_symbols::find(symbol).map_or(symbol.as_str(), |s| s.legend);
            let text = label(cx, Vec2::new(name_x, centre.y), name, height, HAlign::Left, VAlign::Middle);
            made.push(cx.add_tagged(Role::Table, EntityKind::Text(text), KIND, &data)?);
            top -= pitch;
        }
        for system in systems {
            let y = top - row / 2.0;
            made.push(cx.add_tagged(system.role(), line(Vec2::new(at.x, y), Vec2::new(at.x + sample, y)), KIND, &data)?);
            let text = label(cx, Vec2::new(name_x, y), system_name(system), height, HAlign::Left, VAlign::Middle);
            made.push(cx.add_tagged(Role::Table, EntityKind::Text(text), KIND, &data)?);
            top -= row;
        }
        Ok(made)
    }
}

/// The plan an element names, else the first in drawing order whose extent holds `first`.
fn plan_of<'a>(plans: &'a [PlanRec], given: Option<&str>, first: Vec2) -> Option<&'a PlanRec> {
    match given {
        Some(id) => plans.iter().find(|p| p.id == id),
        None => plans.iter().find(|p| p.extent.contains(first)),
    }
}
