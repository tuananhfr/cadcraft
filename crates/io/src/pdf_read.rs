//! The vector paths of one PDF page (PDFIMPORT): lines, rectangles and flattened curves, in PDF
//! points with the page's lower-left corner at the origin. Text, pictures, clipping, colours and
//! widths are not read.

use crate::{IoError, Result};
use cadcraft_geom::Vec2;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, LoadOptions, Object};

/// One subpath: an open polyline, or a closed one (its first point is not repeated at the end).
#[derive(Clone, Debug, PartialEq)]
pub struct PdfPath {
    pub points: Vec<Vec2>,
    pub closed: bool,
}

/// What [`read_paths`] found on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfPage {
    /// The number of pages in the file.
    pub pages: u32,
    /// The page's `MediaBox` size in points.
    pub size_pt: Vec2,
    pub paths: Vec<PdfPath>,
    /// `BT … ET` blocks, one per block.
    pub skipped_text: usize,
    /// Image XObjects drawn and inline images.
    pub skipped_images: usize,
}

const MAX_INPUT: usize = 64 << 20;
const MAX_POINTS: usize = 1_000_000;
const MAX_PATHS: usize = 200_000;
/// Decoded bytes of one content stream (the page's, or one form's).
const MAX_CONTENT: usize = 256 << 20;
/// Operators run in all, forms included: a form drawn many times by forms drawn many times
/// would otherwise multiply the work without drawing any point.
const MAX_OPERATIONS: usize = 20_000_000;
const MAX_FORM_DEPTH: usize = 16;
const MAX_CHORDS: f64 = 32.0;
/// Largest distance (points) between a curve and its chords.
const FLATNESS: f64 = 0.1;
/// Parents walked for an inherited page attribute; a page tree is never this deep, a cycle is.
const MAX_TREE_DEPTH: usize = 64;

fn too_large() -> IoError {
    IoError::Format("PDF page is too large to import".into())
}

/// Read the vector paths of page `page` (1-based).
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
    // US Letter is the PDF default when a page names no MediaBox.
    let media = inherited(&doc, page_dict, b"MediaBox").and_then(|o| rect(&doc, o)).unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let origin = Vec2::new(media[0].min(media[2]), media[1].min(media[3]));
    let size_pt = Vec2::new((media[2] - media[0]).abs(), (media[3] - media[1]).abs());
    let resources = inherited(&doc, page_dict, b"Resources").and_then(|o| dict(&doc, o));
    let content = doc.get_page_content_with_limit(page_id, MAX_CONTENT).map_err(|_| too_large())?;

    let mut reader = Reader { doc: &doc, paths: Vec::new(), points: 0, operations: 0, skipped_text: 0, skipped_images: 0 };
    reader.run(&content, resources, Matrix::translate(-origin.x, -origin.y), 0)?;
    Ok(PdfPage { pages: count, size_pt, paths: reader.paths, skipped_text: reader.skipped_text, skipped_images: reader.skipped_images })
}

/// A page attribute, looked up through its parents in the page tree (ISO 32000-1, 7.7.3.4).
fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut node = page;
    for _ in 0..MAX_TREE_DEPTH {
        if let Ok(value) = node.get(key) {
            return Some(value);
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
}

/// The path being built (points already on the page) until a painting operator ends it.
#[derive(Default)]
struct Builder {
    subpaths: Vec<PdfPath>,
    points: usize,
}

impl Builder {
    fn move_to(&mut self, p: Vec2) {
        self.subpaths.push(PdfPath { points: vec![p], closed: false });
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
            Some(s) => s.points.push(p),
            None => {
                self.subpaths.push(PdfPath { points: vec![p], closed: false });
            }
        }
        self.points += 1;
    }

    fn curve_to(&mut self, c1: Option<Vec2>, c2: Option<Vec2>, end: Vec2) {
        let Some(start) = self.open().and_then(|s| s.points.last().copied()) else {
            return self.line_to(end);
        };
        let (c1, c2) = (c1.unwrap_or(start), c2.unwrap_or(end));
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
        self.subpaths.push(PdfPath { points: corners.to_vec(), closed: true });
        self.points += 4;
    }

    fn take(&mut self) -> Vec<PdfPath> {
        self.points = 0;
        std::mem::take(&mut self.subpaths)
    }
}

/// Repeated points dropped; an end point back on the start closes the path.
fn tidy(mut path: PdfPath) -> Option<PdfPath> {
    let same = |a: Vec2, b: Vec2| (a - b).len() <= 1e-9 * (1.0 + a.len());
    path.points.dedup_by(|b, a| same(*a, *b));
    if path.points.len() > 2
        && let (Some(first), Some(last)) = (path.points.first(), path.points.last())
        && same(*first, *last)
    {
        path.points.pop();
        path.closed = true;
    }
    if path.points.len() < 3 {
        path.closed = false;
    }
    (path.points.len() >= 2).then_some(path)
}

struct Reader<'a> {
    doc: &'a Document,
    paths: Vec<PdfPath>,
    points: usize,
    operations: usize,
    skipped_text: usize,
    skipped_images: usize,
}

impl<'a> Reader<'a> {
    fn run(&mut self, content: &[u8], resources: Option<&'a Dictionary>, base: Matrix, depth: usize) -> Result<()> {
        let content = Content::decode(content).map_err(|e| IoError::Format(format!("the PDF page cannot be read: {e}")))?;
        let mut ctm = base;
        let mut saved: Vec<Matrix> = Vec::new();
        let mut path = Builder::default();
        for Operation { operator, operands } in &content.operations {
            self.operations += 1;
            if self.operations > MAX_OPERATIONS || self.points + path.points > MAX_POINTS {
                return Err(too_large());
            }
            let nums: Option<Vec<f64>> = operands.iter().map(number).collect();
            let nums = nums.unwrap_or_default();
            let m = ctm;
            let at = |i: usize| m.apply(nums[2 * i], nums[2 * i + 1]);
            match (operator.as_str(), nums.len()) {
                ("q", _) => saved.push(ctm),
                ("Q", _) => ctm = saved.pop().unwrap_or(base),
                ("cm", _) => {
                    if let Some(m) = Matrix::from_operands(operands) {
                        ctm = m.then(ctm);
                    }
                }
                ("m", 2) => path.move_to(at(0)),
                ("l", 2) => path.line_to(at(0)),
                ("c", 6) => path.curve_to(Some(at(0)), Some(at(1)), at(2)),
                ("v", 4) => path.curve_to(None, Some(at(0)), at(1)),
                ("y", 4) => path.curve_to(Some(at(0)), None, at(1)),
                ("h", _) => path.close(),
                ("re", 4) => {
                    let (x, y, w, h) = (nums[0], nums[1], nums[2], nums[3]);
                    path.rectangle([m.apply(x, y), m.apply(x + w, y), m.apply(x + w, y + h), m.apply(x, y + h)]);
                }
                ("S", _) => self.paint(path.take(), false)?,
                ("s", _) => {
                    path.close();
                    self.paint(path.take(), false)?;
                }
                // Filling closes every subpath.
                ("f" | "F" | "f*" | "B" | "B*" | "b" | "b*", _) => self.paint(path.take(), true)?,
                ("n", _) => {
                    path.take();
                }
                ("BT", _) => self.skipped_text += 1,
                ("BI", _) => self.skipped_images += 1,
                ("Do", _) => {
                    if let Some(name) = operands.first().and_then(|o| o.as_name().ok()) {
                        self.draw_xobject(name, resources, ctm, depth)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn paint(&mut self, subpaths: Vec<PdfPath>, fill: bool) -> Result<()> {
        for mut s in subpaths {
            s.closed |= fill;
            let Some(s) = tidy(s) else { continue };
            self.points += s.points.len();
            if self.points > MAX_POINTS || self.paths.len() >= MAX_PATHS {
                return Err(too_large());
            }
            self.paths.push(s);
        }
        Ok(())
    }

    fn draw_xobject(&mut self, name: &[u8], resources: Option<&'a Dictionary>, ctm: Matrix, depth: usize) -> Result<()> {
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
                self.run(&content, own.or(resources), matrix.then(ctm), depth + 1)?;
            }
            _ => {}
        }
        Ok(())
    }
}
