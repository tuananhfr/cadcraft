//! Which entities of a block definition can touch a box: an R-tree over each definition's entity
//! bounds, kept between builds, for [`crate::Options::near`] (picking under the cursor).
//!
//! Without it, a pick over a block reference measured every entity of the definition, and every
//! nested reference among them by walking its whole definition again: on a site plan of a few
//! large blocks (300 000 drawn primitives) each cursor move took 350 ms, so moving the cursor or
//! panning ran at 3 frames a second.
//!
//! An entry is reused only while the drawing still holds the same definition (`Arc` identity)
//! and everything an entity's bounds depend on is unchanged: every block definition (nested
//! references measure through them), the dimension styles, DIMSCALE and the hidden layers (block
//! contents on them take no room). Bounds are measured at depth 1, the shallowest a definition's
//! entities are drawn at; deeper references cut nesting off sooner, so their contents fit inside.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use cadcraft_doc::{Block, BlockBounds, DimStyle, Drawing, Entity, EntityKind, entity_bounds_cached};
use cadcraft_geom::Bounds2;
use rstar::primitives::{GeomWithData, Rectangle};
use rstar::{AABB, RTree};

type Item = GeomWithData<Rectangle<[f64; 2]>, u32>;

/// One definition's entities (in draw order) and an R-tree over their bounds.
pub(crate) struct BlockIx {
    pub ents: Vec<Arc<Entity>>,
    tree: RTree<Item>,
    /// Entities kept whatever the box (no finite bounds: xlines, rays, empty or unmeasurable).
    always: Vec<u32>,
}

impl BlockIx {
    fn build(d: &Drawing, blk: &Block) -> BlockIx {
        let ents: Vec<Arc<Entity>> = blk.entities.iter().cloned().collect();
        let mut cache = BlockBounds::default();
        let mut always = Vec::new();
        let mut items = Vec::new();
        for (i, e) in ents.iter().enumerate() {
            let Ok(i) = u32::try_from(i) else { break };
            let b =
                if matches!(e.kind, EntityKind::XLine(_) | EntityKind::Ray(_)) { Bounds2::EMPTY } else { entity_bounds_cached(d, e, 1, &mut cache) };
            if b.is_empty() || !(b.min.is_finite() && b.max.is_finite()) {
                always.push(i);
            } else {
                items.push(GeomWithData::new(Rectangle::from_corners([b.min.x, b.min.y], [b.max.x, b.max.y]), i));
            }
        }
        BlockIx { ents, tree: RTree::bulk_load(items), always }
    }

    /// Indices (ascending: draw order) of the entities whose bounds touch `q` (block coordinates),
    /// with the ones always kept. `None` when `q` isn't finite (the caller scans).
    pub fn query(&self, q: &Bounds2) -> Option<Vec<u32>> {
        if q.is_empty() || !(q.min.is_finite() && q.max.is_finite()) {
            return None;
        }
        // Pad a little so rounding never loses an entity the exact test would keep.
        let pad = (q.width() + q.height()) * 1e-9 + (q.min.x.abs() + q.min.y.abs() + q.max.x.abs() + q.max.y.abs()) * 1e-12 + 1e-300;
        let env = AABB::from_corners([q.min.x - pad, q.min.y - pad], [q.max.x + pad, q.max.y + pad]);
        let mut out: Vec<u32> = self.tree.locate_in_envelope_intersecting(&env).map(|it| it.data).collect();
        out.extend_from_slice(&self.always);
        out.sort_unstable();
        out.dedup();
        Some(out)
    }
}

/// What every definition's entity bounds depend on besides the definition itself.
struct Context {
    blocks: BTreeMap<String, Arc<Block>>,
    dim_styles: Vec<DimStyle>,
    dimscale: u64,
    hidden_layers: Vec<String>,
    /// Indexes by definition address (the `Arc` in `blocks` keeps the address taken).
    ixs: HashMap<usize, Arc<BlockIx>>,
}

fn hidden_layers(d: &Drawing) -> impl Iterator<Item = &str> {
    d.layers.iter().filter(|l| !l.visible()).map(|l| l.name.as_str())
}

impl Context {
    fn new(d: &Drawing) -> Context {
        Context {
            blocks: d.blocks.clone(),
            dim_styles: d.dim_styles.clone(),
            dimscale: d.header.f64("DIMSCALE", 1.0).to_bits(),
            hidden_layers: hidden_layers(d).map(str::to_owned).collect(),
            ixs: HashMap::new(),
        }
    }
    fn matches(&self, d: &Drawing) -> bool {
        self.blocks.len() == d.blocks.len()
            && self.blocks.iter().zip(&d.blocks).all(|((ka, a), (kb, b))| ka == kb && Arc::ptr_eq(a, b))
            && self.dimscale == d.header.f64("DIMSCALE", 1.0).to_bits()
            && self.dim_styles == d.dim_styles
            && self.hidden_layers.iter().map(String::as_str).eq(hidden_layers(d))
    }
}

/// Drawings (and their states, an edit ago) whose indexes are kept.
const CACHE_SIZE: usize = 4;
/// Definitions with fewer entities are scanned directly.
pub(crate) const MIN_INDEXED: usize = 8;

static CACHE: Mutex<Vec<Context>> = Mutex::new(Vec::new());

/// The index of `blk` (a definition of `d`), built the first time it is asked for. `None` for a
/// definition too small to index or not in `d`'s block table.
pub(crate) fn block_index(d: &Drawing, blk: &Arc<Block>) -> Option<Arc<BlockIx>> {
    if blk.entities.len() < MIN_INDEXED {
        return None;
    }
    let key = Arc::as_ptr(blk) as usize;
    {
        let cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ix) = cache.iter().rev().find(|c| c.matches(d)).and_then(|c| c.ixs.get(&key)) {
            return Some(ix.clone());
        }
    }
    // Only definitions of this drawing: the context's `Arc`s keep their addresses taken.
    if !d.blocks.values().any(|b| Arc::ptr_eq(b, blk)) {
        return None;
    }
    // Build outside the lock (a large definition takes a while; other threads keep picking).
    let ix = Arc::new(BlockIx::build(d, blk));
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let pos = match cache.iter().position(|c| c.matches(d)) {
        Some(pos) => pos,
        None => {
            while cache.len() >= CACHE_SIZE {
                cache.remove(0);
            }
            cache.push(Context::new(d));
            cache.len() - 1
        }
    };
    // Most recently used last.
    let mut ctx = cache.remove(pos);
    ctx.ixs.insert(key, ix.clone());
    cache.push(ctx);
    Some(ix)
}

/// Drop every kept index (frees the memory of closed drawings).
pub fn clear_near_cache() {
    CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
}
