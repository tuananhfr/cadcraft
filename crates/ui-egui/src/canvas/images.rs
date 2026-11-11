//! The pixels of raster images kept in the drawing ([`cadcraft_doc::Drawing::images`], UbotCAD
//! V5.8.1 #40): each image file is decoded once into a texture and drawn as a quad along the
//! image's pixel vectors, under the drawing's lines; in a layout, model space images show
//! through its rectangular viewports too. Images without kept pixels show only the crossed frame
//! of the display list.

use std::collections::HashMap;
use std::sync::Arc;

use cadcraft_doc::{Drawing, EntityKind, Space};
use cadcraft_geom::Vec2;
use egui::{Color32, Mesh, Pos2, Shape, TextureHandle, TextureOptions, epaint::Vertex};

use super::Xf;

/// Textures larger than this on a side are scaled down when decoded.
const MAX_TEXTURE_SIDE: u32 = 4096;
/// Decoded image files kept; more are forgotten all at once (they decode again when shown).
const MAX_CACHED: usize = 64;

/// Decoded image files by the address of their bytes (held, so the address stays theirs).
#[derive(Default)]
pub struct ImageCache {
    textures: HashMap<usize, (Arc<Vec<u8>>, Option<TextureHandle>)>,
}

impl ImageCache {
    fn texture(&mut self, ctx: &egui::Context, bytes: &Arc<Vec<u8>>) -> Option<TextureHandle> {
        let key = Arc::as_ptr(bytes) as usize;
        if let Some((_, t)) = self.textures.get(&key) {
            return t.clone();
        }
        if self.textures.len() >= MAX_CACHED {
            self.textures.clear();
        }
        let t = decode(bytes).map(|img| ctx.load_texture(format!("cc_image_{key:x}"), img, TextureOptions::LINEAR));
        self.textures.insert(key, (bytes.clone(), t.clone()));
        t
    }
}

/// Largest side an image file may declare.
const MAX_DECODE_SIDE: u32 = 16_384;
/// Most memory decoding one image may take.
const MAX_DECODE_BYTES: u64 = 256 * 1024 * 1024;

/// The decoder limits for an image a drawing carries: a file declaring a huge size (a
/// decompression bomb) is refused before any pixels are allocated.
fn limits() -> image::Limits {
    let mut l = image::Limits::default();
    l.max_image_width = Some(MAX_DECODE_SIDE);
    l.max_image_height = Some(MAX_DECODE_SIDE);
    l.max_alloc = Some(MAX_DECODE_BYTES);
    l
}

/// An image file as egui pixels, scaled down to [`MAX_TEXTURE_SIDE`]. `None` for a file that
/// isn't an image, or is beyond the decoder [`limits`].
pub(crate) fn decode(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits());
    let img = reader.decode().ok()?;
    let img = if img.width().max(img.height()) > MAX_TEXTURE_SIDE { img.thumbnail(MAX_TEXTURE_SIDE, MAX_TEXTURE_SIDE) } else { img };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Draw the kept images of `space` of `d` seen through `xf` with `p`; for a layout, also the
/// model space ones its viewports show.
pub fn draw(cache: &mut ImageCache, p: &egui::Painter, xf: &Xf, d: &Drawing, space: &Space) {
    if d.images.is_empty() {
        return;
    }
    if space.is_paper() {
        for vp in viewports(d, space) {
            let k = vp.height / vp.view_height;
            let mxf = Xf { rect: xf.rect, center: vp.view_center + (xf.center - vp.center.xy()) / k, scale: xf.scale * k };
            let (lo, hi) = (vp.center.xy() - Vec2::new(vp.width, vp.height) * 0.5, vp.center.xy() + Vec2::new(vp.width, vp.height) * 0.5);
            let r = egui::Rect::from_two_pos(xf.to_screen(Vec2::new(lo.x, hi.y)), xf.to_screen(Vec2::new(hi.x, lo.y)));
            let clipped = p.with_clip_rect(r.intersect(p.clip_rect()));
            draw_space(cache, &clipped, &mxf, d, &Space::Model, &vp.frozen_layers);
        }
    }
    draw_space(cache, p, xf, d, space, &[]);
}

/// The viewports of layout `space` that show model space in a rectangle (on, not the layout's
/// own paper viewport, not clipped to an outline).
pub fn viewports<'a>(d: &'a Drawing, space: &Space) -> impl Iterator<Item = &'a cadcraft_doc::Viewport> {
    d.space(space).into_iter().flat_map(|s| s.iter()).filter_map(move |e| match &e.kind {
        EntityKind::Viewport(vp)
            if vp.on && vp.id != 1 && vp.clip.is_none() && d.is_visible(e) && vp.view_height > 1e-12 && vp.height > 1e-12 && vp.width > 1e-12 =>
        {
            Some(vp)
        }
        _ => None,
    })
}

/// [`draw`] for the images of one space, leaving out those on `frozen` layers.
fn draw_space(cache: &mut ImageCache, p: &egui::Painter, xf: &Xf, d: &Drawing, space: &Space, frozen: &[String]) {
    let Some(store) = d.space(space) else { return };
    let view = xf.world_bounds();
    for e in store.iter() {
        let EntityKind::Image(i) = &e.kind else { continue };
        let Some(bytes) = d.images.get(&i.path) else { continue };
        if i.display & 1 == 0 || !d.is_visible(e) || frozen.iter().any(|l| l.eq_ignore_ascii_case(&e.common.layer)) {
            continue;
        }
        let o = i.insert.xy();
        let (u, v) = (i.u.xy() * i.size.x, i.v.xy() * i.size.y);
        let corners = [o, o + u, o + u + v, o + v];
        if !corners.iter().all(|c| c.is_finite()) {
            continue;
        }
        if !cadcraft_geom::Bounds2::from_points(corners).intersects(&view) {
            continue;
        }
        let Some(tex) = cache.texture(p.ctx(), bytes) else { continue };
        // Fade (0..=100) lightens the image toward transparent, as AutoCAD fades it.
        let alpha = 255 - (u32::from(i.fade.min(100)) * 255 / 100) as u8;
        let tint = Color32::from_white_alpha(alpha);
        let mut mesh = Mesh::with_texture(tex.id());
        // The insertion point is the image's lower-left corner; texture rows run top down.
        let uv = [Pos2::new(0.0, 1.0), Pos2::new(1.0, 1.0), Pos2::new(1.0, 0.0), Pos2::new(0.0, 0.0)];
        for (c, t) in corners.iter().zip(uv) {
            mesh.vertices.push(Vertex { pos: xf.to_screen(*c), uv: t, color: tint });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        p.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG whose header claims `w` x `h` pixels, with no pixel data.
    fn png_header(w: u32, h: u32) -> Vec<u8> {
        fn crc(bytes: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for b in bytes {
                c ^= u32::from(*b);
                for _ in 0..8 {
                    c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        let mut ihdr = b"IHDR".to_vec();
        ihdr.extend(w.to_be_bytes());
        ihdr.extend(h.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        out.extend(13u32.to_be_bytes());
        out.extend(&ihdr);
        out.extend(crc(&ihdr).to_be_bytes());
        out
    }

    #[test]
    fn an_image_claiming_a_huge_size_is_refused_before_decoding() {
        // 100 000 x 100 000 RGBA would be 40 GB.
        assert!(decode(&png_header(100_000, 100_000)).is_none());
        assert!(decode(&png_header(MAX_DECODE_SIDE + 1, 8)).is_none());
        assert!(decode(b"not an image").is_none());
    }

    #[test]
    fn an_ordinary_image_decodes() {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(6, 4, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        let img = decode(&bytes).unwrap();
        assert_eq!(img.size, [6, 4]);
    }
}
