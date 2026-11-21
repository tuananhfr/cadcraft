//! The `text` op: one line of text, moved a little off texts already there.

use cadcraft_doc::{Drawing, EntityKind, HAlign, Handle, VAlign};
use cadcraft_geom::Vec2;

use super::ops::Text;
use super::styles::{self, Styles, VN_STYLE};
use super::{Build, Ctx, Role, invalid, place, positive, units};
use crate::Result;

/// Longest single-line text the op accepts.
const MAX_CHARS: usize = 500;

impl Build for Text {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let paper = cx.standard.and_then(|s| s.text_mm.text).unwrap_or(units::TEXT_MM);
        let height = positive("height", self.height.unwrap_or(cx.scale.size(paper)))?;
        let value = line("text", &self.text)?;
        let mut t = label(cx, at, value, height, HAlign::Left, VAlign::Baseline);
        let want = place::text_box(cx.doc, &t);
        let taken = cx.texts.near(cx.doc, want.expand(place::search_margin(height, place::TEXT_RINGS)));
        match place::free_offset(want, &taken, height, &|_| true, place::TEXT_RINGS) {
            Some(off) if off == Vec2::ZERO => {}
            Some(off) => {
                t.insert = (t.insert.xy() + off).to3(0.0);
                cx.warn("LABEL_MOVED", format!("text {value:?} was moved by [{}, {}] off a text already there", off.x, off.y));
            }
            None if !want.is_empty() => cx.warn("LABEL_CROWDED", format!("text {value:?} overlaps other texts and was left where asked")),
            None => {}
        }
        Ok(vec![cx.add(Role::Text, EntityKind::Text(t))?])
    }
}

/// [`single_line`] in the batch's text style; warns `TEXT_STYLE_FALLBACK` when that style cannot
/// write `value` and it went to `PICORE-VN`.
pub(crate) fn label(cx: &mut Ctx, at: Vec2, value: &str, height: f64, h: HAlign, v: VAlign) -> cadcraft_doc::Text {
    let t = single_line(cx.doc, cx.styles, at, value, height, h, v);
    if !t.style.eq_ignore_ascii_case(&cx.styles.text) {
        let message = format!("text {value:?} has letters style `{}` cannot write; it uses {VN_STYLE}", cx.styles.text);
        cx.warn("TEXT_STYLE_FALLBACK", message);
    }
    t
}

/// A single-line text in the style `styles` gives `value`, placed by `h`/`v` at `at`.
pub(crate) fn single_line(d: &mut Drawing, styles: &Styles, at: Vec2, value: &str, height: f64, h: HAlign, v: VAlign) -> cadcraft_doc::Text {
    let (mut style, stored) = styles.text(value);
    // A fallback may need PICORE-VN where the batch did not add it, or after a raw op removed it.
    if style.eq_ignore_ascii_case(VN_STYLE) {
        style = styles::ensure_vn(d);
    }
    let left = h == HAlign::Left && v == VAlign::Baseline;
    cadcraft_doc::Text {
        insert: at.to3(0.0),
        align_pt: if left { None } else { Some(at.to3(0.0)) },
        height,
        value: stored,
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style,
        halign: h,
        valign: v,
    }
}

/// `value` as one line of text: not blank, no line breaks or other control characters.
pub(crate) fn line<'a>(field: &str, value: &'a str) -> Result<&'a str> {
    if value.trim().is_empty() {
        return Err(invalid(format!("`{field}` must not be empty")));
    }
    if value.chars().any(char::is_control) {
        return Err(invalid(format!("`{field}` must be one line, without control characters")));
    }
    if value.chars().count() > MAX_CHARS {
        return Err(invalid(format!("`{field}` is longer than {MAX_CHARS} characters")));
    }
    Ok(value)
}
