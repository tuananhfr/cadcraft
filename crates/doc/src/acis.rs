//! ACIS solid-modeler data of REGION, 3DSOLID and BODY objects from other programs, read far
//! enough to draw their edges seen from above, as AutoCAD's 2D wireframe shows them. Drawings
//! up to AutoCAD 2010 carry the data as SAT text in the object's own groups (1 and 3, each
//! character c written as 159 − c); from 2013 on as SAB binary in the drawing's data store, under
//! the object's handle. The data is kept as read; this only draws it.

use cadcraft_geom::{Arc as GArc, Circle as GCircle, Segment, Spline as GSpline, Vec2, Vec3};

use crate::proxy::{ProxyItem, ProxyPart, hex_into};
use crate::{Drawing, Entity, Prim, RawTag, Unknown};

/// Object types whose geometry is ACIS data.
pub const MODELER_TYPES: [&str; 3] = ["3DSOLID", "REGION", "BODY"];
/// Data larger than this is not read (broken or hostile files).
const MAX_BYTES: usize = 64 << 20;
const MAX_RECORDS: usize = 2_000_000;
/// Points of a full ellipse (or spline) drawn as a polyline.
const TURN_STEPS: f64 = 96.0;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ptr(i64),
    Num(f64),
    Word(String),
    Str(String),
}

#[derive(Debug)]
struct Rec {
    name: String,
    toks: Vec<Tok>,
}

/// The edges of `e` when it is a REGION, 3DSOLID or BODY whose ACIS data CADCraft can read.
pub fn acis_wireframe(d: &Drawing, e: &Entity, u: &Unknown) -> Vec<ProxyItem> {
    if !MODELER_TYPES.iter().any(|t| u.dxf_type.eq_ignore_ascii_case(t)) {
        return Vec::new();
    }
    let recs = data_store_bytes(&d.foreign.data_store, e.handle).and_then(|b| parse(&b)).or_else(|| sat_text(&u.tags).and_then(|t| sat_records(&t)));
    recs.map(|r| wireframe(&r)).unwrap_or_default()
}

fn parse(b: &[u8]) -> Option<Vec<Rec>> {
    if SAB_SIGNATURES.iter().any(|s| b.starts_with(s)) { sab_records(b) } else { sat_records(std::str::from_utf8(b).ok()?) }
}

/// The ACIS bytes the data store keeps for `handle`: the 310 chunks of its record (after the 320
/// group naming the object).
fn data_store_bytes(ds: &[RawTag], handle: crate::Handle) -> Option<Vec<u8>> {
    let at = ds.iter().position(|t| t.code == 320 && crate::Handle::parse_hex(t.value.trim()) == Some(handle))?;
    let mut bytes = Vec::new();
    for t in ds.iter().skip(at + 1).take_while(|t| t.code != 0 && t.code != 320) {
        if t.code == 310 && (bytes.len() + t.value.len() / 2 > MAX_BYTES || !hex_into(&t.value, &mut bytes)) {
            return None;
        }
    }
    (!bytes.is_empty()).then_some(bytes)
}

/// The SAT text in an object's 1 (line) and 3 (rest of the line) groups, decoded.
fn sat_text(tags: &[RawTag]) -> Option<String> {
    let mut raw = String::new();
    for t in tags.iter().filter(|t| t.code == 1 || t.code == 3) {
        if t.code == 1 && !raw.is_empty() {
            raw.push('\n');
        }
        if raw.len() + t.value.len() > MAX_BYTES {
            return None;
        }
        raw.push_str(&t.value);
    }
    let starts = |s: &str| s.trim_start().starts_with(|c: char| c.is_ascii_digit());
    let decoded = decode(&raw);
    if starts(&decoded) {
        Some(decoded)
    } else if starts(&raw) {
        Some(raw)
    } else {
        None
    }
}

/// DXF's encoding of SAT text: each character c (but space) is 159 − c, and a `^` is written
/// `^ ` (a caret before `@`..`_` is a control character).
fn decode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars().peekable();
    while let Some(mut c) = it.next() {
        if c == '^'
            && let Some(&n) = it.peek()
        {
            if n == ' ' {
                it.next();
            } else if ('@'..='_').contains(&n) {
                it.next();
                c = char::from_u32(n as u32 - 64).unwrap_or(n);
            }
        }
        out.push(match c {
            ' ' | '\n' => c,
            c if (c as u32) < 159 => char::from_u32(159 - c as u32).unwrap_or(c),
            c => c,
        });
    }
    out
}

/// Records of SAT text: a header (three lines; two before ACIS 4), then records ending with `#`.
fn sat_records(text: &str) -> Option<Vec<Rec>> {
    let mut lines = text.lines();
    let version: f64 = lines.next()?.split_whitespace().next()?.parse().ok()?;
    for _ in 0..if version >= 400.0 { 2 } else { 1 } {
        lines.next();
    }
    let body: Vec<char> = lines.collect::<Vec<_>>().join("\n").chars().collect();
    let mut recs = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < body.len() && recs.len() < MAX_RECORDS {
        let c = body[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '#' {
            i += 1;
            if let Some(r) = record(std::mem::take(&mut cur)) {
                recs.push(r);
            }
        } else if c == '@' {
            // @n, a space, then n characters.
            let digits: String = body[i + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
            let n: usize = digits.parse().ok()?;
            let from = (i + 2 + digits.len()).min(body.len());
            let to = (from + n).min(body.len());
            cur.push(Tok::Str(body[from..to].iter().collect()));
            i = to;
        } else {
            let w: String = body[i..].iter().take_while(|c| !c.is_whitespace() && **c != '#').collect();
            i += w.chars().count();
            if cur.is_empty() && w.starts_with("End-of-") {
                break;
            }
            cur.push(match (w.strip_prefix('$').and_then(|p| p.parse().ok()), w.parse::<f64>()) {
                (Some(p), _) => Tok::Ptr(p),
                (None, Ok(v)) => Tok::Num(v),
                _ => Tok::Word(w),
            });
        }
    }
    Some(recs)
}

/// A record from its tokens: its name first (after an index, when the file numbers them).
fn record(mut toks: Vec<Tok>) -> Option<Rec> {
    let at = toks.iter().position(|t| matches!(t, Tok::Word(_)))?;
    let Tok::Word(name) = toks.drain(..=at).next_back()? else { return None };
    Some(Rec { name, toks })
}

/// ACIS, and AutoCAD's own ASM (AutoCAD 2013 and later).
const SAB_SIGNATURES: [&[u8]; 2] = [b"ACIS BinaryFile", b"ASM BinaryFile4"];

struct Sab<'a> {
    d: &'a [u8],
    at: usize,
}

impl Sab<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.d.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn str(&mut self, n: usize) -> Option<String> {
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    /// One tagged value.
    fn value(&mut self, tag: u8, out: &mut Vec<Tok>) -> Option<()> {
        match tag {
            0x04 | 0x15 => out.push(Tok::Num(f64::from(self.i32()?))),
            0x06 | 0x17 => out.push(Tok::Num(self.f64()?)),
            0x07 | 0x0D | 0x0E => {
                let n = usize::from(self.u8()?);
                let s = self.str(n)?;
                out.push(if tag == 0x07 { Tok::Str(s) } else { Tok::Word(s) });
            }
            0x08 => {
                let n = u16::from_le_bytes(self.take(2)?.try_into().ok()?);
                out.push(Tok::Str(self.str(usize::from(n))?));
            }
            0x12 => {
                let n = usize::try_from(self.i32()?).ok()?;
                out.push(Tok::Str(self.str(n)?));
            }
            0x0A => out.push(Tok::Word("T".into())),
            0x0B => out.push(Tok::Word("F".into())),
            0x0C => out.push(Tok::Ptr(i64::from(self.i32()?))),
            0x0F => out.push(Tok::Word("{".into())),
            0x10 => out.push(Tok::Word("}".into())),
            0x13 | 0x14 => {
                for _ in 0..3 {
                    out.push(Tok::Num(self.f64()?));
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// Records of SAB data: the signature, four header numbers, three strings and three numbers,
/// then records, each a name (parts joined by `-`) and tagged values up to an end tag.
fn sab_records(b: &[u8]) -> Option<Vec<Rec>> {
    let mut r = Sab { d: b, at: 15 };
    for _ in 0..4 {
        r.i32()?;
    }
    let mut header = Vec::new();
    for _ in 0..6 {
        let tag = r.u8()?;
        r.value(tag, &mut header)?;
    }
    let mut recs = Vec::new();
    while recs.len() < MAX_RECORDS {
        let mut parts = Vec::new();
        loop {
            let tag = r.u8()?;
            let n = usize::from(r.u8()?);
            parts.push(r.str(n)?);
            match tag {
                0x0E => {}
                0x0D => break,
                _ => return None,
            }
        }
        let name = parts.join("-");
        if name.starts_with("End-of-") {
            break;
        }
        let mut toks = Vec::new();
        loop {
            let tag = r.u8()?;
            if tag == 0x11 {
                break;
            }
            r.value(tag, &mut toks)?;
        }
        recs.push(Rec { name, toks });
    }
    Some(recs)
}

/// The body's placement: x' = s·(x·r0 + y·r3 + z·r6) + t, rows of the rotation then the
/// translation and scale (the last 13 numbers of a `transform` record).
#[derive(Clone, Copy)]
struct Xf([f64; 13]);

impl Xf {
    const IDENTITY: Xf = Xf([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    fn lin(&self, v: Vec3) -> Vec3 {
        let m = &self.0;
        Vec3::new(v.x * m[0] + v.y * m[3] + v.z * m[6], v.x * m[1] + v.y * m[4] + v.z * m[7], v.x * m[2] + v.y * m[5] + v.z * m[8]) * m[12]
    }
    fn pt(&self, p: Vec3) -> Vec2 {
        let q = self.lin(p);
        Vec2::new(q.x + self.0[9], q.y + self.0[10])
    }
}

fn nums(toks: &[Tok]) -> impl Iterator<Item = f64> + '_ {
    toks.iter().filter_map(|t| if let Tok::Num(v) = t { Some(*v) } else { None })
}

/// The numbers after a record's last pointer: a curve's or point's own data.
fn data(r: &Rec) -> Vec<f64> {
    let from = r.toks.iter().rposition(|t| matches!(t, Tok::Ptr(_))).map_or(0, |i| i + 1);
    nums(&r.toks[from..]).collect()
}

fn v3(v: &[f64], at: usize) -> Option<Vec3> {
    Some(Vec3::new(*v.get(at)?, *v.get(at + 1)?, *v.get(at + 2)?)).filter(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite())
}

fn wireframe(recs: &[Rec]) -> Vec<ProxyItem> {
    let get = |p: i64| usize::try_from(p).ok().and_then(|i| recs.get(i));
    let named = |p: i64, base: &str| get(p).filter(|r| r.name == base || r.name.ends_with(&format!("-{base}")));
    let xf = recs
        .iter()
        .filter(|r| r.name == "body")
        .flat_map(|r| r.toks.iter())
        .find_map(|t| if let Tok::Ptr(p) = t { named(*p, "transform") } else { None })
        .and_then(|t| {
            let mut v: Vec<f64> = nums(&t.toks).collect();
            if v.len() < 13 {
                // Some writers keep the matrix as text.
                v.extend(
                    t.toks
                        .iter()
                        .filter_map(|t| if let Tok::Str(s) = t { Some(s) } else { None })
                        .flat_map(|s| s.split_whitespace().filter_map(|w| w.parse::<f64>().ok())),
                );
            }
            let v = v.get(v.len().checked_sub(13)?..)?;
            let m: [f64; 13] = v.try_into().ok()?;
            (m.iter().all(|x| x.is_finite()) && m[12] != 0.0).then_some(Xf(m))
        })
        .unwrap_or(Xf::IDENTITY);
    let point = |vertex: &Rec| -> Option<Vec3> {
        let p = vertex.toks.iter().rev().find_map(|t| if let Tok::Ptr(p) = t { named(*p, "point") } else { None })?;
        let v = data(p);
        v3(&v, v.len().checked_sub(3)?)
    };

    let mut out = Vec::new();
    for edge in recs.iter().filter(|r| r.name == "edge" || r.name.ends_with("-edge")) {
        // The two vertex pointers, each followed by its parameter on the curve (ACIS 7 and later).
        let mut ends = Vec::new();
        let mut curve = None;
        let mut sense_reversed = false;
        for (i, t) in edge.toks.iter().enumerate() {
            match t {
                Tok::Ptr(p) if ends.len() < 2 && named(*p, "vertex").is_some() => {
                    let param = if let Some(Tok::Num(v)) = edge.toks.get(i + 1) { Some(*v) } else { None };
                    ends.push((named(*p, "vertex").and_then(point), param));
                }
                Tok::Ptr(p) if curve.is_none() => curve = get(*p).filter(|r| r.name.ends_with("curve")),
                Tok::Word(w) if curve.is_some() && (w == "reversed" || w == "T") => sense_reversed = true,
                _ => {}
            }
        }
        let (Some((Some(s), sp)), Some((Some(e), ep))) = (ends.first().copied(), ends.get(1).copied()) else { continue };
        let params = sp.zip(ep).map(|(a, b)| if sense_reversed { (-b, -a) } else { (a, b) });
        let part = curve.and_then(|c| {
            if c.name.starts_with("ellipse") {
                ellipse(&data(c), s, e, params, &xf)
            } else if c.name.starts_with("intcurve") {
                spline(&c.toks, s, e, params, &xf)
            } else {
                None
            }
        });
        out.push(ProxyItem { color: None, part: part.unwrap_or_else(|| ProxyPart::Polyline(vec![xf.pt(s), xf.pt(e)])) });
    }
    out
}

/// Of the parameter ranges `cands` on `at`, the one that runs between the edge's vertices.
fn matching(cands: &[(f64, f64)], at: &dyn Fn(f64) -> Vec3, s: Vec3, e: Vec3, size: f64) -> Option<(f64, f64)> {
    let tol = 1e-6 * size.max(1.0);
    cands.iter().copied().find(|(a, b)| {
        let (pa, pb) = (at(*a), at(*b));
        ((pa - s).len() <= tol && (pb - e).len() <= tol) || ((pa - e).len() <= tol && (pb - s).len() <= tol)
    })
}

/// An edge on an `ellipse-curve`: centre, normal, major axis and ratio.
fn ellipse(v: &[f64], s: Vec3, e: Vec3, params: Option<(f64, f64)>, xf: &Xf) -> Option<ProxyPart> {
    let (c, n, m, ratio) = (v3(v, 0)?, v3(v, 3)?, v3(v, 6)?, *v.get(9)?);
    if n.len() < 1e-12 || m.len() < 1e-12 || !ratio.is_finite() {
        return None;
    }
    let minor = n.normalized().cross(m) * ratio;
    let at = |t: f64| c + m * t.cos() + minor * t.sin();
    let angle = |p: Vec3| {
        let q = p - c;
        (q.dot(minor) / minor.len().powi(2).max(1e-300)).atan2(q.dot(m) / m.len().powi(2))
    };
    let tau = std::f64::consts::TAU;
    let closed = (s - e).len() <= 1e-9 * m.len();
    let (t0, t1) = params.and_then(|(a, b)| matching(&[(a, b), (-b, -a)], &at, s, e, m.len()).filter(|(a, b)| b > a)).unwrap_or_else(|| {
        let a = angle(s);
        let b = angle(e);
        (
            a,
            if closed {
                a + tau
            } else if b > a {
                b
            } else {
                b + tau
            },
        )
    });
    let span = (t1 - t0).min(tau);
    let (p0, p1) = (xf.pt(at(t0)), xf.pt(at(t0 + span)));
    // A circle seen face on (through a placement keeping it round) draws exact.
    let nz = xf.lin(n).normalized().z.abs();
    let (rx, ry) = (xf.lin(m).len(), xf.lin(minor).len());
    if (ratio - 1.0).abs() <= 1e-9 && (nz - 1.0).abs() <= 1e-9 && (rx - ry).abs() <= 1e-9 * rx {
        let center = xf.pt(c);
        if span >= tau - 1e-9 {
            return Some(ProxyPart::Prim(Prim::Circle(GCircle::new(center, rx))));
        }
        let arc = GArc::from_3_points(p0, xf.pt(at(t0 + span / 2.0)), p1)?;
        return Some(ProxyPart::Prim(Prim::Seg(Segment::Arc { arc, ccw: true })));
    }
    let steps = (TURN_STEPS * span / tau).ceil().max(4.0) as usize;
    Some(ProxyPart::Polyline((0..=steps).map(|i| xf.pt(at(t0 + span * i as f64 / steps as f64))).collect()))
}

/// An edge on an `intcurve-curve`: the B-spline of its exact curve (`nubs` or `nurbs` degree,
/// closure, knots with multiplicities, then control points), between the edge's parameters.
fn spline(toks: &[Tok], s: Vec3, e: Vec3, params: Option<(f64, f64)>, xf: &Xf) -> Option<ProxyPart> {
    let at = toks.iter().position(|t| matches!(t, Tok::Word(w) | Tok::Str(w) if w == "nubs" || w == "nurbs"))?;
    let rational = matches!(&toks[at], Tok::Word(w) | Tok::Str(w) if w == "nurbs");
    let rest = &toks[at + 1..];
    let mut v = rest.iter().filter_map(|t| if let Tok::Num(v) = t { Some(*v) } else { None });
    let degree = v.next()?;
    let count = v.next()?;
    if !(1.0..=25.0).contains(&degree) || !(2.0..=1e6).contains(&count) {
        return None;
    }
    let (degree, count) = (degree as usize, count as usize);
    let mut knots = Vec::new();
    for _ in 0..count {
        let (k, mult) = (v.next()?, v.next()?);
        if !(1.0..=26.0).contains(&mult) {
            return None;
        }
        knots.extend(std::iter::repeat_n(k, mult as usize));
    }
    // ACIS leaves out one end knot at each end.
    let (first, last) = (*knots.first()?, *knots.last()?);
    knots.insert(0, first);
    knots.push(last);
    let n = knots.len().checked_sub(degree + 1)?;
    let mut ctrl = Vec::with_capacity(n);
    let mut weights = Vec::new();
    for _ in 0..n {
        let p = Vec3::new(v.next()?, v.next()?, v.next()?);
        ctrl.push(p);
        if rational {
            weights.push(v.next()?);
        }
    }
    let planar = |f: &dyn Fn(&Vec3) -> Vec2| GSpline {
        degree,
        knots: knots.clone(),
        control: ctrl.iter().map(f).collect(),
        weights: weights.clone(),
        ..Default::default()
    };
    let sp = planar(&|p| xf.pt(*p));
    if !sp.is_valid() {
        return None;
    }
    // The curve in model coordinates (x and y, then z), to find the vertices on it.
    let (xy, z) = (planar(&|p| Vec2::new(p.x, p.y)), planar(&|p| Vec2::new(p.z, 0.0)));
    let at3 = |t: f64| {
        let q = xy.eval(t);
        Vec3::new(q.x, q.y, z.eval(t).x)
    };
    let (lo, hi) = sp.domain();
    let size = ctrl.iter().map(|p| p.len()).fold(1.0, f64::max);
    let (t0, t1) = params.and_then(|(a, b)| matching(&[(a, b), (-b, -a)], &at3, s, e, size)).unwrap_or((lo, hi));
    let (t0, t1) = (t0.min(t1).max(lo), t0.max(t1).min(hi));
    let steps = (TURN_STEPS / 4.0 * n as f64).clamp(8.0, 2000.0) as usize;
    Some(ProxyPart::Polyline((0..=steps).map(|i| sp.eval(t0 + (t1 - t0) * i as f64 / steps as f64)).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Common, EntityKind, Space};

    /// SAT as DXF writes it: each character but space c → 159 − c, a resulting `^` as `^ `.
    fn encrypt(sat: &str) -> Vec<RawTag> {
        sat.lines()
            .map(|l| {
                let v: String = l
                    .chars()
                    .map(|c| {
                        if c == ' ' {
                            " ".to_string()
                        } else {
                            char::from_u32(159 - c as u32).map(|c| if c == '^' { "^ ".into() } else { c.to_string() }).unwrap_or_default()
                        }
                    })
                    .collect();
                RawTag { code: 1, value: v }
            })
            .collect()
    }

    const REGION: &str = "21200 12 2 0
16 Autodesk AutoCAD 19 ASM 230.1.0.65535 NT 24 Tue Oct  6 16:48:04 2026
1 1e-006 1e-010
asmheader $-1 -1 @13 230.1.0.65535 #
body $-1 -1 $-1 $-1 $-1 $2 #
transform $-1 -1 1 0 0 0 1 0 0 0 1 100 50 0 1 rotate no_reflect no_shear #
edge $-1 -1 $-1 $4 0 $5 10 $-1 $8 forward @7 unknown #
vertex $-1 -1 $-1 $3 0 $6 #
vertex $-1 -1 $-1 $3 1 $7 #
point $-1 -1 $-1 0 0 0 #
point $-1 -1 $-1 10 0 0 #
straight-curve $-1 -1 $-1 0 0 0 1 0 0 I I #
edge $-1 -1 $-1 $10 0 $10 6.283185307179586 $-1 $11 forward @7 unknown #
vertex $-1 -1 $-1 $9 0 $12 #
ellipse-curve $-1 -1 $-1 5 5 0 0 0 1 2 0 0 1 I I #
point $-1 -1 $-1 7 5 0 #
edge $-1 -1 $-1 $14 0 $15 1.5707963267948966 $-1 $16 reversed @7 unknown #
vertex $-1 -1 $-1 $13 0 $17 #
vertex $-1 -1 $-1 $13 1 $18 #
ellipse-curve $-1 -1 $-1 0 0 0 0 0 1 3 0 0 1 I I #
point $-1 -1 $-1 3 0 0 #
point $-1 -1 $-1 0 -3 0 #
End-of-ACIS-data";

    #[test]
    fn a_region_draws_its_edges_where_its_body_is_placed() {
        let mut d = Drawing::new_imperial();
        let u = Unknown { dxf_type: "REGION".into(), tags: [vec![RawTag { code: 70, value: "1".into() }], encrypt(REGION)].concat() };
        let h = d.add(&Space::Model, Common::default(), EntityKind::Unknown(u.clone())).unwrap_or_default();
        let e = d.entity(h).cloned().unwrap_or_else(|| panic!("added"));
        let items = acis_wireframe(&d, &e, &u);
        let parts: Vec<&ProxyPart> = items.iter().map(|i| &i.part).collect();
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert_eq!(parts[0], &ProxyPart::Polyline(vec![Vec2::new(100.0, 50.0), Vec2::new(110.0, 50.0)]));
        assert_eq!(parts[1], &ProxyPart::Prim(Prim::Circle(GCircle::new(Vec2::new(105.0, 55.0), 2.0))));
        // A reversed edge: the quarter from (3, 0) clockwise to (0, -3).
        let ProxyPart::Prim(Prim::Seg(Segment::Arc { arc, .. })) = parts[2] else { panic!("{:?}", parts[2]) };
        let ends = [arc.start_point(), arc.end_point()];
        assert!(ends.iter().any(|p| p.dist(Vec2::new(103.0, 50.0)) < 1e-9) && ends.iter().any(|p| p.dist(Vec2::new(100.0, 47.0)) < 1e-9), "{arc:?}");
        assert!(arc.mid_point().dist(Vec2::new(100.0 + 3.0 * 0.5f64.sqrt(), 50.0 - 3.0 * 0.5f64.sqrt())) < 1e-9, "{arc:?}");
    }

    #[test]
    fn sab_reads_like_sat() {
        // The first edge of REGION, in SAB.
        let mut b = b"ASM BinaryFile4".to_vec();
        for v in [21200, 8, 2, 0] {
            b.extend(i32::to_le_bytes(v));
        }
        let s = |b: &mut Vec<u8>, tag: u8, v: &str| {
            b.extend([tag, v.len() as u8]);
            b.extend(v.as_bytes());
        };
        s(&mut b, 7, "Autodesk AutoCAD");
        s(&mut b, 7, "ASM 230");
        s(&mut b, 7, "Tue Oct  6 16:48:04 2026");
        for v in [1.0f64, 1e-6, 1e-10] {
            b.push(6);
            b.extend(v.to_le_bytes());
        }
        let ptr = |b: &mut Vec<u8>, p: i32| {
            b.push(0x0C);
            b.extend(p.to_le_bytes());
        };
        let int = |b: &mut Vec<u8>, v: i32| {
            b.push(0x04);
            b.extend(v.to_le_bytes());
        };
        let pos = |b: &mut Vec<u8>, v: [f64; 3]| {
            b.push(0x13);
            v.iter().for_each(|x| b.extend(x.to_le_bytes()));
        };
        // 0 body, 1 edge, 2/3 vertex, 4/5 point, 6 curve
        s(&mut b, 0x0D, "body");
        ptr(&mut b, -1);
        int(&mut b, -1);
        b.push(0x11);
        s(&mut b, 0x0D, "edge");
        ptr(&mut b, -1);
        int(&mut b, -1);
        ptr(&mut b, -1);
        ptr(&mut b, 2);
        b.push(6);
        b.extend(0f64.to_le_bytes());
        ptr(&mut b, 3);
        b.push(6);
        b.extend(10f64.to_le_bytes());
        ptr(&mut b, -1);
        ptr(&mut b, 6);
        b.push(0x0B);
        s(&mut b, 7, "unknown");
        b.push(0x11);
        for p in [4, 5] {
            s(&mut b, 0x0D, "vertex");
            ptr(&mut b, -1);
            int(&mut b, -1);
            ptr(&mut b, -1);
            ptr(&mut b, 1);
            int(&mut b, 0);
            ptr(&mut b, p);
            b.push(0x11);
        }
        for x in [0.0, 10.0] {
            s(&mut b, 0x0D, "point");
            ptr(&mut b, -1);
            int(&mut b, -1);
            ptr(&mut b, -1);
            pos(&mut b, [x, 0.0, 0.0]);
            b.push(0x11);
        }
        s(&mut b, 0x0E, "straight");
        s(&mut b, 0x0D, "curve");
        ptr(&mut b, -1);
        int(&mut b, -1);
        ptr(&mut b, -1);
        pos(&mut b, [0.0; 3]);
        b.push(0x14);
        [1.0f64, 0.0, 0.0].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.push(0x11);
        s(&mut b, 0x0E, "End");
        s(&mut b, 0x0E, "of");
        s(&mut b, 0x0E, "ASM");
        s(&mut b, 0x0D, "data");

        let recs = sab_records(&b).unwrap_or_default();
        assert_eq!(
            recs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["body", "edge", "vertex", "vertex", "point", "point", "straight-curve"]
        );
        let parts: Vec<ProxyPart> = wireframe(&recs).into_iter().map(|i| i.part).collect();
        assert_eq!(parts, [ProxyPart::Polyline(vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)])]);

        // Kept in the data store under the object's handle.
        let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
        let mut ds = vec![
            RawTag { code: 0, value: "ACDSRECORD".into() },
            RawTag { code: 320, value: "1F".into() },
            RawTag { code: 2, value: "ASM_Data".into() },
        ];
        ds.extend(hex.as_bytes().chunks(254).map(|c| RawTag { code: 310, value: String::from_utf8_lossy(c).into() }));
        ds.push(RawTag { code: 0, value: "ACDSRECORD".into() });
        assert_eq!(data_store_bytes(&ds, crate::Handle(0x1F)), Some(b));
        assert_eq!(data_store_bytes(&ds, crate::Handle(0x20)), None);
    }
}
