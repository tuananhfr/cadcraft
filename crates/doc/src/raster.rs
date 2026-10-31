//! Raster image files kept in a drawing ([`crate::Drawing::images`]): which kind a file is and
//! its size in pixels, read from its header without decoding it.

/// The image file kinds a drawing keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RasterKind {
    Png,
    Jpeg,
}

impl RasterKind {
    /// The file extension for this kind.
    pub fn extension(self) -> &'static str {
        match self {
            RasterKind::Png => "png",
            RasterKind::Jpeg => "jpg",
        }
    }
}

/// Most pixels along either side of an image a drawing takes.
pub const MAX_RASTER_SIDE: u32 = 30_000;

/// The kind and size in pixels (width, height) of a PNG or JPEG file; `None` for anything else
/// or a size of 0 or over [`MAX_RASTER_SIDE`].
pub fn raster_info(bytes: &[u8]) -> Option<(RasterKind, u32, u32)> {
    let (kind, w, h) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The IHDR chunk comes first: width and height, big-endian, after its length and name.
        let be = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        (RasterKind::Png, be(16)?, be(20)?)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        let (w, h) = jpeg_size(bytes)?;
        (RasterKind::Jpeg, w, h)
    } else {
        return None;
    };
    let ok = |v: u32| (1..=MAX_RASTER_SIDE).contains(&v);
    (ok(w) && ok(h)).then_some((kind, w, h))
}

/// A JPEG's size from its first start-of-frame marker.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        // Fill bytes and markers without a length.
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], *b.get(i + 3)?]));
        // SOF0..SOF15 except DHT (C4), JPG (C8) and DAC (CC): precision, height, width.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([*b.get(i + 5)?, *b.get(i + 6)?]);
            let w = u16::from_be_bytes([*b.get(i + 7)?, *b.get(i + 8)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        if len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_jpeg_sizes() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(640u32.to_be_bytes());
        png.extend(480u32.to_be_bytes());
        assert_eq!(raster_info(&png), Some((RasterKind::Png, 640, 480)));
        // SOI, an APP0 of 4 bytes, then SOF0 with height 2 and width 3.
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8, 0, 2, 0, 3, 1, 0, 0, 0];
        assert_eq!(raster_info(&jpg), Some((RasterKind::Jpeg, 3, 2)));
        assert_eq!(raster_info(b"GIF89a"), None);
        assert_eq!(raster_info(&png[..20]), None);
    }
}
