//! XCLIP boundaries of block references in DXF: AutoCAD's `SPATIAL_FILTER` object, found through
//! the reference's extension dictionary (`ACAD_XDICTIONARY` → `ACAD_FILTER` → `SPATIAL`).
//!
//! AutoCAD writes the boundary in its own coordinate system with two 4×3 matrices: the clip
//! boundary transform (boundary → world, usually the identity) and the inverse block transform
//! (world → block definition). CADCraft keeps the boundary in block coordinates
//! ([`cadcraft_doc::XClip`]), so reading applies both and writing writes the boundary in world
//! coordinates with the reference's inverse transform, as AutoCAD itself does.
//!
//! An inverted clip is written as AutoCAD writes it: the outline in the filter's round-trip record
//! (`ACAD_XREC_ROUNDTRIP`: `ACAD_INVERTEDCLIP_ROUNDTRIP`, and `…_COMPARE` repeating the
//! boundary), and as the boundary itself the contents' box with the outline cut out of it, so a
//! reader that knows nothing of inverted clips still hides the inside.

use std::collections::HashMap;

use cadcraft_doc::XClip;
use cadcraft_dxf::{Section, Tag, records};
use cadcraft_geom::{Bounds2, Mat3, Vec2};

/// Extension dictionary entry holding the filter dictionary.
pub(crate) const FILTER_KEY: &str = "ACAD_FILTER";
/// Filter dictionary entry holding the spatial filter.
pub(crate) const SPATIAL_KEY: &str = "SPATIAL";
/// Most spatial filters read from one file.
const MAX_FILTERS: usize = 1_000_000;

/// A 4×3 affine transform: rows of `[x y z translation]`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine([[f64; 4]; 3]);

impl Affine {
    const IDENTITY: Affine = Affine([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
    /// From 12 values, one row of four per group (translation last), as AutoCAD writes them.
    fn from_values(v: &[f64]) -> Option<Affine> {
        let r = |i: usize| -> Option<[f64; 4]> { Some([*v.get(i)?, *v.get(i + 1)?, *v.get(i + 2)?, *v.get(i + 3)?]) };
        let a = Affine([r(0)?, r(4)?, r(8)?]);
        a.0.iter().flatten().all(|x| x.is_finite()).then_some(a)
    }
    fn values(&self) -> [f64; 12] {
        let m = &self.0;
        [m[0][0], m[0][1], m[0][2], m[0][3], m[1][0], m[1][1], m[1][2], m[1][3], m[2][0], m[2][1], m[2][2], m[2][3]]
    }
    fn apply(&self, p: Vec2) -> Vec2 {
        let m = &self.0;
        Vec2::new(m[0][0] * p.x + m[0][1] * p.y + m[0][3], m[1][0] * p.x + m[1][1] * p.y + m[1][3])
    }
    fn then(&self, next: &Affine) -> Affine {
        // next ∘ self
        let (a, b) = (&next.0, &self.0);
        let mut out = [[0.0; 4]; 3];
        for (i, row) in out.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum::<f64>() + if j == 3 { a[i][3] } else { 0.0 };
            }
        }
        Affine(out)
    }
    fn inverse(&self) -> Option<Affine> {
        let m = &self.0;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        if !(det.is_finite() && det.abs() > 1e-300) {
            return None;
        }
        let c = |r1: usize, c1: usize, r2: usize, c2: usize| m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1];
        let inv = [
            [c(1, 1, 2, 2) / det, -c(0, 1, 2, 2) / det, c(0, 1, 1, 2) / det],
            [-c(1, 0, 2, 2) / det, c(0, 0, 2, 2) / det, -c(0, 0, 1, 2) / det],
            [c(1, 0, 2, 1) / det, -c(0, 0, 2, 1) / det, c(0, 0, 1, 1) / det],
        ];
        let mut out = [[0.0; 4]; 3];
        for i in 0..3 {
            for j in 0..3 {
                out[i][j] = inv[i][j];
            }
            out[i][3] = -(0..3).map(|k| inv[i][k] * m[k][3]).sum::<f64>();
        }
        Some(Affine(out))
    }
    /// The 2D transform `m` as a 4×3 matrix (Z unchanged).
    fn from_mat3(m: &Mat3) -> Affine {
        let o = m.apply(Vec2::ZERO);
        let x = m.apply(Vec2::new(1.0, 0.0)) - o;
        let y = m.apply(Vec2::new(0.0, 1.0)) - o;
        Affine([[x.x, y.x, 0.0, o.x], [x.y, y.y, 0.0, o.y], [0.0, 0.0, 1.0, 0.0]])
    }
}

/// The four corners of the box two points span.
fn rect(a: Vec2, b: Vec2) -> Vec<Vec2> {
    let r = Bounds2::new(a, b);
    vec![r.min, Vec2::new(r.max.x, r.min.y), r.max, Vec2::new(r.min.x, r.max.y)]
}

/// 10/20 point pairs in order.
fn points(tags: &[Tag]) -> Vec<Vec2> {
    let mut out = Vec::new();
    let mut x: Option<f64> = None;
    for t in tags {
        match t.code {
            10 | 1010 => x = Some(t.f64()),
            20 | 1020 => {
                if let Some(px) = x.take() {
                    out.push(Vec2::new(px, t.f64()));
                }
            }
            _ => {}
        }
    }
    out
}

/// Dictionary entries: name (upper case) → handle (upper case).
fn entries(tags: &[Tag]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut name: Option<String> = None;
    for t in tags {
        match t.code {
            3 => name = Some(t.str().trim().to_ascii_uppercase()),
            350 | 360 => {
                if let Some(n) = name.take() {
                    v.push((n, t.str().trim().to_ascii_uppercase()));
                }
            }
            _ => {}
        }
    }
    v
}

fn handle_of(tags: &[Tag]) -> String {
    tags.iter().find(|t| t.code == 5).map(|t| t.str().trim().to_ascii_uppercase()).unwrap_or_default()
}

/// The extension dictionary of an object (upper case).
fn xdict_of(tags: &[Tag]) -> Option<String> {
    let i = tags.iter().position(|t| t.code == 102 && t.str().trim().eq_ignore_ascii_case("{ACAD_XDICTIONARY"))?;
    tags.get(i + 1).filter(|t| t.code == 360).map(|t| t.str().trim().to_ascii_uppercase())
}

/// The clip boundaries of a file by the extension dictionary (upper-case handle) of the block
/// reference they belong to.
pub(crate) fn read(secs: &[Section]) -> HashMap<String, XClip> {
    let mut out = HashMap::new();
    let Some(objects) = secs.iter().find(|s| s.name == "OBJECTS") else { return out };
    let recs = records(&objects.tags);
    if !recs.iter().any(|(k, _)| k == "SPATIAL_FILTER") {
        return out;
    }
    let mut dicts: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut filters: HashMap<String, &[Tag]> = HashMap::new();
    let mut xrecords: HashMap<String, &[Tag]> = HashMap::new();
    for (k, tags) in &recs {
        match k.as_str() {
            "DICTIONARY" | "ACDBDICTIONARYWDFLT" if dicts.len() < MAX_FILTERS * 4 => {
                dicts.insert(handle_of(tags), entries(tags));
            }
            "SPATIAL_FILTER" if filters.len() < MAX_FILTERS => {
                filters.insert(handle_of(tags), tags);
            }
            "XRECORD" if xrecords.len() < MAX_FILTERS => {
                xrecords.insert(handle_of(tags), tags);
            }
            _ => {}
        }
    }
    let entry = |d: &str, key: &str| dicts.get(d).and_then(|es| es.iter().find(|(n, _)| n == key).map(|(_, h)| h.clone()));
    for (xd, es) in &dicts {
        let Some(fd) = es.iter().find(|(n, _)| n == FILTER_KEY).map(|(_, h)| h.clone()) else { continue };
        let Some(tags) = entry(&fd, SPATIAL_KEY).and_then(|f| filters.get(&f).copied()) else { continue };
        let roundtrip = xdict_of(tags).and_then(|x| entry(&x, "ACAD_XREC_ROUNDTRIP")).and_then(|r| xrecords.get(&r).copied());
        if let Some(c) = filter(tags, roundtrip) {
            out.insert(xd.clone(), c);
        }
    }
    out
}

/// The outline AutoCAD's round-trip record keeps for an inverted clip (section
/// `ACAD_INVERTEDCLIP_ROUNDTRIP`, its points up to the next named section).
fn roundtrip_outline(tags: &[Tag]) -> Option<Vec<Vec2>> {
    let mut inside = false;
    let mut section: Vec<Tag> = Vec::new();
    for t in tags {
        if matches!(t.code, 1 | 2 | 3 | 102 | 300 | 301) {
            let name = t.str();
            let name = name.trim().trim_start_matches('{').trim_end_matches('}');
            if inside && !name.is_empty() {
                break;
            }
            inside = name.eq_ignore_ascii_case("ACAD_INVERTEDCLIP_ROUNDTRIP");
            continue;
        }
        if inside {
            section.push(t.clone());
        }
    }
    let pts = points(&section);
    (pts.len() >= 2).then_some(pts)
}

/// One SPATIAL_FILTER as a clip in block coordinates.
fn filter(tags: &[Tag], roundtrip: Option<&[Tag]>) -> Option<XClip> {
    let start = tags.iter().position(|t| t.code == 100 && t.str().trim() == "AcDbSpatialFilter")?;
    let body = tags.get(start + 1..)?;
    let xdata = body.iter().position(|t| t.code >= 1000).unwrap_or(body.len());
    let body = body.get(..xdata)?;
    let boundary = points(body);
    let i = |code: i32| body.iter().find(|t| t.code == code).map(Tag::i64);
    let enabled = i(71).is_none_or(|v| v != 0);
    let front_flag = i(72).is_some_and(|v| v != 0);
    let back_flag = i(73).is_some_and(|v| v != 0);
    let forties: Vec<f64> = body.iter().filter(|t| t.code == 40).map(Tag::f64).collect();
    let n = forties.len();
    let (inverse_block, clip_bound) = if n >= 24 {
        (Affine::from_values(&forties[n - 24..n - 12])?, Affine::from_values(&forties[n - 12..])?)
    } else {
        (Affine::IDENTITY, Affine::IDENTITY)
    };
    let front = (front_flag && n >= 25).then(|| forties.first().copied()).flatten();
    let back = back_flag.then(|| body.iter().find(|t| t.code == 41).map(Tag::f64)).flatten();
    // Boundary → world → block.
    let m = clip_bound.inverse()?.then(&inverse_block);
    let to_block = |pts: Vec<Vec2>| -> Vec<Vec2> {
        let pts = if pts.len() == 2 { rect(pts[0], pts[1]) } else { pts };
        pts.into_iter().map(|p| m.apply(p)).collect()
    };
    let inverted_outline = roundtrip.and_then(roundtrip_outline);
    let rectangular = inverted_outline.as_ref().map_or(boundary.len(), Vec::len) == 2;
    let mut c = match inverted_outline {
        Some(outline) => {
            let mut c = XClip::new(to_block(outline))?;
            c.inverted = true;
            c
        }
        None => XClip::new(to_block(boundary))?,
    };
    c.rectangular = rectangular;
    c.enabled = enabled;
    c.front = front.filter(|f| f.is_finite());
    c.back = back.filter(|b| b.is_finite());
    Some(c)
}

/// The handles a clipped block reference's objects take in a written file.
pub(crate) struct Planned {
    pub xdict: String,
    pub filters: String,
    pub filter: String,
    /// An inverted clip's round-trip record: the filter's extension dictionary and the XRECORD.
    pub roundtrip: Option<(String, String)>,
}

/// What the writer needs to write one clip: the reference's block-to-world transform and the
/// contents' box in block coordinates (for an inverted clip's outer edge).
pub(crate) struct ClipOut<'a> {
    pub insert: cadcraft_doc::Handle,
    pub clip: &'a XClip,
    pub to_world: Mat3,
    pub contents: Bounds2,
}

/// An upright rectangle as its two corners.
fn upright_corners(pts: &[Vec2]) -> Option<[Vec2; 2]> {
    if pts.len() != 4 {
        return None;
    }
    let b = Bounds2::from_points(pts.iter().copied());
    let tol = 1e-9 * (1.0 + b.width().max(b.height()));
    let on = |v: f64, a: f64, c: f64| (v - a).abs() < tol || (v - c).abs() < tol;
    pts.iter().all(|p| on(p.x, b.min.x, b.max.x) && on(p.y, b.min.y, b.max.y)).then_some([b.min, b.max])
}

/// Whether segments `a`–`b` and `c`–`d` meet (touching counts).
fn segments_meet(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return true;
    }
    let on = |p: Vec2, q: Vec2, r: Vec2| o(p, q, r) == 0.0 && r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y);
    on(c, d, a) || on(c, d, b) || on(a, b, c) || on(a, b, d)
}

/// A closed outline whose edges only meet their neighbours, at their shared vertex.
fn is_simple(poly: &[Vec2]) -> bool {
    let n = poly.len();
    if !(3..=2048).contains(&n) {
        return n >= 3;
    }
    let edge = |i: usize| (poly[i], poly[(i + 1) % n]);
    for i in 0..n {
        for j in i + 1..n {
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            let ((a, b), (c, d)) = (edge(i), edge(j));
            if segments_meet(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

/// The inverted clip's region as one outline: `outer` with `inner` cut out of it through a
/// keyhole (a passage of tiny width between their closest vertices), so a reader that knows
/// nothing of inverted clips still hides the inside. The outline never touches itself, which
/// AutoCAD requires of a clip boundary.
fn slit_polygon(inner: &[Vec2], outer: Bounds2) -> Vec<Vec2> {
    let rect = vec![outer.min, Vec2::new(outer.max.x, outer.min.y), outer.max, Vec2::new(outer.min.x, outer.max.y)];
    if inner.len() < 3 {
        return rect;
    }
    let mut first = None;
    for (rev_inner, rev_outer) in [(false, true), (true, false), (false, false), (true, true)] {
        let mut i: Vec<Vec2> = inner.to_vec();
        let mut o = rect.clone();
        if rev_inner {
            i.reverse();
        }
        if rev_outer {
            o.reverse();
        }
        let mut best = (0, 0, f64::INFINITY);
        for (a, p) in i.iter().enumerate() {
            for (b, q) in o.iter().enumerate() {
                let d = p.dist(*q);
                if d < best.2 {
                    best = (a, b, d);
                }
            }
        }
        let (ci, co, _) = best;
        let (ni, no) = (i.len(), o.len());
        let step = 1e-4;
        let a1 = i[ci] + (i[(ci + 1) % ni] - i[ci]) * step;
        let b1 = o[co] + (o[(co + no - 1) % no] - o[co]) * step;
        let mut ring = vec![a1];
        ring.extend((1..=ni).map(|k| i[(ci + k) % ni]));
        ring.extend((0..no).map(|k| o[(co + k) % no]));
        ring.push(b1);
        if is_simple(&ring) {
            return ring;
        }
        first.get_or_insert(ring);
    }
    first.unwrap_or(rect)
}

/// Write the extension dictionary, filter dictionary and SPATIAL_FILTER of one clipped reference.
pub(crate) fn write(t: &mut Vec<Tag>, p: &Planned, c: &ClipOut) {
    let ih = c.insert.hex();
    let s = |t: &mut Vec<Tag>, code: i32, v: &str| t.push(Tag::s(code, v));
    let f = |t: &mut Vec<Tag>, code: i32, v: f64| t.push(Tag::f(code, v));
    let i = |t: &mut Vec<Tag>, code: i32, v: i64| t.push(Tag::i(code, v));
    for (h, owner, key, entry) in [(&p.xdict, &ih, FILTER_KEY, &p.filters), (&p.filters, &p.xdict, SPATIAL_KEY, &p.filter)] {
        s(t, 0, "DICTIONARY");
        s(t, 5, h);
        s(t, 102, "{ACAD_REACTORS");
        s(t, 330, owner);
        s(t, 102, "}");
        s(t, 330, owner);
        s(t, 100, "AcDbDictionary");
        i(t, 280, 1);
        i(t, 281, 1);
        s(t, 3, key);
        s(t, 360, entry);
    }
    let world: Vec<Vec2> = c.clip.boundary.iter().map(|q| c.to_world.apply(*q)).collect();
    let outline: Vec<Vec2> = match upright_corners(&world) {
        Some(corners) if c.clip.rectangular || !c.clip.inverted => corners.to_vec(),
        _ => world.clone(),
    };
    let written = if c.clip.inverted {
        let inner_box = Bounds2::from_points(c.clip.boundary.iter().copied());
        let all = if c.contents.is_empty() { inner_box } else { c.contents.union(&inner_box) };
        let pad = all.width().max(all.height()) * 0.1 + 1e-6;
        let outer_block = all.expand(pad);
        let outer_world = Bounds2::from_points(outer_block.corners().map(|q| c.to_world.apply(q)));
        slit_polygon(&world, outer_world)
    } else {
        outline.clone()
    };
    s(t, 0, "SPATIAL_FILTER");
    s(t, 5, &p.filter);
    let roundtrip = p.roundtrip.as_ref().filter(|_| c.clip.inverted);
    if let Some((xd, _)) = roundtrip {
        s(t, 102, "{ACAD_XDICTIONARY");
        s(t, 360, xd);
        s(t, 102, "}");
    }
    s(t, 102, "{ACAD_REACTORS");
    s(t, 330, &p.filters);
    s(t, 102, "}");
    s(t, 330, &p.filters);
    s(t, 100, "AcDbFilter");
    s(t, 100, "AcDbSpatialFilter");
    i(t, 70, written.len() as i64);
    for q in &written {
        f(t, 10, q.x);
        f(t, 20, q.y);
    }
    for (code, v) in [(210, 0.0), (220, 0.0), (230, 1.0), (11, 0.0), (21, 0.0), (31, 0.0)] {
        f(t, code, v);
    }
    i(t, 71, i64::from(c.clip.enabled));
    i(t, 72, i64::from(c.clip.front.is_some()));
    if let Some(v) = c.clip.front {
        f(t, 40, v);
    }
    i(t, 73, i64::from(c.clip.back.is_some()));
    if let Some(v) = c.clip.back {
        f(t, 41, v);
    }
    let inverse_block = Affine::from_mat3(&c.to_world).inverse().unwrap_or(Affine::IDENTITY);
    for v in inverse_block.values().into_iter().chain(Affine::IDENTITY.values()) {
        f(t, 40, v);
    }
    // AutoCAD's round-trip record of an inverted clip: the outline, and the boundary written
    // above to tell whether another program changed it since.
    if let Some((xd, xr)) = roundtrip {
        s(t, 0, "DICTIONARY");
        s(t, 5, xd);
        s(t, 330, &p.filter);
        s(t, 100, "AcDbDictionary");
        i(t, 280, 1);
        i(t, 281, 1);
        s(t, 3, "ACAD_XREC_ROUNDTRIP");
        s(t, 360, xr);
        s(t, 0, "XRECORD");
        s(t, 5, xr);
        s(t, 102, "{ACAD_REACTORS");
        s(t, 330, xd);
        s(t, 102, "}");
        s(t, 330, xd);
        s(t, 100, "AcDbXrecord");
        i(t, 280, 1);
        for (name, pts) in [("ACAD_INVERTEDCLIP_ROUNDTRIP", &outline), ("ACAD_INVERTEDCLIP_ROUNDTRIP_COMPARE", &written)] {
            s(t, 102, name);
            for q in pts {
                f(t, 10, q.x);
                f(t, 20, q.y);
                f(t, 30, 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_inverse_and_values_round_trip() {
        let m = Mat3::translate(Vec2::new(5.0, 7.0)).then_before(Mat3::rotate(0.3)).then_before(Mat3::scale(2.0, 3.0));
        let a = Affine::from_mat3(&m);
        let inv = a.inverse().unwrap();
        let p = Vec2::new(1.5, -2.0);
        assert!(inv.apply(a.apply(p)).near(p, 1e-12));
        assert_eq!(Affine::from_values(&a.values()), Some(a));
    }

    #[test]
    fn slit_polygon_keeps_outer_box_and_hole() {
        let inner = [Vec2::new(4.0, 4.0), Vec2::new(6.0, 4.0), Vec2::new(6.0, 6.0), Vec2::new(4.0, 6.0)];
        let poly = slit_polygon(&inner, Bounds2::new(Vec2::ZERO, Vec2::new(10.0, 10.0)));
        assert_eq!(poly.len(), 1 + 4 + 4 + 1);
        // AutoCAD refuses a boundary that touches itself.
        assert!(is_simple(&poly), "{poly:?}");
        // A turned, non-convex hole too.
        let l = [Vec2::new(3.0, 2.0), Vec2::new(8.0, 3.0), Vec2::new(7.0, 8.0), Vec2::new(5.0, 5.0), Vec2::new(2.0, 7.0)];
        assert!(is_simple(&slit_polygon(&l, Bounds2::new(Vec2::ZERO, Vec2::new(10.0, 10.0)))));
        let region = cadcraft_render::clip::PolyClip::new(&poly).expect("a region");
        assert!(region.contains(Vec2::new(1.0, 9.0)) && region.contains(Vec2::new(9.0, 1.0)) && !region.contains(Vec2::new(5.0, 5.0)));
    }
}
