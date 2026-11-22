//! The `elevation` op (design §4.3 step 7): one side of the building seen from outside, through
//! the section pipeline with its cut line 1000 mm beyond the building, so nothing is cut. The
//! union of what it sees is outlined, and a heavy ground line runs under it.

use cadcraft_doc::{Handle, Lineweight};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::json;

use super::joins::line;
use super::ops::{Elevation, Facing};
use super::section::annotate::{self, View};
use super::section::hidden::{Rect, union_outline};
use super::section::model::{self, Building};
use super::section::project::{self, Frame};
use super::section::{ELEVATION_KIND, claim, emit, ground, or_old, replaced, required, warn_unplaced};
use super::{Build, Ctx, Role, invalid, plan, units};
use crate::Result;

/// How far beyond the building the view stands, and how far the ground line reaches past what it shows.
const STAND_OFF_MM: f64 = 1000.0;
const GROUND_REACH_MM: f64 = 1000.0;

const GROUND_WEIGHT: Lineweight = Lineweight::Mm100(70);

impl Build for Elevation {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let old = replaced(cx.doc, self.id.as_deref(), self.replace, ELEVATION_KIND)?;
        let old = old.as_ref();
        let plan_id: String = required(or_old(self.plan.clone(), old, "plan"), "plan")?;
        let on = plan::plans(cx.doc).remove(&plan_id).ok_or_else(|| invalid(format!("there is no plan `{plan_id}` in the drawing")))?;
        let facing: Facing = required(or_old(self.facing, old, "facing"), "facing")?;
        let at = required(or_old(self.at.clone(), old, "at"), "at")?.point("at")?;
        let ground = ground(cx.doc, or_old(self.ground, old, "ground"))?;
        let id = claim(cx.doc, self.id.as_deref(), self.replace, "md", ELEVATION_KIND)?;

        let building = model::building(cx.doc)?;
        let bbox = footprint_bounds(&building);
        if bbox.is_empty() {
            return Err(invalid("the plans hold no wall, slab, column or beam to draw an elevation of"));
        }
        let off = units::mm(cx.doc, STAND_OFF_MM);
        let frame = frame(facing, bbox, off);
        let projection = project::project(&building, &frame);
        warn_unplaced(cx, &building);
        let (a, b) = (frame.origin + on.origin, frame.origin + frame.along * frame.length + on.origin);
        let data = json!({
            "id": id,
            "plan": on.id,
            "facing": facing_name(facing),
            "cut": [[a.x, a.y], [b.x, b.y]],
            "look": "left",
            "depth": null,
            "at": [at.x, at.y],
            "ground": ground,
            "inputs": format!("{:016x}", building.inputs),
        });

        let mut made = emit::beyond(cx, &projection, at, &[], Role::Elevation, ELEVATION_KIND, &data)?;
        let seen: Vec<Rect> = projection.beyond.iter().map(|p| p.rect).collect();
        for (p, q) in union_outline(&seen) {
            made.push(cx.add_tagged(Role::ElevationOutline, line(at + p, at + q), ELEVATION_KIND, &data)?);
        }
        let span = annotate::extent(&projection);
        let reach = units::mm(cx.doc, GROUND_REACH_MM);
        let h = cx.add_tagged(
            Role::ElevationOutline,
            line(at + Vec2::new(span.min.x - reach, ground), at + Vec2::new(span.max.x + reach, ground)),
            ELEVATION_KIND,
            &data,
        )?;
        cx.doc.modify_entity(h, |e| e.common.lineweight = GROUND_WEIGHT)?;
        made.push(h);

        let levels = plan::levels(&plan::plans(cx.doc));
        let axes = model::grid_axes(cx.doc, &on.extent);
        let mut view = View { at, cut: (a, b), levels: &levels, axes: &axes, whole_axes: true, ground, title: "", kind: ELEVATION_KIND, data: &data };
        let title = title(facing, &annotate::crossings(&view));
        view.title = &title;
        made.extend(annotate::annotate(cx, &projection, &view)?);
        cx.id = Some(id);
        Ok(made)
    }
}

/// The building's extent on plan: its elements' footprints and its stairs.
fn footprint_bounds(b: &Building) -> Bounds2 {
    let prisms = b.prisms.iter().flat_map(|p| p.footprint.iter().copied());
    let stairs = b.stairs.iter().flat_map(|st| {
        let runs = st.layout.runs.iter().flat_map(|r| r.ring(st.layout.width));
        let pads = st.layout.pads.iter().flat_map(|p| p.ring.iter().copied());
        runs.chain(pads).collect::<Vec<_>>()
    });
    Bounds2::from_points(prisms.chain(stairs))
}

/// The view of `facing`'s side: a cut `off` outside `bbox` on that side, as long as `bbox` plus
/// `off` each way, looking in; `s` runs left to right as the viewer sees it.
fn frame(facing: Facing, bbox: Bounds2, off: f64) -> Frame {
    let look = match facing {
        Facing::South => Vec2::new(0.0, 1.0),
        Facing::North => Vec2::new(0.0, -1.0),
        Facing::East => Vec2::new(-1.0, 0.0),
        Facing::West => Vec2::new(1.0, 0.0),
    };
    // A section looking left of its cut sees `along.perp()`; so does this view.
    let along = Vec2::new(look.y, -look.x);
    let (lo, hi) = (bbox.min - Vec2::new(off, off), bbox.max + Vec2::new(off, off));
    let (origin, length) = match facing {
        Facing::South => (lo, hi.x - lo.x),
        Facing::North => (hi, hi.x - lo.x),
        Facing::East => (Vec2::new(hi.x, lo.y), hi.y - lo.y),
        Facing::West => (Vec2::new(lo.x, hi.y), hi.y - lo.y),
    };
    Frame { origin, along, look, depth: f64::INFINITY, length }
}

fn facing_name(facing: Facing) -> &'static str {
    match facing {
        Facing::South => "south",
        Facing::North => "north",
        Facing::East => "east",
        Facing::West => "west",
    }
}

/// `MẶT ĐỨNG TRỤC <first>-<last>` from the grid axes the view crosses, else the side's name.
fn title(facing: Facing, crossings: &[(f64, &str)]) -> String {
    match (crossings.first(), crossings.last()) {
        (Some((_, first)), Some((_, last))) if crossings.len() > 1 => format!("MẶT ĐỨNG TRỤC {first}-{last}"),
        (Some((_, only)), _) => format!("MẶT ĐỨNG TRỤC {only}"),
        _ => {
            let side = match facing {
                Facing::South => "NAM",
                Facing::North => "BẮC",
                Facing::East => "ĐÔNG",
                Facing::West => "TÂY",
            };
            format!("MẶT ĐỨNG {side}")
        }
    }
}
