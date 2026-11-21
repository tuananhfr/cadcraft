//! CPU rasteriser: draws a display list with tiny-skia (PNG export, plot preview, tests).

use cadcraft_color::Rgb;
use cadcraft_geom::{Bounds2, Vec2};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::{DisplayList, Kind};

/// A 2D view: world point at the image centre and pixels per drawing unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub center: Vec2,
    pub scale: f64,
    pub width: u32,
    pub height: u32,
}

impl View {
    pub fn to_screen(&self, p: Vec2) -> (f32, f32) {
        let x = (p.x - self.center.x) * self.scale + f64::from(self.width) / 2.0;
        let y = f64::from(self.height) / 2.0 - (p.y - self.center.y) * self.scale;
        (x as f32, y as f32)
    }
    /// Fit `b` with a margin fraction.
    pub fn fit(b: &Bounds2, width: u32, height: u32, margin: f64) -> View {
        if b.is_empty() {
            return View { center: Vec2::ZERO, scale: 1.0, width, height };
        }
        let w = b.width().max(1e-9);
        let h = b.height().max(1e-9);
        let s = (f64::from(width) / w).min(f64::from(height) / h) * (1.0 - margin);
        View { center: b.center(), scale: if s.is_finite() && s > 0.0 { s } else { 1.0 }, width, height }
    }
    /// The view of `window` (drawing units), filling the image: `width` × `height` pixels when both
    /// are given; otherwise the side given (default 1600 wide) with the other matching the window's
    /// shape, each side 16..=8192.
    pub fn of_window(window: &Bounds2, width: Option<u32>, height: Option<u32>) -> View {
        let aspect = if window.width() > 1e-12 && window.height() > 1e-12 { window.width() / window.height() } else { 1.0 };
        let side = |v: f64| v.round().clamp(16.0, 8192.0) as u32;
        let (w, h) = match (width, height) {
            (Some(w), Some(h)) => (side(f64::from(w)), side(f64::from(h))),
            (None, Some(h)) => (side(f64::from(h) * aspect), side(f64::from(h))),
            (w, None) => {
                let w = f64::from(w.unwrap_or(1600));
                (side(w), side(w / aspect))
            }
        };
        View::fit(window, w, h, 0.0)
    }
    pub fn world_bounds(&self) -> Bounds2 {
        let hw = f64::from(self.width) / 2.0 / self.scale;
        let hh = f64::from(self.height) / 2.0 / self.scale;
        Bounds2::new(self.center - Vec2::new(hw, hh), self.center + Vec2::new(hw, hh))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RasterOptions {
    pub background: Rgb,
    /// Line width in pixels for zero-lineweight lines.
    pub hairline: f32,
    /// Pixels per mm for lineweights (0 = ignore lineweights).
    pub px_per_mm: f32,
    pub antialias: bool,
}

impl Default for RasterOptions {
    fn default() -> Self {
        RasterOptions { background: Rgb(33, 40, 48), hairline: 1.0, px_per_mm: 0.0, antialias: true }
    }
}

/// A picture drawn under the primitives: straight RGBA, row 0 at the top.
#[derive(Clone, Debug, PartialEq)]
pub struct RasterImage {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The lower-left corner of the picture in drawing units.
    pub insert: Vec2,
    /// One pixel's width (U) and height (V) vectors in drawing units.
    pub u: Vec2,
    pub v: Vec2,
    pub opacity: f32,
}

/// Render to a pixmap. Returns `None` for zero or absurd sizes.
pub fn render(list: &DisplayList, view: &View, o: &RasterOptions) -> Option<Pixmap> {
    render_with_images(list, view, o, &[])
}

/// Render to a pixmap with `images` drawn over the background and under the primitives, in the
/// order given. Returns `None` for zero or absurd sizes.
pub fn render_with_images(list: &DisplayList, view: &View, o: &RasterOptions, images: &[RasterImage]) -> Option<Pixmap> {
    if view.width == 0 || view.height == 0 || view.width > 16384 || view.height > 16384 {
        return None;
    }
    let mut pm = Pixmap::new(view.width, view.height)?;
    pm.fill(tiny_skia::Color::from_rgba8(o.background.0, o.background.1, o.background.2, 255));
    for image in images {
        draw_image(&mut pm, view, image);
    }
    draw_prims(&mut pm, list, view, o);
    Some(pm)
}

/// Render with pictures and encode as PNG.
pub fn render_png_with_images(list: &DisplayList, view: &View, o: &RasterOptions, images: &[RasterImage]) -> Option<Vec<u8>> {
    render_with_images(list, view, o, images)?.encode_png().ok()
}

fn draw_image(pm: &mut Pixmap, view: &View, image: &RasterImage) {
    let Some(len) = (image.width as usize).checked_mul(image.height as usize).and_then(|n| n.checked_mul(4)) else { return };
    if image.rgba.len() != len || image.opacity.is_nan() || image.opacity <= 0.0 {
        return;
    }
    // tiny-skia takes premultiplied pixels.
    let mut data = image.rgba.clone();
    for px in data.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        for c in &mut px[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    let Some(size) = tiny_skia::IntSize::from_wh(image.width, image.height) else { return };
    let Some(src) = Pixmap::from_vec(data, size) else { return };
    // Pixel (column, row-from-top) maps to the screen through the picture's top-left corner.
    let h = f64::from(image.height);
    let top_left = image.insert + image.v * h;
    let (ax, ay) = view.to_screen(top_left);
    let (bx, by) = view.to_screen(top_left + image.u);
    let (cx, cy) = view.to_screen(image.insert + image.v * (h - 1.0));
    let t = Transform::from_row(bx - ax, by - ay, cx - ax, cy - ay, ax, ay);
    let paint = tiny_skia::PixmapPaint { opacity: image.opacity.min(1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    pm.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
}

fn draw_prims(pm: &mut Pixmap, list: &DisplayList, view: &View, o: &RasterOptions) {
    let vis = view.world_bounds();
    for p in &list.prims {
        let c = p.display_rgb(o.background);
        let mut paint = Paint::default();
        // A transparent object blends with what is drawn under it.
        paint.set_color_rgba8(c.0, c.1, c.2, p.alpha());
        paint.anti_alias = o.antialias;
        let pts = list.points(p);
        match p.kind {
            Kind::Polyline => {
                let bb = Bounds2::from_points(pts.iter().copied());
                if !bb.intersects(&vis) {
                    continue;
                }
                let mut pb = PathBuilder::new();
                for (i, q) in pts.iter().enumerate() {
                    let (x, y) = view.to_screen(*q);
                    if i == 0 {
                        pb.move_to(x, y);
                    } else {
                        pb.line_to(x, y);
                    }
                }
                if let Some(path) = pb.finish() {
                    let w = if o.px_per_mm > 0.0 && p.lw > 0.0 { (p.lw * o.px_per_mm).max(o.hairline) } else { o.hairline };
                    let stroke = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
            Kind::Tris | Kind::Mask => {
                if p.kind == Kind::Mask {
                    paint.set_color_rgba8(o.background.0, o.background.1, o.background.2, 255);
                }
                let mut pb = PathBuilder::new();
                for t in pts.chunks(3) {
                    if let [a, b, c] = t {
                        let (ax, ay) = view.to_screen(*a);
                        let (bx, by) = view.to_screen(*b);
                        let (cx, cy) = view.to_screen(*c);
                        pb.move_to(ax, ay);
                        pb.line_to(bx, by);
                        pb.line_to(cx, cy);
                        pb.close();
                    }
                }
                if let Some(path) = pb.finish() {
                    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
            Kind::Point => {
                if let Some(q) = pts.first() {
                    let (x, y) = view.to_screen(*q);
                    // Filled as a path: tiny-skia's anti-aliased `fill_rect` trips a debug
                    // assertion on rects under two pixels wide whose sides both fall mid-pixel.
                    if let Some(r) = tiny_skia::Rect::from_xywh(x - 0.5, y - 0.5, 1.5, 1.5) {
                        pm.fill_path(&PathBuilder::from_rect(r), &paint, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            Kind::Infinite { ray } => {
                let (Some(base), Some(dir)) = (pts.first(), pts.get(1)) else { continue };
                let far = (vis.width() + vis.height()) * 2.0 + base.dist(vis.center());
                let a = if ray { *base } else { *base - *dir * far };
                let b = *base + *dir * far;
                let mut pb = PathBuilder::new();
                let (ax, ay) = view.to_screen(a);
                let (bx, by) = view.to_screen(b);
                pb.move_to(ax, ay);
                pb.line_to(bx, by);
                if let Some(path) = pb.finish() {
                    pm.stroke_path(&path, &paint, &Stroke { width: o.hairline, ..Default::default() }, Transform::identity(), None);
                }
            }
        }
    }
}

/// Render and encode as PNG.
pub fn render_png(list: &DisplayList, view: &View, o: &RasterOptions) -> Option<Vec<u8>> {
    render(list, view, o)?.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use cadcraft_doc::{Common, Drawing, EntityKind, Line, Space};
    use cadcraft_geom::Vec3;

    use super::*;

    /// The window (0,0)–(100,100) at one pixel per unit, on black.
    fn setup() -> (View, RasterOptions) {
        let view = View { center: Vec2::new(50.0, 50.0), scale: 1.0, width: 100, height: 100 };
        (view, RasterOptions { background: Rgb(0, 0, 0), hairline: 3.0, ..Default::default() })
    }

    fn list_with_line() -> DisplayList {
        let mut d = Drawing::new_metric();
        let line = Line { a: Vec3::new(0.0, 50.0, 0.0), b: Vec3::new(100.0, 50.0, 0.0) };
        d.add(&Space::Model, Common::default(), EntityKind::Line(line)).unwrap();
        crate::build(&d, &Space::Model, &crate::Options::default())
    }

    fn picture(pixels: &[[u8; 4]], width: u32, u: Vec2, v: Vec2, opacity: f32) -> RasterImage {
        let height = pixels.len() as u32 / width;
        RasterImage { rgba: pixels.concat(), width, height, insert: Vec2::ZERO, u, v, opacity }
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn an_image_is_drawn_under_the_lines() {
        let (view, o) = setup();
        let red = picture(&[RED; 4], 2, Vec2::new(50.0, 0.0), Vec2::new(0.0, 50.0), 1.0);
        let pm = render_with_images(&list_with_line(), &view, &o, &[red]).unwrap();
        let px = pm.pixel(25, 25).unwrap();
        assert!(px.red() > 200 && px.green() < 50 && px.blue() < 50, "{px:?}");
        let px = pm.pixel(50, 50).unwrap();
        assert!(px.green() > 200, "the line is over the picture: {px:?}");
    }

    #[test]
    fn image_rows_run_top_down() {
        let (view, o) = setup();
        let pic = picture(&[RED, BLUE], 1, Vec2::new(100.0, 0.0), Vec2::new(0.0, 50.0), 1.0);
        let pm = render_with_images(&DisplayList::default(), &view, &o, &[pic]).unwrap();
        // World (50,75) is screen (50,25); world (50,25) is screen (50,75).
        let top = pm.pixel(50, 25).unwrap();
        assert!(top.red() > 200 && top.blue() < 50, "{top:?}");
        let bottom = pm.pixel(50, 75).unwrap();
        assert!(bottom.blue() > 200 && bottom.red() < 50, "{bottom:?}");
    }

    #[test]
    fn a_faded_image_is_blended() {
        let (view, o) = setup();
        let red = picture(&[RED; 4], 2, Vec2::new(50.0, 0.0), Vec2::new(0.0, 50.0), 0.5);
        let pm = render_with_images(&DisplayList::default(), &view, &o, &[red]).unwrap();
        let r = pm.pixel(25, 25).unwrap().red();
        assert!((100..=160).contains(&r), "{r}");
    }
}
