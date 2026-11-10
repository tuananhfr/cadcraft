//! The picture of an OLE object (OLE2FRAME): an embedded Excel sheet, Word document… keeps a
//! presentation of itself next to its data ([MS-OLEDS] `\x02OlePres000` stream inside the
//! compound file the 310 groups carry), the picture AutoCAD shows. Excel saves an enhanced
//! metafile split in comment records of a Windows metafile ([MS-WMF] META_ESCAPE "WMFC"), or
//! the metafile alone; CADCraft plays the drawing records of it ([MS-EMF]: cell fills, lines,
//! text) into the object's frame on a white page. Pictures (bitmaps) still show only the frame.

use cadcraft_color::{Color, Rgb};
use cadcraft_geom::Vec2;

use crate::proxy::{ProxyItem, ProxyPart, hex_into};
use crate::{HAlign, Prim, Text, Unknown, VAlign};

/// OLE data larger than this is not read (broken or hostile files).
const MAX_BYTES: usize = 32 << 20;
/// Metafile records played, at most.
const MAX_RECORDS: usize = 200_000;
/// Parts drawn for one object, at most.
const MAX_PARTS: usize = 100_000;
/// Saved device contexts kept, at most.
const MAX_SAVED: usize = 64;
/// GDI objects a metafile may create (its object table).
const MAX_OBJECTS: usize = 65_536;
/// Characters of one text output, at most.
const MAX_CHARS: usize = 4096;
/// Sectors of one compound-file chain, at most (also stops a chain that loops).
const MAX_CHAIN: usize = 1 << 20;

const END_OF_CHAIN: u32 = 0xFFFF_FFFA;
const WHITE: Rgb = Rgb(255, 255, 255);
const BLACK: Rgb = Rgb(0, 0, 0);

/// The drawing of an OLE object with frame corners `a` (upper left) and `b` (lower right):
/// empty when it carries no metafile CADCraft can read.
pub(crate) fn ole_picture(u: &Unknown, a: Vec2, b: Vec2) -> Vec<ProxyItem> {
    // A bitmap's presentation is a bitmap too: not worth decoding its (large) data.
    if u.tags.iter().find(|t| t.code == 3).is_some_and(|t| t.value.starts_with("Picture (Device Independent Bitmap)")) {
        return Vec::new();
    }
    let Some(data) = ole_data(u) else { return Vec::new() };
    let Some(emf) = cfb_presentation(&data).and_then(|p| emf_of(&p)) else { return Vec::new() };
    let Some(mut items) = Player::play(&emf, a, b) else { return Vec::new() };
    if items.is_empty() {
        return items;
    }
    // The object shows on its own page, as AutoCAD draws it.
    let page = vec![a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)];
    items.insert(0, ProxyItem { color: Some(Color::True(WHITE)), part: ProxyPart::Prim(Prim::Fill(page)) });
    items
}

/// The OLE data: the 310 groups after the size (90).
fn ole_data(u: &Unknown) -> Option<Vec<u8>> {
    let at = u.tags.iter().position(|t| t.code == 310)?;
    let mut bytes = Vec::new();
    for t in u.tags[at..].iter().take_while(|t| t.code == 310) {
        if bytes.len() + t.value.len() / 2 > MAX_BYTES || !hex_into(&t.value, &mut bytes) {
            return None;
        }
    }
    Some(bytes)
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    u32_at(d, at).map(|v| v as i32)
}

/// The presentation stream of the compound file in `data` (after AutoCAD's own header).
fn cfb_presentation(data: &[u8]) -> Option<Vec<u8>> {
    const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    let start = data.windows(8).take(4096).position(|w| w == SIGNATURE)?;
    let f = Cfb::new(&data[start..])?;
    f.stream(|name| name.starts_with("\u{2}OlePres"))
}

/// A compound file ([MS-CFB]), read only as far as its streams.
struct Cfb<'a> {
    d: &'a [u8],
    sector: usize,
    mini: usize,
    fat: Vec<u32>,
    dir_start: u32,
    minifat_start: u32,
    cutoff: u64,
}

impl<'a> Cfb<'a> {
    fn new(d: &'a [u8]) -> Option<Cfb<'a>> {
        let shift = u16_at(d, 30)?;
        let mini_shift = u16_at(d, 32)?;
        if !(shift == 9 || shift == 12) || mini_shift != 6 {
            return None;
        }
        let sector = 1usize << shift;
        let mut f = Cfb {
            d,
            sector,
            mini: 1 << mini_shift,
            fat: Vec::new(),
            dir_start: u32_at(d, 48)?,
            minifat_start: u32_at(d, 60)?,
            cutoff: u64::from(u32_at(d, 56)?),
        };
        let fat_sectors = u32_at(d, 44)? as usize;
        let mut difat: Vec<u32> = (0..109).filter_map(|i| u32_at(d, 76 + 4 * i)).collect();
        // More FAT sector numbers in a chain of DIFAT sectors.
        let mut next = u32_at(d, 68)?;
        let per = sector / 4 - 1;
        while next < END_OF_CHAIN && difat.len() < fat_sectors && difat.len() < MAX_CHAIN {
            let s = f.sector_bytes(next)?;
            difat.extend((0..per).filter_map(|i| u32_at(s, 4 * i)));
            next = u32_at(s, 4 * per)?;
        }
        for &s in difat.iter().take(fat_sectors) {
            let s = f.sector_bytes(s)?;
            f.fat.extend((0..sector / 4).filter_map(|i| u32_at(s, 4 * i)));
            if f.fat.len() > MAX_CHAIN * 4 {
                return None;
            }
        }
        Some(f)
    }

    fn sector_bytes(&self, n: u32) -> Option<&'a [u8]> {
        let at = (n as usize).checked_add(1)?.checked_mul(self.sector)?;
        let d: &'a [u8] = self.d;
        // The last sector of a file may be cut short.
        d.get(at..at.checked_add(self.sector)?.min(d.len())).filter(|s| !s.is_empty())
    }

    /// The bytes of the chain starting at `start` in `table`, each sector read by `read`.
    fn chain(table: &[u32], start: u32, mut read: impl FnMut(u32) -> Option<Vec<u8>>, limit: usize) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut s = start;
        let mut n = 0;
        while s < END_OF_CHAIN && out.len() < limit {
            n += 1;
            if n > MAX_CHAIN {
                return None;
            }
            out.extend(read(s)?);
            s = *table.get(s as usize)?;
        }
        Some(out)
    }

    fn big(&self, start: u32, limit: usize) -> Option<Vec<u8>> {
        Self::chain(&self.fat, start, |s| self.sector_bytes(s).map(<[u8]>::to_vec), limit)
    }

    /// The first stream whose name `want` accepts.
    fn stream(&self, want: impl Fn(&str) -> bool) -> Option<Vec<u8>> {
        let dir = self.big(self.dir_start, MAX_BYTES)?;
        let entry = |k: usize| dir.get(k * 128..(k + 1) * 128);
        let root = entry(0)?;
        let mut found = None;
        for k in 1..dir.len() / 128 {
            let e = entry(k)?;
            let name_len = (u16_at(e, 64)? as usize).min(64);
            let units: Vec<u16> = e[..name_len.saturating_sub(2)].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            let name = String::from_utf16_lossy(&units);
            if e[66] == 2 && want(&name) && found.as_ref().is_none_or(|(n, _): &(String, &[u8])| name < *n) {
                found = Some((name, e));
            }
        }
        let (_, e) = found?;
        let (start, size) = (u32_at(e, 116)?, u32_at(e, 120)? as usize);
        if size > MAX_BYTES {
            return None;
        }
        let mut bytes = if (size as u64) < self.cutoff {
            let ministream = self.big(u32_at(root, 116)?, MAX_BYTES)?;
            let minifat_bytes = self.big(self.minifat_start, MAX_BYTES)?;
            let minifat: Vec<u32> = minifat_bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
            let mini = self.mini;
            Self::chain(&minifat, start, |s| ministream.get(s as usize * mini..(s as usize + 1) * mini).map(<[u8]>::to_vec), size)?
        } else {
            self.big(start, size)?
        };
        if bytes.len() < size {
            return None;
        }
        bytes.truncate(size);
        Some(bytes)
    }
}

/// The enhanced metafile of a presentation: joined from the "WMFC" comments of a Windows
/// metafile, else the metafile itself.
fn emf_of(p: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut total = None;
    let mut at = 0;
    while let Some(k) = p.get(at..).and_then(|s| s.windows(4).position(|w| w == b"WMFC")) {
        let j = at + k;
        // META_ESCAPE (0x0626) with MFCOMMENT (0x000F) right before the identifier.
        let escape = j >= 6 && p[j - 6..j - 2] == [0x26, 0x06, 0x0F, 0x00];
        let (Some(len), Some(size)) = (u32_at(p, j + 22), u32_at(p, j + 30)) else { break };
        let len = len as usize;
        if escape && u32_at(p, j + 4) == Some(1) {
            let chunk = p.get(j + 34..j + 34 + len)?;
            out.extend_from_slice(chunk);
            total = Some(size as usize);
            if out.len() > MAX_BYTES {
                return None;
            }
        }
        at = j + 4;
    }
    if let Some(total) = total {
        return (out.len() >= total && total > 0).then(|| {
            out.truncate(total);
            out
        });
    }
    // An EMF header: type 1, " EMF" at 40.
    let mut at = 0;
    while let Some(k) = p.get(at..).and_then(|s| s.windows(4).position(|w| w == b" EMF")) {
        let sig = at + k;
        if sig >= 40 && u32_at(p, sig - 40) == Some(1) {
            let start = sig - 40;
            let size = u32_at(p, start + 48)? as usize;
            return p.get(start..start.checked_add(size)?).map(<[u8]>::to_vec);
        }
        at = sig + 4;
    }
    None
}

#[derive(Clone, Copy, PartialEq)]
enum Obj {
    Pen(Option<Rgb>),
    Brush(Option<Rgb>),
    Font(Font),
    Other,
}

#[derive(Clone, Copy, PartialEq)]
struct Font {
    /// Character height (em) in logical units; negative per LOGFONT means the em itself.
    height: f64,
    escapement: f64,
    italic: bool,
    face: [u16; 32],
}

impl Default for Font {
    fn default() -> Font {
        let mut face = [0; 32];
        for (d, c) in face.iter_mut().zip("Arial".encode_utf16()) {
            *d = c;
        }
        Font { height: 16.0, escapement: 0.0, italic: false, face }
    }
}

#[derive(Clone, Copy)]
struct Dc {
    pen: Option<Rgb>,
    brush: Option<Rgb>,
    font: Font,
    text_color: Rgb,
    align: u32,
    map_mode: u32,
    win_org: (f64, f64),
    win_ext: (f64, f64),
    vp_org: (f64, f64),
    vp_ext: (f64, f64),
    pos: (f64, f64),
}

impl Default for Dc {
    fn default() -> Dc {
        Dc {
            pen: Some(BLACK),
            brush: Some(WHITE),
            font: Font::default(),
            text_color: BLACK,
            align: 0,
            map_mode: 1,
            win_org: (0.0, 0.0),
            win_ext: (1.0, 1.0),
            vp_org: (0.0, 0.0),
            vp_ext: (1.0, 1.0),
            pos: (0.0, 0.0),
        }
    }
}

fn colorref(v: u32) -> Rgb {
    Rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8)
}

fn stock(i: u32) -> Option<Obj> {
    Some(match i & 0x7FFF_FFFF {
        0 => Obj::Brush(Some(WHITE)),
        1 => Obj::Brush(Some(Rgb(192, 192, 192))),
        2 => Obj::Brush(Some(Rgb(128, 128, 128))),
        3 => Obj::Brush(Some(Rgb(64, 64, 64))),
        4 => Obj::Brush(Some(BLACK)),
        5 => Obj::Brush(None),
        6 => Obj::Pen(Some(WHITE)),
        7 | 19 => Obj::Pen(Some(BLACK)),
        8 => Obj::Pen(None),
        18 => Obj::Brush(Some(WHITE)),
        10..=17 => Obj::Font(Font::default()),
        _ => return None,
    })
}

/// Plays an enhanced metafile into a frame.
struct Player {
    dc: Dc,
    saved: Vec<Dc>,
    objects: Vec<Option<Obj>>,
    /// Device pixels per millimetre.
    px_mm: (f64, f64),
    /// The picture's rectangle in device pixels, and the frame it maps to.
    pic: (f64, f64, f64, f64),
    a: Vec2,
    b: Vec2,
    items: Vec<ProxyItem>,
    path: Vec<Vec2>,
}

impl Player {
    fn play(emf: &[u8], a: Vec2, b: Vec2) -> Option<Vec<ProxyItem>> {
        if u32_at(emf, 0)? != 1 || u32_at(emf, 40)? != 0x464D_4520 {
            return None;
        }
        let r = |at| i32_at(emf, at).map(f64::from);
        let (dev, mm) = ((r(72)?, r(76)?), (r(80)?, r(84)?));
        let px_mm = if dev.0 > 0.0 && dev.1 > 0.0 && mm.0 > 0.0 && mm.1 > 0.0 { (dev.0 / mm.0, dev.1 / mm.1) } else { (96.0 / 25.4, 96.0 / 25.4) };
        // The frame (0.01 mm, inclusive) places the picture; the bounds when it's empty.
        let frame = (r(24)? * px_mm.0 / 100.0, r(28)? * px_mm.1 / 100.0, r(32)? * px_mm.0 / 100.0, r(36)? * px_mm.1 / 100.0);
        let bounds = (r(8)?, r(12)?, r(16)? + 1.0, r(20)? + 1.0);
        let pic = if frame.2 - frame.0 > 1e-9 && frame.3 - frame.1 > 1e-9 { frame } else { bounds };
        if !(pic.2 - pic.0 > 1e-9 && pic.3 - pic.1 > 1e-9) || ![pic.0, pic.1, pic.2, pic.3].iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut p = Player { dc: Dc::default(), saved: Vec::new(), objects: Vec::new(), px_mm, pic, a, b, items: Vec::new(), path: Vec::new() };
        let mut at = 0usize;
        for _ in 0..MAX_RECORDS {
            let (Some(kind), Some(size)) = (u32_at(emf, at), u32_at(emf, at + 4)) else { break };
            let size = size as usize;
            if size < 8 || !size.is_multiple_of(4) {
                break;
            }
            let Some(rec) = emf.get(at..at + size) else { break };
            // EMR_EOF.
            if kind == 14 {
                break;
            }
            p.record(kind, rec);
            if p.items.len() >= MAX_PARTS {
                break;
            }
            at += size;
        }
        p.flush();
        Some(p.items)
    }

    /// A logical point in the frame.
    fn pt(&self, x: f64, y: f64) -> Vec2 {
        let dc = &self.dc;
        let (dx, dy) = match dc.map_mode {
            // MM_ISOTROPIC, MM_ANISOTROPIC.
            7 | 8 => {
                let sx = if dc.win_ext.0 != 0.0 { dc.vp_ext.0 / dc.win_ext.0 } else { 1.0 };
                let sy = if dc.win_ext.1 != 0.0 { dc.vp_ext.1 / dc.win_ext.1 } else { 1.0 };
                ((x - dc.win_org.0) * sx + dc.vp_org.0, (y - dc.win_org.1) * sy + dc.vp_org.1)
            }
            // Metric and English modes: y up, fixed units.
            2..=6 => {
                let mm = match dc.map_mode {
                    2 => 0.1,
                    3 => 0.01,
                    4 => 0.254,
                    5 => 0.0254,
                    _ => 25.4 / 1440.0,
                };
                ((x - dc.win_org.0) * mm * self.px_mm.0 + dc.vp_org.0, -(y - dc.win_org.1) * mm * self.px_mm.1 + dc.vp_org.1)
            }
            _ => (x - dc.win_org.0 + dc.vp_org.0, y - dc.win_org.1 + dc.vp_org.1),
        };
        let (x0, y0, x1, y1) = self.pic;
        let (a, b) = (self.a, self.b);
        Vec2::new(a.x + (dx - x0) / (x1 - x0) * (b.x - a.x), a.y + (dy - y0) / (y1 - y0) * (b.y - a.y))
    }

    /// Logical units per frame unit along y, for text heights.
    fn scale_y(&self) -> f64 {
        (self.pt(0.0, 1.0) - self.pt(0.0, 0.0)).len()
    }

    fn push(&mut self, color: Rgb, part: ProxyPart) {
        if self.items.len() < MAX_PARTS {
            self.items.push(ProxyItem { color: Some(Color::True(color)), part });
        }
    }

    /// Ends the line drawn by MOVETO / LINETO.
    fn flush(&mut self) {
        let path = std::mem::take(&mut self.path);
        if let (true, Some(pen)) = (path.len() >= 2, self.dc.pen) {
            self.push(pen, ProxyPart::Polyline(path));
        }
    }

    fn line_to(&mut self, x: f64, y: f64) {
        if self.path.is_empty() {
            self.path.push(self.pt(self.dc.pos.0, self.dc.pos.1));
        }
        self.path.push(self.pt(x, y));
        self.dc.pos = (x, y);
    }

    /// A polygon: filled with the brush, outlined with the pen.
    fn polygon(&mut self, pts: Vec<Vec2>, closed: bool) {
        if pts.len() < 2 {
            return;
        }
        if let (true, Some(brush)) = (closed && pts.len() >= 3, self.dc.brush) {
            self.push(brush, ProxyPart::Prim(Prim::Fill(pts.clone())));
        }
        if let Some(pen) = self.dc.pen {
            let mut pts = pts;
            if closed {
                pts.push(pts[0]);
            }
            self.push(pen, ProxyPart::Polyline(pts));
        }
    }

    fn rect(&self, l: f64, t: f64, r: f64, b: f64) -> Vec<Vec2> {
        vec![self.pt(l, t), self.pt(r, t), self.pt(r, b), self.pt(l, b)]
    }

    /// The points of a POLY*16 (`small`) or 32-bit record after its bounds and count.
    fn points(&self, rec: &[u8], at: usize, n: usize, small: bool) -> Vec<Vec2> {
        let n = n.min(rec.len() / if small { 4 } else { 8 });
        (0..n)
            .filter_map(|i| {
                let (x, y) = if small {
                    let o = at + 4 * i;
                    (f64::from(u16_at(rec, o)? as i16), f64::from(u16_at(rec, o + 2)? as i16))
                } else {
                    let o = at + 8 * i;
                    (f64::from(i32_at(rec, o)?), f64::from(i32_at(rec, o + 4)?))
                };
                Some(self.pt(x, y))
            })
            .collect()
    }

    fn record(&mut self, kind: u32, rec: &[u8]) -> Option<()> {
        let i = |at: usize| i32_at(rec, at).map(f64::from);
        let u = |at: usize| u32_at(rec, at);
        // Only MOVETO and LINETO continue a line.
        if !matches!(kind, 27 | 54) {
            self.flush();
        }
        match kind {
            // SETWINDOWEXTEX, SETWINDOWORGEX, SETVIEWPORTEXTEX, SETVIEWPORTORGEX.
            9 => self.dc.win_ext = (i(8)?, i(12)?),
            10 => self.dc.win_org = (i(8)?, i(12)?),
            11 => self.dc.vp_ext = (i(8)?, i(12)?),
            12 => self.dc.vp_org = (i(8)?, i(12)?),
            // SETMAPMODE, SETTEXTALIGN, SETTEXTCOLOR.
            17 => self.dc.map_mode = u(8)?,
            22 => self.dc.align = u(8)?,
            24 => self.dc.text_color = colorref(u(8)?),
            // MOVETOEX, LINETO.
            27 => {
                self.flush();
                self.dc.pos = (i(8)?, i(12)?);
            }
            54 => self.line_to(i(8)?, i(12)?),
            // SAVEDC, RESTOREDC.
            33 => {
                if self.saved.len() < MAX_SAVED {
                    self.saved.push(self.dc);
                }
            }
            34 => {
                let n = i32_at(rec, 8)?;
                let keep = if n < 0 { self.saved.len().checked_sub(n.unsigned_abs() as usize)? } else { (n as usize).checked_sub(1)? };
                if keep < self.saved.len() {
                    self.dc = self.saved[keep];
                    self.saved.truncate(keep);
                }
            }
            // SELECTOBJECT, DELETEOBJECT.
            37 => {
                let h = u(8)?;
                let obj = if h & 0x8000_0000 != 0 { stock(h)? } else { (*self.objects.get(h as usize)?)? };
                match obj {
                    Obj::Pen(c) => self.dc.pen = c,
                    Obj::Brush(c) => self.dc.brush = c,
                    Obj::Font(f) => self.dc.font = f,
                    Obj::Other => {}
                }
            }
            40 => {
                if let Some(o) = self.objects.get_mut(u(8)? as usize) {
                    *o = None;
                }
            }
            // CREATEPEN: style 5 is PS_NULL.
            38 => {
                let c = (u(12)? & 0xF != 5).then(|| colorref(u(24).unwrap_or(0)));
                self.store(u(8)?, Obj::Pen(c))?;
            }
            // EXTCREATEPEN.
            95 => {
                let c = (u(28)? & 0xF != 5).then(|| colorref(u(40).unwrap_or(0)));
                self.store(u(8)?, Obj::Pen(c))?;
            }
            // CREATEBRUSHINDIRECT: style 1 is BS_NULL.
            39 => {
                let c = (u(12)? != 1).then(|| colorref(u(16).unwrap_or(0)));
                self.store(u(8)?, Obj::Brush(c))?;
            }
            // EXTCREATEFONTINDIRECTW.
            82 => {
                let mut face = [0u16; 32];
                for (k, d) in face.iter_mut().enumerate() {
                    *d = u16_at(rec, 40 + 2 * k).unwrap_or(0);
                }
                let font = Font { height: i(12)?, escapement: i(20)? / 10.0, italic: rec.get(32).is_some_and(|&b| b != 0), face };
                self.store(u(8)?, Obj::Font(font))?;
            }
            // Patterns, palettes, colour spaces: kept so selecting them changes nothing.
            93 | 94 | 49 | 99 | 100 => self.store(u(8)?, Obj::Other)?,
            // RECTANGLE.
            43 => {
                let pts = self.rect(i(8)?, i(12)?, i(16)?, i(20)?);
                self.polygon(pts, true);
            }
            // POLYGON, POLYLINE, POLYLINETO (32- and 16-bit).
            3 | 4 | 6 | 86 | 87 | 89 => {
                let small = kind >= 86;
                let mut pts = self.points(rec, 28, u(24)? as usize, small);
                if kind == 6 || kind == 89 {
                    pts.insert(0, self.pt(self.dc.pos.0, self.dc.pos.1));
                    if let Some(last) = last_logical(rec, 28, u(24)? as usize, small) {
                        self.dc.pos = last;
                    }
                }
                self.polygon(pts, kind == 3 || kind == 86);
            }
            // POLYPOLYLINE, POLYPOLYGON (32- and 16-bit).
            7 | 8 | 90 | 91 => {
                let small = kind >= 90;
                let polys = u(24)? as usize;
                let counts_at = 32usize;
                let mut at = counts_at.checked_add(polys.checked_mul(4)?)?;
                for k in 0..polys.min(rec.len() / 4) {
                    let n = u(counts_at + 4 * k)? as usize;
                    let pts = self.points(rec, at, n, small);
                    at = at.checked_add(n.checked_mul(if small { 4 } else { 8 })?)?;
                    self.polygon(pts, kind == 8 || kind == 91);
                }
            }
            // BITBLT without a source bitmap paints a rectangle: the brush (PATCOPY), black or white.
            76 => {
                let (x, y, w, h) = (i(24)?, i(28)?, i(32)?, i(36)?);
                let rop = u(40)?;
                let has_source = u(88).is_some_and(|n| n != 0);
                let color = match rop {
                    0x00F0_0021 => self.dc.brush,
                    0x0000_0042 => Some(BLACK),
                    0x00FF_0062 => Some(WHITE),
                    _ => None,
                };
                if let (false, Some(c), true) = (has_source, color, w != 0.0 && h != 0.0) {
                    let pts = self.rect(x, y, x + w, y + h);
                    self.push(c, ProxyPart::Prim(Prim::Fill(pts)));
                }
            }
            // EXTTEXTOUTA, EXTTEXTOUTW.
            83 | 84 => self.text(rec, kind == 84)?,
            _ => {}
        }
        Some(())
    }

    fn store(&mut self, index: u32, obj: Obj) -> Option<()> {
        let k = index as usize;
        if k >= MAX_OBJECTS {
            return None;
        }
        if self.objects.len() <= k {
            self.objects.resize(k + 1, None);
        }
        self.objects[k] = Some(obj);
        Some(())
    }

    fn text(&mut self, rec: &[u8], wide: bool) -> Option<()> {
        let (x, y) = (f64::from(i32_at(rec, 36)?), f64::from(i32_at(rec, 40)?));
        let n = (u32_at(rec, 44)? as usize).min(MAX_CHARS);
        let off = u32_at(rec, 48)? as usize;
        let value: String = if wide {
            let units: Vec<u16> = (0..n).filter_map(|k| u16_at(rec, off + 2 * k)).collect();
            String::from_utf16_lossy(&units)
        } else {
            rec.get(off..off + n)?.iter().map(|&b| char::from(b)).collect()
        };
        let value = value.trim_end_matches(['\0', '\r', '\n']).trim_end().to_string();
        if value.trim().is_empty() {
            return Some(());
        }
        // The advance of each character the program laid the text out with (pairs with ETO_PDY);
        // the text spans their sum, whatever font draws it here.
        let (off_dx, step) = (u32_at(rec, 72)? as usize, if u32_at(rec, 52)? & 0x2000 != 0 { 8 } else { 4 });
        let shown = if wide { value.encode_utf16().count() } else { value.chars().count() };
        let span: Option<f64> =
            (off_dx != 0).then(|| (0..shown).map(|k| i32_at(rec, off_dx + step * k).map(f64::from)).sum()).flatten().filter(|w| *w > 0.0);
        let font = self.dc.font;
        // LOGFONT height: negative is the em, positive the cell (em plus internal leading).
        let em = if font.height < 0.0 { -font.height } else { font.height * 0.85 };
        let em = if em > 0.0 { em } else { 16.0 };
        let theta = font.escapement.to_radians();
        // Baseline below the reference point: top (ascent), bottom (descent) or the baseline.
        let below = match self.dc.align & 24 {
            0 => 0.9 * em,
            8 => -0.21 * em,
            _ => 0.0,
        };
        // Device y points down; "down" for text at the escapement.
        let (bx, by) = (x + below * theta.sin(), y + below * theta.cos());
        let at = self.pt(bx, by).to3(0.0);
        let dir = self.pt(bx + theta.cos(), by - theta.sin()) - self.pt(bx, by);
        let halign = match self.dc.align & 6 {
            6 => HAlign::Center,
            2 => HAlign::Right,
            _ => HAlign::Left,
        };
        let face_units: Vec<u16> = font.face.iter().copied().take_while(|&c| c != 0).collect();
        let face = String::from_utf16_lossy(&face_units);
        // Fit between the ends of the laid-out span, else placed by the alignment.
        let (insert, align_pt, halign) = match span {
            Some(w) => {
                let lead = match halign {
                    HAlign::Center => w / 2.0,
                    HAlign::Right => w,
                    _ => 0.0,
                };
                let (sx, sy) = (bx - lead * theta.cos(), by + lead * theta.sin());
                (self.pt(sx, sy).to3(0.0), Some(self.pt(sx + w * theta.cos(), sy - w * theta.sin()).to3(0.0)), HAlign::Fit)
            }
            None => (at, (halign != HAlign::Left).then_some(at), halign),
        };
        let t = Text {
            insert,
            align_pt,
            // A TrueType text's height is its capital letters' (about 0.68 em).
            height: 0.68 * em * self.scale_y(),
            value,
            rotation: dir.angle(),
            width_factor: 1.0,
            oblique: if font.italic { 15f64.to_radians() } else { 0.0 },
            // The font's family: no text style is named so, and a picture's text draws in it.
            style: if face.trim().is_empty() { "Arial".into() } else { face.trim().into() },
            halign,
            valign: VAlign::Baseline,
        };
        let color = self.dc.text_color;
        self.push(color, ProxyPart::Text(t));
        Some(())
    }
}

/// The last point of a POLYLINETO, in logical units.
fn last_logical(rec: &[u8], at: usize, n: usize, small: bool) -> Option<(f64, f64)> {
    let k = n.checked_sub(1)?;
    if small {
        let o = at + 4 * k;
        Some((f64::from(u16_at(rec, o)? as i16), f64::from(u16_at(rec, o + 2)? as i16)))
    } else {
        let o = at + 8 * k;
        Some((f64::from(i32_at(rec, o)?), f64::from(i32_at(rec, o + 4)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RawTag;

    fn rec(kind: u32, words: &[u32]) -> Vec<u8> {
        let mut r = Vec::new();
        r.extend(kind.to_le_bytes());
        r.extend((8 + 4 * words.len() as u32).to_le_bytes());
        words.iter().for_each(|w| r.extend(w.to_le_bytes()));
        r
    }

    /// A 100 x 50 pixel metafile (1 pixel per mm): a red band at the top, a black line through
    /// the middle and "Ô1" centred under it in Times New Roman, 12 pixels wide.
    fn emf() -> Vec<u8> {
        let mut header = vec![0u32; 20];
        header[..4].copy_from_slice(&[0, 0, 99, 49]);
        header[4..8].copy_from_slice(&[0, 0, 10_000, 5_000]);
        header[8] = 0x464D_4520;
        header[16..20].copy_from_slice(&[100, 100, 100, 100]);
        let mut font = vec![2, (-10i32) as u32, 0, 0, 0, 400, 0, 0];
        let face: Vec<u16> = "Times New Roman".encode_utf16().chain(std::iter::repeat(0)).take(32).collect();
        font.extend(face.chunks(2).map(|c| u32::from(c[0]) | (u32::from(c[1]) << 16)));
        let mut text = vec![0u32; 20];
        text[7..9].copy_from_slice(&[50, 30]);
        text[9] = 2;
        text[10] = 76;
        text[16] = 80;
        text[17] = 0xD4 | (u32::from(b'1') << 16);
        // Each character 6 pixels apart.
        text[18..20].copy_from_slice(&[6, 6]);
        let mut out = [
            rec(1, &header),
            rec(39, &[1, 0, 0x0000_00FF, 0]),
            rec(37, &[1]),
            rec(76, &[0, 0, 0, 0, 0, 0, 100, 10, 0x00F0_0021, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            rec(27, &[0, 25]),
            rec(54, &[100, 25]),
            rec(82, &font),
            rec(37, &[2]),
            rec(22, &[6]),
            rec(84, &text),
            rec(14, &[0, 0, 0]),
        ]
        .concat();
        let n = out.len() as u32;
        out[48..52].copy_from_slice(&n.to_le_bytes());
        out
    }

    /// The metafile in "WMFC" comments of a Windows metafile, in the presentation stream of a
    /// compound file (FAT in sector 0, directory in 1, the stream from 2), after 16 bytes.
    fn ole_bytes(emf: &[u8]) -> Vec<u8> {
        let mut wmf = vec![0u8; 18];
        for chunk in emf.chunks(40) {
            let mut c = Vec::new();
            c.extend([0, 0, 0, 0, 0x26, 0x06, 0x0F, 0x00, 0, 0]);
            c.extend(b"WMFC");
            c.extend(1u32.to_le_bytes());
            c.extend(0x0001_0000u32.to_le_bytes());
            c.extend([0, 0, 0, 0, 0, 0]);
            c.extend(0u32.to_le_bytes());
            c.extend((chunk.len() as u32).to_le_bytes());
            c.extend(0u32.to_le_bytes());
            c.extend((emf.len() as u32).to_le_bytes());
            c.extend(chunk);
            wmf.extend(c);
        }
        wmf.resize(wmf.len().max(4096), 0);
        let sectors = wmf.len().div_ceil(512);
        let mut header = vec![0u8; 512];
        header[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        header[30] = 9;
        header[32] = 6;
        header[44] = 1;
        header[48] = 1;
        header[56..60].copy_from_slice(&4096u32.to_le_bytes());
        header[60..64].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        header[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        for k in 1..109 {
            header[76 + 4 * k..80 + 4 * k].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        let mut fat = vec![0xFFFF_FFFDu32, 0xFFFF_FFFE];
        fat.extend((0..sectors).map(|k| if k + 1 == sectors { 0xFFFF_FFFE } else { k as u32 + 3 }));
        fat.resize(128, u32::MAX);
        let mut dir = vec![0u8; 512];
        for (k, (name, kind, start, size)) in
            [("Root Entry", 5u8, 0xFFFF_FFFEu32, 0u32), ("\u{2}OlePres000", 2, 2, wmf.len() as u32)].into_iter().enumerate()
        {
            let e = &mut dir[k * 128..(k + 1) * 128];
            let units: Vec<u8> = name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            e[..units.len()].copy_from_slice(&units);
            e[64..66].copy_from_slice(&(units.len() as u16).to_le_bytes());
            e[66] = kind;
            e[116..120].copy_from_slice(&start.to_le_bytes());
            e[120..124].copy_from_slice(&size.to_le_bytes());
        }
        wmf.resize(sectors * 512, 0);
        [vec![0u8; 16], header, fat.iter().flat_map(|v| v.to_le_bytes()).collect(), dir, wmf].concat()
    }

    fn ole(bytes: &[u8]) -> Unknown {
        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        let mut tags: Vec<RawTag> =
            [(10, "0"), (20, "5"), (11, "10"), (21, "0"), (90, "0")].map(|(code, v)| RawTag { code, value: v.into() }).to_vec();
        tags.extend(hex.as_bytes().chunks(254).map(|c| RawTag { code: 310, value: String::from_utf8(c.to_vec()).unwrap() }));
        Unknown { dxf_type: "OLE2FRAME".into(), tags }
    }

    #[test]
    fn an_embedded_sheet_draws_its_metafile_in_the_frame_on_a_white_page() {
        let items = crate::proxy_graphics(&ole(&ole_bytes(&emf())));
        assert_eq!(items.len(), 5, "page, band, line, text, frame: {items:?}");
        let near = |a: Vec2, b: Vec2| (a - b).len() < 1e-9;
        let ProxyPart::Prim(Prim::Fill(page)) = &items[0].part else { panic!() };
        assert_eq!((items[0].color, page[0], page[2]), (Some(Color::True(WHITE)), Vec2::new(0.0, 5.0), Vec2::new(10.0, 0.0)));
        let ProxyPart::Prim(Prim::Fill(band)) = &items[1].part else { panic!() };
        assert_eq!(items[1].color, Some(Color::True(Rgb(255, 0, 0))));
        assert!(near(band[0], Vec2::new(0.0, 5.0)) && near(band[2], Vec2::new(10.0, 4.0)), "{band:?}");
        let ProxyPart::Polyline(line) = &items[2].part else { panic!() };
        assert!(near(line[0], Vec2::new(0.0, 2.5)) && near(line[1], Vec2::new(10.0, 2.5)), "{line:?}");
        let ProxyPart::Text(t) = &items[3].part else { panic!() };
        assert_eq!((t.value.as_str(), t.style.as_str(), t.halign, t.valign), ("Ô1", "Times New Roman", HAlign::Fit, VAlign::Baseline));
        // Fit over the 12 pixels laid out around x = 50; top-aligned at y = 30 px, the baseline
        // sits 0.9 em (9 px) lower.
        assert!(near(t.insert.xy(), Vec2::new(4.4, 5.0 - 3.9)) && near(t.align_pt.unwrap().xy(), Vec2::new(5.6, 5.0 - 3.9)), "{t:?}");
        assert!((t.height - 0.68).abs() < 1e-9 && t.rotation.abs() < 1e-9);
        assert!(matches!(items[4].part, ProxyPart::Polyline(_)) && items[4].color.is_none());
    }

    #[test]
    fn broken_ole_data_shows_only_the_frame() {
        let bytes = ole_bytes(&emf());
        for cut in [20, 600, 1100, bytes.len() - 300] {
            let items = crate::proxy_graphics(&ole(&bytes[..cut]));
            assert!(!items.is_empty() && matches!(items.last().unwrap().part, ProxyPart::Polyline(_)), "cut at {cut}");
        }
        let mut looped = bytes.clone();
        // The stream's chain points back at itself.
        looped[16 + 512 + 8..16 + 512 + 12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(crate::proxy_graphics(&ole(&looped)).len(), 1);
    }
}
