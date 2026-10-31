//! Raster images with pixels kept in the drawing ([`cadcraft_doc::Drawing::images`]) on a plotted
//! page, under the lines: a JPEG goes in as it is (`/DCTDecode`), a PNG as its pixels with its
//! transparency as a soft mask. Images of the plotted space are drawn, and on a layout the model
//! space ones its rectangular viewports show, clipped to them.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use cadcraft_doc::{Drawing, EntityKind, RasterKind, Space, raster_info};
use cadcraft_geom::Vec2;

use super::{Map, Objects, num, stream};

/// An image on a page: its file, where the unit square of the image goes (`cm`, in points) and
/// the viewport rectangle it is clipped to (points).
pub(super) struct Placed {
    pub bytes: Arc<Vec<u8>>,
    pub cm: [f64; 6],
    pub clip: Option<[Vec2; 2]>,
}

/// The images of `space` with kept pixels, turned about `rotate` (a rotated plot frame) and
/// mapped to points by `map`.
pub(super) fn placed(d: &Drawing, space: &Space, rotate: Option<(Vec2, f64)>, map: &Map) -> Vec<Placed> {
    if d.images.is_empty() {
        return Vec::new();
    }
    let turn = |p: Vec2| rotate.map_or(p, |(c, a)| p.rotate_about(c, a));
    let mut out = Vec::new();
    if space.is_paper() {
        let vps = d.space(space).into_iter().flat_map(|s| s.iter()).filter_map(|e| match &e.kind {
            EntityKind::Viewport(vp)
                if vp.on && vp.id != 1 && vp.clip.is_none() && d.is_visible(e) && vp.view_height > 1e-12 && vp.height > 1e-12 && vp.width > 1e-12 =>
            {
                Some(vp)
            }
            _ => None,
        });
        for vp in vps {
            let k = vp.height / vp.view_height;
            let to_paper = |p: Vec2| vp.center.xy() + (p - vp.view_center) * k;
            let half = Vec2::new(vp.width, vp.height) * 0.5;
            let (lo, hi) = (map.pt(turn(vp.center.xy() - half)), map.pt(turn(vp.center.xy() + half)));
            let clip = [Vec2::new(lo.x.min(hi.x), lo.y.min(hi.y)), Vec2::new(lo.x.max(hi.x), lo.y.max(hi.y))];
            place(d, &Space::Model, &vp.frozen_layers, &|p| map.pt(turn(to_paper(p))), Some(clip), &mut out);
        }
    }
    place(d, space, &[], &|p| map.pt(turn(p)), None, &mut out);
    out
}

/// Add the images of `space` (leaving out those on `frozen` layers), `to_pt` taking their points
/// to the page.
fn place(d: &Drawing, space: &Space, frozen: &[String], to_pt: &dyn Fn(Vec2) -> Vec2, clip: Option<[Vec2; 2]>, out: &mut Vec<Placed>) {
    let Some(store) = d.space(space) else { return };
    for e in store.iter() {
        let EntityKind::Image(i) = &e.kind else { continue };
        let Some(bytes) = d.images.get(&i.path) else { continue };
        if i.display & 1 == 0 || !d.is_visible(e) || frozen.iter().any(|l| l.eq_ignore_ascii_case(&e.common.layer)) {
            continue;
        }
        let o = i.insert.xy();
        let (u, v) = (i.u.xy() * i.size.x, i.v.xy() * i.size.y);
        let (p0, pu, pv) = (to_pt(o), to_pt(o + u), to_pt(o + v));
        let (a, b) = (pu - p0, pv - p0);
        let cm = [a.x, a.y, b.x, b.y, p0.x, p0.y];
        if cm.iter().all(|c| c.is_finite()) && a.cross(b).abs() > 1e-9 {
            out.push(Placed { bytes: bytes.clone(), cm, clip });
        }
    }
}

/// The content that draws `images`, named `/Im<n>` by `names`.
pub(super) fn marks(images: &[Placed], names: &HashMap<usize, usize>) -> String {
    let mut c = String::new();
    for p in images {
        let Some(n) = names.get(&(Arc::as_ptr(&p.bytes) as usize)) else { continue };
        c.push_str("q ");
        if let Some([lo, hi]) = p.clip {
            for v in [lo.x, lo.y, hi.x - lo.x, hi.y - lo.y] {
                num(&mut c, v);
                c.push(' ');
            }
            c.push_str("re W n ");
        }
        for v in p.cm {
            num(&mut c, v);
            c.push(' ');
        }
        let _ = writeln!(c, "cm /Im{n} Do Q");
    }
    c
}

/// Write the image XObject of an image file; `None` when it can't be read.
pub(super) fn xobject(objs: &mut Objects, bytes: &[u8], compress: bool) -> Option<usize> {
    let (kind, w, h) = raster_info(bytes)?;
    match kind {
        RasterKind::Jpeg => {
            let space = match jpeg_components(bytes)? {
                1 => "/DeviceGray",
                3 => "/DeviceRGB",
                // Adobe's CMYK JPEGs are stored inverted.
                4 => "/DeviceCMYK /Decode [1 0 1 0 1 0 1 0]",
                _ => return None,
            };
            let head = format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace {space} /BitsPerComponent 8 /Filter /DCTDecode");
            let mut body = format!("<< {head} /Length {} >>\nstream\n", bytes.len()).into_bytes();
            body.extend_from_slice(bytes);
            body.extend_from_slice(b"\nendstream");
            Some(objs.add(body))
        }
        RasterKind::Png => {
            let pixmap = tiny_skia::Pixmap::decode_png(bytes).ok()?;
            let (w, h) = (pixmap.width(), pixmap.height());
            let mut rgb = Vec::with_capacity(pixmap.pixels().len() * 3);
            let mut alpha = Vec::with_capacity(pixmap.pixels().len());
            for px in pixmap.pixels() {
                let c = px.demultiply();
                rgb.extend([c.red(), c.green(), c.blue()]);
                alpha.push(c.alpha());
            }
            let smask = alpha.iter().any(|a| *a < 255).then(|| {
                let head = format!(" /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8");
                objs.add(stream(&alpha, compress, &head))
            });
            let mask = smask.map_or(String::new(), |m| format!(" /SMask {m} 0 R"));
            let head = format!(" /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8{mask}");
            Some(objs.add(stream(&rgb, compress, &head)))
        }
    }
}

/// The number of colour components of a JPEG (its first start-of-frame marker).
fn jpeg_components(b: &[u8]) -> Option<u8> {
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], *b.get(i + 3)?]));
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return b.get(i + 9).copied();
        }
        if len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}
