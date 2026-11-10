//! Proxy graphics: the picture an object from another program carries for programs that don't
//! know its type (DXF groups 92/160 and 310 of AcDbEntity or AcDbProxyEntity; the ODA DWG
//! specification, "Proxy Entity Graphics"). AutoCAD draws proxies and the objects of its vertical
//! products (AEC walls and doors, Civil 3D surfaces…) by it, and so does CADCraft. An OLE object
//! shows the metafile it keeps of itself ([`crate::ole`]) in its frame, else only the frame.

use cadcraft_color::{Color, Rgb};
use cadcraft_geom::{Arc as GArc, Circle as GCircle, Segment, Vec2, Vec3};

use crate::{Prim, Text, Unknown};

/// Metafiles larger than this are not read (broken or hostile files).
const MAX_BYTES: usize = 64 << 20;
/// Parts drawn for one object, at most.
const MAX_PARTS: usize = 200_000;
/// Points of a full circle drawn through a transform that doesn't keep circles round.
const CIRCLE_STEPS: f64 = 72.0;
/// Nested model transforms kept, at most.
const MAX_DEPTH: usize = 64;

/// One part of an object's picture, in WCS (projected on XY).
#[derive(Clone, Debug, PartialEq)]
pub enum ProxyPart {
    /// A polyline through the points; a closed one repeats its first point.
    Polyline(Vec<Vec2>),
    /// A circle, an arc or a filled polygon.
    Prim(Prim),
    Text(Text),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProxyItem {
    /// The part's own colour; `None` draws it in the object's.
    pub color: Option<Color>,
    pub part: ProxyPart,
}

/// What an object of a type CADCraft doesn't model shows: the picture it carries, else the edges
/// of its ACIS data (REGION, 3DSOLID, BODY). Empty when there is nothing CADCraft can read.
pub fn foreign_picture(d: &crate::Drawing, e: &crate::Entity) -> Vec<ProxyItem> {
    let crate::EntityKind::Unknown(u) = &e.kind else { return Vec::new() };
    let items = proxy_graphics(u);
    if items.is_empty() { crate::acis::acis_wireframe(d, e, u) } else { items }
}

/// The picture of `u`: its proxy graphics, or an OLE object's picture and frame. Empty when it carries none
/// CADCraft can read.
pub fn proxy_graphics(u: &Unknown) -> Vec<ProxyItem> {
    if let Some(m) = metafile(u) {
        let items = decode(&m);
        if !items.is_empty() {
            return items;
        }
    }
    if u.dxf_type.eq_ignore_ascii_case("OLE2FRAME") {
        let Some((a, b)) = ole_corners(u) else { return Vec::new() };
        let mut items = crate::ole::ole_picture(u, a, b);
        let pts = vec![a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y), a];
        items.push(ProxyItem { color: None, part: ProxyPart::Polyline(pts) });
        return items;
    }
    Vec::new()
}

/// The block holding the drawn geometry of a dimension type CADCraft doesn't model (ARC_DIMENSION,
/// LARGE_RADIAL_DIMENSION): its `2` group after `100 AcDbDimension`. Drawn instead of the
/// object's proxy graphics, which are only a placeholder when another program saved it.
pub fn foreign_block(u: &Unknown) -> Option<&str> {
    let at = u.tags.iter().position(|t| t.code == 100 && t.value == "AcDbDimension")?;
    u.tags.iter().skip(at).find(|t| t.code == 2).map(|t| t.value.as_str()).filter(|n| !n.is_empty())
}

/// Whether `u` carries a picture of its own (not only an OLE object's frame).
pub fn has_proxy_graphics(u: &Unknown) -> bool {
    metafile(u).is_some_and(|m| !decode(&m).is_empty())
        || (u.dxf_type.eq_ignore_ascii_case("OLE2FRAME") && ole_corners(u).is_some_and(|(a, b)| !crate::ole::ole_picture(u, a, b).is_empty()))
}

/// The proxy graphics bytes: the 310 chunks after the first 92 (or 64-bit 160) size group that
/// form a whole metafile. An ACAD_PROXY_ENTITY's object data follows in more 310 chunks after a 93.
fn metafile(u: &Unknown) -> Option<Vec<u8>> {
    let tags = &u.tags;
    for (i, t) in tags.iter().enumerate() {
        if !(t.code == 92 || t.code == 160) || tags.get(i + 1).is_none_or(|n| n.code != 310) {
            continue;
        }
        let mut bytes = Vec::new();
        for c in tags.iter().skip(i + 1).take_while(|c| c.code == 310) {
            if bytes.len() + c.value.len() / 2 > MAX_BYTES || !hex_into(&c.value, &mut bytes) {
                bytes.clear();
                break;
            }
        }
        let total = read_u32(&bytes, 0).map_or(0, |n| n as usize);
        if total >= 8 && total <= bytes.len() {
            bytes.truncate(total);
            return Some(bytes);
        }
    }
    None
}

pub(crate) fn hex_into(s: &str, out: &mut Vec<u8>) -> bool {
    let digits: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let (pairs, rest) = digits.as_chunks::<2>();
    if !rest.is_empty() {
        return false;
    }
    for [a, b] in pairs {
        let v = |b: u8| (b as char).to_digit(16);
        let (Some(hi), Some(lo)) = (v(*a), v(*b)) else { return false };
        out.push((hi * 16 + lo) as u8);
    }
    true
}

/// An OLE object's frame: upper-left (10) and lower-right (11) corners.
pub(crate) fn ole_corners(u: &Unknown) -> Option<(Vec2, Vec2)> {
    let f = |code: i32| u.tags.iter().find(|t| t.code == code).and_then(|t| t.value.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
    Some((Vec2::new(f(10)?, f(20)?), Vec2::new(f(11)?, f(21)?)))
}

fn read_u32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A record's data, read in order.
struct Bytes<'a> {
    d: &'a [u8],
    at: usize,
}

impl Bytes<'_> {
    fn u32(&mut self) -> Option<u32> {
        let v = read_u32(self.d, self.at)?;
        self.at += 4;
        Some(v)
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }
    fn f64(&mut self) -> Option<f64> {
        let v = f64::from_le_bytes(self.d.get(self.at..self.at.checked_add(8)?)?.try_into().ok()?);
        self.at += 8;
        Some(v).filter(|v| v.is_finite())
    }
    fn v3(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.f64()?, self.f64()?, self.f64()?))
    }
    /// A count of items of `size` bytes each, no more than the record holds.
    fn count(&mut self, size: usize) -> Option<usize> {
        let n = self.u32()? as usize;
        (n <= self.d.len().saturating_sub(self.at) / size.max(1)).then_some(n)
    }
    fn align(&mut self) {
        self.at = self.at.div_ceil(4) * 4;
    }
    /// A zero-terminated string in single bytes, padded to 4 bytes.
    fn ascii(&mut self) -> Option<String> {
        let rest = self.d.get(self.at..)?;
        let n = rest.iter().position(|b| *b == 0)?;
        let s = rest.get(..n)?.iter().map(|b| char::from(*b)).collect();
        self.at += n + 1;
        self.align();
        Some(s)
    }
    /// A zero-terminated UTF-16 string, padded to 4 bytes.
    fn utf16(&mut self) -> Option<String> {
        let rest = self.d.get(self.at..)?;
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0).collect();
        if rest.len() < (units.len() + 1) * 2 {
            return None;
        }
        self.at += (units.len() + 1) * 2;
        self.align();
        Some(String::from_utf16_lossy(&units))
    }
}

/// An affine transform, row by row: x' = m0·x + m1·y + m2·z + m3, and so on.
type Xf = [f64; 12];
const IDENTITY: Xf = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

fn compose(a: &Xf, b: &Xf) -> Xf {
    // a ∘ b: b first.
    let mut m = [0.0; 12];
    for r in 0..3 {
        for c in 0..4 {
            let mut v = if c == 3 { a[r * 4 + 3] } else { 0.0 };
            for k in 0..3 {
                v += a[r * 4 + k] * b[k * 4 + c];
            }
            m[r * 4 + c] = v;
        }
    }
    m
}

struct State {
    color: Option<Color>,
    fill: bool,
    xf: Vec<Xf>,
    out: Vec<ProxyItem>,
}

impl State {
    fn top(&self) -> &Xf {
        self.xf.last().unwrap_or(&IDENTITY)
    }
    fn pt(&self, p: Vec3) -> Vec2 {
        let m = self.top();
        Vec2::new(m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3], m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7])
    }
    fn dir(&self, v: Vec3) -> Vec2 {
        let m = self.top();
        Vec2::new(m[0] * v.x + m[1] * v.y + m[2] * v.z, m[4] * v.x + m[5] * v.y + m[6] * v.z)
    }
    /// The XY part of the transform as (scale, mirrored) when it keeps circles round.
    fn similarity(&self) -> Option<(f64, bool)> {
        let m = self.top();
        let det = m[0] * m[5] - m[1] * m[4];
        let s = det.abs().sqrt();
        let tol = 1e-9 * s.max(1e-300);
        let round = if det >= 0.0 {
            (m[0] - m[5]).abs() <= tol && (m[1] + m[4]).abs() <= tol
        } else {
            (m[0] + m[5]).abs() <= tol && (m[1] - m[4]).abs() <= tol
        };
        (round && s > 0.0).then_some((s, det < 0.0))
    }
    fn push(&mut self, part: ProxyPart) {
        if self.out.len() < MAX_PARTS {
            self.out.push(ProxyItem { color: self.color, part });
        }
    }
    fn polyline(&mut self, pts: &[Vec3], closed: bool) {
        let mut v: Vec<Vec2> = pts.iter().map(|p| self.pt(*p)).collect();
        if closed && let Some(f) = v.first().copied() {
            v.push(f);
        }
        if v.len() >= 2 {
            self.push(ProxyPart::Polyline(v));
        }
    }

    /// A circle (`start` none) or an arc from `start` sweeping `sweep` radians about normal `n`.
    fn arc(&mut self, c: Vec3, r: f64, n: Vec3, start: Option<(Vec3, f64)>) {
        let n = if n.len() > 1e-12 { n.normalized() } else { Vec3::new(0.0, 0.0, 1.0) };
        let sweep = start.map_or(std::f64::consts::TAU, |s| s.1.clamp(-std::f64::consts::TAU, std::f64::consts::TAU));
        let full = sweep.abs() >= std::f64::consts::TAU - 1e-12;
        // The start direction in the arc's plane; a circle starts on the plane's arbitrary axis.
        let u = start.map(|s| s.0 - n * s.0.dot(n)).filter(|u| u.len() > 1e-12).unwrap_or_else(|| {
            let w = if n.x.abs() < 1.0 / 64.0 && n.y.abs() < 1.0 / 64.0 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(0.0, 0.0, 1.0) };
            w.cross(n)
        });
        let u = u.normalized();
        let v = n.cross(u);
        let flat = n.x.hypot(n.y) <= 1e-9;
        if let (true, Some((s, mirrored))) = (flat, self.similarity()) {
            let center = self.pt(c);
            let radius = r.abs() * s;
            if full {
                self.push(ProxyPart::Prim(Prim::Circle(GCircle::new(center, radius))));
                return;
            }
            let a0 = self.dir(u).angle();
            // About -Z, or through a mirror, a positive sweep runs clockwise on screen.
            let ccw = (n.z > 0.0) != mirrored;
            let sw = if ccw { sweep } else { -sweep };
            let (from, to) = if sw >= 0.0 { (a0, a0 + sw) } else { (a0 + sw, a0) };
            self.push(ProxyPart::Prim(Prim::Seg(Segment::Arc { arc: GArc::new(center, radius, from, to), ccw: true })));
            return;
        }
        let steps = (CIRCLE_STEPS * sweep.abs() / std::f64::consts::TAU).ceil().max(2.0) as usize;
        let pts: Vec<Vec3> = (0..=steps)
            .map(|i| {
                let t = sweep * i as f64 / steps as f64;
                c + u * (r * t.cos()) + v * (r * t.sin())
            })
            .collect();
        self.polyline(&pts, false);
    }

    fn text(&mut self, start: Vec3, dir: Vec3, height: f64, width_factor: f64, oblique: f64, value: String) {
        if value.is_empty() {
            return;
        }
        let scale = self.similarity().map_or_else(
            || {
                let m = self.top();
                (m[0] * m[5] - m[1] * m[4]).abs().sqrt()
            },
            |s| s.0,
        );
        let d = self.dir(if dir.len() > 1e-12 { dir } else { Vec3::new(1.0, 0.0, 0.0) });
        self.push(ProxyPart::Text(Text {
            insert: self.pt(start).to3(0.0),
            align_pt: None,
            height: height.abs() * scale,
            value,
            rotation: if d.len() > 1e-12 { d.angle() } else { 0.0 },
            width_factor: if width_factor > 0.0 { width_factor } else { 1.0 },
            oblique,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        }));
    }

    /// Reads one record; `None` when its data is short (the record is skipped).
    fn record(&mut self, kind: u32, data: &[u8]) -> Option<()> {
        let mut r = Bytes { d: data, at: 0 };
        match kind {
            // Circle: centre, radius, normal.
            2 => {
                let (c, rad, n) = (r.v3()?, r.f64()?, r.v3()?);
                self.arc(c, rad, n, None);
            }
            // Circle through three points.
            3 => {
                let (a, b, c) = (r.v3()?, r.v3()?, r.v3()?);
                let circle = GCircle::from_3_points(self.pt(a), self.pt(b), self.pt(c))?;
                self.push(ProxyPart::Prim(Prim::Circle(circle)));
            }
            // Arc: centre, radius, normal, start direction, sweep, arc type.
            4 => {
                let (c, rad, n, start, sweep) = (r.v3()?, r.f64()?, r.v3()?, r.v3()?, r.f64()?);
                self.arc(c, rad, n, Some((start, sweep)));
            }
            // Arc through three points.
            5 => {
                let (a, b, c) = (r.v3()?, r.v3()?, r.v3()?);
                let arc = GArc::from_3_points(self.pt(a), self.pt(b), self.pt(c))?;
                self.push(ProxyPart::Prim(Prim::Seg(Segment::Arc { arc, ccw: true })));
            }
            // Polyline; with normal (32).
            6 | 32 => {
                let n = r.count(24)?;
                if kind == 32 {
                    r.v3()?;
                }
                let pts = (0..n).map(|_| r.v3()).collect::<Option<Vec<_>>>()?;
                self.polyline(&pts, false);
            }
            // Polygon: filled when fill is on.
            7 => {
                let n = r.count(24)?;
                let pts = (0..n).map(|_| r.v3()).collect::<Option<Vec<_>>>()?;
                if self.fill && pts.len() >= 3 {
                    let pts = pts.iter().map(|p| self.pt(*p)).collect();
                    self.push(ProxyPart::Prim(Prim::Fill(pts)));
                } else {
                    self.polyline(&pts, true);
                }
            }
            // Mesh: rows × columns of vertices, drawn as its grid.
            8 => {
                let (rows, cols) = (r.u32()? as usize, r.u32()? as usize);
                let n = rows.checked_mul(cols).filter(|n| *n <= data.len() / 24)?;
                let pts = (0..n).map(|_| r.v3()).collect::<Option<Vec<_>>>()?;
                for row in pts.chunks(cols.max(1)) {
                    self.polyline(row, false);
                }
                for c in 0..cols {
                    let col: Vec<Vec3> = pts.iter().skip(c).step_by(cols).copied().collect();
                    self.polyline(&col, false);
                }
            }
            // Shell: vertices, then faces as a vertex count (negative for a hole) and indices.
            9 => {
                let n = r.count(24)?;
                let pts = (0..n).map(|_| r.v3()).collect::<Option<Vec<_>>>()?;
                let entries = r.count(4)?;
                let mut read = 0;
                while read < entries {
                    let k = r.i32()?.unsigned_abs() as usize;
                    read += 1 + k;
                    let face = (0..k).map(|_| r.u32().and_then(|i| pts.get(i as usize).copied())).collect::<Option<Vec<_>>>()?;
                    self.polyline(&face, true);
                }
            }
            // Text: start, normal, direction, height, width factor, oblique, then the string.
            10 | 36 => {
                let (start, _normal, dir) = (r.v3()?, r.v3()?, r.v3()?);
                let (h, w, o) = (r.f64()?, r.f64()?, r.f64()?);
                let s = if kind == 36 { r.utf16()? } else { r.ascii()? };
                self.text(start, dir, h, w, o, s);
            }
            // Text2: start, normal, direction, the string, its length and raw flag, then the sizes.
            11 | 38 => {
                let (start, _normal, dir) = (r.v3()?, r.v3()?, r.v3()?);
                let s = if kind == 38 { r.utf16()? } else { r.ascii()? };
                let _ = (r.i32()?, r.i32()?);
                let (h, w, o) = (r.f64()?, r.f64()?, r.f64()?);
                self.text(start, dir, h, w, o, s);
            }
            // Colour number: 0 ByBlock, 256 ByLayer (the object's own colour), 1..=255.
            14 => {
                let c = r.u32()?;
                self.color = u8::try_from(c).ok().filter(|c| *c >= 1).map(Color::Index);
            }
            20 => self.fill = r.u32()? != 0,
            // An empty record turns fill off.
            21 if data.is_empty() => self.fill = false,
            // True colour: the top byte says how (0xC2 RGB, 0xC3 a colour number, 0xC0/0xC1 by layer/block).
            22 => {
                let v = r.u32()?;
                let [b, g, red, how] = v.to_le_bytes();
                self.color = match how {
                    0xC2 => Some(Color::True(Rgb(red, g, b))),
                    0xC3 if b >= 1 => Some(Color::Index(b)),
                    0xC0 | 0xC1 => None,
                    _ => self.color,
                };
            }
            // Push a model transform (4×4, row by row); pop it.
            29 | 30 => {
                let m = (0..16).map(|_| r.f64()).collect::<Option<Vec<_>>>();
                let next = match m.as_deref() {
                    Some([a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3, ..]) => {
                        compose(self.top(), &[*a0, *a1, *a2, *a3, *b0, *b1, *b2, *b3, *c0, *c1, *c2, *c3])
                    }
                    _ => *self.top(),
                };
                if self.xf.len() < MAX_DEPTH {
                    self.xf.push(next);
                }
            }
            31 => {
                self.xf.pop();
            }
            _ => {}
        }
        Some(())
    }
}

fn decode(d: &[u8]) -> Vec<ProxyItem> {
    let mut st = State { color: None, fill: false, xf: Vec::new(), out: Vec::new() };
    let (Some(total), Some(count)) = (read_u32(d, 0), read_u32(d, 4)) else { return Vec::new() };
    let total = (total as usize).min(d.len());
    let mut at = 8usize;
    for _ in 0..count {
        let (Some(size), Some(kind)) = (read_u32(d, at), read_u32(d, at + 4)) else { break };
        let end = at.saturating_add(size as usize);
        if size < 8 || end > total || st.out.len() >= MAX_PARTS {
            break;
        }
        let _ = st.record(kind, d.get(at + 8..end).unwrap_or_default());
        at = end;
    }
    st.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RawTag;

    fn rec(kind: u32, data: &[u8]) -> Vec<u8> {
        let mut v = ((data.len() + 8) as u32).to_le_bytes().to_vec();
        v.extend_from_slice(&kind.to_le_bytes());
        v.extend_from_slice(data);
        v
    }
    fn f(vs: &[f64]) -> Vec<u8> {
        vs.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    fn u(v: u32) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }
    /// An object whose proxy graphics are `records`, written as DXF would: 92 then 310 chunks.
    fn proxy(records: &[Vec<u8>]) -> Unknown {
        let body: Vec<u8> = records.concat();
        let mut m = u((body.len() + 8) as u32);
        m.extend(u(records.len() as u32));
        m.extend(body);
        let hex: String = m.iter().map(|b| format!("{b:02X}")).collect();
        let mut tags = vec![RawTag { code: 100, value: "AcDbEntity".into() }, RawTag { code: 92, value: m.len().to_string() }];
        tags.extend(hex.as_bytes().chunks(254).map(|c| RawTag { code: 310, value: String::from_utf8_lossy(c).into() }));
        tags.push(RawTag { code: 100, value: "AecDbWall".into() });
        Unknown { dxf_type: "AEC_WALL".into(), tags }
    }

    #[test]
    fn draws_lines_circles_arcs_and_text_with_their_colours() {
        let mut text = f(&[1.0, 2.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 2.5, 1.0, 0.0]);
        text.extend("Tường".encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()));
        while !text.len().is_multiple_of(4) {
            text.push(0);
        }
        let items = proxy_graphics(&proxy(&[
            rec(1, &f(&[0.0, 0.0, 0.0, 10.0, 10.0, 0.0])),
            rec(14, &u(1)),
            rec(6, &[u(3), f(&[0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 5.0, 0.0])].concat()),
            rec(22, &u(0xC2_00_80_FF)),
            rec(2, &f(&[5.0, 5.0, 0.0, 2.0, 0.0, 0.0, 1.0])),
            rec(14, &u(256)),
            // Quarter arc from +X about -Z: runs clockwise to -Y.
            rec(4, &[f(&[0.0, 0.0, 0.0, 3.0, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0, std::f64::consts::FRAC_PI_2]), u(0)].concat()),
            rec(36, &text),
        ]));
        assert_eq!(items.len(), 4);
        assert_eq!(
            items[0],
            ProxyItem {
                color: Some(Color::Index(1)),
                part: ProxyPart::Polyline(vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 5.0)])
            }
        );
        assert_eq!(
            items[1],
            ProxyItem { color: Some(Color::True(Rgb(0, 0x80, 0xFF))), part: ProxyPart::Prim(Prim::Circle(GCircle::new(Vec2::new(5.0, 5.0), 2.0))) }
        );
        let ProxyItem { color: None, part: ProxyPart::Prim(Prim::Seg(Segment::Arc { arc, .. })) } = &items[2] else { panic!("{:?}", items[2]) };
        assert!(arc.start_point().dist(Vec2::new(0.0, -3.0)) < 1e-9 && arc.end_point().dist(Vec2::new(3.0, 0.0)) < 1e-9, "{arc:?}");
        let ProxyPart::Text(t) = &items[3].part else { panic!("{:?}", items[3]) };
        assert_eq!((t.value.as_str(), t.insert, t.height), ("Tường", Vec3::new(1.0, 2.0, 0.0), 2.5));
        assert!((t.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn model_transforms_nest_and_fill_draws_polygons() {
        // Move by (100, 0), then scale by 2 inside it.
        let mv = f(&[1.0, 0.0, 0.0, 100.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let sc = f(&[2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let tri = [u(3), f(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0])].concat();
        let items = proxy_graphics(&proxy(&[
            rec(29, &mv),
            rec(29, &sc),
            rec(20, &u(1)),
            rec(7, &tri),
            rec(31, &[]),
            rec(21, &[]),
            rec(7, &tri),
            rec(31, &[]),
            rec(2, &f(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0])),
        ]));
        let parts: Vec<ProxyPart> = items.into_iter().map(|i| i.part).collect();
        assert_eq!(
            parts,
            [
                ProxyPart::Prim(Prim::Fill(vec![Vec2::new(100.0, 0.0), Vec2::new(102.0, 0.0), Vec2::new(100.0, 2.0)])),
                ProxyPart::Polyline(vec![Vec2::new(100.0, 0.0), Vec2::new(101.0, 0.0), Vec2::new(100.0, 1.0), Vec2::new(100.0, 0.0)]),
                ProxyPart::Prim(Prim::Circle(GCircle::new(Vec2::ZERO, 1.0))),
            ]
        );
    }

    #[test]
    fn broken_or_missing_graphics_draw_nothing_and_ole_shows_its_frame() {
        let mut bad = proxy(&[rec(6, &[u(1000), f(&[0.0; 3])].concat())]);
        assert!(proxy_graphics(&bad).is_empty(), "a count past the record is skipped");
        bad.tags.retain(|t| t.code != 92);
        assert!(proxy_graphics(&bad).is_empty());
        let ole = Unknown {
            dxf_type: "OLE2FRAME".into(),
            tags: [(10, "1"), (20, "9"), (11, "5"), (21, "2")].map(|(code, v)| RawTag { code, value: v.into() }).to_vec(),
        };
        let ProxyPart::Polyline(frame) = &proxy_graphics(&ole)[0].part else { panic!() };
        assert_eq!(frame.len(), 5);
        assert_eq!((frame[0], frame[2]), (Vec2::new(1.0, 9.0), Vec2::new(5.0, 2.0)));
    }
}
