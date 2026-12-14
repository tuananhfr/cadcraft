//! Trim crossing curves on the picked side of one boundary, in a single undo step.

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::{Arc, Line, Polyline, Segment, TAU, Vec2, intersect_segments, norm_angle};
use serde_json::{Value, json};

use super::modify::{Edges, trim};
use super::{CommandSpec, bad, point_req, targets};
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

const MAX_SEGMENTS: usize = 10_000;
const MAX_PICKS: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("extrim", "Trim to Boundary", run)
        .params("{handle: boundary, side: [x,y]}: trim crossing lines, arcs, circles and 2D polylines on that side of a line, circle or closed 2D polyline; locked layers and non-crossing objects stay")
        .interactive(|_| Ok(Box::new(ExtrimM::default())))]
}

enum Boundary {
    Line(Line),
    Circle(Vec2, f64),
    Polyline(Polyline),
}

impl Boundary {
    fn read(kind: &EntityKind) -> Result<Self> {
        match kind {
            EntityKind::Line(l) if l.a.xy().dist(l.b.xy()) > 1e-9 => Ok(Self::Line(Line::new(l.a.xy(), l.b.xy()))),
            EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 1e-9 => Ok(Self::Circle(c.center.xy(), c.radius)),
            EntityKind::LwPolyline(p) if p.closed && (3..=MAX_SEGMENTS).contains(&p.vertices.len()) => {
                Ok(Self::Polyline(Polyline { vertices: p.vertices.clone(), closed: true }))
            }
            _ => Err(bad("extrim", "Select a line, circle or closed 2D polyline boundary.")),
        }
    }

    fn side(&self, p: Vec2) -> bool {
        match self {
            Self::Line(l) => (l.b - l.a).cross(p - l.a) > 0.0,
            Self::Circle(c, r) => p.dist(*c) < *r,
            Self::Polyline(pl) => pl.contains(p),
        }
    }

    fn distance(&self, p: Vec2) -> f64 {
        match self {
            Self::Line(l) => l.closest(p).dist(p),
            Self::Circle(c, r) => (p.dist(*c) - r).abs(),
            Self::Polyline(pl) => pl.closest(p).map_or(f64::INFINITY, |q| q.dist(p)),
        }
    }
}

fn segments(kind: &EntityKind) -> Vec<Segment> {
    match kind {
        EntityKind::Line(l) => vec![Segment::Line(Line::new(l.a.xy(), l.b.xy()))],
        EntityKind::Arc(a) => vec![Segment::Arc { arc: Arc::new(a.center.xy(), a.radius, a.start, a.end), ccw: true }],
        EntityKind::Circle(c) => vec![Segment::Arc { arc: Arc::new(c.center.xy(), c.radius, 0.0, TAU - 1e-12), ccw: true }],
        EntityKind::LwPolyline(p) if p.vertices.len() <= MAX_SEGMENTS => Polyline { vertices: p.vertices.clone(), closed: p.closed }.segments(),
        _ => Vec::new(),
    }
}

fn parameter(seg: &Segment, p: Vec2) -> f64 {
    match seg {
        Segment::Line(l) => l.param_of(p),
        Segment::Arc { arc, ccw } => {
            let t = norm_angle(arc.center.angle_to(p) - arc.start) / arc.sweep();
            if *ccw { t } else { 1.0 - t }
        }
    }
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let boundary = targets(s, p)?.first().copied().ok_or_else(|| bad("extrim", "Select a boundary object."))?;
    let side = point_req("extrim", p, "side")?;
    let space = s.space();
    let d = s.doc()?;
    if !d.space(&space).is_some_and(|st| st.iter().any(|e| e.handle == boundary)) {
        return Err(bad("extrim", "Select a boundary in the current space."));
    }
    let entity = d.entity(boundary).ok_or_else(|| bad("extrim", "Select a boundary object."))?;
    let region = Boundary::read(&entity.kind)?;
    if region.distance(side) < 1e-8 {
        return Err(bad("extrim", "Pick a point away from the boundary."));
    }
    let chosen = region.side(side);
    let edges = segments(&entity.kind);
    let mut work = Vec::new();
    let mut skipped_locked = 0;
    let mut budget = 0usize;
    let mut pick_count = 0usize;
    for e in d.space(&space).into_iter().flat_map(|st| st.iter()) {
        if e.handle == boundary || !e.common.visible || d.layer(&e.common.layer).is_some_and(|l| l.frozen || !l.on) {
            continue;
        }
        if super::curves::is_locked(s, e.handle) {
            skipped_locked += 1;
            continue;
        }
        let segs = segments(&e.kind);
        let mut picks = Vec::new();
        let mut crosses = false;
        let mut retains = false;
        for seg in segs {
            budget = budget.saturating_add(edges.len());
            if budget > 2_000_000 {
                return Err(bad("extrim", "Too many boundary intersections; simplify the selection."));
            }
            let mut ts = vec![0.0, 1.0];
            for cut in &edges {
                let hits = intersect_segments(&seg, cut);
                crosses |= !hits.is_empty();
                ts.extend(hits.into_iter().map(|x| parameter(&seg, x)).filter(|t| t.is_finite() && *t > 1e-9 && *t < 1.0 - 1e-9));
            }
            ts.sort_by(f64::total_cmp);
            ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
            for pair in ts.windows(2) {
                let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else { continue };
                let mid = seg.at((a + b) * 0.5);
                if mid.is_finite() && region.distance(mid) > 1e-8 {
                    if region.side(mid) == chosen {
                        picks.push(mid);
                    } else {
                        retains = true;
                    }
                }
            }
        }
        if crosses && retains && !picks.is_empty() {
            pick_count = pick_count.saturating_add(picks.len());
            work.push((e.handle, picks));
        }
        if pick_count > MAX_PICKS {
            return Err(bad("extrim", "Too many boundary intersections; simplify the selection."));
        }
    }
    let only = [boundary];
    let mut trimmed = 0;
    for (handle, picks) in work {
        let mut live = vec![handle];
        for at in picks {
            let d = s.doc()?;
            let target =
                live.iter().copied().find(|h| d.entity(*h).is_some_and(|e| segments(&e.kind).iter().any(|seg| seg.closest(at).dist(at) <= 1e-6)));
            let Some(h) = target else { continue };
            let new = trim(s, h, at, Edges { only: Some(&only), implied: false })?;
            live.retain(|old| *old != h);
            live.extend(new);
            trimmed += 1;
        }
    }
    Ok(json!({"trimmed": trimmed, "skippedLocked": skipped_locked}))
}

#[derive(Default)]
struct ExtrimM {
    boundary: Option<Handle>,
}

impl Interactive for ExtrimM {
    fn name(&self) -> &'static str {
        "EXTRIM"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        Prompt::new(if self.boundary.is_some() { "Pick the side to trim" } else { "Select a boundary object" }, Accept::POINT)
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        match input {
            Input::Point(at) => match self.boundary {
                Some(h) => {
                    run(s, &json!({"handle": h.hex(), "side": [at.x, at.y]}))?;
                    Ok(Step::Done)
                }
                None => {
                    let ap = s.pixel_size() * s.settings.pickbox.max(1.0) * 1.5;
                    let h = crate::select::pick(s.doc()?, &s.space(), at, ap).ok_or_else(|| bad("extrim", "Select a boundary object."))?;
                    let e = s.doc()?.entity(h).ok_or_else(|| bad("extrim", "Select a boundary object."))?;
                    Boundary::read(&e.kind)?;
                    self.boundary = Some(h);
                    Ok(Step::Continue)
                }
            },
            Input::Enter => Ok(Step::Cancel),
            _ => Ok(Step::Continue),
        }
    }
}
