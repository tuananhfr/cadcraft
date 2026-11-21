//! A projection drawn in model space (design §4.3 step 6): the point (s, z) at `at + (s, z)`, the
//! cut outlined and hatched, frames and what lies beyond in thin lines with hidden parts removed.

use cadcraft_doc::{EntityKind, Handle, Hatch, HatchLoop};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::Value;

use super::super::joins::line;
use super::super::{Ctx, Role, units};
use super::KIND;
use super::hidden::{self, Occlusion, Rect};
use super::model::Material;
use super::project::Projection;
use crate::Result;

const MASONRY_PATTERN: &str = "ANSI31";
const MASONRY_SCALE_MM: f64 = 25.0;

/// Draw `p` with `(0, 0)` at `at`, every entity tagged as the section `data`.
pub(crate) fn emit(cx: &mut Ctx, p: &Projection, at: Vec2, data: &Value) -> Result<Vec<Handle>> {
    let mut made = Vec::new();
    let mut add_line = |cx: &mut Ctx, role: Role, (a, b): (Vec2, Vec2)| -> Result<()> {
        if a != b {
            made.push(cx.add_tagged(role, line(at + a, at + b), KIND, data)?);
        }
        Ok(())
    };
    for material in [Material::Concrete, Material::Masonry] {
        let rects: Vec<Rect> = p.cut.iter().filter(|c| c.material == material).map(|c| c.rect).collect();
        for seg in hidden::union_outline(&rects) {
            add_line(cx, Role::SectionCut, seg)?;
        }
    }
    for &seg in &p.frames {
        add_line(cx, Role::SectionBeyond, seg)?;
    }
    let cut: Vec<Rect> = p.cut.iter().map(|c| c.rect).collect();
    let mut occlusion = Occlusion::new(&cut);
    for b in &p.beyond {
        for seg in occlusion.add(b.rect, &b.inner) {
            add_line(cx, Role::SectionBeyond, seg)?;
        }
    }
    let scale = units::mm(cx.doc, MASONRY_SCALE_MM);
    for c in &p.cut {
        let (lo, hi) = (at + c.rect.lo, at + c.rect.hi);
        let ring = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
        let masonry = c.material == Material::Masonry;
        let hatch = Hatch {
            pattern: if masonry { MASONRY_PATTERN } else { "SOLID" }.to_string(),
            solid: !masonry,
            loops: vec![HatchLoop { vertices: ring.into_iter().map(PolyVertex::new).collect(), outer: true, sources: Vec::new() }],
            scale: if masonry { scale } else { 1.0 },
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        };
        made.push(cx.add_tagged(Role::SectionHatch, EntityKind::Hatch(hatch), KIND, data)?);
    }
    Ok(made)
}
