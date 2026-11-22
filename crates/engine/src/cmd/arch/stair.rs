//! The `stair` op: straight, L and U stairs as runs and landings between a plan's level and the
//! next, drawn as seen on a plan: the treads, the walk line with its arrow, and where the cut plane
//! breaks the stair with the treads above it hidden.

use std::collections::BTreeSet;

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, LwPolyline, VAlign};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

use super::joins::line;
use super::layers::ensure_linetype;
use super::ops::{Stair, StairShow};
use super::stair_layout::{self, Layout};
use super::tag::{self, read_tag};
use super::text::label;
use super::wall::VALID_TOL;
use super::{Build, Ctx, LIMIT, Role, invalid, plan, positive, units};
use crate::Result;

pub(crate) const KIND: &str = "stair";

const MAX_RISER_MM: f64 = 175.0;
/// A riser within this many mm of the maximum is on it, so 3500 mm in 20 risers passes.
const RISER_SLACK_MM: f64 = 1e-6;
const GOING_MM: f64 = 260.0;
const WAIST_MM: f64 = 120.0;
/// Height of the plan's cut plane above the floor.
const CUT_MM: f64 = 1200.0;
const ARROW_MM: f64 = 150.0;
const TEXT_MM: f64 = 250.0;
/// How far before the foot the `LÊN` / `XUỐNG` text stands.
const TEXT_GAP_MM: f64 = 300.0;
const MAX_RISERS: u32 = 500;
const TURNS: [f64; 5] = [0.0, 90.0, -90.0, 180.0, -180.0];

/// A stair whose first run lies where its tag puts it.
pub(crate) struct StairRec {
    pub id: String,
    pub plan: Option<String>,
    pub layout: Layout,
    pub riser: f64,
    pub going: f64,
    #[allow(dead_code, reason = "sections count each run's own risers; nothing reads the total yet")]
    pub risers: u32,
    /// `None` in a tag written without it.
    pub waist: Option<f64>,
}

impl Build for Stair {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let start = self.start.point("start")?;
        if !(self.angle.is_finite() && self.angle.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a number of degrees"));
        }
        let width = positive("width", self.width)?;
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), start)?
            .ok_or_else(|| invalid("a stair rises from a plan's level to the next: give `plan` or start it inside a plan's extent"))?;
        let levels = plan::levels(&plan::plans(cx.doc));
        let level = &on.level;
        let rise = plan::above(&levels, &level.id)
            .map(|next| next.elevation - level.elevation)
            .or_else(|| plan::storey_height(&levels, &level.id))
            .filter(|r| r.is_finite() && *r > 0.0)
            .ok_or_else(|| invalid(format!("the stair needs the height of level `{}`; give the plan's level a `height`", level.id)))?;
        let fewest = (rise / units::mm(cx.doc, MAX_RISER_MM)).ceil().clamp(2.0, f64::from(MAX_RISERS)) as u32;
        let risers = self.risers.unwrap_or(fewest);
        if !(2..=MAX_RISERS).contains(&risers) {
            return Err(invalid(format!("`risers` must be from 2 to {MAX_RISERS}")));
        }
        let riser_mm = rise / f64::from(risers) / units::mm(cx.doc, 1.0);
        if riser_mm > MAX_RISER_MM + RISER_SLACK_MM {
            return Err(invalid(format!(
                "STAIR_RISER: {risers} risers make each riser {:.1} mm, over the {MAX_RISER_MM} mm maximum; give `risers` of at least {fewest} or leave it out",
                riser_mm
            )));
        }
        let riser = rise / f64::from(risers);
        let going = match self.going {
            Some(g) => positive("going", g)?,
            None => units::mm(cx.doc, GOING_MM),
        };
        let mut last = 0;
        for l in &self.landings {
            if l.at <= last || l.at >= risers {
                return Err(invalid(format!("`landings`: each `at` must be greater than the one before, from 1 to {}", risers - 1)));
            }
            if !TURNS.contains(&l.turn) {
                return Err(invalid("`landings`: `turn` must be 0, 90, -90, 180 or -180"));
            }
            last = l.at;
        }
        let landings: Vec<(u32, f64)> = self.landings.iter().map(|l| (l.at, l.turn)).collect();
        let layout = lay_out(start, self.angle, width, risers, riser, going, &landings, level.elevation);
        let show = self.show.unwrap_or_default();
        let id = tag::new_id(self.id.as_deref(), "st", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.id.as_str(),
            "start": [start.x, start.y],
            "angle": self.angle,
            "width": width,
            "risers": risers,
            "riser": riser,
            "going": going,
            "waist": units::mm(cx.doc, WAIST_MM),
            "landings": landings.iter().map(|(at, turn)| json!({"at": at, "turn": turn})).collect::<Vec<_>>(),
            "show": show_name(show),
        });

        let mut made = Vec::new();
        for ring in layout.runs.iter().map(|r| r.ring(width)).chain(layout.pads.iter().map(|p| p.ring.clone())) {
            made.push(cx.add_tagged(Role::Stair, polyline(&ring, true), KIND, &data)?);
        }
        // Treads above the cut plane are seen through it: hidden, past a break line where it cuts.
        let cut = (show == StairShow::Base).then(|| (units::mm(cx.doc, CUT_MM) / riser).ceil() as u32).filter(|k| *k <= risers);
        let ltscale = units::linetype_scale(cx.doc, cx.scale.k);
        let mut first = 0;
        for run in &layout.runs {
            let n = run.u.perp() * (width / 2.0);
            for i in 0..run.risers {
                let at = run.start + run.u * (f64::from(i) * going);
                let h = cx.add_tagged(Role::Stair, line(at - n, at + n), KIND, &data)?;
                if cut.is_some_and(|k| first + i >= k) {
                    ensure_linetype(cx.doc, "HIDDEN");
                    cx.doc.modify_entity(h, |e| {
                        e.common.linetype = "HIDDEN".into();
                        e.common.ltscale = ltscale;
                    })?;
                }
                made.push(h);
            }
            if let Some(k) = cut
                && (first..first + run.risers).contains(&(k - 1))
            {
                let y = f64::from(k - 1 - first) * going;
                let (a, b) = (run.start + run.u * (y - going / 2.0) - n, run.start + run.u * (y + going / 2.0) + n);
                made.push(cx.add_tagged(Role::Stair, line(a, b), KIND, &data)?);
            }
            first += run.risers;
        }
        let walk: Vec<Vec2> = layout.walk.iter().map(|(p, _)| *p).collect();
        made.push(cx.add_tagged(Role::Stair, polyline(&walk, false), KIND, &data)?);
        let (tip, toward) = match (show, walk.as_slice()) {
            (StairShow::Top, [a, b, ..]) => (*a, *a - *b),
            (_, [.., a, b]) => (*b, *b - *a),
            _ => (start, Vec2::ZERO),
        };
        let back = toward.normalized() * -units::mm(cx.doc, ARROW_MM);
        if back != Vec2::ZERO {
            for turn in [30f64, -30.0] {
                made.push(cx.add_tagged(Role::Stair, line(tip, tip + back.rotate(turn.to_radians())), KIND, &data)?);
            }
        }
        let foot = layout.runs.first().map_or(Vec2::ZERO, |r| r.u);
        let word = if show == StairShow::Top { "XUỐNG" } else { "LÊN" };
        let at = start - foot * units::mm(cx.doc, TEXT_GAP_MM);
        let text = label(cx, at, word, units::mm(cx.doc, TEXT_MM), HAlign::Center, VAlign::Middle);
        made.push(cx.add_tagged(Role::Stair, EntityKind::Text(text), KIND, &data)?);
        cx.id = Some(id);
        Ok(made)
    }
}

fn show_name(show: StairShow) -> &'static str {
    match show {
        StairShow::Base => "base",
        StairShow::Top => "top",
        StairShow::Full => "full",
    }
}

fn polyline(points: &[Vec2], closed: bool) -> EntityKind {
    EntityKind::LwPolyline(LwPolyline {
        vertices: points.iter().copied().map(PolyVertex::new).collect(),
        closed,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    })
}

/// The runs between the landings (`at` riser, `turn`), each a going shorter than its risers, as
/// UbotBIM lays out a stair, rising `riser` a step from `base`.
#[allow(clippy::too_many_arguments, reason = "the stair's own fields, read from an op or a tag")]
fn lay_out(start: Vec2, angle: f64, width: f64, risers: u32, riser: f64, going: f64, landings: &[(u32, f64)], base: f64) -> Layout {
    let mut breaks = vec![0];
    breaks.extend(landings.iter().map(|(at, _)| *at));
    breaks.push(risers);
    let runs = breaks
        .windows(2)
        .map(|w| (f64::from(w[1] - w[0] - 1) * going, (base + f64::from(w[0]) * riser, base + f64::from(w[1]) * riser), w[1] - w[0]))
        .collect();
    let turns: Vec<f64> = landings.iter().map(|(_, turn)| *turn).collect();
    stair_layout::chain(start, angle, width, runs, &turns)
}

/// The stairs whose first run's outline lies where their tag puts it; the first of a repeated id
/// wins.
pub(crate) fn stairs(doc: &Drawing) -> Vec<StairRec> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != KIND || !p.closed || seen.contains(data.get("id").and_then(Value::as_str).unwrap_or_default()) {
            continue;
        }
        let Some(rec) = from_tag(&data) else { continue };
        let Some(ring) = rec.layout.runs.first().map(|r| r.ring(rec.layout.width)) else { continue };
        let placed = p.vertices.len() == ring.len() && p.vertices.iter().zip(&ring).all(|(v, w)| v.p.near(*w, VALID_TOL));
        if placed && seen.insert(rec.id.clone()) {
            out.push(rec);
        }
    }
    out
}

fn from_tag(data: &Value) -> Option<StairRec> {
    let num = |k: &str| data.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() <= LIMIT);
    let start = data.get("start")?;
    let start = Vec2::new(start.get(0)?.as_f64()?, start.get(1)?.as_f64()?);
    let risers = u32::try_from(data.get("risers")?.as_u64()?).ok().filter(|n| (2..=MAX_RISERS).contains(n))?;
    let (riser, going, width) = (num("riser")?, num("going")?, num("width")?);
    let mut landings = Vec::new();
    let mut last = 0;
    for l in data.get("landings").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let at = u32::try_from(l.get("at")?.as_u64()?).ok()?;
        let turn = l.get("turn")?.as_f64()?;
        if at <= last || at >= risers || !TURNS.contains(&turn) {
            return None;
        }
        last = at;
        landings.push((at, turn));
    }
    if !(riser > 0.0 && going > 0.0 && width > 0.0) {
        return None;
    }
    let layout = lay_out(start, num("angle").unwrap_or(0.0), width, risers, riser, going, &landings, 0.0);
    Some(StairRec {
        id: data.get("id")?.as_str()?.to_string(),
        plan: data.get("plan").and_then(Value::as_str).map(str::to_string),
        layout,
        riser,
        going,
        risers,
        waist: num("waist"),
    })
}
