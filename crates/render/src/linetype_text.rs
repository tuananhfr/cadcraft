//! Text embedded in complex linetypes (a gas line's `---- GAS ---- GAS ----`).
//!
//! A dash element may carry a text (DXF `74` bit 2, `9` string). As in a `.lin` definition,
//! where the bracketed text follows the dash or gap that carries it, the text is placed where
//! that element ends, at every repeat of the pattern (laid out along the run like the dashes,
//! [`crate::linetype::layout`]):
//! - height: the element's scale (`46`), times the text style's fixed height when it has one,
//!   times the linetype scale;
//! - origin: the anchor shifted by the X/Y offsets (`44`/`45`, times the linetype scale) along
//!   and across the line;
//! - rotation (`50`): relative to the line direction, or absolute (`74` bit 1);
//! - font, width factor, oblique angle and mirroring from the text style (`340`).
//!
//! Shape elements (`74` bit 4) are drawn the same way from the SHX shape file the user added
//! (LTYPESHP.SHX…, Tools > Fonts): the shape's vectors times the element's scale and the
//! linetype scale. Without the file, the shapes of the standard linetypes (`ltypeshp.shx`
//! 130–134: the ticks of TRACKS, the zigzag, boxes, circles of FENCELINE1/2 and the loops of
//! BATTING) are drawn from our own outlines sized like AutoCAD draws them; other shapes draw
//! nothing and leave their gap empty.

use crate::linetype::Run;
use cadcraft_doc::{Drawing, Linetype};
use cadcraft_fonts::{Shaped, TextParams};
use cadcraft_geom::Vec2;

/// Upper bound on the texts drawn along one run (hostile scales; `apply` caps the dashes).
const MAX_TEXTS: usize = 10_000;

/// One text element of the pattern, shaped once at the origin.
struct Element {
    /// The pattern element carrying it: it is anchored where that element ends.
    index: usize,
    local: Shaped,
    rotation: f64,
    absolute: bool,
    offset: Vec2,
}

/// The texts of `lt` along the polyline `pts` (an open or a closed run), in the coordinates of
/// `pts`, the pattern laid out like its dashes. Empty when the linetype has no text or the run is
/// drawn continuous (see [`crate::linetype::layout`]).
pub fn texts(d: &Drawing, pts: &[Vec2], lt: &Linetype, scale: f64, min_pattern: f64, run: Run) -> Vec<Shaped> {
    let mut out = Vec::new();
    if pts.len() < 2 || !lt.pattern.iter().any(|e| e.shape.is_some() || e.text.as_deref().is_some_and(|t| !t.trim().is_empty())) {
        return out;
    }
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let len = crate::linetype::run_length(pts);
    let Some(placed) = crate::linetype::layout(len, lt, scale, min_pattern, run) else { return out };
    let elements = elements(d, lt, scale);
    if elements.is_empty() {
        return out;
    }
    let mut walk = Walk { pts, i: 0, start: 0.0 };
    'placed: for p in &placed {
        for el in elements.iter().filter(|el| el.index == p.index) {
            if p.end > len + 1e-9 || out.len() >= MAX_TEXTS {
                break 'placed;
            }
            let Some((q, dir)) = walk.at(p.end) else { break 'placed };
            let origin = q + dir * el.offset.x + dir.perp() * el.offset.y;
            let rot = if el.absolute { el.rotation } else { dir.angle() + el.rotation };
            let mut sh = el.local.clone();
            sh.map(|v| origin + v.rotate(rot));
            out.push(sh);
        }
    }
    out
}

/// The text and shape elements of `lt`, scaled by `scale`, in pattern order.
fn elements(d: &Drawing, lt: &Linetype, scale: f64) -> Vec<Element> {
    let mut out = Vec::new();
    let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
    for (index, el) in lt.pattern.iter().enumerate() {
        if let (Some(number), Some(file)) = (el.shape, el.style.as_deref()) {
            let k = if el.scale.is_finite() && el.scale > 0.0 { el.scale } else { 1.0 };
            let size = k * scale;
            let shaped = cadcraft_fonts::shape(file, number, size).or_else(|| standard_shape(file, number, size));
            if let Some(local) = shaped.filter(|_| size.is_finite() && size > 0.0) {
                out.push(Element {
                    index,
                    local,
                    rotation: finite(el.rotation),
                    absolute: el.absolute,
                    offset: Vec2::new(finite(el.offset.x), finite(el.offset.y)) * scale,
                });
            }
            continue;
        }
        let Some(text) = el.text.as_deref().filter(|t| !t.trim().is_empty()) else { continue };
        let ts = d.text_style(el.style.as_deref().unwrap_or("Standard")).cloned().unwrap_or_default();
        let k = if el.scale.is_finite() && el.scale > 0.0 { el.scale } else { 1.0 };
        let fixed = if ts.height.is_finite() && ts.height > 0.0 { ts.height } else { 1.0 };
        let height = k * fixed * scale;
        if !(height.is_finite() && height > 0.0) {
            continue;
        }
        let font = crate::text_font(d, &ts);
        let params = TextParams {
            width_factor: if ts.width_factor.is_finite() && ts.width_factor > 0.0 { ts.width_factor } else { 1.0 },
            oblique: if ts.oblique.is_finite() { ts.oblique } else { 0.0 },
            backwards: ts.backwards,
            upside_down: ts.upside_down,
            ..TextParams::new(Vec2::ZERO, height)
        };
        let (local, _) = cadcraft_fonts::place(&font, text, &params);
        out.push(Element {
            index,
            local,
            rotation: finite(el.rotation),
            absolute: el.absolute,
            offset: Vec2::new(finite(el.offset.x), finite(el.offset.y)) * scale,
        });
    }
    out
}

/// A shape of the standard linetypes' `ltypeshp.shx`, in shape units times `size`: ours, sized
/// like AutoCAD's (measured from its plots), for when that file was not added.
fn standard_shape(file: &str, number: u16, size: f64) -> Option<Shaped> {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    if !["ltypeshp", "ltypeshp.shx"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
        return None;
    }
    let p = |x: f64, y: f64| Vec2::new(x, y);
    // Points of an arc about `c`, radius `r`, from angle `a0` to `a1` (radians).
    let arc = |c: Vec2, r: f64, a0: f64, a1: f64, n: usize| -> Vec<Vec2> {
        (0..=n).map(|i| c + Vec2::from_angle(a0 + (a1 - a0) * i as f64 / n as f64) * r).collect()
    };
    let pi = std::f64::consts::PI;
    let strokes = match number {
        // TRACK1: a cross tie.
        130 => vec![vec![p(0.0, -1.0), p(0.0, 1.0)]],
        // ZIG: one tooth.
        131 => vec![vec![p(0.0, 0.0), p(1.0, 1.0), p(2.0, 0.0)]],
        // BOX: a square on the line.
        132 => vec![vec![p(0.0, -1.0), p(2.0, -1.0), p(2.0, 1.0), p(0.0, 1.0), p(0.0, -1.0)]],
        // CIRC1: a circle on the line.
        133 => vec![arc(p(1.0, 0.0), 1.0, pi, -pi, 32)],
        // BAT: a loop of insulation, its feet two units apart.
        134 => {
            let mut s = vec![p(0.0, 0.0)];
            s.extend(arc(p(1.0, 2.0), 2.0, pi, 0.0, 16));
            s.push(p(2.0, 0.0));
            vec![s]
        }
        _ => return None,
    };
    let strokes = strokes.into_iter().map(|s| s.into_iter().map(|q| q * size).collect()).collect();
    Some(Shaped { strokes, width: 2.0 * size, ..Shaped::default() })
}

/// Points along a polyline at increasing distances.
struct Walk<'a> {
    pts: &'a [Vec2],
    /// Current segment `pts[i]..pts[i + 1]`.
    i: usize,
    /// Distance from the start of the polyline to `pts[i]`.
    start: f64,
}

impl Walk<'_> {
    /// The point at distance `s` (not less than the previous call's) and the unit direction of
    /// its segment; the last segment is extended for `s` slightly past the end.
    fn at(&mut self, s: f64) -> Option<(Vec2, Vec2)> {
        loop {
            let (a, b) = (*self.pts.get(self.i)?, *self.pts.get(self.i + 1)?);
            let seg = a.dist(b);
            let last = self.i + 2 >= self.pts.len();
            if seg > 1e-15 && (s <= self.start + seg || last) {
                let dir = (b - a) / seg;
                return Some((a + dir * (s - self.start), dir));
            }
            if last {
                return None;
            }
            self.start += seg;
            self.i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_doc::DashElement;

    fn gas() -> Linetype {
        Linetype {
            name: "GAS".into(),
            description: String::new(),
            pattern: vec![
                DashElement::dash(0.5),
                DashElement { text: Some("G".into()), scale: 0.1, ..DashElement::dash(-0.2) },
                DashElement::dash(-0.25),
            ],
        }
    }

    /// The leftmost x of each text.
    fn starts(sh: &[Shaped]) -> Vec<f64> {
        sh.iter().map(|s| s.strokes.iter().flatten().map(|p| p.x).fold(f64::INFINITY, f64::min)).collect()
    }

    #[test]
    fn one_text_per_repeat_at_the_end_of_its_element() {
        let d = Drawing::new_imperial();
        let t = texts(&d, &[Vec2::ZERO, Vec2::new(1.9, 0.0)], &gas(), 1.0, 0.0, Run::Open);
        // Pattern 0.95 long, twice: half a dash at each end, anchors at 0.45 and 1.4.
        assert_eq!(t.len(), 2);
        let x = starts(&t);
        assert!(x[0] >= 0.44 && x[0] < 0.5, "{x:?}");
        assert!(x[1] >= 1.39 && x[1] < 1.45, "{x:?}");
    }

    #[test]
    fn no_text_when_drawn_continuous() {
        let d = Drawing::new_imperial();
        assert!(texts(&d, &[Vec2::ZERO, Vec2::new(2.0, 0.0)], &gas(), 1.0, 5.0, Run::Open).is_empty());
        let plain = Linetype::simple("DASHED", "", &[0.5, -0.25]);
        assert!(texts(&d, &[Vec2::ZERO, Vec2::new(2.0, 0.0)], &plain, 1.0, 0.0, Run::Open).is_empty());
    }

    /// A shape file with shape 1: one unit to the right.
    fn shape_file() -> Vec<u8> {
        let mut b = b"AutoCAD-86 shapes 1.0\r\n\x1a".to_vec();
        let body: &[u8] = b"DASH\0\x01\x10\x00";
        b.extend([1, 0, 1, 0, 1, 0]);
        b.extend([1, 0, body.len() as u8, 0]);
        b.extend(body);
        b
    }

    #[test]
    fn shapes_are_drawn_from_the_added_shape_file() {
        let d = Drawing::new_imperial();
        let lt = Linetype {
            name: "SHAPED".into(),
            description: String::new(),
            pattern: vec![
                DashElement::dash(0.5),
                DashElement { shape: Some(1), style: Some("lt-test-shapes.shx".into()), scale: 0.2, ..DashElement::dash(-0.2) },
            ],
        };
        // Without the file the gap stays empty.
        assert!(texts(&d, &[Vec2::ZERO, Vec2::new(1.0, 0.0)], &lt, 1.0, 0.0, Run::Open).is_empty());
        cadcraft_fonts::ttf::add_user_font("lt-test-shapes.shx", shape_file()).unwrap();
        let t = texts(&d, &[Vec2::ZERO, Vec2::new(1.0, 0.0)], &lt, 1.0, 0.0, Run::Open);
        assert_eq!(t.len(), 1);
        let xs: Vec<f64> = t[0].strokes.iter().flatten().map(|p| p.x).collect();
        let (lo, hi) = xs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(*x), b.max(*x)));
        // Pattern 0.7 in a run of 1: the first dash 0.4 long, the shape at 0.6.
        assert!((lo - 0.6).abs() < 1e-6 && (hi - 0.8).abs() < 1e-6, "{xs:?}");
        cadcraft_fonts::ttf::remove_user_font("lt-test-shapes.shx");
    }

    /// The extent of the points of `t`.
    fn extent(t: &[Shaped]) -> (Vec2, Vec2) {
        t.iter()
            .flat_map(|s| s.strokes.iter().flatten())
            .fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), p| {
                (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)))
            })
    }

    fn near(a: Vec2, b: Vec2) -> bool {
        a.dist(b) < 1e-3
    }

    #[test]
    fn standard_shapes_are_drawn_without_ltypeshp() {
        let d = Drawing::new_imperial();
        let shape = |n: u16, s: f64, x: f64, rotation: f64, len: f64| DashElement {
            shape: Some(n),
            style: Some("ltypeshp.shx".into()),
            scale: s,
            offset: Vec2::new(x, 0.0),
            rotation,
            ..DashElement::dash(len)
        };
        let line = [Vec2::ZERO, Vec2::new(1.0, 0.0)];
        // FENCELINE1 (acad.lin): a circle 0.2 across in the gap after the 0.25 dash.
        let fence = Linetype {
            name: "FENCELINE1".into(),
            description: String::new(),
            pattern: vec![DashElement::dash(0.25), shape(133, 0.1, -0.1, 0.0, -0.1), DashElement::dash(-0.1), DashElement::dash(1.0)],
        };
        // One pattern (1.45): the first dash halved.
        let (lo, hi) = extent(&texts(&d, &[Vec2::ZERO, Vec2::new(1.45, 0.0)], &fence, 1.0, 0.0, Run::Open));
        assert!(near(lo, Vec2::new(0.125, -0.1)) && near(hi, Vec2::new(0.325, 0.1)), "{lo:?} {hi:?}");
        // TRACKS: ties 0.5 long, 0.3 apart.
        let tracks = Linetype {
            name: "TRACKS".into(),
            description: String::new(),
            pattern: vec![DashElement::dash(0.15), shape(130, 0.25, 0.0, 0.0, 0.0), DashElement::dash(0.15)],
        };
        let t = texts(&d, &line, &tracks, 1.0, 0.0, Run::Open);
        assert_eq!(t.len(), 3);
        let (lo, hi) = extent(&t[..1]);
        // 1 = 3 × 0.3 + 0.1: the first dash (0.15 + 0.1) / 2.
        assert!(near(lo, Vec2::new(0.125, -0.25)) && near(hi, Vec2::new(0.125, 0.25)), "{lo:?} {hi:?}");
        // ZIGZAG: teeth 0.2 high above and below, every 0.8.
        let zigzag = Linetype {
            name: "ZIGZAG".into(),
            description: String::new(),
            pattern: vec![
                DashElement::dash(0.0001),
                shape(131, 0.2, -0.2, 0.0, -0.2),
                shape(131, 0.2, 0.2, std::f64::consts::PI, -0.4),
                DashElement::dash(-0.2),
            ],
        };
        let (lo, hi) = extent(&texts(&d, &[Vec2::ZERO, Vec2::new(0.8001, 0.0)], &zigzag, 1.0, 0.0, Run::Open));
        assert!(near(lo, Vec2::new(0.0001, -0.2)) && near(hi, Vec2::new(0.8001, 0.2)), "{lo:?} {hi:?}");
        // BATTING: loops 0.4 wide and 0.4 high, their feet 0.2 apart on the line.
        let batting = Linetype {
            name: "BATTING".into(),
            description: String::new(),
            pattern: vec![DashElement::dash(0.0001), shape(134, 0.1, -0.1, 0.0, -0.1), DashElement::dash(-0.2)],
        };
        let t = texts(&d, &[Vec2::ZERO, Vec2::new(0.3001, 0.0)], &batting, 1.0, 0.0, Run::Open);
        let (lo, hi) = extent(&t);
        assert!(near(lo, Vec2::new(-0.1, 0.0)) && near(hi, Vec2::new(0.3, 0.4)), "{lo:?} {hi:?}");
        // Other shape files still need the file.
        let other = Linetype {
            name: "X".into(),
            description: String::new(),
            pattern: vec![DashElement { style: Some("mine.shx".into()), ..shape(133, 0.1, 0.0, 0.0, -0.1) }],
        };
        assert!(texts(&d, &line, &other, 1.0, 0.0, Run::Open).is_empty());
    }

    #[test]
    fn hostile_values_never_panic() {
        let d = Drawing::new_imperial();
        let mut lt = gas();
        for el in &mut lt.pattern {
            el.scale = f64::NAN;
            el.offset = Vec2::new(f64::INFINITY, f64::NAN);
            el.rotation = f64::NEG_INFINITY;
        }
        let pts = [Vec2::ZERO, Vec2::ZERO, Vec2::new(1e6, 0.0), Vec2::new(1e6, 0.0)];
        for scale in [f64::NAN, 0.0, -1.0, 1e-9, 1e300] {
            let t = texts(&d, &pts, &lt, scale, 0.0, Run::Open);
            assert!(t.len() <= MAX_TEXTS);
        }
    }
}
