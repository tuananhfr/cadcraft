//! The vector paths and the text of one PDF page (PDFIMPORT): lines, rectangles, circular arcs
//! (a Bézier curve that draws one) and other curves flattened, and text runs with their position,
//! height and angle, in PDF points with the lower-left corner of the page as a viewer shows it at
//! the origin. The page is read as it is shown: its `CropBox` (else its `MediaBox`), turned by its
//! `/Rotate`, scaled by its `/UserUnit`. Paths are cut to rectangular clips (a non-rectangular clip
//! clips to its bounds). Each path and run keeps its colour, line width, dash pattern and the PDF
//! layer (optional content group) it is drawn in. Pictures are not read.

use std::collections::BTreeMap;

use crate::{IoError, Result};
use cadcraft_geom::Vec2;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, LoadOptions, Object};

/// One subpath: an open polyline, or a closed one (its first point is not repeated at the end).
/// `bulges[i]` is the bulge of the segment from point `i` to the next (the tangent of a quarter of
/// its sweep, positive counter-clockwise; 0 for a straight one), the last one closing a closed
/// path and 0 on an open one.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfPath {
    pub points: Vec<Vec2>,
    pub bulges: Vec<f64>,
    pub closed: bool,
    pub style: PdfStyle,
}

/// How a path is painted, and the layer it is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfStyle {
    /// The stroke colour (the fill colour of a path only filled), 8-bit RGB.
    pub color: [u8; 3],
    /// The line width on the page in points (0: the thinnest line; a path only filled has 0).
    pub width: f64,
    /// The dash pattern on the page in points, dash then gap; empty for a solid line.
    pub dash: Vec<f64>,
    /// The name of the optional content group (PDF layer) the path is drawn in.
    pub layer: Option<String>,
}

/// A run of text the page shows (`Tj`, `TJ`, `'`, `"`): where its baseline starts, its height
/// (the font size on the page), its angle (radians, counter-clockwise), its colour and its layer.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfText {
    pub value: String,
    pub at: Vec2,
    pub height: f64,
    pub rotation: f64,
    pub color: [u8; 3],
    pub layer: Option<String>,
}

/// What [`read_paths`] found on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfPage {
    /// The number of pages in the file.
    pub pages: u32,
    /// The page's size as shown (cropped, turned, scaled) in points.
    pub size_pt: Vec2,
    pub paths: Vec<PdfPath>,
    pub texts: Vec<PdfText>,
    /// Text runs that could not be read: a font with no way back to Unicode, or no font.
    pub skipped_text: usize,
    /// Image XObjects drawn and inline images.
    pub skipped_images: usize,
}

const MAX_INPUT: usize = 64 << 20;
const MAX_POINTS: usize = 1_000_000;
const MAX_PATHS: usize = 200_000;
const MAX_TEXTS: usize = 200_000;
/// Characters of one text run kept.
const MAX_TEXT_CHARS: usize = 4096;
/// Decoded bytes of one content stream (the page's, or one form's).
const MAX_CONTENT: usize = 256 << 20;
/// Operators run in all, forms included: a form drawn many times by forms drawn many times
/// would otherwise multiply the work without drawing any point.
const MAX_OPERATIONS: usize = 20_000_000;
const MAX_FORM_DEPTH: usize = 16;
const MAX_CHORDS: f64 = 32.0;
/// Chords of an arc cut by a clip.
const MAX_ARC_CHORDS: f64 = 256.0;
/// Largest distance (points) between a curve and its chords.
const FLATNESS: f64 = 0.1;
/// Parents walked for an inherited page attribute; a page tree is never this deep, a cycle is.
const MAX_TREE_DEPTH: usize = 64;
/// Codes one `ToUnicode` map may name, and the span of one of its ranges.
const MAX_CMAP_CODES: usize = 200_000;
const MAX_CMAP_RANGE: u32 = 65_536;
/// Entries of a dash array kept (a longer one is drawn solid).
const MAX_DASH: usize = 32;
/// Marked-content sequences open at once that are tracked.
const MAX_MARKED: usize = 256;
/// Characters of a PDF layer's name.
const MAX_LAYER_NAME: usize = 255;
/// Fonts read for one page (a font is read once, the first time it is set).
const MAX_FONTS: usize = 4096;
/// `UserUnit` a page may have: ISO 32000-1 allows any positive number, viewers clamp it.
const MAX_USER_UNIT: f64 = 75_000.0;

fn too_large() -> IoError {
    IoError::Format("PDF page is too large to import".into())
}

/// Read the vector paths and text of page `page` (1-based).
pub fn read_paths(bytes: &[u8], page: u32) -> Result<PdfPage> {
    if bytes.len() > MAX_INPUT {
        return Err(too_large());
    }
    if !bytes.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return Err(IoError::Format("not a PDF".into()));
    }
    let doc = Document::load_mem_with_options(bytes, LoadOptions::with_max_decompressed_size(MAX_CONTENT))
        .map_err(|e| IoError::Format(format!("the PDF cannot be read: {e}")))?;
    let pages = doc.get_pages();
    let count = u32::try_from(pages.len()).unwrap_or(u32::MAX);
    let Some(&page_id) = pages.get(&page) else {
        return Err(IoError::Format(format!("the PDF has {count} page(s); there is no page {page}")));
    };
    let page_dict = doc.get_dictionary(page_id).map_err(|e| IoError::Format(format!("the PDF cannot be read: {e}")))?;
    let shown = Shown::of(&doc, page_dict);
    let resources = inherited(&doc, page_dict, b"Resources").and_then(|o| dict(&doc, o));
    let content = doc.get_page_content_with_limit(page_id, MAX_CONTENT).map_err(|_| too_large())?;

    let mut reader = Reader {
        doc: &doc,
        paths: Vec::new(),
        texts: Vec::new(),
        points: 0,
        operations: 0,
        skipped_text: 0,
        skipped_images: 0,
        fonts: BTreeMap::new(),
        marked: Vec::new(),
        marked_over: 0,
    };
    let state = State { ctm: shown.matrix, clip: Some(shown.bounds()), ..State::default() };
    reader.run(&content, resources, state, 0)?;
    Ok(PdfPage {
        pages: count,
        size_pt: shown.size,
        paths: reader.paths,
        texts: reader.texts,
        skipped_text: reader.skipped_text,
        skipped_images: reader.skipped_images,
    })
}

/// How a page is shown: the matrix from its user space to the shown page (cropped to its lower-left
/// corner, turned, scaled) and the shown page's size.
struct Shown {
    matrix: Matrix,
    size: Vec2,
}

impl Shown {
    fn of(doc: &Document, page: &Dictionary) -> Shown {
        // US Letter is the PDF default when a page names no MediaBox.
        let media = inherited(doc, page, b"MediaBox").and_then(|o| rect(doc, o)).map_or([0.0, 0.0, 612.0, 792.0], normal);
        // The crop box is what a viewer shows, clipped to the media box (ISO 32000-1, 14.11.2).
        let crop = inherited(doc, page, b"CropBox")
            .and_then(|o| rect(doc, o))
            .map(normal)
            .and_then(|c| intersect(c, media))
            .filter(|c| c[2] > c[0] && c[3] > c[1])
            .unwrap_or(media);
        let (w, h) = (crop[2] - crop[0], crop[3] - crop[1]);
        // `/Rotate` turns the page clockwise as shown, in steps of 90°.
        let turns = inherited(doc, page, b"Rotate").and_then(number).map_or(0, |r| ((r / 90.0).round() as i64).rem_euclid(4));
        let unit = page
            .get(b"UserUnit")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| number(o))
            .filter(|u| *u > 0.0 && *u <= MAX_USER_UNIT)
            .unwrap_or(1.0);
        let turn = match turns {
            1 => Matrix([0.0, -1.0, 1.0, 0.0, 0.0, w]),
            2 => Matrix([-1.0, 0.0, 0.0, -1.0, w, h]),
            3 => Matrix([0.0, 1.0, -1.0, 0.0, h, 0.0]),
            _ => Matrix::IDENTITY,
        };
        let (sw, sh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
        let matrix = Matrix::translate(-crop[0], -crop[1]).then(turn).then(Matrix([unit, 0.0, 0.0, unit, 0.0, 0.0]));
        Shown { matrix, size: Vec2::new(sw * unit, sh * unit) }
    }

    /// The shown page as a clip: what lies off it is not drawn.
    fn bounds(&self) -> [f64; 4] {
        [0.0, 0.0, self.size.x, self.size.y]
    }
}

fn normal(r: [f64; 4]) -> [f64; 4] {
    [r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])]
}

fn intersect(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[0] <= r[2] && r[1] <= r[3]).then_some(r)
}

/// A clip nothing is inside.
const EMPTY: [f64; 4] = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];

/// The clip `clip` narrowed to `b`.
fn clip_to(clip: Option<[f64; 4]>, b: [f64; 4]) -> Option<[f64; 4]> {
    Some(match clip {
        Some(c) => intersect(c, b).unwrap_or(EMPTY),
        None => b,
    })
}

/// A page attribute, looked up through its parents in the page tree (ISO 32000-1, 7.7.3.4).
fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut node = page;
    for _ in 0..MAX_TREE_DEPTH {
        if let Ok(value) = node.get(key) {
            return doc.dereference(value).ok().map(|(_, o)| o);
        }
        node = node.get(b"Parent").ok().and_then(|p| dict(doc, p))?;
    }
    None
}

fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    doc.dereference(o).ok().and_then(|(_, o)| o.as_dict().ok())
}

fn number(o: &Object) -> Option<f64> {
    let n = match o {
        Object::Integer(i) => *i as f64,
        Object::Real(r) => f64::from(*r),
        _ => return None,
    };
    n.is_finite().then_some(n)
}

fn rect(doc: &Document, o: &Object) -> Option<[f64; 4]> {
    let (_, o) = doc.dereference(o).ok()?;
    match o.as_array().ok()?.as_slice() {
        [a, b, c, d] => Some([number(a)?, number(b)?, number(c)?, number(d)?]),
        _ => None,
    }
}

/// A PDF transformation `[a b c d e f]`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug)]
struct Matrix([f64; 6]);

impl Matrix {
    const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn translate(x: f64, y: f64) -> Matrix {
        Matrix([1.0, 0.0, 0.0, 1.0, x, y])
    }

    fn from_operands(ops: &[Object]) -> Option<Matrix> {
        match ops {
            [a, b, c, d, e, f] => Some(Matrix([number(a)?, number(b)?, number(c)?, number(d)?, number(e)?, number(f)?])),
            _ => None,
        }
    }

    /// `self` applied first, then `next`.
    fn then(self, next: Matrix) -> Matrix {
        let [a, b, c, d, e, f] = self.0;
        let [na, nb, nc, nd, ne, nf] = next.0;
        Matrix([a * na + b * nc, a * nb + b * nd, c * na + d * nc, c * nb + d * nd, e * na + f * nc + ne, e * nb + f * nd + nf])
    }

    fn apply(self, x: f64, y: f64) -> Vec2 {
        let [a, b, c, d, e, f] = self.0;
        Vec2::new(a * x + c * y + e, b * x + d * y + f)
    }

    /// Where a unit step along x and along y go (no translation).
    fn axes(self) -> (Vec2, Vec2) {
        let [a, b, c, d, _, _] = self.0;
        (Vec2::new(a, b), Vec2::new(c, d))
    }
}

/// One segment of a path: a straight one or (bulge ≠ 0) a circular arc.
#[derive(Clone, Copy, Debug)]
struct Segment {
    a: Vec2,
    b: Vec2,
    bulge: f64,
}

impl Segment {
    /// The sweep (radians, counter-clockwise positive).
    fn sweep(self) -> f64 {
        4.0 * self.bulge.atan()
    }

    /// The centre and radius of an arc segment.
    fn circle(self) -> Option<(Vec2, f64)> {
        let chord = self.b - self.a;
        let length = chord.len();
        let sweep = self.sweep();
        let half = (sweep / 2.0).abs().sin();
        if self.bulge == 0.0 || length <= 0.0 || half <= 0.0 || !length.is_finite() {
            return None;
        }
        let r = length / (2.0 * half);
        let left = Vec2::new(-chord.y, chord.x) * (1.0 / length);
        let centre = (self.a + self.b) * 0.5 + left * (sweep.signum() * r * (sweep / 2.0).cos());
        (r.is_finite() && centre.x.is_finite() && centre.y.is_finite()).then_some((centre, r))
    }

    /// Points along the segment after `a` (just `b` for a straight one), each chord within
    /// [`FLATNESS`] of the arc.
    fn flatten(self, out: &mut Vec<Vec2>) {
        let Some((centre, r)) = self.circle() else { return out.push(self.b) };
        let sweep = self.sweep();
        let step = 2.0 * (1.0 - (FLATNESS / r).min(1.0)).acos();
        let n = if step > 0.0 { (sweep.abs() / step).ceil().clamp(1.0, MAX_ARC_CHORDS) as usize } else { 1 };
        let start = (self.a - centre).y.atan2((self.a - centre).x);
        for i in 1..n {
            let t = start + sweep * i as f64 / n as f64;
            out.push(centre + Vec2::new(t.cos(), t.sin()) * r);
        }
        out.push(self.b);
    }
}

/// The tolerance (points) a curve keeps to the circle it is taken for, for a radius `r`.
fn arc_tolerance(r: f64) -> f64 {
    (0.02 * r).clamp(1e-9, FLATNESS)
}

/// The bulge of the circular arc a Bézier curve from `start` draws, if it draws one: its end
/// tangents turn by less than half a turn and its points lie on the circle through its ends that
/// they touch.
fn arc_bulge(start: Vec2, c1: Vec2, c2: Vec2, end: Vec2) -> Option<f64> {
    let (t0, t1) = (c1 - start, end - c2);
    let (l0, l1) = (t0.len(), t1.len());
    if l0 <= 1e-9 || l1 <= 1e-9 || (end - start).len() <= 1e-9 {
        return None;
    }
    let sweep = (t0.x * t1.y - t0.y * t1.x).atan2(t0.x * t1.x + t0.y * t1.y);
    if !(sweep.abs() > 1e-3 && sweep.abs() < 0.95 * std::f64::consts::PI) {
        return None;
    }
    let bulge = (sweep / 4.0).tan();
    let (centre, r) = Segment { a: start, b: end, bulge }.circle()?;
    let tol = arc_tolerance(r);
    let on = (1..8).all(|i| {
        let t = f64::from(i) / 8.0;
        let u = 1.0 - t;
        let p = start * (u * u * u) + c1 * (3.0 * u * u * t) + c2 * (3.0 * u * t * t) + end * (t * t * t);
        ((p - centre).len() - r).abs() <= tol
    });
    on.then_some(bulge)
}

impl PdfPath {
    fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let n = self.points.len();
        let count = if self.closed { n } else { n.saturating_sub(1) };
        (0..count).filter_map(move |i| {
            Some(Segment { a: *self.points.get(i)?, b: *self.points.get((i + 1) % n)?, bulge: self.bulges.get(i).copied().unwrap_or(0.0) })
        })
    }

    /// Every segment an arc of one circle: that circle and the sweep in all.
    fn one_circle(&self) -> Option<(Vec2, f64, f64)> {
        let mut first: Option<(Vec2, f64)> = None;
        let mut sweep = 0.0;
        for s in self.segments() {
            let (c, r) = s.circle()?;
            match first {
                Some((c0, r0)) if (c - c0).len() > 2.0 * arc_tolerance(r0) || (r - r0).abs() > 2.0 * arc_tolerance(r0) => return None,
                Some(_) => {}
                None => first = Some((c, r)),
            }
            // All one way round.
            if sweep != 0.0 && s.sweep().signum() != f64::signum(sweep) {
                return None;
            }
            sweep += s.sweep();
        }
        first.map(|(c, r)| (c, r, sweep))
    }

    /// The circle a closed path of arcs draws all the way round: its centre and radius.
    pub fn circle(&self) -> Option<(Vec2, f64)> {
        let (c, r, sweep) = self.one_circle().filter(|_| self.closed)?;
        ((sweep.abs() - std::f64::consts::TAU).abs() < 1e-6).then_some((c, r))
    }

    /// The arc an open path of arcs of one circle draws: its centre, radius, and its start and
    /// end angles going counter-clockwise (radians).
    pub fn arc(&self) -> Option<(Vec2, f64, f64, f64)> {
        if self.closed {
            return None;
        }
        let (c, r, sweep) = self.one_circle()?;
        if sweep.abs() >= std::f64::consts::TAU - 1e-6 {
            return None;
        }
        let angle = |p: &Vec2| (p.y - c.y).atan2(p.x - c.x);
        let (a, b) = (angle(self.points.first()?), angle(self.points.last()?));
        Some(if sweep > 0.0 { (c, r, a, b) } else { (c, r, b, a) })
    }

    /// The path with its arcs as chords.
    fn flattened(&self) -> PdfPath {
        if self.bulges.iter().all(|b| *b == 0.0) {
            return self.clone();
        }
        let mut points: Vec<Vec2> = self.points.first().copied().into_iter().collect();
        for s in self.segments() {
            s.flatten(&mut points);
        }
        if self.closed {
            points.pop();
        }
        let bulges = vec![0.0; points.len()];
        PdfPath { points, bulges, closed: self.closed, style: self.style.clone() }
    }
}

/// The path being built (points already on the page) until a painting operator ends it.
#[derive(Default)]
struct Builder {
    subpaths: Vec<PdfPath>,
    points: usize,
}

fn subpath(p: Vec2) -> PdfPath {
    PdfPath { points: vec![p], bulges: vec![0.0], closed: false, style: PdfStyle::default() }
}

impl Builder {
    fn move_to(&mut self, p: Vec2) {
        self.subpaths.push(subpath(p));
        self.points += 1;
    }

    /// The subpath a segment extends: after `h` or `re` the next segment starts a new subpath at
    /// the closed one's first point.
    fn open(&mut self) -> Option<&mut PdfPath> {
        let restart = match self.subpaths.last() {
            Some(s) if s.closed => s.points.first().copied(),
            Some(_) => None,
            None => return None,
        };
        if let Some(p) = restart {
            self.move_to(p);
        }
        self.subpaths.last_mut()
    }

    fn line_to(&mut self, p: Vec2) {
        match self.open() {
            Some(s) => {
                s.points.push(p);
                s.bulges.push(0.0);
            }
            None => self.subpaths.push(subpath(p)),
        }
        self.points += 1;
    }

    fn curve_to(&mut self, c1: Option<Vec2>, c2: Option<Vec2>, end: Vec2) {
        let Some(start) = self.open().and_then(|s| s.points.last().copied()) else {
            return self.line_to(end);
        };
        let (c1, c2) = (c1.unwrap_or(start), c2.unwrap_or(end));
        // A curve that draws a circular arc stays one: the line's bulge.
        if let Some(bulge) = arc_bulge(start, c1, c2, end) {
            self.line_to(end);
            if let Some(s) = self.subpaths.last_mut()
                && let Some(b) = s.bulges.len().checked_sub(2).and_then(|i| s.bulges.get_mut(i))
            {
                *b = bulge;
            }
            return;
        }
        let bend = (start - c1 * 2.0 + c2).len().max((c1 - c2 * 2.0 + end).len());
        let chords = (0.75 * bend / FLATNESS).sqrt().ceil().clamp(1.0, MAX_CHORDS);
        let n = if chords.is_finite() { chords as usize } else { 1 };
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let p = start * (u * u * u) + c1 * (3.0 * u * u * t) + c2 * (3.0 * u * t * t) + end * (t * t * t);
            self.line_to(p);
        }
    }

    fn close(&mut self) {
        if let Some(s) = self.subpaths.last_mut() {
            s.closed = true;
        }
    }

    fn rectangle(&mut self, corners: [Vec2; 4]) {
        self.subpaths.push(PdfPath { points: corners.to_vec(), bulges: vec![0.0; 4], closed: true, style: PdfStyle::default() });
        self.points += 4;
    }

    /// The bounds of the path (its arcs as chords), if it has any point.
    fn bounds(&self) -> Option<[f64; 4]> {
        let flat: Vec<PdfPath> = self.subpaths.iter().map(PdfPath::flattened).collect();
        let mut points = flat.iter().flat_map(|s| s.points.iter());
        let first = points.next()?;
        Some(points.fold([first.x, first.y, first.x, first.y], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]))
    }

    fn take(&mut self) -> Vec<PdfPath> {
        self.points = 0;
        std::mem::take(&mut self.subpaths)
    }
}

/// Repeated points dropped (a segment of no length goes, the next one's bulge kept); an end point
/// back on the start closes the path.
fn tidy(mut path: PdfPath) -> Option<PdfPath> {
    let same = |a: Vec2, b: Vec2| (a - b).len() <= 1e-9 * (1.0 + a.len());
    path.bulges.resize(path.points.len(), 0.0);
    let mut points: Vec<Vec2> = Vec::with_capacity(path.points.len());
    let mut bulges: Vec<f64> = Vec::with_capacity(path.points.len());
    for (p, b) in path.points.iter().zip(&path.bulges) {
        match (points.last(), bulges.last_mut()) {
            (Some(last), Some(lb)) if same(*last, *p) => *lb = *b,
            _ => {
                points.push(*p);
                bulges.push(*b);
            }
        }
    }
    if points.len() > 2
        && let (Some(first), Some(last)) = (points.first(), points.last())
        && same(*first, *last)
    {
        points.pop();
        bulges.pop();
        path.closed = true;
    }
    // A path of two points closes only through an arc (a circle of two halves).
    let arcs = bulges.iter().any(|b| *b != 0.0);
    if points.len() == 2 && path.closed && !arcs {
        path.closed = false;
    }
    if points.len() < 2 {
        path.closed = false;
    }
    if !path.closed
        && let Some(b) = bulges.last_mut()
    {
        *b = 0.0;
    }
    path.points = points;
    path.bulges = bulges;
    (path.points.len() >= 2).then_some(path)
}

/// Whether `p` is in the clip `r` (its edges included, with a hair of slack for rounding).
fn inside(r: [f64; 4], p: Vec2) -> bool {
    if r[0] > r[2] {
        return false;
    }
    let e = 1e-9 * (1.0 + r[2].abs().max(r[3].abs()));
    p.x >= r[0] - e && p.x <= r[2] + e && p.y >= r[1] - e && p.y <= r[3] + e
}

/// The part of segment `a`–`b` inside `r` (Liang–Barsky), if any.
fn clip_segment(r: [f64; 4], a: Vec2, b: Vec2) -> Option<(Vec2, Vec2)> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [(-d.x, a.x - r[0]), (d.x, r[2] - a.x), (-d.y, a.y - r[1]), (d.y, r[3] - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((a + d * t0, a + d * t1))
}

/// `path` cut to the clip `r`: as it is when wholly inside, else the pieces of it inside, open
/// (an arc cut is a run of chords).
fn clip_path(r: [f64; 4], path: PdfPath) -> Vec<PdfPath> {
    if r[0] > r[2] {
        return Vec::new();
    }
    let flat = path.flattened();
    if flat.points.iter().all(|p| inside(r, *p)) {
        return vec![path];
    }
    let path = flat;
    let n = path.points.len();
    let segments = if path.closed { n } else { n.saturating_sub(1) };
    let mut pieces: Vec<PdfPath> = Vec::new();
    for i in 0..segments {
        let (Some(&a), Some(&b)) = (path.points.get(i), path.points.get((i + 1) % n)) else { continue };
        let Some((p, q)) = clip_segment(r, a, b) else { continue };
        match pieces.last_mut() {
            // A piece goes on while each segment starts where the last one left off.
            Some(last) if last.points.last().is_some_and(|l| (*l - p).len() <= 1e-9 * (1.0 + l.len())) => {
                last.points.push(q);
                last.bulges.push(0.0);
            }
            _ => pieces.push(PdfPath { points: vec![p, q], bulges: vec![0.0; 2], closed: false, style: path.style.clone() }),
        }
    }
    pieces
}

/// The graphics state `q` saves and `Q` restores: the transformation, the clip (its bounds on the
/// page), the colours, the line width and dash, and the text state.
#[derive(Clone)]
struct State {
    ctm: Matrix,
    clip: Option<[f64; 4]>,
    stroke: Paint,
    fill: Paint,
    /// `w` and `d`, in user space.
    width: f64,
    dash: Vec<f64>,
    /// The font set by `Tf`, by its key in [`Reader::fonts`].
    font: Option<Vec<u8>>,
    size: f64,
    /// `Tc`, `Tw` (unscaled text space), `Tz` (as a fraction), `TL`, `Ts`.
    char_space: f64,
    word_space: f64,
    h_scale: f64,
    leading: f64,
    rise: f64,
}

impl Default for State {
    fn default() -> State {
        State {
            ctm: Matrix::IDENTITY,
            clip: None,
            stroke: Paint::default(),
            fill: Paint::default(),
            width: 1.0,
            dash: Vec::new(),
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            h_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
        }
    }
}

/// A colour space as far as reading a colour goes.
#[derive(Clone, Copy, Default, PartialEq)]
enum Space {
    #[default]
    Gray,
    Rgb,
    Cmyk,
    /// Separation, DeviceN, Indexed, Lab, Pattern: read as black.
    Other,
}

/// A stroking or non-stroking colour and its space.
#[derive(Clone, Copy, Default)]
struct Paint {
    space: Space,
    rgb: [u8; 3],
}

impl Paint {
    /// The colour `components` give in `space`.
    fn set(&mut self, space: Space, components: &[f64]) {
        let c = |i: usize| components.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let byte = |v: f64| (v * 255.0).round() as u8;
        self.space = space;
        self.rgb = match (space, components.len()) {
            (Space::Gray, 1) => [byte(c(0)); 3],
            (Space::Rgb, 3) => [byte(c(0)), byte(c(1)), byte(c(2))],
            (Space::Cmyk, 4) => {
                let k = 1.0 - c(3);
                [byte((1.0 - c(0)) * k), byte((1.0 - c(1)) * k), byte((1.0 - c(2)) * k)]
            }
            _ => [0; 3],
        };
    }
}

/// What a font gives the reader: how to cut a string into codes, their text, and their widths.
struct Font {
    /// Two-byte codes (a `Type0` font with an `Identity` encoding); else one byte per code.
    two_byte: bool,
    /// The font's `ToUnicode` map, when it has one.
    unicode: Option<BTreeMap<u32, String>>,
    /// Glyph widths (thousandths of an em) from `FirstChar`, for a simple font.
    widths: Option<(u32, Vec<f64>)>,
    /// The width of a code with none given (thousandths of an em).
    default_width: f64,
}

impl Font {
    fn read(doc: &Document, d: &Dictionary) -> Font {
        let subtype = d.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"");
        let two_byte = subtype == b"Type0";
        let unicode = d
            .get(b"ToUnicode")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_stream().ok())
            .and_then(|s| s.get_plain_content_with_limit(MAX_CONTENT).ok())
            .map(|bytes| to_unicode(&bytes));
        let num = |key: &[u8]| d.get(key).ok().and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| number(o));
        let widths = (!two_byte)
            .then(|| {
                let first = num(b"FirstChar")?;
                let list = d.get(b"Widths").ok().and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_array().ok())?;
                let list: Vec<f64> = list.iter().take(256).map(|o| doc.dereference(o).ok().and_then(|(_, o)| number(o)).unwrap_or(0.0)).collect();
                (0.0..256.0).contains(&first).then_some((first as u32, list))
            })
            .flatten();
        // A CID font's widths are its descendant's `DW` (1000 by default); per-glyph `W` is not read.
        let default_width = if two_byte {
            d.get(b"DescendantFonts")
                .ok()
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_array().ok())
                .and_then(|a| a.first())
                .and_then(|o| dict(doc, o))
                .and_then(|f| f.get(b"DW").ok().and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| number(o)))
                .unwrap_or(1000.0)
        } else {
            500.0
        };
        Font { two_byte, unicode, widths, default_width }
    }

    /// The codes of a string's bytes.
    fn codes(&self, bytes: &[u8]) -> Vec<u32> {
        if self.two_byte {
            bytes.chunks(2).map(|c| c.iter().fold(0u32, |v, b| (v << 8) | u32::from(*b))).collect()
        } else {
            bytes.iter().map(|b| u32::from(*b)).collect()
        }
    }

    /// The text of code `c`: its `ToUnicode` entry, else (a simple font) its WinAnsi character.
    fn text(&self, c: u32) -> Option<String> {
        if let Some(map) = &self.unicode
            && let Some(s) = map.get(&c)
        {
            return Some(s.clone());
        }
        if self.two_byte {
            return None;
        }
        u8::try_from(c).ok().and_then(win_ansi).map(String::from)
    }

    fn width(&self, c: u32) -> f64 {
        self.widths
            .as_ref()
            .and_then(|(first, list)| c.checked_sub(*first).and_then(|i| list.get(i as usize)))
            .copied()
            .filter(|w| *w > 0.0)
            .unwrap_or(self.default_width)
    }
}

/// A WinAnsi code's character (ISO 32000-1, D.2): Latin-1 but for 0x80–0x9F.
fn win_ansi(b: u8) -> Option<char> {
    const HIGH: [char; 32] = [
        '€', '\u{FFFD}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{FFFD}', 'Ž', '\u{FFFD}', '\u{FFFD}', '‘', '’', '“', '”', '•',
        '–', '—', '˜', '™', 'š', '›', 'œ', '\u{FFFD}', 'ž', 'Ÿ',
    ];
    match b {
        0x20..=0x7E | 0xA0..=0xFF => Some(char::from(b)),
        0x80..=0x9F => HIGH.get(usize::from(b - 0x80)).copied().filter(|c| *c != '\u{FFFD}'),
        _ => None,
    }
}

/// A `ToUnicode` CMap's `bfchar` and `bfrange` entries (ISO 32000-1, 9.10.3): code → text.
fn to_unicode(bytes: &[u8]) -> BTreeMap<u32, String> {
    let mut map = BTreeMap::new();
    let tokens = cmap_tokens(bytes);
    let mut i = 0;
    let hex = |t: Option<&Token>| match t {
        Some(Token::Hex(h)) => Some(h.clone()),
        _ => None,
    };
    let code = |h: &[u8]| (h.len() <= 4).then(|| h.iter().fold(0u32, |v, b| (v << 8) | u32::from(*b)));
    while i < tokens.len() && map.len() < MAX_CMAP_CODES {
        match tokens.get(i) {
            Some(Token::Word(w)) if w == b"beginbfchar" => {
                i += 1;
                while let (Some(src), Some(dst)) = (hex(tokens.get(i)), hex(tokens.get(i + 1))) {
                    if let Some(c) = code(src.as_slice()) {
                        map.insert(c, utf16(&dst));
                    }
                    i += 2;
                }
            }
            Some(Token::Word(w)) if w == b"beginbfrange" => {
                i += 1;
                while let (Some(lo), Some(hi)) = (hex(tokens.get(i)), hex(tokens.get(i + 1))) {
                    let (Some(lo_c), Some(hi_c)) = (code(lo.as_slice()), code(hi.as_slice())) else { break };
                    let span = hi_c.saturating_sub(lo_c).min(MAX_CMAP_RANGE);
                    match tokens.get(i + 2) {
                        Some(Token::Hex(dst)) => {
                            // The last UTF-16 unit counts up across the range.
                            let base = utf16_units(dst);
                            for k in 0..=span {
                                if map.len() >= MAX_CMAP_CODES {
                                    break;
                                }
                                let mut units = base.clone();
                                if let Some(last) = units.last_mut() {
                                    *last = last.wrapping_add(k as u16);
                                }
                                map.insert(lo_c + k, String::from_utf16_lossy(&units));
                            }
                            i += 3;
                        }
                        Some(Token::Open) => {
                            let mut k = 0;
                            let mut j = i + 3;
                            while let Some(Token::Hex(dst)) = tokens.get(j) {
                                if k <= span {
                                    map.insert(lo_c + k, utf16(dst));
                                }
                                k += 1;
                                j += 1;
                            }
                            i = j + 1;
                        }
                        _ => break,
                    }
                }
            }
            _ => i += 1,
        }
    }
    map
}

fn utf16_units(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks(2).map(|c| c.iter().fold(0u16, |v, b| (v << 8) | u16::from(*b))).collect()
}

fn utf16(bytes: &[u8]) -> String {
    String::from_utf16_lossy(&utf16_units(bytes)).replace('\u{0}', "")
}

#[derive(Debug)]
enum Token {
    Hex(Vec<u8>),
    Word(Vec<u8>),
    Open,
    Close,
}

/// The tokens of a CMap that matter here: hex strings, words, and array brackets.
fn cmap_tokens(bytes: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() && out.len() < 4 * MAX_CMAP_CODES {
        let Some(&b) = bytes.get(i) else { break };
        match b {
            b'<' => {
                let end = bytes.get(i + 1..).and_then(|r| r.iter().position(|c| *c == b'>')).map_or(bytes.len(), |p| i + 1 + p);
                let digits: Vec<u8> = bytes.get(i + 1..end).unwrap_or(&[]).iter().filter(|c| c.is_ascii_hexdigit()).copied().collect();
                let mut h: Vec<u8> = digits
                    .chunks(2)
                    .map(|p| {
                        let v = |c: u8| char::from(c).to_digit(16).unwrap_or(0) as u8;
                        let hi = p.first().map_or(0, |c| v(*c));
                        let lo = p.get(1).map_or(0, |c| v(*c));
                        (hi << 4) | lo
                    })
                    .collect();
                h.truncate(64);
                out.push(Token::Hex(h));
                i = end + 1;
            }
            b'[' => {
                out.push(Token::Open);
                i += 1;
            }
            b']' => {
                out.push(Token::Close);
                i += 1;
            }
            b'%' => {
                while i < bytes.len() && !matches!(bytes.get(i), Some(b'\n' | b'\r')) {
                    i += 1;
                }
            }
            c if c.is_ascii_alphabetic() => {
                let start = i;
                while bytes.get(i).is_some_and(|c| c.is_ascii_alphanumeric()) {
                    i += 1;
                }
                out.push(Token::Word(bytes.get(start..i).unwrap_or(&[]).to_vec()));
            }
            _ => i += 1,
        }
    }
    out
}

struct Reader<'a> {
    doc: &'a Document,
    paths: Vec<PdfPath>,
    texts: Vec<PdfText>,
    points: usize,
    operations: usize,
    skipped_text: usize,
    skipped_images: usize,
    /// Fonts read so far, by their dictionary's place in the file (or, written in a resource
    /// dictionary, by that dictionary's place in memory and the font's name).
    fonts: BTreeMap<Vec<u8>, Option<Font>>,
    /// The marked-content sequences open (`BDC`/`BMC` … `EMC`), each with the PDF layer it puts
    /// what is drawn in when it is an optional content one; forms drawn inside them included.
    marked: Vec<Option<String>>,
    /// Sequences opened past [`MAX_MARKED`], closed before those kept.
    marked_over: usize,
}

/// The text matrix and the line matrix of a `BT … ET` block.
struct TextPos {
    tm: Matrix,
    tlm: Matrix,
}

impl<'a> Reader<'a> {
    fn run(&mut self, content: &[u8], resources: Option<&'a Dictionary>, start: State, depth: usize) -> Result<()> {
        let content = Content::decode(content).map_err(|e| IoError::Format(format!("the PDF page cannot be read: {e}")))?;
        // A sequence left open at the end of a stream ends with it.
        let (marks, over) = (self.marked.len(), self.marked_over);
        let result = self.run_operations(&content, resources, start, depth);
        self.marked.truncate(marks);
        self.marked_over = over;
        result
    }

    fn run_operations(&mut self, content: &Content, resources: Option<&'a Dictionary>, start: State, depth: usize) -> Result<()> {
        let base = start.clone();
        let mut g = start;
        let mut saved: Vec<State> = Vec::new();
        let mut path = Builder::default();
        let mut clip_next = false;
        let mut text = TextPos { tm: Matrix::IDENTITY, tlm: Matrix::IDENTITY };
        for Operation { operator, operands } in &content.operations {
            self.operations += 1;
            if self.operations > MAX_OPERATIONS || self.points + path.points > MAX_POINTS {
                return Err(too_large());
            }
            let nums: Option<Vec<f64>> = operands.iter().map(number).collect();
            let nums = nums.unwrap_or_default();
            let m = g.ctm;
            let at = |i: usize| m.apply(nums.get(2 * i).copied().unwrap_or(0.0), nums.get(2 * i + 1).copied().unwrap_or(0.0));
            let n = |i: usize| nums.get(i).copied().unwrap_or(0.0);
            match (operator.as_str(), nums.len()) {
                ("q", _) => saved.push(g.clone()),
                ("Q", _) => g = saved.pop().unwrap_or_else(|| base.clone()),
                ("cm", _) => {
                    if let Some(m) = Matrix::from_operands(operands) {
                        g.ctm = m.then(g.ctm);
                    }
                }
                ("m", 2) => path.move_to(at(0)),
                ("l", 2) => path.line_to(at(0)),
                ("c", 6) => path.curve_to(Some(at(0)), Some(at(1)), at(2)),
                ("v", 4) => path.curve_to(None, Some(at(0)), at(1)),
                ("y", 4) => path.curve_to(Some(at(0)), None, at(1)),
                ("h", _) => path.close(),
                ("re", 4) => {
                    let (x, y, w, h) = (n(0), n(1), n(2), n(3));
                    path.rectangle([m.apply(x, y), m.apply(x + w, y), m.apply(x + w, y + h), m.apply(x, y + h)]);
                }
                // The clip a path sets takes effect when the path is ended (ISO 32000-1, 8.5.4).
                ("W" | "W*", _) => clip_next = true,
                ("S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n", _) => {
                    if operator == "s" {
                        path.close();
                    }
                    if clip_next {
                        clip_next = false;
                        g.clip = clip_to(g.clip, path.bounds().unwrap_or(EMPTY));
                    }
                    let subpaths = path.take();
                    // Filling closes every subpath.
                    let fill = matches!(operator.as_str(), "f" | "F" | "f*" | "B" | "B*" | "b" | "b*");
                    let stroke = matches!(operator.as_str(), "S" | "s" | "B" | "B*" | "b" | "b*");
                    if operator != "n" {
                        self.paint(subpaths, fill, stroke, &g)?;
                    }
                }
                ("w", 1) => g.width = n(0).abs(),
                ("d", _) => {
                    let dash =
                        operands.first().and_then(|o| o.as_array().ok()).map(|a| a.iter().filter_map(number).map(f64::abs).collect::<Vec<_>>());
                    g.dash = dash.filter(|d| d.len() <= MAX_DASH && d.iter().any(|x| *x > 0.0)).unwrap_or_default();
                }
                ("G", 1) => g.stroke.set(Space::Gray, &nums),
                ("g", 1) => g.fill.set(Space::Gray, &nums),
                ("RG", 3) => g.stroke.set(Space::Rgb, &nums),
                ("rg", 3) => g.fill.set(Space::Rgb, &nums),
                ("K", 4) => g.stroke.set(Space::Cmyk, &nums),
                ("k", 4) => g.fill.set(Space::Cmyk, &nums),
                // Setting a space sets its initial colour (black for these).
                ("CS", _) => g.stroke.set(self.color_space(operands.first(), resources), &[]),
                ("cs", _) => g.fill.set(self.color_space(operands.first(), resources), &[]),
                ("SC" | "SCN", _) => g.stroke.set(g.stroke.space, &nums),
                ("sc" | "scn", _) => g.fill.set(g.fill.space, &nums),
                ("BMC", _) => self.open_marked(None),
                ("BDC", _) => {
                    let tag = operands.first().and_then(|o| o.as_name().ok());
                    let layer = if tag == Some(b"OC".as_slice()) { self.layer_of(operands.get(1), resources) } else { None };
                    self.open_marked(layer);
                }
                ("EMC", _) => {
                    if self.marked_over > 0 {
                        self.marked_over -= 1;
                    } else {
                        self.marked.pop();
                    }
                }
                ("BT", _) => text = TextPos { tm: Matrix::IDENTITY, tlm: Matrix::IDENTITY },
                ("Tf", _) => {
                    g.font = operands.first().and_then(|o| o.as_name().ok()).map(|name| self.load_font(name, resources));
                    g.size = operands.get(1).and_then(number).unwrap_or(0.0);
                }
                ("Tc", 1) => g.char_space = n(0),
                ("Tw", 1) => g.word_space = n(0),
                ("Tz", 1) => g.h_scale = n(0) / 100.0,
                ("TL", 1) => g.leading = n(0),
                ("Ts", 1) => g.rise = n(0),
                ("Td", 2) => text.next_line(n(0), n(1)),
                ("TD", 2) => {
                    g.leading = -n(1);
                    text.next_line(n(0), n(1));
                }
                ("Tm", 6) => {
                    if let Some(m) = Matrix::from_operands(operands) {
                        text = TextPos { tm: m, tlm: m };
                    }
                }
                ("T*", _) => text.next_line(0.0, -g.leading),
                ("Tj", _) => {
                    if let Some(s) = operands.first().and_then(|o| o.as_str().ok()) {
                        self.show(&g, &mut text, s);
                    }
                }
                ("'", _) => {
                    text.next_line(0.0, -g.leading);
                    if let Some(s) = operands.first().and_then(|o| o.as_str().ok()) {
                        self.show(&g, &mut text, s);
                    }
                }
                ("\"", _) => {
                    g.word_space = operands.first().and_then(number).unwrap_or(g.word_space);
                    g.char_space = operands.get(1).and_then(number).unwrap_or(g.char_space);
                    text.next_line(0.0, -g.leading);
                    if let Some(s) = operands.get(2).and_then(|o| o.as_str().ok()) {
                        self.show(&g, &mut text, s);
                    }
                }
                ("TJ", _) => {
                    // One run for the whole array: its kerning numbers only move the glyphs.
                    let Some(items) = operands.first().and_then(|o| o.as_array().ok()) else { continue };
                    let start = text.tm;
                    let mut value = String::new();
                    let mut ok = true;
                    for item in items {
                        match item {
                            Object::String(s, _) => match self.decode(&g, s) {
                                Some((t, advance)) => {
                                    value.push_str(&t);
                                    text.tm = Matrix::translate(advance, 0.0).then(text.tm);
                                }
                                None => ok = false,
                            },
                            other => {
                                if let Some(k) = number(other) {
                                    text.tm = Matrix::translate(-k / 1000.0 * g.size * g.h_scale, 0.0).then(text.tm);
                                }
                            }
                        }
                    }
                    if ok {
                        self.emit(&g, start, value);
                    } else {
                        self.skipped_text += 1;
                    }
                }
                ("BI", _) => self.skipped_images += 1,
                ("Do", _) => {
                    if let Some(name) = operands.first().and_then(|o| o.as_name().ok()) {
                        self.draw_xobject(name, resources, &g, depth)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The key of the font `name` of `resources`, read the first time it is set.
    fn load_font(&mut self, name: &[u8], resources: Option<&'a Dictionary>) -> Vec<u8> {
        let doc = self.doc;
        let fonts = resources.and_then(|r| r.get(b"Font").ok()).and_then(|f| dict(doc, f));
        let entry = fonts.and_then(|f| f.get(name).ok());
        let key = match entry {
            Some(Object::Reference((n, g))) => format!("R{n} {g}").into_bytes(),
            _ => {
                let mut k = format!("I{:p} ", fonts.map_or(std::ptr::null(), |f| f as *const Dictionary)).into_bytes();
                k.extend_from_slice(name);
                k
            }
        };
        if !self.fonts.contains_key(&key) && self.fonts.len() < MAX_FONTS {
            let font = entry.and_then(|o| dict(doc, o)).map(|d| Font::read(doc, d));
            self.fonts.insert(key.clone(), font);
        }
        key
    }

    /// A string's text in the current font and how far it moves the text position (unscaled text
    /// space); `None` when the font can't say what it reads.
    fn decode(&self, g: &State, bytes: &[u8]) -> Option<(String, f64)> {
        let font = self.fonts.get(g.font.as_ref()?)?.as_ref()?;
        let mut value = String::new();
        let mut kept = 0;
        let mut advance = 0.0;
        for c in font.codes(bytes) {
            let t = font.text(c)?;
            let space = !font.two_byte && c == 32;
            advance += (font.width(c) / 1000.0 * g.size + g.char_space + if space { g.word_space } else { 0.0 }) * g.h_scale;
            if kept < MAX_TEXT_CHARS {
                kept += t.chars().count();
                value.push_str(&t);
            }
        }
        Some((value, advance))
    }

    fn show(&mut self, g: &State, text: &mut TextPos, bytes: &[u8]) {
        let start = text.tm;
        match self.decode(g, bytes) {
            Some((value, advance)) => {
                text.tm = Matrix::translate(advance, 0.0).then(text.tm);
                self.emit(g, start, value);
            }
            None => self.skipped_text += 1,
        }
    }

    /// A run of text placed by text matrix `tm`, unless it is blank or off the clip.
    fn emit(&mut self, g: &State, tm: Matrix, value: String) {
        let value = value.trim_end().to_string();
        if value.trim().is_empty() || self.texts.len() >= MAX_TEXTS {
            return;
        }
        let trm = Matrix([g.size * g.h_scale, 0.0, 0.0, g.size, 0.0, g.rise]).then(tm).then(g.ctm);
        let at = trm.apply(0.0, 0.0);
        if g.clip.is_some_and(|c| !inside(c, at)) {
            return;
        }
        let (x, y) = trm.axes();
        let (height, rotation) = (y.len(), x.y.atan2(x.x));
        if !(height.is_finite() && height > 0.0 && rotation.is_finite() && at.x.is_finite() && at.y.is_finite()) {
            return;
        }
        let layer = self.layer();
        self.texts.push(PdfText { value, at, height, rotation, color: g.fill.rgb, layer });
    }

    fn open_marked(&mut self, layer: Option<String>) {
        if self.marked.len() < MAX_MARKED {
            self.marked.push(layer);
        } else {
            self.marked_over += 1;
        }
    }

    /// The PDF layer what is drawn now is in: the innermost optional content sequence's.
    fn layer(&self) -> Option<String> {
        self.marked.iter().rev().find_map(Clone::clone)
    }

    /// The name of the optional content group `/OC` names (by a name in the resources'
    /// `Properties`, or written in place): a group's `/Name`, or a membership dictionary's first
    /// group's.
    fn layer_of(&self, props: Option<&'a Object>, resources: Option<&'a Dictionary>) -> Option<String> {
        let doc = self.doc;
        let d = match props? {
            Object::Name(name) => resources
                .and_then(|r| r.get(b"Properties").ok())
                .and_then(|p| dict(doc, p))
                .and_then(|p| p.get(name).ok())
                .and_then(|o| dict(doc, o))?,
            other => dict(doc, other)?,
        };
        group_name(doc, d)
    }

    /// The colour space a `CS`/`cs` operand names: a device space, or one of the resources'.
    fn color_space(&self, name: Option<&Object>, resources: Option<&'a Dictionary>) -> Space {
        let doc = self.doc;
        let Some(name) = name.and_then(|o| o.as_name().ok()) else { return Space::Other };
        if let Some(space) = device_space(name) {
            return space;
        }
        let Some(entry) = resources.and_then(|r| r.get(b"ColorSpace").ok()).and_then(|c| dict(doc, c)).and_then(|c| c.get(name).ok()) else {
            return Space::Other;
        };
        let Ok((_, entry)) = doc.dereference(entry) else { return Space::Other };
        match entry {
            Object::Name(n) => device_space(n).unwrap_or(Space::Other),
            Object::Array(a) => match a.first().and_then(|o| o.as_name().ok()) {
                Some(b"ICCBased") => {
                    let n = a
                        .get(1)
                        .and_then(|o| doc.dereference(o).ok())
                        .and_then(|(_, o)| o.as_stream().ok())
                        .and_then(|s| s.dict.get(b"N").ok())
                        .and_then(number);
                    match n.map(|n| n.round() as i64) {
                        Some(1) => Space::Gray,
                        Some(3) => Space::Rgb,
                        Some(4) => Space::Cmyk,
                        _ => Space::Other,
                    }
                }
                Some(b"CalGray") => Space::Gray,
                Some(b"CalRGB") => Space::Rgb,
                _ => Space::Other,
            },
            _ => Space::Other,
        }
    }

    fn paint(&mut self, subpaths: Vec<PdfPath>, fill: bool, stroke: bool, g: &State) -> Result<()> {
        // A stroke's width and dash are in user space when it is painted (ISO 32000-1, 8.4.3).
        let (x, y) = g.ctm.axes();
        let k = (x.x * y.y - x.y * y.x).abs().sqrt();
        let style = PdfStyle {
            color: if stroke { g.stroke.rgb } else { g.fill.rgb },
            width: if stroke { g.width * k } else { 0.0 },
            dash: if stroke { g.dash.iter().map(|d| d * k).collect() } else { Vec::new() },
            layer: self.layer(),
        };
        let clip = g.clip;
        for mut s in subpaths {
            s.closed |= fill;
            s.style = style.clone();
            let Some(s) = tidy(s) else { continue };
            let pieces = match clip {
                Some(r) => clip_path(r, s),
                None => vec![s],
            };
            for s in pieces.into_iter().filter_map(tidy) {
                self.points += s.points.len();
                if self.points > MAX_POINTS || self.paths.len() >= MAX_PATHS {
                    return Err(too_large());
                }
                self.paths.push(s);
            }
        }
        Ok(())
    }

    fn draw_xobject(&mut self, name: &[u8], resources: Option<&'a Dictionary>, g: &State, depth: usize) -> Result<()> {
        let doc = self.doc;
        let Some(stream) = resources
            .and_then(|r| r.get(b"XObject").ok())
            .and_then(|x| dict(doc, x))
            .and_then(|x| x.get(name).ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_stream().ok())
        else {
            return Ok(());
        };
        match stream.dict.get(b"Subtype").and_then(Object::as_name) {
            Ok(b"Image") => self.skipped_images += 1,
            Ok(b"Form") if depth < MAX_FORM_DEPTH => {
                let matrix = stream
                    .dict
                    .get(b"Matrix")
                    .ok()
                    .and_then(|o| doc.dereference(o).ok())
                    .and_then(|(_, o)| o.as_array().ok())
                    .and_then(|a| Matrix::from_operands(a))
                    .unwrap_or(Matrix::IDENTITY);
                let own = stream.dict.get(b"Resources").ok().and_then(|o| dict(doc, o));
                let content = stream.get_plain_content_with_limit(MAX_CONTENT).map_err(|_| too_large())?;
                let mut inner = g.clone();
                inner.ctm = matrix.then(g.ctm);
                // A form is clipped to its bounding box.
                if let Some(b) = stream.dict.get(b"BBox").ok().and_then(|o| rect(doc, o)).map(normal) {
                    let corners =
                        [inner.ctm.apply(b[0], b[1]), inner.ctm.apply(b[2], b[1]), inner.ctm.apply(b[2], b[3]), inner.ctm.apply(b[0], b[3])];
                    let lo = corners.iter().fold(corners[0], |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
                    let hi = corners.iter().fold(corners[0], |a, p| Vec2::new(a.x.max(p.x), a.y.max(p.y)));
                    let bbox = [lo.x, lo.y, hi.x, hi.y];
                    inner.clip = clip_to(inner.clip, bbox);
                }
                // A form in an optional content group is drawn in that layer.
                let layer = stream.dict.get(b"OC").ok().and_then(|o| dict(doc, o)).and_then(|d| group_name(doc, d));
                let marks = (self.marked.len(), self.marked_over);
                if layer.is_some() {
                    self.open_marked(layer);
                }
                let result = self.run(&content, own.or(resources), inner, depth + 1);
                self.marked.truncate(marks.0);
                self.marked_over = marks.1;
                result?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// The device colour space `name` names.
fn device_space(name: &[u8]) -> Option<Space> {
    match name {
        b"DeviceGray" | b"G" | b"CalGray" => Some(Space::Gray),
        b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(Space::Rgb),
        b"DeviceCMYK" | b"CMYK" => Some(Space::Cmyk),
        _ => None,
    }
}

/// The name of an optional content group, or of a membership dictionary's first group.
fn group_name(doc: &Document, d: &Dictionary) -> Option<String> {
    let group = match d.get(b"Type").and_then(Object::as_name) {
        Ok(b"OCMD") => {
            let ocgs = d.get(b"OCGs").ok().and_then(|o| doc.dereference(o).ok()).map(|(_, o)| o)?;
            match ocgs {
                Object::Array(a) => a.first().and_then(|o| dict(doc, o))?,
                other => other.as_dict().ok()?,
            }
        }
        _ => d,
    };
    let (_, name) = doc.dereference(group.get(b"Name").ok()?).ok()?;
    let name = text_string(name.as_str().ok()?);
    let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_LAYER_NAME).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// A PDF text string: UTF-16 after its byte order mark, UTF-8 after its own (PDF 2.0), else
/// UTF-8 when it reads as that (as some writers put it), else PDFDocEncoding (Latin-1 near enough).
fn text_string(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| win_ansi(*b).unwrap_or(char::from(*b))).collect(),
    }
}

impl TextPos {
    /// `Td`: the next line, `tx`, `ty` from the start of this one.
    fn next_line(&mut self, tx: f64, ty: f64) {
        self.tlm = Matrix::translate(tx, ty).then(self.tlm);
        self.tm = self.tlm;
    }
}
