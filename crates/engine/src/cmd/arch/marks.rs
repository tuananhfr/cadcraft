//! The `level`, `north_arrow` and `view_title` ops (contract S-C3): drafting symbols placed where
//! the caller asks, as the standard's block or a built-in drawing (design §4.5).

use cadcraft_doc::{Circle, EntityKind, HAlign, Handle, Hatch, HatchLoop, Text, VAlign};
use cadcraft_geom::{PolyVertex, Vec2};

use super::joins::line;
use super::ops::{Level, NorthArrow, ViewTitle};
use super::symbol::{self, SymbolKind};
use super::text::label;
use super::{Build, Ctx, LIMIT, Role, invalid, place, units};
use crate::Result;
use crate::cmd::standard::parse_scale;

/// Built-in sizes on paper, in mm: a level's triangle side and leader, the north arrow's circle
/// and a view number's circle across, and the space between a symbol's lines and its texts.
const LEVEL_TRIANGLE_MM: f64 = 3.0;
const LEVEL_LEADER_MM: f64 = 12.0;
const NORTH_MM: f64 = 15.0;
const VIEW_NUMBER_MM: f64 = 10.0;
const GAP_MM: f64 = 1.0;

const MAX_LEVEL_NAME: usize = 60;
const MAX_TITLE: usize = 120;
const MAX_NUMBER: usize = 8;
const MAX_REF: usize = 16;

/// The scale line under a view title when the standard gives no format.
const VIEW_TITLE_SCALE: &str = "TỈ LỆ 1:{n}";

/// A level in metres as a level mark writes it: three decimals, `±0.000` within half a
/// millimetre of zero, `+` above it.
pub fn level_text(value_mm: f64) -> String {
    // Whole millimetres, so the decimals are exact and never round to a negative zero.
    let mm = value_mm.round();
    if mm.is_nan() || mm.abs() < 1.0 {
        return "±0.000".into();
    }
    let whole = mm.abs() as u64;
    let sign = if mm > 0.0 { '+' } else { '-' };
    format!("{sign}{}.{:03}", whole / 1000, whole % 1000)
}

impl Build for Level {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        if !(self.value.is_finite() && self.value.abs() <= LIMIT) {
            return Err(invalid(format!("`value` must be a number within ±{LIMIT:e}")));
        }
        let name = self.name.as_deref().map(|n| one_line("name", n, MAX_LEVEL_NAME)).transpose()?;
        let value = level_text(self.value / cx.scale.u);
        // An absent name blanks the block's attribute rather than leaving its default floor name.
        let fields = [("value", value.clone()), ("name", name.unwrap_or_default().to_string())];
        let builtin = |cx: &mut Ctx| -> Result<Vec<Handle>> {
            let (paper, height) = (cx.scale.size(1.0), tag_height(cx));
            let (half, rise, gap) = (LEVEL_TRIANGLE_MM / 2.0 * paper, LEVEL_TRIANGLE_MM * 3f64.sqrt() / 2.0 * paper, GAP_MM * paper);
            // The triangle hangs from the leader with its tip on the level; the texts sit past it.
            let top = at.y + rise;
            let x = at.x + half + gap;
            let value = label(cx, Vec2::new(x, top + gap), &value, height, HAlign::Left, VAlign::Baseline);
            let name = name.map(|n| label(cx, Vec2::new(x, top - gap), n, height, HAlign::Left, VAlign::Top));
            let widest = std::iter::once(&value).chain(name.as_ref()).map(|t| width(cx, t)).fold(0.0, f64::max);
            let end = (at.x - half + LEVEL_LEADER_MM * paper).max(x + widest);
            let mut made = vec![
                cx.add(Role::Symbol, solid(&[at, at + Vec2::new(half, rise), at + Vec2::new(-half, rise)]))?,
                cx.add(Role::Symbol, line(Vec2::new(at.x - half, top), Vec2::new(end, top)))?,
                cx.add(Role::Symbol, EntityKind::Text(value))?,
            ];
            if let Some(name) = name {
                made.push(cx.add(Role::Symbol, EntityKind::Text(name))?);
            }
            Ok(made)
        };
        let (id, made) = symbol::place(cx, SymbolKind::Level, at, 0.0, &fields, self.id.as_deref(), builtin)?;
        cx.id = Some(id);
        Ok(made)
    }
}

impl Build for NorthArrow {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let degrees = self.angle.unwrap_or(90.0);
        if !(degrees.is_finite() && degrees.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a finite number of degrees"));
        }
        let north = Vec2::from_angle(degrees.to_radians());
        let builtin = |cx: &mut Ctx| -> Result<Vec<Handle>> {
            let (paper, height) = (cx.scale.size(1.0), tag_height(cx));
            let r = NORTH_MM / 2.0 * paper;
            let side = north.perp();
            let (tip, tail) = (at + north * r, at - north * (r * 0.6));
            let arrow = [tip, tail + side * (r * 0.4), at - north * (r * 0.25), tail - side * (r * 0.4)];
            let n = label(cx, tip + north * (GAP_MM * paper + height * 0.5), "N", height, HAlign::Center, VAlign::Middle);
            Ok(vec![
                cx.add(Role::Symbol, EntityKind::Circle(Circle { center: at.to3(0.0), radius: r }))?,
                cx.add(Role::Symbol, solid(&arrow))?,
                cx.add(Role::Symbol, EntityKind::Text(n))?,
            ])
        };
        // A north block is drawn pointing up.
        let rotation = (degrees - 90.0).to_radians();
        let (id, made) = symbol::place(cx, SymbolKind::North, at, rotation, &[], self.id.as_deref(), builtin)?;
        cx.id = Some(id);
        Ok(made)
    }
}

impl Build for ViewTitle {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let title = one_line("title", &self.title, MAX_TITLE)?;
        let number = optional("number", self.number.as_deref(), MAX_NUMBER)?;
        let reference = optional("ref", self.reference.as_deref(), MAX_REF)?;
        let n = match self.scale.as_deref() {
            Some(text) => parse_scale(text).ok_or_else(|| invalid("`scale` must be \"1:N\" with N from 1 to 100000"))?.to_string(),
            None => cx.scale.n_text(),
        };
        let scale = cx.standard.and_then(|s| s.formats.view_title_scale.as_deref()).unwrap_or(VIEW_TITLE_SCALE).replace("{n}", &n);
        let fields = [
            ("number", number.unwrap_or_default().to_string()),
            ("title", title.to_string()),
            ("scale", scale.clone()),
            ("ref", reference.unwrap_or_default().to_string()),
        ];
        let builtin = |cx: &mut Ctx| -> Result<Vec<Handle>> {
            let (paper, small) = (cx.scale.size(1.0), tag_height(cx));
            let big = cx.scale.size(cx.standard.and_then(|s| s.text_mm.title).unwrap_or(units::TITLE_MM));
            let gap = GAP_MM * paper;
            let mut made = Vec::new();
            let mut x = at.x;
            if let Some(number) = number {
                let r = VIEW_NUMBER_MM / 2.0 * paper;
                let centre = at + Vec2::new(r, 0.0);
                made.push(cx.add(Role::Symbol, EntityKind::Circle(Circle { center: centre.to3(0.0), radius: r }))?);
                let t = label(cx, centre, number, small, HAlign::Center, VAlign::Middle);
                made.push(cx.add(Role::Symbol, EntityKind::Text(t))?);
                x += 2.0 * (r + gap);
            }
            // The title stands on the underline, the scale and the reference hang under it.
            let title = label(cx, Vec2::new(x, at.y + gap), title, big, HAlign::Left, VAlign::Baseline);
            let scale = label(cx, Vec2::new(x, at.y - gap), &scale, small, HAlign::Left, VAlign::Top);
            let mut length = width(cx, &title).max(width(cx, &scale));
            let reference = reference.map(|r| label(cx, Vec2::new(x, at.y - gap), r, small, HAlign::Right, VAlign::Top));
            if let Some(mut r) = reference {
                length = length.max(width(cx, &scale) + 3.0 * gap + width(cx, &r));
                let end = Vec2::new(x + length, at.y - gap).to3(0.0);
                (r.insert, r.align_pt) = (end, Some(end));
                made.push(cx.add(Role::Symbol, EntityKind::Text(r))?);
            }
            made.push(cx.add(Role::Symbol, line(Vec2::new(x, at.y), Vec2::new(x + length, at.y)))?);
            made.push(cx.add(Role::Symbol, EntityKind::Text(title))?);
            made.push(cx.add(Role::Symbol, EntityKind::Text(scale))?);
            Ok(made)
        };
        let (id, made) = symbol::place(cx, SymbolKind::ViewTitle, at, 0.0, &fields, self.id.as_deref(), builtin)?;
        cx.id = Some(id);
        Ok(made)
    }
}

/// The height of a symbol's small texts: the standard's tag height on paper, else 2.5 mm.
fn tag_height(cx: &Ctx) -> f64 {
    cx.scale.size(cx.standard.and_then(|s| s.text_mm.tag).unwrap_or(units::TAG_MM))
}

/// How wide `t` is drawn; 0.7 of its height per character when its font cannot measure it.
fn width(cx: &Ctx, t: &Text) -> f64 {
    let b = place::text_box(cx.doc, t);
    if b.is_empty() { t.value.chars().count() as f64 * 0.7 * t.height } else { b.width() }
}

/// A solid fill of the polygon `corners`.
fn solid(corners: &[Vec2]) -> EntityKind {
    EntityKind::Hatch(Hatch {
        pattern: "SOLID".into(),
        solid: true,
        loops: vec![HatchLoop { vertices: corners.iter().copied().map(PolyVertex::new).collect(), outer: true, sources: Vec::new() }],
        scale: 1.0,
        angle: 0.0,
        associative: false,
        style: 0,
        elevation: 0.0,
        gradient: None,
        origin: Vec2::ZERO,
        background: None,
        pattern_lines: Vec::new(),
    })
}

fn one_line<'a>(field: &str, value: &'a str, max: usize) -> Result<&'a str> {
    if value.trim().is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(invalid(format!("`{field}` must be 1 to {max} characters on one line")));
    }
    Ok(value)
}

/// A short text that may be left out; a blank one counts as left out, as pi-core may send it.
fn optional<'a>(field: &str, value: Option<&'a str>, max: usize) -> Result<Option<&'a str>> {
    value.filter(|v| !v.trim().is_empty()).map(|v| one_line(field, v, max)).transpose()
}

#[cfg(test)]
mod tests {
    use super::level_text;

    #[test]
    fn levels_round_to_whole_millimetres() {
        assert_eq!(level_text(-0.4), "±0.000");
        assert_eq!(level_text(0.5), "+0.001");
        assert_eq!(level_text(-12345.6), "-12.346");
    }
}
