//! Where the points of a batch lie: given as `[x, y]`, or as the crossing of two labelled grid
//! axes (`{grid: ["B", "3"], off?: [dx, dy]}`), and read in the world or in the model-space UCS
//! (`frame`). Every point of every op is resolved to world coordinates before the first op runs,
//! so a bad reference fails the batch before anything is drawn.

use cadcraft_doc::{Drawing, Handle, Space};
use cadcraft_geom::{Bounds2, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::detect::{self, Axis};
use super::modify::coord;
use super::ops::{Op, Pt};
use super::{invalid, point, units};
use crate::ucs::{self, Frame};
use crate::{EngineError, Result};

/// How far past either end, as a part of its length, an axis still crosses another: labels and
/// bubbles often stop an axis just short of the last axis across it.
const REACH: f64 = 0.1;

/// The crossings the ambiguity error lists.
const MAX_LISTED: usize = 5;

/// The `edit` fields that hold points (a wall's `path`, an opening's `at`, a room's `boundary`
/// and `pick`); the other fields hold none.
const EDIT_POINTS: [&str; 4] = ["path", "at", "boundary", "pick"];

/// A point of an op: `[x, y]`, or the crossing of the axes labelled `grid` moved by `off`.
/// Written back as given, so a room's tag keeps its `pick` and `close` as `[x, y]`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Loc {
    At(Pt),
    Grid(GridRef),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GridRef {
    grid: [String; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    off: Option<Pt>,
}

impl Loc {
    /// The point, within the limits. [`resolve`] has turned every axis reference into a point by
    /// the time an op reads it.
    pub(crate) fn point(&self, field: &str) -> Result<Vec2> {
        match self {
            Loc::At(p) => point(field, *p),
            Loc::Grid(g) => Err(invalid(format!("`{field}` names axes `{}` and `{}` that were not located", g.grid[0], g.grid[1]))),
        }
    }
}

/// The coordinate system a batch's points, `off` and `by` are given in.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FrameName {
    #[default]
    World,
    Ucs,
}

/// What a batch's points are read against: its frame, the grid axes of the drawing and of the
/// batch's own grid ops, and the `grid_window` (world) that picks among repeated axis names.
pub(crate) struct Locator {
    frame: Frame,
    axes: Vec<Axis>,
    window: Option<Bounds2>,
}

/// Turn every point of `ops` into world coordinates on `doc` as the batch found it, and every
/// vector (`by`, `off`) and window into world directions and boxes.
pub(crate) fn resolve(
    doc: &Drawing,
    ops: &mut [Op],
    frame: FrameName,
    grid_window: Option<[Vec2; 2]>,
    scale: f64,
    grid_skip: Option<&[String]>,
) -> Result<()> {
    let frame = match frame {
        FrameName::World => Frame::WORLD,
        FrameName::Ucs => ucs::current(doc, &Space::Model),
    };
    let named = ops.iter_mut().any(names_axes);
    if !named && frame == Frame::WORLD {
        return Ok(());
    }
    let axes = if named { axes(doc, ops, units::model_per_paper_mm(doc, scale), grid_skip) } else { Vec::new() };
    let window = grid_window.map(|[a, b]| world_box(&frame, a, b));
    let locator = Locator { frame, axes, window };
    for (i, op) in ops.iter_mut().enumerate() {
        visit(op, &mut |slot| locator.rewrite(slot)).map_err(|e| match e {
            EngineError::BadParams { msg, .. } => invalid(format!("op {i}: {msg}")),
            other => other,
        })?;
    }
    Ok(())
}

/// The labelled axes points may name: the drawing's (its grids' axes first, then those detected,
/// nested ones included), then those the batch's grid ops will draw, lettered leaving out `skip`.
fn axes(doc: &Drawing, ops: &[Op], paper: f64, skip: Option<&[String]>) -> Vec<Axis> {
    let mut out: Vec<Axis> = detect::axes(doc, None).into_iter().filter(|a| a.label.is_some()).collect();
    for op in ops {
        if let Op::Grid(g) = op {
            out.extend(g.lines(paper, skip).into_iter().map(|l| Axis {
                id: None,
                label: Some(l.label),
                a: l.a,
                b: l.b,
                layer: String::new(),
                handle: Handle(0),
                nested: false,
            }));
        }
    }
    out
}

impl Locator {
    /// `l` in world coordinates.
    fn point(&self, l: &Loc) -> Result<Vec2> {
        match l {
            Loc::At([x, y]) => Ok(self.place(Vec2::new(*x, *y))),
            Loc::Grid(g) => {
                let at = self.crossing(&g.grid[0], &g.grid[1])?;
                Ok(g.off.map_or(at, |off| at + self.vector(off)))
            }
        }
    }

    /// `v` as a world direction: turned with the frame, never shifted by its origin.
    fn vector(&self, [x, y]: Pt) -> Vec2 {
        let v = Vec2::new(x, y);
        if self.frame == Frame::WORLD { v } else { v.rotate(self.frame.angle) }
    }

    fn place(&self, p: Vec2) -> Vec2 {
        if self.frame == Frame::WORLD { p } else { self.frame.to_world(p) }
    }

    /// The one place the axes labelled `a` and `b` cross within `grid_window`.
    fn crossing(&self, a: &str, b: &str) -> Result<Vec2> {
        let (a, b) = (a.trim(), b.trim());
        let first = self.labelled(a)?;
        let second = self.labelled(b)?;
        let mut found: Vec<Vec2> = Vec::new();
        for p in &first {
            for q in &second {
                if let Some(x) = cross(p, q).filter(|x| !found.iter().any(|f| same_place(*f, *x))) {
                    found.push(x);
                }
            }
        }
        match found[..] {
            [x] => Ok(x),
            [] => Err(invalid(format!("axes `{a}` and `{b}` do not cross"))),
            _ => {
                let mut places: Vec<String> = found.iter().take(MAX_LISTED).map(|p| format!("[{}, {}]", coord(p.x), coord(p.y))).collect();
                if found.len() > MAX_LISTED {
                    places.push("…".into());
                }
                Err(invalid(format!(
                    "axes `{a}` and `{b}` cross at {} places ({}); give `grid_window` around the plan you mean",
                    found.len(),
                    places.join(", ")
                )))
            }
        }
    }

    /// The axes labelled `label` that meet the window; fails when the drawing has none at all.
    fn labelled(&self, label: &str) -> Result<Vec<&Axis>> {
        let all: Vec<&Axis> = self.axes.iter().filter(|x| x.label.as_deref().map(str::trim) == Some(label)).collect();
        if all.is_empty() {
            return Err(invalid(format!("there is no axis `{label}` in the drawing")));
        }
        Ok(all.into_iter().filter(|x| self.window.is_none_or(|w| Bounds2::new(x.a, x.b).intersects(&w))).collect())
    }

    fn rewrite(&self, slot: Slot) -> Result<()> {
        match slot {
            Slot::Loc(l) => {
                let p = self.point(l)?;
                *l = Loc::At([p.x, p.y]);
            }
            Slot::Vector(v) => {
                let w = self.vector(*v);
                *v = [w.x, w.y];
            }
            Slot::Window(w) => {
                let b = world_box(&self.frame, Vec2::new(w[0][0], w[0][1]), Vec2::new(w[1][0], w[1][1]));
                *w = [[b.min.x, b.min.y], [b.max.x, b.max.y]];
            }
            // A value that holds no point is left for the op to refuse.
            Slot::Json(v) => {
                if let Ok(l) = Loc::deserialize(&*v) {
                    *v = self.json(&l)?;
                } else if let Ok(list) = Vec::<Loc>::deserialize(&*v) {
                    *v = Value::Array(list.iter().map(|l| self.json(l)).collect::<Result<_>>()?);
                }
            }
        }
        Ok(())
    }

    fn json(&self, l: &Loc) -> Result<Value> {
        let p = self.point(l)?;
        Ok(json!([p.x, p.y]))
    }
}

/// Where the axis `p` crosses the axis `q`, each reaching [`REACH`] of its length past its ends.
fn cross(p: &Axis, q: &Axis) -> Option<Vec2> {
    let (d, e) = (p.b - p.a, q.b - q.a);
    let den = d.cross(e);
    if den.abs() <= 1e-9 * d.len() * e.len() {
        return None;
    }
    let w = q.a - p.a;
    let (t, u) = (w.cross(e) / den, w.cross(d) / den);
    let reaches = |s: f64| (-REACH..=1.0 + REACH).contains(&s);
    if !(reaches(t) && reaches(u)) {
        return None;
    }
    let mut at = p.a + d * t;
    // An upright or level axis fixes one coordinate; take it as drawn, free of rounding.
    for (axis, dir) in [(p, d), (q, e)] {
        if dir.x == 0.0 {
            at.x = axis.a.x;
        }
        if dir.y == 0.0 {
            at.y = axis.a.y;
        }
    }
    Some(at)
}

fn same_place(p: Vec2, q: Vec2) -> bool {
    p.near(q, 1e-6 * (1.0 + p.x.abs().max(p.y.abs())))
}

/// The world box around the frame's rectangle with corners `a` and `b`.
fn world_box(frame: &Frame, a: Vec2, b: Vec2) -> Bounds2 {
    if *frame == Frame::WORLD {
        return Bounds2::new(a, b);
    }
    Bounds2::from_points([a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)].map(|p| frame.to_world(p)))
}

/// A place in an op that holds a point, a vector, a window or, in `edit`, a field that may hold
/// points.
enum Slot<'a> {
    Loc(&'a mut Loc),
    Vector(&'a mut Pt),
    Window(&'a mut [Pt; 2]),
    Json(&'a mut Value),
}

/// Call `f` on every place in `op` that holds a point, a vector or a window.
fn visit(op: &mut Op, f: &mut dyn FnMut(Slot) -> Result<()>) -> Result<()> {
    match op {
        Op::Wall(w) => w.path.iter_mut().try_for_each(|l| f(Slot::Loc(l))),
        Op::Opening(o) => std::iter::once(&mut o.at).chain(o.into.iter_mut()).chain(o.hinge_toward.iter_mut()).try_for_each(|l| f(Slot::Loc(l))),
        Op::Room(r) => {
            r.boundary.iter_mut().flatten().chain(r.pick.iter_mut()).chain(r.close.iter_mut().flatten().flatten()).try_for_each(|l| f(Slot::Loc(l)))
        }
        Op::Dims(d) => d.points.iter_mut().try_for_each(|l| f(Slot::Loc(l))),
        Op::Text(t) => f(Slot::Loc(&mut t.at)),
        Op::Level(l) => f(Slot::Loc(&mut l.at)),
        Op::NorthArrow(n) => f(Slot::Loc(&mut n.at)),
        Op::ViewTitle(v) => f(Slot::Loc(&mut v.at)),
        Op::SectionMark(m) => [&mut m.from, &mut m.to].into_iter().try_for_each(|l| f(Slot::Loc(l))),
        Op::ElevationMark(m) => f(Slot::Loc(&mut m.at)),
        Op::Schedule(s) => f(Slot::Loc(&mut s.at)),
        Op::Block(b) => f(Slot::Loc(&mut b.at)),
        Op::DetailMark(m) => std::iter::once(&mut m.at).chain(m.around.as_mut().map(|a| &mut a.center)).try_for_each(|l| f(Slot::Loc(l))),
        Op::Move(m) => f(Slot::Vector(&mut m.by)),
        Op::Edit(e) => e.fields.iter_mut().filter(|(k, _)| EDIT_POINTS.contains(&k.as_str())).try_for_each(|(_, v)| f(Slot::Json(v))),
        Op::Adopt(a) => {
            if let Some(l) = a.at.as_mut() {
                f(Slot::Loc(l))?;
            }
            a.window.as_mut().map_or(Ok(()), |w| f(Slot::Window(w)))
        }
        Op::Column(c) => f(Slot::Loc(&mut c.at)),
        Op::Beam(b) => b.path.iter_mut().try_for_each(|l| f(Slot::Loc(l))),
        Op::Slab(s) => s.boundary.iter_mut().flatten().chain(s.holes.iter_mut().flatten()).try_for_each(|l| f(Slot::Loc(l))),
        Op::Stair(s) => f(Slot::Loc(&mut s.start)),
        Op::Fixture(x) => f(Slot::Loc(&mut x.at)),
        Op::Lift(l) => f(Slot::Loc(&mut l.at)),
        Op::Ramp(r) => r.path.iter_mut().try_for_each(|l| f(Slot::Loc(l))),
        Op::Section(x) => x.cut.iter_mut().flatten().chain(x.at.iter_mut()).try_for_each(|l| f(Slot::Loc(l))),
        Op::Elevation(x) => x.at.iter_mut().try_for_each(|l| f(Slot::Loc(l))),
        Op::Footing(x) => f(Slot::Loc(&mut x.at)),
        Op::MepPoint(x) => f(Slot::Loc(&mut x.at)),
        Op::MepRun(r) => r.path.iter_mut().try_for_each(|l| f(Slot::Loc(l))),
        Op::Legend(x) => f(Slot::Loc(&mut x.at)),
        Op::Plan(p) => {
            f(Slot::Loc(&mut p.origin))?;
            f(Slot::Window(&mut p.extent))
        }
        Op::Grid(_) | Op::Raw(_) | Op::Delete(_) => Ok(()),
    }
}

/// Whether a point of `op` names axes.
fn names_axes(op: &mut Op) -> bool {
    let grid = |l: &Loc| matches!(l, Loc::Grid(_));
    let mut named = false;
    let _ = visit(op, &mut |slot| {
        named |= match slot {
            Slot::Loc(l) => grid(l),
            Slot::Json(v) => Loc::deserialize(&*v).is_ok_and(|l| grid(&l)) || Vec::<Loc>::deserialize(&*v).is_ok_and(|list| list.iter().any(grid)),
            Slot::Vector(_) | Slot::Window(_) => false,
        };
        Ok(())
    });
    named
}
