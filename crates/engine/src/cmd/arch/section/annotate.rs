//! What a section or elevation is read by (design §4.3 step 6): level lines with their marks, the
//! grid axes it crosses with bubbles, a chain of floor heights and the view title; and, for a
//! section, its cut marked on the plan. Level marks, view titles and section heads are area S's
//! symbols, so an org standard's blocks draw them.

use cadcraft_doc::{Circle, EntityKind, HAlign, Handle, Lineweight, VAlign};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Value, json};

use super::super::joins::line;
use super::super::marks::{level_mark, level_text, section_head_mark, view_title, view_title_scale, view_title_width};
use super::super::plan::LevelRec;
use super::super::text::label;
use super::super::{Ctx, Role, dims, tag, units};
use super::MARK_KIND;
use super::model::GridAxisLine;
use super::project::Projection;
use crate::Result;

/// How far level lines reach past the drawing, the dimension chain stands off it, grid axes
/// reach below the ground and above the top, the title stands under it, and the cut mark's length.
const LEVEL_REACH_MM: f64 = 1000.0;
const DIMS_OFF_MM: f64 = 1500.0;
const GRID_BELOW_MM: f64 = 1500.0;
const GRID_ABOVE_MM: f64 = 1000.0;
const GRID_BUBBLE_MM: f64 = 800.0;
const TITLE_GAP_MM: f64 = 1500.0;
const CUT_MARK_MM: f64 = 1000.0;

const CUT_MARK_WEIGHT: Lineweight = Lineweight::Mm100(70);

/// How near, relative to its size, an elevation counts as one already marked.
const LEVEL_TOL: f64 = 1e-9;

/// Bubble labels are half the bubble across, as the grid op draws them.
const BUBBLE_LABEL: f64 = 0.5;

/// A view drawn from a projection: `(s, z)` is at `at + (s, z)`; the cut runs from `cut.0` to
/// `cut.1` in model space; `data` is the view's tag. With `whole_axes` a grid axis counts as its
/// whole line: an elevation's cut lies outside the building, past where the axes are drawn to.
pub(crate) struct View<'a> {
    pub at: Vec2,
    pub cut: (Vec2, Vec2),
    pub levels: &'a [LevelRec],
    pub axes: &'a [GridAxisLine],
    pub whole_axes: bool,
    pub ground: f64,
    pub title: &'a str,
    pub kind: &'a str,
    pub data: &'a Value,
}

/// Level lines, grid axes, the floor-height chain and the title of `v`, all tagged as the view.
pub(crate) fn annotate(cx: &mut Ctx, p: &Projection, v: &View) -> Result<Vec<Handle>> {
    let mut made = Vec::new();
    let span = extent(p);
    let mm = |cx: &Ctx, x: f64| units::mm(cx.doc, x);
    let ltscale = units::linetype_scale(cx.doc, cx.scale.k);
    let (left, right) = (span.min.x - mm(cx, LEVEL_REACH_MM), span.max.x + mm(cx, LEVEL_REACH_MM));
    let mut lowest = span.min.y;
    for e in v.levels.iter().map(|l| l.elevation).chain(top(v.levels)) {
        let h = cx.add(Role::LevelLine, line(v.at + Vec2::new(left, e), v.at + Vec2::new(right, e)))?;
        cx.doc.modify_entity(h, |x| x.common.ltscale = ltscale)?;
        made.push(h);
        let value = level_text(e / cx.scale.u);
        made.extend(level_mark(cx, v.at + Vec2::new(left, e), &value, None)?);
    }

    let (bottom, top) = (v.ground - mm(cx, GRID_BELOW_MM), span.max.y + mm(cx, GRID_ABOVE_MM));
    let r = mm(cx, GRID_BUBBLE_MM) / 2.0;
    for (s, name) in crossings(v) {
        let h = cx.add(Role::Grid, line(v.at + Vec2::new(s, bottom), v.at + Vec2::new(s, top)))?;
        cx.doc.modify_entity(h, |x| x.common.ltscale = ltscale)?;
        made.push(h);
        let centre = v.at + Vec2::new(s, bottom - r);
        made.push(cx.add(Role::Grid, EntityKind::Circle(Circle { center: centre.to3(0.0), radius: r }))?);
        let t = label(cx, centre, name, 2.0 * r * BUBBLE_LABEL, HAlign::Middle, VAlign::Baseline);
        made.push(cx.add(Role::Grid, EntityKind::Text(t))?);
        lowest = lowest.min(bottom - 2.0 * r);
    }

    if v.levels.len() > 1 {
        let pts: Vec<Vec2> = v.levels.iter().map(|l| v.at + Vec2::new(span.min.x, l.elevation)).collect();
        // Going up the chain, its left is away from the drawing.
        made.extend(dims::chain(cx, &pts, mm(cx, DIMS_OFF_MM), true, None)?);
    }

    let width = view_title_width(cx, v.title);
    let at = v.at + Vec2::new((span.min.x + span.max.x - width) / 2.0, lowest - mm(cx, TITLE_GAP_MM));
    let scale = view_title_scale(cx, &cx.scale.n_text());
    made.extend(view_title(cx, at, v.title, None, &scale, None)?);
    tag_all(cx, &made, v.kind, v.data)?;
    Ok(made)
}

/// The top of the building, the highest level plus its height, unless a level is already there:
/// a roof has no plan of its own to give it a level.
fn top(levels: &[LevelRec]) -> Option<f64> {
    let highest = levels.last()?;
    let top = highest.elevation + highest.height?;
    let scale = 1.0 + top.abs();
    levels.iter().all(|l| (l.elevation - top).abs() > LEVEL_TOL * scale).then_some(top)
}

/// The section's cut on its plan: at each end a heavy stroke along the cut and a section head
/// toward `look`, labelled `id` and tagged as its mark.
pub(crate) fn plan_mark(cx: &mut Ctx, cut: (Vec2, Vec2), look: Vec2, id: &str) -> Result<Vec<Handle>> {
    let (a, b) = cut;
    let along = (b - a).normalized();
    let reach = units::mm(cx.doc, CUT_MARK_MM).min(a.dist(b) / 2.0);
    let mut made = Vec::new();
    for (end, out) in [(a, -along), (b, along)] {
        let h = cx.add(Role::Symbol, line(end, end - out * reach))?;
        cx.doc.modify_entity(h, |x| x.common.lineweight = CUT_MARK_WEIGHT)?;
        made.push(h);
        made.extend(section_head_mark(cx, end, out, look, id, None)?);
    }
    tag_all(cx, &made, MARK_KIND, &json!({"id": id}))?;
    Ok(made)
}

fn tag_all(cx: &mut Ctx, made: &[Handle], kind: &str, data: &Value) -> Result<()> {
    for h in made {
        cx.doc.modify_entity(*h, |e| tag::tag(&mut e.common, kind, data))?;
    }
    Ok(())
}

/// The (s, z) bounds of what the projection draws.
pub(crate) fn extent(p: &Projection) -> Bounds2 {
    let rects = p.cut.iter().map(|c| c.rect).chain(p.beyond.iter().map(|b| b.rect));
    let corners = rects
        .flat_map(|r| [r.lo, r.hi])
        .chain(p.frames.iter().flat_map(|(a, b)| [*a, *b]))
        .chain(p.stair_cut.iter().flatten().copied())
        .chain(p.stair_beyond.iter().flat_map(|s| s.edges.iter().flat_map(|(a, b)| [*a, *b])));
    Bounds2::from_points(corners)
}

/// The grid axes `v`'s cut crosses, as their `s` along it and their labels, in `s` order.
pub(crate) fn crossings<'a>(v: &View<'a>) -> Vec<(f64, &'a str)> {
    let (a, b) = v.cut;
    let along = (b - a).normalized();
    let mut out: Vec<(f64, &str)> =
        v.axes.iter().filter_map(|axis| crossing(a, b, axis.a, axis.b, v.whole_axes).map(|p| ((p - a).dot(along), axis.label.as_str()))).collect();
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    out
}

/// Where segment `a`-`b` crosses segment `c`-`d` (or, when `whole`, the line through them), ends
/// included.
fn crossing(a: Vec2, b: Vec2, c: Vec2, d: Vec2, whole: bool) -> Option<Vec2> {
    let (u, w) = (b - a, d - c);
    let den = u.cross(w);
    if den == 0.0 {
        return None;
    }
    let (t, k) = ((c - a).cross(w) / den, (c - a).cross(u) / den);
    ((0.0..=1.0).contains(&t) && (whole || (0.0..=1.0).contains(&k))).then(|| a + u * t)
}
