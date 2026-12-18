//! Structural member drawings, each from its main sizes (written from how such members are
//! drawn, no other program's code or data):
//!
//! - LINTEL: a lintel over an opening: elevation with its bars and links, and its section;
//! - PADFOOTING: a pad footing under a column: plan, and section with its lean concrete and bars;
//! - PILECAP: a pile cap on 1 to 9 piles in the usual layouts: plan, and section with the piles;
//! - STRIPFOOTING: the section of a strip footing (a slab with a rib on it) and its bars;
//! - STAIRFLIGHT: the section of a stair flight and its top landing, with its bottom bars.
//!
//! Concrete is drawn on the current layer and hatched; bars go on layer THEP. One prompt
//! machine ([`FormM`]) serves them all: a point, with a keyword for each size.

use std::collections::BTreeMap;

use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

use super::detail::concrete_hatch;
use super::plan::{column_size, common_on, fmt_size};
use super::{hex, patterned, positive};
use crate::cmd::helpers::{circle, line, lwpoly};
use crate::cmd::machines::number;
use crate::cmd::{CommandSpec, bad, point_param, str_param};
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

/// The layer bars are drawn on.
const BAR_LAYER: &str = "THEP";
/// Bars drawn in a section: dots of this radius (a 16 mm bar, the drawing in millimetres).
const BAR_R: f64 = 8.0;
/// Most bars or links one view draws.
const MAX_BARS: usize = 500;
/// Largest size any member takes (100 m in millimetres).
const MAX_SIZE: f64 = 100_000.0;

/// One size a member is drawn from: its JSON key(s), its keyword and prompt, its default.
/// Two keys: a `b x h` pair typed as one answer.
struct Field {
    keys: &'static [&'static str],
    kw: &'static str,
    prompt: &'static str,
    default: &'static [f64],
    whole: bool,
}

struct Member {
    id: &'static str,
    name: &'static str,
    point: &'static str,
    done: &'static str,
    fields: &'static [Field],
    sketch: fn(Vec2, &Sizes) -> Result<Sketch>,
}

type Sizes = BTreeMap<&'static str, f64>;

const LINTEL: Member = Member {
    id: "lintel",
    name: "LINTEL",
    point: "Specify the opening's top left corner",
    done: "Drew the lintel",
    fields: &[
        Field { keys: &["span"], kw: "Span", prompt: "Specify the opening width", default: &[1200.0], whole: false },
        Field { keys: &["bearing"], kw: "Bearing", prompt: "Specify the bearing on each side", default: &[200.0], whole: false },
        Field {
            keys: &["width", "height"],
            kw: "Section",
            prompt: "Enter the lintel section b x h (e.g. 220x200)",
            default: &[220.0, 200.0],
            whole: false,
        },
        Field { keys: &["links"], kw: "Links", prompt: "Specify the link spacing", default: &[150.0], whole: false },
    ],
    sketch: lintel,
};

const PADFOOTING: Member = Member {
    id: "padfooting",
    name: "PADFOOTING",
    point: "Specify the footing centre",
    done: "Drew the pad footing",
    fields: &[
        Field { keys: &["a", "b"], kw: "Size", prompt: "Enter the footing size a x b (e.g. 1800x1800)", default: &[1800.0, 1800.0], whole: false },
        Field { keys: &["depth"], kw: "Depth", prompt: "Specify the footing depth", default: &[500.0], whole: false },
        Field { keys: &["cx", "cy"], kw: "Column", prompt: "Enter column size b x h (e.g. 300x400)", default: &[300.0, 300.0], whole: false },
        Field { keys: &["spacing"], kw: "Bars", prompt: "Specify the bar spacing", default: &[200.0], whole: false },
    ],
    sketch: padfooting,
};

const PILECAP: Member = Member {
    id: "pilecap",
    name: "PILECAP",
    point: "Specify the pile cap centre",
    done: "Drew the pile cap",
    fields: &[
        Field { keys: &["piles"], kw: "Piles", prompt: "Enter the number of piles (1 to 9)", default: &[4.0], whole: true },
        Field { keys: &["pile"], kw: "Size", prompt: "Specify the pile size", default: &[300.0], whole: false },
        Field { keys: &["spacing"], kw: "Spacing", prompt: "Specify the pile spacing", default: &[900.0], whole: false },
        Field { keys: &["edge"], kw: "Edge", prompt: "Specify the distance from a pile centre to the cap edge", default: &[300.0], whole: false },
        Field { keys: &["depth"], kw: "Depth", prompt: "Specify the cap depth", default: &[800.0], whole: false },
        Field { keys: &["cx", "cy"], kw: "Column", prompt: "Enter column size b x h (e.g. 300x400)", default: &[400.0, 400.0], whole: false },
    ],
    sketch: pilecap,
};

const STRIPFOOTING: Member = Member {
    id: "stripfooting",
    name: "STRIPFOOTING",
    point: "Specify the section's bottom centre",
    done: "Drew the strip footing section",
    fields: &[
        Field { keys: &["width"], kw: "Width", prompt: "Specify the footing width", default: &[1200.0], whole: false },
        Field { keys: &["slab"], kw: "Slab", prompt: "Specify the footing slab thickness", default: &[300.0], whole: false },
        Field { keys: &["rib", "ribHeight"], kw: "Rib", prompt: "Enter the rib size b x h (e.g. 300x500)", default: &[300.0, 500.0], whole: false },
        Field { keys: &["spacing"], kw: "Bars", prompt: "Specify the bar spacing", default: &[200.0], whole: false },
    ],
    sketch: stripfooting,
};

const STAIRFLIGHT: Member = Member {
    id: "stairflight",
    name: "STAIRFLIGHT",
    point: "Specify the foot of the first riser",
    done: "Drew the stair flight section",
    fields: &[
        Field { keys: &["steps"], kw: "Steps", prompt: "Enter the number of risers", default: &[10.0], whole: true },
        Field { keys: &["rise"], kw: "Rise", prompt: "Specify the riser height", default: &[150.0], whole: false },
        Field { keys: &["going"], kw: "Going", prompt: "Specify the tread depth", default: &[280.0], whole: false },
        Field { keys: &["waist"], kw: "Waist", prompt: "Specify the waist thickness", default: &[120.0], whole: false },
        Field { keys: &["landing"], kw: "Landing", prompt: "Specify the landing length", default: &[1200.0], whole: false },
    ],
    sketch: stairflight,
};

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("lintel", "Lintel", |s, p| run(&LINTEL, s, p))
            .alias(&["at", "kcs_velanhto"])
            .menu(&["Tools", "Structural Quick Tools", "Lintel"])
            .params("{at: [x,y] (the opening's top left corner), span?: 1200, bearing?: 200, width?: 220, height?: 200, links?: 150 (link spacing), layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(FormM::new(&LINTEL)))),
        CommandSpec::new("padfooting", "Pad Footing", |s, p| run(&PADFOOTING, s, p))
            .alias(&["ifd", "kcsifde"])
            .menu(&["Tools", "Structural Quick Tools", "Pad Footing"])
            .params("{at: [x,y] (centre), a?: 1800, b?: 1800, depth?: 500, cx?: 300, cy?: 300 (column), spacing?: 200 (bars), layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(FormM::new(&PADFOOTING)))),
        CommandSpec::new("pilecap", "Pile Cap", |s, p| run(&PILECAP, s, p))
            .alias(&["pfd", "vdc", "vemongcoc", "vematbangdaicoc2"])
            .menu(&["Tools", "Structural Quick Tools", "Pile Cap"])
            .params("{at: [x,y] (centre), piles?: 4 (1 to 9), pile?: 300 (size), spacing?: 900, edge?: 300 (pile centre to cap edge), depth?: 800, cx?: 400, cy?: 400 (column), layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(FormM::new(&PILECAP)))),
        CommandSpec::new("stripfooting", "Strip Footing Section", |s, p| run(&STRIPFOOTING, s, p))
            .alias(&["sfd", "vemongbang"])
            .menu(&["Tools", "Structural Quick Tools", "Strip Footing Section"])
            .params("{at: [x,y] (bottom centre), width?: 1200, slab?: 300, rib?: 300, ribHeight?: 500, spacing?: 200 (bars), layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(FormM::new(&STRIPFOOTING)))),
        CommandSpec::new("stairflight", "Stair Flight Section", |s, p| run(&STAIRFLIGHT, s, p))
            .alias(&["vct", "vct3", "kcsvecauthang", "kcsvecauthang3ve"])
            .menu(&["Tools", "Structural Quick Tools", "Stair Flight Section"])
            .params("{at: [x,y] (foot of the first riser), steps?: 10, rise?: 150, going?: 280, waist?: 120, landing?: 1200, layer?: name} → {handles}")
            .interactive(|_| Ok(Box::new(FormM::new(&STAIRFLIGHT)))),
    ]
}

// ---------------------------------------------------------------------------------------------
// Drawing

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pen {
    /// Concrete outlines.
    Line,
    /// What lies behind (dashes about this long).
    Hidden(f64),
    /// Reinforcement.
    Bar,
}

/// A member's drawing before it is added: what to draw with which pen, and which closed outlines
/// get the concrete hatch (with the thinnest size across them).
#[derive(Default)]
struct Sketch {
    items: Vec<(Pen, EntityKind)>,
    hatches: Vec<(Vec<usize>, f64)>,
}

impl Sketch {
    fn add(&mut self, pen: Pen, k: EntityKind) -> usize {
        self.items.push((pen, k));
        self.items.len() - 1
    }
    fn poly(&mut self, pen: Pen, pts: &[Vec2], closed: bool) -> usize {
        self.add(pen, lwpoly(pts.iter().map(|p| PolyVertex::new(*p)).collect(), closed))
    }
    fn rect(&mut self, pen: Pen, x0: f64, y0: f64, x1: f64, y1: f64) -> usize {
        self.poly(pen, &[Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)], true)
    }
    fn seg(&mut self, pen: Pen, a: Vec2, b: Vec2) -> usize {
        self.add(pen, line(a, b))
    }
    /// A bar seen end on.
    fn dot(&mut self, at: Vec2) -> usize {
        self.add(Pen::Bar, circle(at, BAR_R))
    }
    fn hatch(&mut self, loops: &[usize], thin: f64) {
        self.hatches.push((loops.to_vec(), thin));
    }
    /// Bars end on, `spacing` apart, along `from`–`to` (both ends included).
    fn dots_along(&mut self, from: Vec2, to: Vec2, spacing: f64) {
        let len = from.dist(to);
        let n = ((len / spacing).floor() as usize).clamp(1, MAX_BARS);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            self.dot(Vec2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t));
        }
    }
}

fn emit(s: &mut Session, sk: Sketch, layer: Option<&str>) -> Result<Vec<Handle>> {
    let common = common_on(s, layer)?;
    let mut bar = common.clone();
    bar.layer = BAR_LAYER.to_string();
    let space = s.space();
    let mut out = Vec::with_capacity(sk.items.len());
    {
        let d = s.doc_mut()?;
        d.ensure_layer(BAR_LAYER);
        for (pen, k) in sk.items {
            let c = match pen {
                Pen::Line => common.clone(),
                Pen::Bar => bar.clone(),
                Pen::Hidden(period) => {
                    let mut c = common.clone();
                    patterned(d, &mut c, "HIDDEN", period);
                    c
                }
            };
            out.push(d.add(&space, c, k)?);
        }
    }
    for (loops, thin) in sk.hatches {
        let hs: Vec<Handle> = loops.iter().filter_map(|i| out.get(*i).copied()).collect();
        if let Some(h) = concrete_hatch(s, &hs, thin, &common.layer)? {
            out.push(h);
        }
    }
    Ok(out)
}

fn get(v: &Sizes, k: &str) -> f64 {
    v.get(k).copied().unwrap_or(f64::NAN)
}

/// Sizes that must be positive and not huge.
fn sizes_ok(cmd: &str, v: &[f64]) -> Result<()> {
    if v.iter().all(|x| x.is_finite() && *x > 0.0 && *x <= MAX_SIZE) {
        Ok(())
    } else {
        Err(bad(cmd, "the sizes must be positive numbers up to 100000"))
    }
}

// ---------------------------------------------------------------------------------------------
// The members

/// Bar cover in beams and lintels.
const COVER: f64 = 25.0;
/// Bar cover in footings and pile caps.
const COVER_FOOTING: f64 = 50.0;
/// Lean concrete under footings.
const LEAN: f64 = 100.0;

fn lintel(at: Vec2, v: &Sizes) -> Result<Sketch> {
    let (span, bearing, b, h, links) = (get(v, "span"), get(v, "bearing"), get(v, "width"), get(v, "height"), get(v, "links"));
    sizes_ok("lintel", &[span, b, h, links])?;
    if !(bearing.is_finite() && (0.0..=MAX_SIZE).contains(&bearing)) {
        return Err(bad("lintel", "the sizes must be positive numbers up to 100000"));
    }
    let c = COVER;
    if b <= 2.0 * c + 4.0 * BAR_R || h <= 2.0 * c + 4.0 * BAR_R {
        return Err(bad("lintel", "the section is too small for its bars"));
    }
    let mut sk = Sketch::default();
    let (x0, x1, y0, y1) = (at.x - bearing, at.x + span + bearing, at.y, at.y + h);
    // Elevation, the opening's jambs under it.
    sk.rect(Pen::Line, x0, y0, x1, y1);
    for x in [at.x, at.x + span] {
        sk.seg(Pen::Hidden(h / 2.0), Vec2::new(x, y0), Vec2::new(x, y0 - 3.0 * h));
    }
    for y in [y0 + c, y1 - c] {
        sk.seg(Pen::Bar, Vec2::new(x0 + c, y), Vec2::new(x1 - c, y));
    }
    let first = x0 + 50.0;
    let n = (((x1 - 50.0 - first) / links).floor().max(0.0) as usize).min(MAX_BARS);
    for i in 0..=n {
        let x = first + i as f64 * links;
        sk.seg(Pen::Bar, Vec2::new(x, y0 + c), Vec2::new(x, y1 - c));
    }
    // Section to the right.
    let sx = x1 + (2.0 * b).max(600.0);
    let o = sk.rect(Pen::Line, sx, y0, sx + b, y1);
    sk.hatch(&[o], b.min(h));
    sk.rect(Pen::Bar, sx + c, y0 + c, sx + b - c, y1 - c);
    let r = c + 2.0 * BAR_R;
    for (x, y) in [(sx + r, y0 + r), (sx + b - r, y0 + r), (sx + r, y1 - r), (sx + b - r, y1 - r)] {
        sk.dot(Vec2::new(x, y));
    }
    Ok(sk)
}

/// A column stub on a section: from `y` up `len`, `w` wide about `x`.
fn stub(sk: &mut Sketch, x: f64, y: f64, w: f64, len: f64) {
    let o = sk.rect(Pen::Line, x - w / 2.0, y, x + w / 2.0, y + len);
    sk.hatch(&[o], w);
}

/// A column on plan: outline, hatched.
fn column_plan(sk: &mut Sketch, at: Vec2, cx: f64, cy: f64) {
    let o = sk.rect(Pen::Line, at.x - cx / 2.0, at.y - cy / 2.0, at.x + cx / 2.0, at.y + cy / 2.0);
    sk.hatch(&[o], cx.min(cy));
}

fn padfooting(at: Vec2, v: &Sizes) -> Result<Sketch> {
    let (a, b, h, cx, cy, spacing) = (get(v, "a"), get(v, "b"), get(v, "depth"), get(v, "cx"), get(v, "cy"), get(v, "spacing"));
    sizes_ok("padfooting", &[a, b, h, cx, cy, spacing])?;
    if cx >= a || cy >= b {
        return Err(bad("padfooting", "the column must be smaller than the footing"));
    }
    let c = COVER_FOOTING;
    if h <= 2.0 * c || a <= 2.0 * c {
        return Err(bad("padfooting", "the footing is too small for its bars"));
    }
    let mut sk = Sketch::default();
    // Plan: footing, lean concrete under it, the column.
    sk.rect(Pen::Line, at.x - a / 2.0, at.y - b / 2.0, at.x + a / 2.0, at.y + b / 2.0);
    sk.rect(Pen::Hidden(LEAN * 2.0), at.x - a / 2.0 - LEAN, at.y - b / 2.0 - LEAN, at.x + a / 2.0 + LEAN, at.y + b / 2.0 + LEAN);
    column_plan(&mut sk, at, cx, cy);
    // Section along a, under the plan.
    let stub_len = h.max(cx) * 1.2;
    let ys = at.y - b / 2.0 - a.max(b) * 0.3 - (LEAN + h + stub_len);
    let lean = sk.rect(Pen::Line, at.x - a / 2.0 - LEAN, ys, at.x + a / 2.0 + LEAN, ys + LEAN);
    sk.hatch(&[lean], LEAN);
    let yb = ys + LEAN;
    let pad = sk.rect(Pen::Line, at.x - a / 2.0, yb, at.x + a / 2.0, yb + h);
    sk.hatch(&[pad], h.min(a));
    stub(&mut sk, at.x, yb + h, cx, stub_len);
    // Bottom bars: those along a as a line turned up at the ends, those along b end on.
    let (l, r) = (at.x - a / 2.0 + c, at.x + a / 2.0 - c);
    let y = yb + c;
    let up = (h - 2.0 * c).min(10.0 * 2.0 * BAR_R);
    sk.poly(Pen::Bar, &[Vec2::new(l, y + up), Vec2::new(l, y), Vec2::new(r, y), Vec2::new(r, y + up)], false);
    sk.dots_along(Vec2::new(l + BAR_R, y + 2.0 * BAR_R), Vec2::new(r - BAR_R, y + 2.0 * BAR_R), spacing);
    Ok(sk)
}

/// Pile centres about the cap centre in the usual layouts, piles `s` apart.
fn pile_layout(n: usize, s: f64) -> Vec<Vec2> {
    let p = Vec2::new;
    let h = s / 2.0;
    match n {
        1 => vec![p(0.0, 0.0)],
        2 => vec![p(-h, 0.0), p(h, 0.0)],
        3 => {
            let k = s * 3f64.sqrt() / 6.0;
            vec![p(-h, -k), p(h, -k), p(0.0, 2.0 * k)]
        }
        4 => vec![p(-h, -h), p(h, -h), p(-h, h), p(h, h)],
        5 => {
            let d = s / 2f64.sqrt();
            vec![p(-d, -d), p(d, -d), p(0.0, 0.0), p(-d, d), p(d, d)]
        }
        6 => vec![p(-s, -h), p(0.0, -h), p(s, -h), p(-s, h), p(0.0, h), p(s, h)],
        7 => {
            let mut v = vec![p(0.0, 0.0)];
            v.extend((0..6).map(|i| {
                let a = f64::from(i) * std::f64::consts::FRAC_PI_3;
                p(s * a.cos(), s * a.sin())
            }));
            v
        }
        8 => [-1.5, -0.5, 0.5, 1.5].iter().flat_map(|k| [p(k * s, -h), p(k * s, h)]).collect(),
        _ => [-s, 0.0, s].iter().flat_map(|x| [p(*x, -s), p(*x, 0.0), p(*x, s)]).collect(),
    }
}

fn pilecap(at: Vec2, v: &Sizes) -> Result<Sketch> {
    let (n, d, s, edge, h, cx, cy) =
        (get(v, "piles"), get(v, "pile"), get(v, "spacing"), get(v, "edge"), get(v, "depth"), get(v, "cx"), get(v, "cy"));
    sizes_ok("pilecap", &[d, s, edge, h, cx, cy])?;
    if !(n.fract() == 0.0 && (1.0..=9.0).contains(&n)) {
        return Err(bad("pilecap", "a pile cap has 1 to 9 piles"));
    }
    if s < d || edge < d / 2.0 {
        return Err(bad("pilecap", "the piles must not overlap each other or the cap edge"));
    }
    let piles: Vec<Vec2> = pile_layout(n as usize, s).into_iter().map(|q| Vec2::new(at.x + q.x, at.y + q.y)).collect();
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for q in &piles {
        (x0, x1, y0, y1) = (x0.min(q.x), x1.max(q.x), y0.min(q.y), y1.max(q.y));
    }
    let (x0, x1, y0, y1) = (x0 - edge, x1 + edge, y0 - edge, y1 + edge);
    if cx >= x1 - x0 || cy >= y1 - y0 {
        return Err(bad("pilecap", "the column must be smaller than the cap"));
    }
    let mut sk = Sketch::default();
    // Plan: the cap, the piles under it, the column.
    sk.rect(Pen::Line, x0, y0, x1, y1);
    for q in &piles {
        sk.rect(Pen::Hidden(d / 2.0), q.x - d / 2.0, q.y - d / 2.0, q.x + d / 2.0, q.y + d / 2.0);
    }
    column_plan(&mut sk, at, cx, cy);
    // Section along X, under the plan: lean concrete, the cap, the piles below.
    let stub_len = h.max(cx);
    let pile_len = 2.5 * d;
    let ys = y0 - (y1 - y0) * 0.3 - (LEAN + h + stub_len);
    let lean = sk.rect(Pen::Line, x0 - LEAN, ys, x1 + LEAN, ys + LEAN);
    sk.hatch(&[lean], LEAN);
    let yb = ys + LEAN;
    let cap = sk.rect(Pen::Line, x0, yb, x1, yb + h);
    sk.hatch(&[cap], h.min(x1 - x0));
    stub(&mut sk, at.x, yb + h, cx, stub_len);
    let mut xs: Vec<f64> = Vec::new();
    for q in &piles {
        if !xs.iter().any(|x| (x - q.x).abs() < d / 2.0) {
            xs.push(q.x);
        }
    }
    for x in xs {
        // Through the lean concrete up to the cap.
        sk.rect(Pen::Line, x - d / 2.0, ys - pile_len, x + d / 2.0, yb);
    }
    // Bars: a bottom mesh just over the pile heads, a top mesh under the top.
    let c = COVER_FOOTING;
    let bottom = yb + 100.0_f64.min(h / 4.0) + c;
    let top = yb + h - c;
    if top > bottom {
        sk.seg(Pen::Bar, Vec2::new(x0 + c, bottom), Vec2::new(x1 - c, bottom));
        sk.seg(Pen::Bar, Vec2::new(x0 + c, top), Vec2::new(x1 - c, top));
    }
    Ok(sk)
}

fn stripfooting(at: Vec2, v: &Sizes) -> Result<Sketch> {
    let (b, hf, br, hr, spacing) = (get(v, "width"), get(v, "slab"), get(v, "rib"), get(v, "ribHeight"), get(v, "spacing"));
    sizes_ok("stripfooting", &[b, hf, br, hr, spacing])?;
    if br >= b {
        return Err(bad("stripfooting", "the rib must be narrower than the footing"));
    }
    let c = COVER_FOOTING;
    if hf <= 2.0 * c || br <= 2.0 * c + 4.0 * BAR_R || hr <= 2.0 * c {
        return Err(bad("stripfooting", "the footing is too small for its bars"));
    }
    let mut sk = Sketch::default();
    let x = at.x;
    let lean = sk.rect(Pen::Line, x - b / 2.0 - LEAN, at.y, x + b / 2.0 + LEAN, at.y + LEAN);
    sk.hatch(&[lean], LEAN);
    let (y1, y2) = (at.y + LEAN, at.y + LEAN + hf);
    let y3 = y2 + hr;
    let body = sk.poly(
        Pen::Line,
        &[
            Vec2::new(x - b / 2.0, y1),
            Vec2::new(x + b / 2.0, y1),
            Vec2::new(x + b / 2.0, y2),
            Vec2::new(x + br / 2.0, y2),
            Vec2::new(x + br / 2.0, y3),
            Vec2::new(x - br / 2.0, y3),
            Vec2::new(x - br / 2.0, y2),
            Vec2::new(x - b / 2.0, y2),
        ],
        true,
    );
    sk.hatch(&[body], hf.min(br));
    // Slab bars across, the bars along the footing end on over them.
    let y = y1 + c;
    sk.seg(Pen::Bar, Vec2::new(x - b / 2.0 + c, y), Vec2::new(x + b / 2.0 - c, y));
    sk.dots_along(Vec2::new(x - b / 2.0 + c + BAR_R, y + 2.0 * BAR_R), Vec2::new(x + b / 2.0 - c - BAR_R, y + 2.0 * BAR_R), spacing);
    // The rib: links and a bar in each corner.
    sk.rect(Pen::Bar, x - br / 2.0 + c, y1 + c, x + br / 2.0 - c, y3 - c);
    let r = c + 2.0 * BAR_R;
    for (px, py) in
        [(x - br / 2.0 + r, y3 - r), (x + br / 2.0 - r, y3 - r), (x - br / 2.0 + r, y1 + r + 2.0 * BAR_R), (x + br / 2.0 - r, y1 + r + 2.0 * BAR_R)]
    {
        sk.dot(Vec2::new(px, py));
    }
    Ok(sk)
}

fn stairflight(at: Vec2, v: &Sizes) -> Result<Sketch> {
    let (n, rise, going, waist, landing) = (get(v, "steps"), get(v, "rise"), get(v, "going"), get(v, "waist"), get(v, "landing"));
    sizes_ok("stairflight", &[rise, going, waist, landing])?;
    if !(n.fract() == 0.0 && (1.0..=100.0).contains(&n)) {
        return Err(bad("stairflight", "a flight has 1 to 100 risers"));
    }
    let steps = n as usize;
    let tan = rise / going;
    let cos = going / rise.hypot(going);
    let (x, y) = (at.x, at.y);
    let yt = y + n * rise;
    let xl = x + (n - 1.0) * going;
    let xe = xl + landing;
    // The soffit runs parallel to the line of the step roots, `waist` under it.
    let soffit = |px: f64| y + (px - x) * tan - waist / cos;
    let x_meet = x + (yt - waist - y + waist / cos) / tan;
    if !(x_meet.is_finite() && x_meet < xe) {
        return Err(bad("stairflight", "the landing is too short for this flight"));
    }
    let mut pts = vec![Vec2::new(x, soffit(x)), Vec2::new(x, y)];
    for i in 0..steps {
        let fx = x + i as f64 * going;
        let top = y + (i + 1) as f64 * rise;
        pts.push(Vec2::new(fx, top));
        if i + 1 < steps {
            pts.push(Vec2::new(fx + going, top));
        }
    }
    pts.extend([Vec2::new(xe, yt), Vec2::new(xe, yt - waist), Vec2::new(x_meet, yt - waist)]);
    let mut sk = Sketch::default();
    let o = sk.poly(Pen::Line, &pts, true);
    sk.hatch(&[o], waist);
    // Bottom bars along the soffit and on into the landing.
    let c = COVER;
    if waist > 2.0 * c {
        let yk = yt - waist + c;
        let xk = x + (yk - y + waist / cos - c / cos) / tan;
        let start = x + c;
        sk.poly(Pen::Bar, &[Vec2::new(start, soffit(start) + c / cos), Vec2::new(xk, yk), Vec2::new(xe - c, yk)], false);
    }
    Ok(sk)
}

// ---------------------------------------------------------------------------------------------
// JSON form and prompts

fn defaults(m: &Member) -> Sizes {
    m.fields.iter().flat_map(|f| f.keys.iter().copied().zip(f.default.iter().copied())).collect()
}

fn run(m: &Member, s: &mut Session, p: &Value) -> Result<Value> {
    let at = point_param(p, "at").ok_or_else(|| bad(m.id, "`at` is required"))?;
    let mut v = defaults(m);
    for (k, val) in v.iter_mut() {
        if let Some(x) = p.get(*k) {
            *val = x.as_f64().unwrap_or(f64::NAN);
        }
    }
    let sk = (m.sketch)(at, &v)?;
    let hs = emit(s, sk, str_param(p, "layer"))?;
    Ok(json!({"handles": hex(&hs)}))
}

struct FormM {
    m: &'static Member,
    sizes: Sizes,
    asking: Option<usize>,
}

impl FormM {
    fn new(m: &'static Member) -> Self {
        FormM { m, sizes: defaults(m), asking: None }
    }
    fn shown(&self, f: &Field) -> String {
        let v: Vec<String> = f.keys.iter().map(|k| fmt_size(get(&self.sizes, k))).collect();
        v.join("x")
    }
}

impl Interactive for FormM {
    fn name(&self) -> &'static str {
        self.m.name
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.asking.and_then(|i| self.m.fields.get(i)) {
            Some(f) => Prompt::new(f.prompt, if f.keys.len() > 1 { Accept::TEXT } else { Accept::NUMBER }).default(self.shown(f)),
            None => {
                let kws: Vec<&str> = self.m.fields.iter().map(|f| f.kw).collect();
                Prompt::new(self.m.point, Accept::POINT).kw(&kws)
            }
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        if self.asking.is_some() {
            return Vec::new();
        }
        (self.m.sketch)(cursor, &self.sizes).map(|sk| sk.items.into_iter().map(|(_, k)| k).collect()).unwrap_or_default()
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        if let Some(f) = self.asking.and_then(|i| self.m.fields.get(i)) {
            let text = match input {
                Input::Text(t) => t,
                Input::Enter => {
                    self.asking = None;
                    return Ok(Step::Continue);
                }
                _ => return Ok(Step::Continue),
            };
            let values: Option<Vec<f64>> = match f.keys {
                [_] => (if f.whole { number(&text).filter(|v| v.fract() == 0.0 && *v >= 1.0) } else { positive(&text) }).map(|v| vec![v]),
                _ => column_size(&text).map(|(a, b)| vec![a, b]),
            };
            match values {
                Some(vs) => {
                    for (k, v) in f.keys.iter().zip(vs) {
                        self.sizes.insert(k, v);
                    }
                    self.asking = None;
                }
                None => s.echo("Invalid value"),
            }
            return Ok(Step::Continue);
        }
        match input {
            Input::Keyword(k) => {
                self.asking = self.m.fields.iter().position(|f| f.kw.eq_ignore_ascii_case(&k));
                Ok(Step::Continue)
            }
            Input::Point(p) => match (self.m.sketch)(p, &self.sizes) {
                Ok(sk) => {
                    emit(s, sk, None)?;
                    s.echo(self.m.done);
                    Ok(Step::Done)
                }
                Err(e) => {
                    s.echo(e.to_string());
                    Ok(Step::Continue)
                }
            },
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

#[cfg(test)]
#[path = "members_tests.rs"]
mod tests;
