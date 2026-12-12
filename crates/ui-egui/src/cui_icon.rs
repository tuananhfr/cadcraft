//! Button images of a loaded customization file (V3-CU-01): the BMP or PNG bytes a .cuix holds,
//! decoded for a tool bar button. The bytes come from a file someone sent: every size, offset
//! and count is checked, the image is at most [`MAX_SIDE`] on a side, and a damaged image gives
//! `None` (the button shows its initials).

use egui::ColorImage;

/// Largest side of a button image decoded (AutoCAD's are 16 or 32 pixels).
pub const MAX_SIDE: u32 = 256;

/// The image `bytes` hold (BMP or PNG, told by their first bytes, not by the name: a `.png`
/// named file of a .cuix is often a bitmap).
pub fn decode(bytes: &[u8]) -> Option<ColorImage> {
    if bytes.starts_with(b"BM") {
        bmp(bytes)
    } else if bytes.starts_with(b"\x89PNG") {
        png(bytes)
    } else {
        None
    }
}

fn png(bytes: &[u8]) -> Option<ColorImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(4 << 20);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.to_rgba8();
    let size = [usize::try_from(rgba.width()).ok()?, usize::try_from(rgba.height()).ok()?];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn u16_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u32::from(u16::from_le_bytes([s[0], s[1]])))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// One colour channel of a packed pixel, scaled to 0–255.
fn channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let value = (pixel & mask) >> mask.trailing_zeros();
    let max = mask >> mask.trailing_zeros();
    u8::try_from(u64::from(value) * 255 / u64::from(max)).unwrap_or(u8::MAX)
}

/// A Windows bitmap: 1, 4 and 8 bits with a palette, 16, 24 and 32 bits, uncompressed or with
/// bit fields; bottom-up or top-down.
fn bmp(b: &[u8]) -> Option<ColorImage> {
    let data_at = usize::try_from(u32_at(b, 10)?).ok()?;
    let header = usize::try_from(u32_at(b, 14)?).ok()?;
    let (width, height, bits, compression, colors_used, entry) = if header == 12 {
        (i64::from(u16_at(b, 18)?), i64::from(u16_at(b, 20)?), u16_at(b, 24)?, 0, 0, 3)
    } else if header >= 40 {
        let w = i64::from(u32_at(b, 18)?.cast_signed());
        let h = i64::from(u32_at(b, 22)?.cast_signed());
        (w, h, u16_at(b, 28)?, u32_at(b, 30)?, u32_at(b, 46)?, 4)
    } else {
        return None;
    };
    let top_down = height < 0;
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height.checked_abs()?).ok()?);
    let side = usize::try_from(MAX_SIDE).ok()?;
    if width == 0 || height == 0 || width > side || height > side {
        return None;
    }
    // 0: uncompressed; 3: bit fields; 6: bit fields with alpha. Run-length bitmaps are not read.
    if !matches!(compression, 0 | 3 | 6) || (compression != 0 && !matches!(bits, 16 | 32)) {
        return None;
    }
    let (masks, mut has_alpha) = match (compression, bits) {
        (0, 16) => ([0x7C00, 0x03E0, 0x001F, 0], false),
        (0, _) => ([0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000], bits == 32),
        _ => {
            let alpha = if header >= 56 || compression == 6 { u32_at(b, 66)? } else { 0 };
            ([u32_at(b, 54)?, u32_at(b, 58)?, u32_at(b, 62)?, alpha], alpha != 0)
        }
    };
    let palette_at = 14 + header + if header == 40 { [0, 0, 0, 12, 0, 0, 16].get(usize::try_from(compression).ok()?).copied()? } else { 0 };
    let palette: Vec<[u8; 3]> = if bits <= 8 {
        let count = if colors_used == 0 { 1usize << bits } else { usize::try_from(colors_used).ok()?.min(256) };
        (0..count)
            .map_while(|i| {
                let at = palette_at.checked_add(i.checked_mul(entry)?)?;
                let c = b.get(at..at.checked_add(3)?)?;
                Some([c[2], c[1], c[0]])
            })
            .collect()
    } else {
        Vec::new()
    };
    let bits_usize = usize::try_from(bits).ok()?;
    if !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
        return None;
    }
    let stride = width.checked_mul(bits_usize)?.div_ceil(32).checked_mul(4)?;
    let mut rgba = vec![0u8; width * height * 4];
    for y in 0..height {
        let source = if top_down { y } else { height - 1 - y };
        let start = data_at.checked_add(source.checked_mul(stride)?)?;
        let row = b.get(start..start.checked_add(stride)?)?;
        for x in 0..width {
            let pixel = match bits {
                1 | 4 | 8 => {
                    let bit = x * bits_usize;
                    let byte = *row.get(bit / 8)?;
                    let shift = 8 - bits_usize - bit % 8;
                    let index = usize::from(byte >> shift) & ((1 << bits_usize) - 1);
                    let [r, g, b] = palette.get(index).copied().unwrap_or([0, 0, 0]);
                    [r, g, b, 255]
                }
                24 => {
                    let p = row.get(x * 3..x * 3 + 3)?;
                    [p[2], p[1], p[0], 255]
                }
                _ => {
                    let size = bits_usize / 8;
                    let p = row.get(x * size..x * size + size)?;
                    let v = if size == 2 { u32::from(u16::from_le_bytes([p[0], p[1]])) } else { u32::from_le_bytes([p[0], p[1], p[2], p[3]]) };
                    let a = if masks[3] == 0 { 255 } else { channel(v, masks[3]) };
                    [channel(v, masks[0]), channel(v, masks[1]), channel(v, masks[2]), a]
                }
            };
            let at = (y * width + x) * 4;
            rgba.get_mut(at..at + 4)?.copy_from_slice(&pixel);
        }
    }
    // Many 32-bit bitmaps leave the alpha byte 0 everywhere: they are opaque.
    if has_alpha && rgba.chunks_exact(4).all(|p| p[3] == 0) {
        rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        has_alpha = false;
    }
    if !has_alpha {
        clear_background(&mut rgba, width, height);
    }
    Some(ColorImage::from_rgba_unmultiplied([width, height], &rgba))
}

/// A bitmap without alpha is drawn on a plain background (the old grey or magenta): when the
/// four corners share a colour, the pixels of that colour reached from the edge become
/// transparent, so the button shows on any theme. The same colour inside the drawing stays.
fn clear_background(rgba: &mut [u8], width: usize, height: usize) {
    let rgb = |rgba: &[u8], x: usize, y: usize| -> Option<[u8; 3]> {
        let at = (y * width + x) * 4;
        rgba.get(at..at + 3).map(|p| [p[0], p[1], p[2]])
    };
    let corners = [(0, 0), (width - 1, 0), (0, height - 1), (width - 1, height - 1)];
    let Some(key) = rgb(rgba, 0, 0) else { return };
    if corners.iter().any(|&(x, y)| rgb(rgba, x, y) != Some(key)) {
        return;
    }
    let mut seen = vec![false; width * height];
    let mut stack: Vec<(usize, usize)> = corners.to_vec();
    while let Some((x, y)) = stack.pop() {
        let index = y * width + x;
        if seen.get(index).copied().unwrap_or(true) || rgb(rgba, x, y) != Some(key) {
            continue;
        }
        if let Some(flag) = seen.get_mut(index) {
            *flag = true;
        }
        if let Some(alpha) = rgba.get_mut(index * 4 + 3) {
            *alpha = 0;
        }
        if x > 0 {
            stack.push((x - 1, y));
        }
        if x + 1 < width {
            stack.push((x + 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if y + 1 < height {
            stack.push((x, y + 1));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// A bottom-up 24-bit bitmap of `pixels` rows (top row first), as Paint writes it.
    pub(crate) fn bmp24(pixels: &[&[[u8; 3]]]) -> Vec<u8> {
        let (w, h) = (pixels[0].len(), pixels.len());
        let stride = (w * 3).div_ceil(4) * 4;
        let mut out = b"BM".to_vec();
        out.extend_from_slice(&u32::try_from(54 + stride * h).unwrap().to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&i32::try_from(w).unwrap().to_le_bytes());
        out.extend_from_slice(&i32::try_from(h).unwrap().to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&[0; 24]);
        for row in pixels.iter().rev() {
            let mut line: Vec<u8> = row.iter().flat_map(|[r, g, b]| [*b, *g, *r]).collect();
            line.resize(stride, 0);
            out.extend_from_slice(&line);
        }
        out
    }

    const GREY: [u8; 3] = [192, 192, 192];
    const RED: [u8; 3] = [255, 0, 0];

    #[test]
    fn a_bitmap_reads_with_its_background_cleared() {
        let bytes = bmp24(&[&[GREY, GREY, GREY], &[RED, GREY, GREY], &[GREY, GREY, GREY], &[GREY, GREY, GREY]]);
        let image = decode(&bytes).unwrap();
        assert_eq!(image.size, [3, 4]);
        let at = |x: usize, y: usize| image.pixels[y * 3 + x];
        assert_eq!(at(0, 1), egui::Color32::from_rgb(255, 0, 0), "rows are bottom-up in the file");
        assert_eq!(at(0, 0).a(), 0, "the corners' colour is the background");
        assert_eq!(at(2, 3).a(), 0);
        // Corners that differ: nothing is cleared.
        let image = decode(&bmp24(&[&[GREY, GREY], &[RED, GREY]])).unwrap();
        assert!(image.pixels.iter().all(|p| p.a() == 255));
    }

    #[test]
    fn the_background_colour_inside_the_drawing_stays() {
        let bytes = bmp24(&[
            &[GREY, GREY, GREY, GREY, GREY],
            &[GREY, RED, RED, RED, GREY],
            &[GREY, RED, GREY, RED, GREY],
            &[GREY, RED, RED, RED, GREY],
            &[GREY, GREY, GREY, GREY, GREY],
        ]);
        let image = decode(&bytes).unwrap();
        assert_eq!(image.pixels[2 * 5 + 2].a(), 255, "grey enclosed by the drawing is kept");
        assert_eq!(image.pixels[0].a(), 0);
    }

    #[test]
    fn a_32_bit_bitmap_keeps_its_alpha_and_one_without_alpha_is_opaque() {
        // Two pixels, red and blue, rewritten as 32 bits (blue, green, red, alpha).
        let mut bytes = bmp24(&[&[RED, RED]]);
        bytes[28] = 32;
        bytes.truncate(54);
        bytes.extend_from_slice(&[0, 0, 255, 128, 255, 0, 0, 255]);
        let image = decode(&bytes).unwrap();
        assert_eq!(image.pixels[0], egui::Color32::from_rgba_unmultiplied(255, 0, 0, 128));
        assert_eq!(image.pixels[1], egui::Color32::from_rgb(0, 0, 255));
        bytes[54 + 3] = 0;
        bytes[54 + 7] = 0;
        let image = decode(&bytes).unwrap();
        assert_eq!([image.pixels[0].a(), image.pixels[1].a()], [255, 255], "alpha 0 everywhere is an opaque bitmap");
    }

    #[test]
    fn hostile_bitmaps_give_none() {
        assert!(decode(b"").is_none());
        assert!(decode(b"BM").is_none());
        assert!(decode(b"GIF89a").is_none());
        let good = bmp24(&[&[RED, RED], &[RED, RED]]);
        let mut huge = good.clone();
        huge[18..22].copy_from_slice(&100_000i32.to_le_bytes());
        assert!(decode(&huge).is_none(), "wider than {MAX_SIDE}");
        let mut short = good.clone();
        short.truncate(60);
        assert!(decode(&short).is_none(), "pixels missing");
        let mut offset = good.clone();
        offset[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&offset).is_none());
        let mut negative = good.clone();
        negative[22..26].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(decode(&negative).is_none());
        let mut bits = good;
        bits[28] = 7;
        assert!(decode(&bits).is_none());
        let full = bmp24(&[&[RED; 3], &[RED; 3], &[RED; 3]]);
        for len in 0..full.len() {
            assert!(decode(&full[..len]).is_none(), "cut at {len}");
        }
    }

    #[test]
    fn a_png_reads_and_a_png_bomb_is_refused() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let image = decode(&png).unwrap();
        assert_eq!(image.size, [4, 2]);
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(0, 0, 255));
        let mut big = Vec::new();
        image::GrayImage::new(MAX_SIDE + 1, 1).write_to(&mut std::io::Cursor::new(&mut big), image::ImageFormat::Png).unwrap();
        assert!(decode(&big).is_none());
    }
}
