//! The objects of a space with block references and loaded xrefs opened up, for readers that look inside them.

use std::borrow::Cow;

use cadcraft_doc::{Drawing, Entity, EntityKind, EntityStore, Handle, Insert, MAX_BLOCK_DEPTH};
use cadcraft_geom::{Mat3, Vec2};

/// One object as it is drawn.
pub(crate) struct Leaf<'a> {
    /// In world coordinates; a nested one keeps its definition's handle, which selects nothing.
    pub entity: Cow<'a, Entity>,
    /// The references it sits in, outermost first; empty at the top level.
    pub path: Vec<Handle>,
    /// Layer `0` inside a block draws on its reference's layer.
    pub layer: String,
}

/// Calls `f` with each object of `space` and, through block references and loaded xrefs (their objects live in the
/// block), with each object nested in them, a reference before its contents. Every visit spends one unit of `budget`;
/// the walk stops when it reaches 0.
pub(crate) fn leaves<'a>(d: &'a Drawing, space: &'a EntityStore, budget: &mut usize, f: &mut dyn FnMut(Leaf<'a>)) {
    for e in space.iter() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        f(Leaf { entity: Cow::Borrowed(&**e), path: Vec::new(), layer: e.common.layer.clone() });
        if let EntityKind::Insert(ins) = &e.kind {
            inside(d, ins, &Mat3::IDENTITY, &[e.handle], &e.common.layer, 0, budget, f);
        }
    }
}

/// The objects of one reference placed by `m`, nested references opened up to [`MAX_BLOCK_DEPTH`] levels.
fn inside<'a>(d: &'a Drawing, ins: &Insert, m: &Mat3, path: &[Handle], layer: &str, depth: usize, budget: &mut usize, f: &mut dyn FnMut(Leaf<'a>)) {
    if depth >= MAX_BLOCK_DEPTH {
        return;
    }
    let Some(blk) = d.block(&ins.block) else { return };
    if blk.entities.is_empty() {
        return;
    }
    let (cols, rows) = (ins.cols.clamp(1, 10_000), ins.rows.clamp(1, 10_000));
    for r in 0..rows {
        for c in 0..cols {
            // Each array cell spends budget too, so a huge array of tiny blocks stays bounded.
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let off = Vec2::new(ins.col_spacing * f64::from(c), ins.row_spacing * f64::from(r)).rotate(ins.rotation);
            let mm = m.then_before(Mat3::translate(off).then_before(ins.transform(blk.base.xy())));
            for be in blk.entities.iter() {
                if *budget == 0 {
                    return;
                }
                *budget -= 1;
                // Attribute definitions are templates; a reference shows its own attributes.
                if matches!(be.kind, EntityKind::AttDef(_)) {
                    continue;
                }
                let own = if be.common.layer == "0" { layer.to_string() } else { be.common.layer.clone() };
                let mut e = Entity::clone(be);
                e.kind.transform(&mm);
                let inner = match &be.kind {
                    EntityKind::Insert(inner) => Some((inner, [path, &[be.handle]].concat(), own.clone())),
                    _ => None,
                };
                f(Leaf { entity: Cow::Owned(e), path: path.to_vec(), layer: own });
                if let Some((inner, inner_path, inner_layer)) = inner {
                    inside(d, inner, &mm, &inner_path, &inner_layer, depth + 1, budget, f);
                }
            }
        }
    }
}
