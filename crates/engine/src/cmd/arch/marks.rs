//! The `level`, `north_arrow`, `view_title`, `section_mark`, `elevation_mark` and `detail_mark`
//! ops (contract S-C3): drafting symbols placed where the caller asks, as the standard's block or
//! a built-in drawing (design §4.5).

use std::f64::consts::FRAC_PI_2;

use cadcraft_doc::{Circle, EntityKind, HAlign, Handle, Hatch, HatchLoop, Text, VAlign};
use cadcraft_geom::{PolyVertex, Vec2};

use super::joins::line;
use super::ops::{DetailMark, ElevationMark, Level, Look, NorthArrow, SectionMark, ViewTitle};
use super::symbol::{self, SymbolKind};
use super::text::{label, single_line};
use super::{Build, Ctx, LIMIT, Role, invalid, place, positive, units};
use crate::Result;
use crate::cmd::standard::parse_scale;

/// Built-in sizes on paper, in mm: a level's triangle side and leader, the north arrow's circle,
/// a view number's circle and the circle of a section head, elevation marker or detail callout
/// across, the length and width of their arrows, and the space between a symbol's lines and its
/// texts.
const LEVEL_TRIANGLE_MM: f64 = 3.0;
const LEVEL_LEADER_MM: f64 = 12.0;
const NORTH_MM: f64 = 15.0;
const VIEW_NUMBER_MM: f64 = 10.0;
const BUBBLE_MM: f64 = 10.0;
const ARROW_MM: f64 = 4.0;
const ARROW_WIDTH_MM: f64 = 6.0;
const GAP_MM: f64 = 1.0;

const MAX_LEVEL_NAME: usize = 60;
const MAX_TITLE: usize = 120;
const MAX_NUMBER: usize = 8;
const MAX_REF: usize = 16;
const MAX_MARK_LABEL: usize = 8;
const MAX_SHEET: usize = 16;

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
        let id = symbol::claim(cx, self.id.as_deref())?;
        let made = level_mark(cx, at, &value, name)?;
        symbol::mark(cx, SymbolKind::Level, &id, &made)?;
        cx.id = Some(id);
        Ok(made)
    }
}

/// A level mark with its tip on `at`: the standard's level block, else the built-in triangle
/// with `value` and `name` on its leader. Left untagged, for the caller to tag.
pub(crate) fn level_mark(cx: &mut Ctx, at: Vec2, value: &str, name: Option<&str>) -> Result<Vec<Handle>> {
    // An absent name blanks the block's attribute rather than leaving its default floor name.
    let fields = [("value", value.to_string()), ("name", name.unwrap_or_default().to_string())];
    let builtin = |cx: &mut Ctx| -> Result<Vec<Handle>> {
        let (paper, height) = (cx.scale.size(1.0), tag_height(cx));
        let (half, rise, gap) = (LEVEL_TRIANGLE_MM / 2.0 * paper, LEVEL_TRIANGLE_MM * 3f64.sqrt() / 2.0 * paper, GAP_MM * paper);
        // The triangle hangs from the leader with its tip on the level; the texts sit past it.
        let top = at.y + rise;
        let x = at.x + half + gap;
        let value = label(cx, Vec2::new(x, top + gap), value, height, HAlign::Left, VAlign::Baseline);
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
    symbol::draw(cx, SymbolKind::Level, at, 0.0, &fields, builtin)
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
        let scale = view_title_scale(cx, &n);
        let id = symbol::claim(cx, self.id.as_deref())?;
        let made = view_title(cx, at, title, number, &scale, reference)?;
        symbol::mark(cx, SymbolKind::ViewTitle, &id, &made)?;
        cx.id = Some(id);
        Ok(made)
    }
}

/// The scale line of a view title at 1:`n`, in the standard's format when it gives one.
pub(crate) fn view_title_scale(cx: &Ctx, n: &str) -> String {
    cx.standard.and_then(|s| s.formats.view_title_scale.as_deref()).unwrap_or(VIEW_TITLE_SCALE).replace("{n}", n)
}

/// A view title from its left end `at`: the standard's block, else the built-in number circle,
/// title on its underline and scale line under it. Left untagged, for the caller to tag.
pub(crate) fn view_title(cx: &mut Ctx, at: Vec2, title: &str, number: Option<&str>, scale: &str, reference: Option<&str>) -> Result<Vec<Handle>> {
    let fields = [
        ("number", number.unwrap_or_default().to_string()),
        ("title", title.to_string()),
        ("scale", scale.to_string()),
        ("ref", reference.unwrap_or_default().to_string()),
    ];
    let builtin = |cx: &mut Ctx| -> Result<Vec<Handle>> {
        let (paper, small) = (cx.scale.size(1.0), tag_height(cx));
        let big = title_height(cx);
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
        let scale = label(cx, Vec2::new(x, at.y - gap), scale, small, HAlign::Left, VAlign::Top);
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
    symbol::draw(cx, SymbolKind::ViewTitle, at, 0.0, &fields, builtin)
}

/// How wide a built-in view title writes `title`, so a caller can centre it.
pub(crate) fn view_title_width(cx: &mut Ctx, title: &str) -> f64 {
    let height = title_height(cx);
    let t = single_line(cx.doc, cx.styles, Vec2::ZERO, title, height, HAlign::Left, VAlign::Baseline);
    width(cx, &t)
}

fn title_height(cx: &Ctx) -> f64 {
    cx.scale.size(cx.standard.and_then(|s| s.text_mm.title).unwrap_or(units::TITLE_MM))
}

impl Build for SectionMark {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let (from, to) = (self.from.point("from")?, self.to.point("to")?);
        if from.near(to, 1e-6 * (1.0 + from.x.abs().max(from.y.abs()))) {
            return Err(invalid("`from` and `to` must differ"));
        }
        let label = one_line("label", &self.label, MAX_MARK_LABEL)?;
        let sheet = optional("sheet", self.sheet.as_deref(), MAX_SHEET)?;
        let along = (to - from).normalized();
        let look = if self.look == Look::Left { along.perp() } else { -along.perp() };
        let id = symbol::claim(cx, self.id.as_deref())?;
        let mut made = vec![cx.add(Role::Symbol, line(from, to))?];
        for (end, out) in [(from, -along), (to, along)] {
            made.extend(section_head_mark(cx, end, out, look, label, sheet)?);
        }
        symbol::mark(cx, SymbolKind::SectionHead, &id, &made)?;
        cx.id = Some(id);
        Ok(made)
    }
}

impl Build for ElevationMark {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let l = &self.labels;
        let directions = [
            ("up", &l.up, Vec2::new(0.0, 1.0)),
            ("down", &l.down, Vec2::new(0.0, -1.0)),
            ("left", &l.left, Vec2::new(-1.0, 0.0)),
            ("right", &l.right, Vec2::new(1.0, 0.0)),
        ];
        let mut given = Vec::new();
        for (field, text, dir) in directions {
            if let Some(text) = text {
                given.push((field, one_line(&format!("labels.{field}"), text, MAX_MARK_LABEL)?, dir));
            }
        }
        if given.is_empty() {
            return Err(invalid("`labels` needs at least one of up, down, left, right"));
        }
        let sheet = optional("sheet", self.sheet.as_deref(), MAX_SHEET)?;
        let mut fields: Vec<(&str, String)> = directions
            .iter()
            .map(|(field, _, _)| (*field, given.iter().find(|g| g.0 == *field).map_or(String::new(), |g| g.1.to_string())))
            .collect();
        fields.push(("sheet", sheet.unwrap_or_default().to_string()));
        let builtin = |cx: &mut Ctx| -> Result<Vec<Handle>> {
            let (paper, height) = (cx.scale.size(1.0), tag_height(cx));
            let r = BUBBLE_MM / 2.0 * paper;
            let mut made = vec![cx.add(Role::Symbol, EntityKind::Circle(Circle { center: at.to3(0.0), radius: r }))?];
            for (_, text, dir) in &given {
                made.push(cx.add(Role::Symbol, arrow(at + *dir * r, *dir, paper))?);
                let t = fitted(cx, at + *dir * (r * 0.5), text, height, VAlign::Middle, r);
                made.push(cx.add(Role::Symbol, EntityKind::Text(t))?);
            }
            // The sheet goes under the marker, past a down arrow.
            if let Some(sheet) = sheet {
                let below = r + if l.down.is_some() { ARROW_MM * paper } else { 0.0 } + GAP_MM * paper;
                let t = label(cx, at - Vec2::new(0.0, below), sheet, height, HAlign::Center, VAlign::Top);
                made.push(cx.add(Role::Symbol, EntityKind::Text(t))?);
            }
            Ok(made)
        };
        let (id, made) = symbol::place(cx, SymbolKind::Elevation, at, 0.0, &fields, self.id.as_deref(), builtin)?;
        cx.id = Some(id);
        Ok(made)
    }
}

impl Build for DetailMark {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let label = one_line("label", &self.label, MAX_MARK_LABEL)?;
        let sheet = optional("sheet", self.sheet.as_deref(), MAX_SHEET)?;
        let around = self
            .around
            .as_ref()
            .map(|a| Ok::<_, crate::EngineError>((a.center.point("around.center")?, positive("around.radius", a.radius)?)))
            .transpose()?;
        let fields = [("label", label.to_string()), ("sheet", sheet.unwrap_or_default().to_string())];
        let id = symbol::claim(cx, self.id.as_deref())?;
        let r = BUBBLE_MM / 2.0 * cx.scale.size(1.0);
        let mut made = symbol::draw(cx, SymbolKind::Detail, at, 0.0, &fields, |cx| bubble(cx, at, r, label, sheet))?;
        if let Some((centre, radius)) = around {
            made.push(cx.add(Role::Symbol, EntityKind::Circle(Circle { center: centre.to3(0.0), radius }))?);
            // The leader stops at the built-in callout's edge, also for a standard block.
            let apart = at.dist(centre);
            if apart > radius + r {
                let toward = (at - centre) / apart;
                made.push(cx.add(Role::Symbol, line(centre + toward * radius, at - toward * r))?);
            }
        }
        symbol::mark(cx, SymbolKind::Detail, &id, &made)?;
        cx.id = Some(id);
        Ok(made)
    }
}

/// One head of a section mark at the cut line's `end`, `out` pointing away from the cut: the
/// standard's head block turned to `look`, else the built-in one. Left untagged.
pub(crate) fn section_head_mark(cx: &mut Ctx, end: Vec2, out: Vec2, look: Vec2, label: &str, sheet: Option<&str>) -> Result<Vec<Handle>> {
    let fields = [("label", label.to_string()), ("sheet", sheet.unwrap_or_default().to_string())];
    // A head block is drawn with its arrow up; its base point is the end of the cut line.
    let rotation = look.angle() - FRAC_PI_2;
    symbol::draw(cx, SymbolKind::SectionHead, end, rotation, &fields, |cx| section_head(cx, end, out, look, label, sheet))
}

/// A built-in section head past `end` along `out`: the callout circle with a solid arrow toward
/// `look`.
fn section_head(cx: &mut Ctx, end: Vec2, out: Vec2, look: Vec2, label: &str, sheet: Option<&str>) -> Result<Vec<Handle>> {
    let paper = cx.scale.size(1.0);
    let r = BUBBLE_MM / 2.0 * paper;
    let centre = end + out * r;
    let mut made = bubble(cx, centre, r, label, sheet)?;
    made.push(cx.add(Role::Symbol, arrow(centre + look * r, look, paper))?);
    Ok(made)
}

/// A circle of radius `r` round `label`, split by a line over `sheet` when there is one.
fn bubble(cx: &mut Ctx, centre: Vec2, r: f64, label: &str, sheet: Option<&str>) -> Result<Vec<Handle>> {
    let height = tag_height(cx);
    let mut made = vec![cx.add(Role::Symbol, EntityKind::Circle(Circle { center: centre.to3(0.0), radius: r }))?];
    let Some(sheet) = sheet else {
        let t = fitted(cx, centre, label, height, VAlign::Middle, 1.8 * r);
        made.push(cx.add(Role::Symbol, EntityKind::Text(t))?);
        return Ok(made);
    };
    let half_gap = GAP_MM * cx.scale.size(1.0) / 2.0;
    // The chord where a text's far edge meets the circle bounds its width.
    let room = 2.0 * (r * r - (half_gap + height).powi(2)).max(0.0).sqrt();
    made.push(cx.add(Role::Symbol, line(centre - Vec2::new(r, 0.0), centre + Vec2::new(r, 0.0)))?);
    let over = fitted(cx, centre + Vec2::new(0.0, half_gap), label, height, VAlign::Bottom, room);
    let under = fitted(cx, centre - Vec2::new(0.0, half_gap), sheet, height, VAlign::Top, room);
    made.push(cx.add(Role::Symbol, EntityKind::Text(over))?);
    made.push(cx.add(Role::Symbol, EntityKind::Text(under))?);
    Ok(made)
}

/// A solid arrow standing on `base`, pointing along `dir`.
fn arrow(base: Vec2, dir: Vec2, paper: f64) -> EntityKind {
    let side = dir.perp() * (ARROW_WIDTH_MM / 2.0 * paper);
    solid(&[base + dir * (ARROW_MM * paper), base + side, base - side])
}

/// A text centred on `at`, narrowed to fit `room` across.
fn fitted(cx: &mut Ctx, at: Vec2, value: &str, height: f64, v: VAlign, room: f64) -> Text {
    let mut t = label(cx, at, value, height, HAlign::Center, v);
    let wide = width(cx, &t);
    if wide > room && room > 0.0 {
        t.width_factor = room / wide;
    }
    t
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
