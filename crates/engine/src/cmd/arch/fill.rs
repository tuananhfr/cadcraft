//! The fill of cut walls: after a batch, the tagged fills around what it drew are drawn again,
//! one hatch per face of the planar graph of wall and jamb lines that lies in a wall, with the
//! parts standing inside it left out.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use cadcraft_doc::library::{pattern, pattern_for};
use cadcraft_doc::{Drawing, EntityKind, Handle, Hatch, HatchLoop, entity_bounds};
use cadcraft_geom::{Bounds2, PolyVertex, Vec2};
use serde::Deserialize;
use serde_json::{Value, json};

use super::joins::{self, Band};
use super::tag::{FILL, read_tag, set_field};
use super::wall::Shape;
use super::{Ctx, Role, column, invalid, loops, opening, units, wall};
use crate::Result;

pub(crate) const KIND: &str = "wall_fill";

/// How far into a face its inside point lies, as a part of the thinnest wall's thickness.
const INSIDE: f64 = 1e-3;

/// The `wall_fill` parameter: `"solid"`, `"none"` or a hatch pattern name.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum WallFill {
    Mode(FillMode),
    Pattern(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FillMode {
    Solid,
    None,
}

impl Default for WallFill {
    fn default() -> Self {
        WallFill::Mode(FillMode::Solid)
    }
}

impl WallFill {
    /// Refuses a pattern name the hatch library does not have.
    pub(crate) fn check(&self) -> Result<()> {
        match self {
            WallFill::Pattern(n) if pattern(n).is_none() => Err(invalid(format!("`wall_fill`: no hatch pattern `{n}`"))),
            _ => Ok(()),
        }
    }
}

/// The bounds of the wall and opening lines among `made`, grown by twice the thickest wall there;
/// empty when there are none.
pub(crate) fn area<'a>(doc: &Drawing, made: impl Iterator<Item = &'a Handle>) -> Bounds2 {
    let made: HashSet<Handle> = made.copied().collect();
    let walls = wall::shapes(doc);
    let mut bounds = Bounds2::EMPTY;
    let mut thickest = 0.0_f64;
    for f in wall::wall_faces(doc).into_iter().filter(|f| made.contains(&f.handle)) {
        bounds.add(f.a);
        bounds.add(f.b);
        thickest = thickest.max(walls.get(&f.wall).map_or(0.0, |s| s.thickness));
    }
    for (h, data) in opening::members(doc, &walls).into_iter().filter(|(h, _)| made.contains(h)) {
        let Some(EntityKind::Line(l)) = doc.entity(h).map(|e| &e.kind) else { continue };
        bounds.add(l.a.xy());
        bounds.add(l.b.xy());
        thickest = thickest.max(opening::placed(&data, &walls).map_or(0.0, |(w, ..)| w.thickness));
    }
    bounds.expand(2.0 * thickest)
}

/// Replace the tagged wall fills meeting `area` with fills of the wall faces there, unless `mode`
/// is `none`; the walls in `bare` are left unfilled. Returns the new fills.
pub(crate) fn refresh(cx: &mut Ctx, area: Bounds2, mode: &WallFill, bare: &BTreeSet<String>, explicit: bool) -> Result<Vec<Handle>> {
    if area.is_empty() {
        return Ok(Vec::new());
    }
    let area = clear(cx.doc, area);
    if explicit {
        // Remember the choice on every face of each affected wall. Recutting an opening rebuilds
        // these faces from their tags; a batch-local choice would disappear at the next edit.
        let affected: BTreeSet<String> =
            wall::wall_faces(cx.doc).into_iter().filter(|f| Bounds2::new(f.a, f.b).intersects(&area)).map(|f| f.wall).collect();
        let handles: Vec<Handle> = wall::wall_faces(cx.doc).into_iter().filter(|f| affected.contains(&f.wall)).map(|f| f.handle).collect();
        let enabled = !matches!(mode, WallFill::Mode(FillMode::None));
        for h in handles {
            cx.doc.modify_entity(h, |e| set_field(&mut e.common, FILL, Value::Bool(enabled)))?;
        }
    }
    let pattern = match mode {
        WallFill::Mode(FillMode::None) => return Ok(Vec::new()),
        WallFill::Mode(FillMode::Solid) => None,
        WallFill::Pattern(n) => {
            let p = pattern_for(cx.doc, n).ok_or_else(|| invalid(format!("`wall_fill`: no hatch pattern `{n}`")))?;
            // SOLID is a library pattern without lines.
            (!p.lines.is_empty()).then_some(p.name)
        }
    };
    let walls = wall::shapes(cx.doc);
    let meets = |(a, b): &(Vec2, Vec2)| Bounds2::new(*a, *b).intersects(&area);
    let mut segments: Vec<(Vec2, Vec2)> = wall::wall_faces(cx.doc).iter().map(|f| (f.a, f.b)).filter(meets).collect();
    segments.extend(jambs(cx.doc, &walls).into_iter().filter(meets));
    // A column closes the wall pieces it cut; its own outline keeps its poché, not a wall fill.
    let columns: Vec<Vec<Vec2>> = column::columns(cx.doc).into_iter().map(|c| c.outline).collect();
    segments.extend(column::edges(cx.doc).into_iter().filter(meets));
    let bands: Vec<(Bounds2, Band)> = walls
        .values()
        .filter(|s| !bare.contains(&s.id))
        .flat_map(|s| joins::bands(s, &[None, None]))
        .map(|b| (Bounds2::from_points(b.corners), b))
        .collect();
    // T/X joins remove the face shared by the two walls. Put back only the seam
    // where a filled band's edge crosses a bare band, not whole band outlines:
    // those would close unrelated door gaps and make them fillable faces.
    let bare_bands: Vec<(Bounds2, Band)> = walls
        .values()
        .filter(|s| bare.contains(&s.id))
        .flat_map(|s| joins::bands(s, &[None, None]))
        .map(|b| (Bounds2::from_points(b.corners), b))
        .filter(|(b, _)| b.intersects(&area))
        .collect();
    let mut pairs = 0usize;
    let mut too_many = false;
    'seams: for (fb, filled) in bands.iter().filter(|(b, _)| b.intersects(&area)) {
        for (bb, bare) in &bare_bands {
            pairs = pairs.saturating_add(1);
            if pairs > 2_000_000 || segments.len() > loops::MAX_SEGMENTS {
                too_many = true;
                break 'seams;
            }
            if !fb.intersects(bb) {
                continue;
            }
            for (a, b) in filled.corners.iter().zip(filled.corners.iter().cycle().skip(1)) {
                if let Some((t0, t1)) = joins::clip(*a, *b, &bare.corners, 0.0) {
                    let seam = (a.lerp(*b, t0), a.lerp(*b, t1));
                    if seam.0.dist(seam.1) > 1e-8 && meets(&seam) {
                        segments.push(seam);
                    }
                }
            }
        }
    }
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    if too_many || segments.len() > loops::MAX_SEGMENTS {
        cx.warn(
            "WALL_FILL_SKIPPED",
            format!("the walls were not filled: more than {} wall lines lie around the batch; fill them with HATCH", loops::MAX_SEGMENTS),
        );
        return Ok(Vec::new());
    }
    let eps = walls.values().map(|s| s.thickness).fold(f64::INFINITY, f64::min) * INSIDE;
    let scale = units::linetype_scale(cx.doc, cx.scale.k);
    let mut made = Vec::new();
    for face in loops::bounded_faces(&segments) {
        let Some(p) = inside_point(&face.outer, eps) else { continue };
        if !bands.iter().any(|(bb, b)| bb.contains(p) && joins::inside(p, &b.corners, 0.0)) || columns.iter().any(|c| joins::inside(p, c, 0.0)) {
            continue;
        }
        let loops = std::iter::once(ring(&face.outer, true)).chain(face.holes.iter().map(|h| ring(h, false))).collect();
        let hatch = Hatch {
            pattern: pattern.unwrap_or("SOLID").to_string(),
            solid: pattern.is_none(),
            loops,
            scale: if pattern.is_some() { scale } else { 1.0 },
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        };
        made.push(cx.add_tagged(Role::WallFill, EntityKind::Hatch(hatch), KIND, &json!({}))?);
    }
    Ok(made)
}

/// The ids of walls explicitly left unfilled, including those `adopt` took back.
pub(crate) fn unfilled(doc: &Drawing) -> BTreeSet<String> {
    doc.model
        .iter()
        .filter_map(|e| read_tag(&e.common))
        .filter(|(kind, data)| kind == wall::KIND && data.get(FILL) == Some(&Value::Bool(false)))
        .filter_map(|(_, data)| data.get("id").and_then(Value::as_str).map(str::to_string))
        .collect()
}

/// Remove the tagged fills meeting `area`, growing it by each one removed, until no other meets it:
/// a fill that reached past the area is drawn again whole.
fn clear(doc: &mut Drawing, mut area: Bounds2) -> Bounds2 {
    loop {
        let hit: Vec<(Handle, Bounds2)> = doc
            .model
            .iter()
            .filter(|e| matches!(e.kind, EntityKind::Hatch(_)) && read_tag(&e.common).is_some_and(|(kind, _)| kind == KIND))
            .map(|e| (e.handle, entity_bounds(doc, e, 0)))
            .filter(|(_, b)| b.intersects(&area))
            .collect();
        if hit.is_empty() {
            return area;
        }
        for (h, b) in hit {
            doc.remove_entity(h);
            area = area.union(&b);
        }
    }
}

/// The jamb lines of the tagged openings: the line across the wall at each side of the gap. The
/// other lines of an opening (a door leaf, a window's lines) stay out of the fill's graph.
fn jambs(doc: &Drawing, walls: &BTreeMap<String, Shape>) -> Vec<(Vec2, Vec2)> {
    opening::members(doc, walls).into_iter().filter_map(|(h, data)| opening::jamb(doc, h, &data, walls)).collect()
}

/// A point just inside a counter-clockwise loop: the middle of its first edge moved `eps` to the left.
fn inside_point(outer: &[Vec2], eps: f64) -> Option<Vec2> {
    let (a, b) = (*outer.first()?, *outer.get(1)?);
    let p = a.mid(b) + (b - a).normalized().perp() * eps;
    p.is_finite().then_some(p)
}

fn ring(points: &[Vec2], outer: bool) -> HatchLoop {
    HatchLoop { vertices: points.iter().copied().map(PolyVertex::new).collect(), outer, sources: Vec::new() }
}
