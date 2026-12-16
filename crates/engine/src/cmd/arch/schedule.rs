//! The `schedule` op (contract S-C3): a TABLE listing the tagged doors and windows by mark, with
//! their size and count and an empty spec column (design §4.5). Member, water and electrical
//! schedules of calculation rows are `calc_schedule`'s.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{EntityKind, HAlign, Handle, TableStyle, Text, VAlign};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::ops::{Schedule, ScheduleKind};
use super::standard::ScheduleEntry;
use super::symbol::{self, SymbolKind};
use super::{Build, Ctx, Role, calc_schedule, invalid, opening, place, tag, units, wall};
use crate::Result;
use crate::cmd::table::{make_table, style_in};

const TITLE: &str = "BẢNG THỐNG KÊ CỬA";
const HEADER: [&str; 4] = ["KÝ HIỆU", "KÍCH THƯỚC", "SỐ LƯỢNG", "QUY CÁCH"];

/// The mark of the rows that list unmarked openings.
const UNMARKED: &str = "—";

/// The narrowest column on paper, in mm; the spec column, left for the designer to fill, is wider.
const MIN_COLUMN_MM: f64 = 12.0;
const SPEC_COLUMN_MM: f64 = 30.0;

/// A tagged opening as a schedule lists it.
struct Listed {
    /// Doors (and marked doorways) come before windows.
    section: u8,
    mark: Option<String>,
    size: String,
}

impl Build for Schedule {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        if self.kind.of_rows() {
            return calc_schedule::build(self, cx);
        }
        let given = [("plan", self.plan.is_some()), ("replace", self.replace), ("source", self.source.is_some()), ("rows", self.rows.is_some())];
        if let Some((field, _)) = given.iter().find(|(_, set)| *set) {
            return Err(invalid(format!("`{field}` goes with kind members, water or electrical")));
        }
        let at = self.at.point("at")?;
        let id = symbol::claim(cx, self.id.as_deref())?;
        let listed = listed(cx, self.kind);
        if listed.is_empty() {
            let what = match self.kind {
                ScheduleKind::Door => "door",
                ScheduleKind::Window => "window",
                _ => "opening",
            };
            return Err(invalid(format!("there is no tagged {what} to list")));
        }
        let rows = rows(cx, listed);
        let entry = cx.standard.and_then(|s| match self.kind {
            ScheduleKind::Door => s.schedules.door.as_ref(),
            ScheduleKind::Window => s.schedules.window.as_ref(),
            ScheduleKind::All => s.schedules.all.as_ref(),
            ScheduleKind::Members | ScheduleKind::Water | ScheduleKind::Electrical | ScheduleKind::Flatslab => None,
        });
        let (title, header) = match entry {
            Some(ScheduleEntry { title, header }) => (title.clone(), header.to_vec()),
            None => (TITLE.to_string(), HEADER.map(str::to_string).to_vec()),
        };
        let height = cx.scale.size(cx.standard.and_then(|s| s.text_mm.text).unwrap_or(units::TEXT_MM));
        let base = style_in(cx.doc);
        // The table is drawn at `height` by scaling its style, as the TABLE command's SCALE does.
        let k = height / base.text_height;
        let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
        let scaled = TableStyle { text_height: height, margin: base.margin * k, ..base.clone() };
        let mut table = make_table(&scaled, at, rows.len(), HEADER.len(), None, None, Some(&title), Some(header.clone()), &rows);
        table.text_height = height;
        table.col_widths = widths(cx, &base, k, &title, &header, &rows);
        let h = cx.add(Role::Table, EntityKind::Table(table))?;
        symbol::mark(cx, SymbolKind::Schedule, &id, &[h])?;
        cx.doc.modify_entity(h, |e| tag::set_field(&mut e.common, "lists", json!(self.kind.name())))?;
        cx.id = Some(id);
        Ok(vec![h])
    }
}

/// The still-placed tagged openings of `kind`, once each. A doorway is listed only when marked,
/// since its tag makes it a door of the schedule.
fn listed(cx: &Ctx, kind: ScheduleKind) -> Vec<Listed> {
    let walls = wall::shapes(cx.doc);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (_, data) in opening::members(cx.doc, &walls) {
        let Some(id) = data.get("id").and_then(Value::as_str) else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let mark = data.get("mark").and_then(Value::as_str).map(str::to_string);
        let section = match (data.get("type").and_then(Value::as_str), kind) {
            (Some("door"), ScheduleKind::Door | ScheduleKind::All) => 0,
            (Some("gap"), ScheduleKind::Door | ScheduleKind::All) if mark.is_some() => 0,
            (Some("window"), ScheduleKind::Window | ScheduleKind::All) => 1,
            _ => continue,
        };
        out.push(Listed { section, mark, size: opening::size_text(&data, cx.scale.u) });
    }
    out
}

/// The schedule's rows (mark, size, count, empty spec): by section, marks in natural order, then
/// the unmarked openings by size under [`UNMARKED`].
fn rows(cx: &mut Ctx, listed: Vec<Listed>) -> Vec<Vec<String>> {
    let mut marked: BTreeMap<u8, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    let mut unmarked: BTreeMap<u8, BTreeMap<String, usize>> = BTreeMap::new();
    let mut without_mark = 0;
    for l in listed {
        match l.mark {
            Some(mark) => marked.entry(l.section).or_default().entry(mark).or_default().push(l.size),
            None => {
                without_mark += 1;
                *unmarked.entry(l.section).or_default().entry(l.size).or_default() += 1;
            }
        }
    }
    let mut rows = Vec::new();
    for section in [0, 1] {
        let mut marks: Vec<(String, Vec<String>)> = marked.remove(&section).unwrap_or_default().into_iter().collect();
        marks.sort_by(|a, b| natural(&a.0, &b.0));
        for (mark, sizes) in marks {
            let mut distinct: Vec<&String> = sizes.iter().collect::<BTreeSet<_>>().into_iter().collect();
            distinct.sort_by(|a, b| natural(a, b));
            let size = distinct.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
            if distinct.len() > 1 {
                cx.warn("MARK_SIZES_DIFFER", format!("openings marked {mark} have different sizes: {size}"));
            }
            rows.push(vec![mark, size, sizes.len().to_string(), String::new()]);
        }
        let mut sizes: Vec<(String, usize)> = unmarked.remove(&section).unwrap_or_default().into_iter().collect();
        sizes.sort_by(|a, b| natural(&a.0, &b.0));
        rows.extend(sizes.into_iter().map(|(size, n)| vec![UNMARKED.to_string(), size, n.to_string(), String::new()]));
    }
    if without_mark > 0 {
        cx.warn("UNMARKED_OPENINGS", format!("{without_mark} openings have no mark; they are listed under {UNMARKED}"));
    }
    rows
}

/// Column widths that hold every cell's text and the title, as the table's cell styles (`style`
/// scaled by `k`) draw them.
fn widths(cx: &Ctx, style: &TableStyle, k: f64, title: &str, header: &[String], rows: &[Vec<String>]) -> Vec<f64> {
    let measure = |cell_style: &str, value: &str| -> f64 {
        let cs = style.cell_style(cell_style);
        let height = cs.text_height * k;
        let t = Text {
            insert: Vec2::ZERO.to3(0.0),
            align_pt: None,
            height,
            value: value.to_string(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: cs.text_style.clone(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        let b = place::text_box(cx.doc, &t);
        let wide = if b.is_empty() { value.chars().count() as f64 * 0.7 * height } else { b.width() };
        wide + 2.0 * cs.margin_h * k
    };
    let mut widths: Vec<f64> = (0..HEADER.len())
        .map(|c| {
            let least = cx.scale.size(if c + 1 == HEADER.len() { SPEC_COLUMN_MM } else { MIN_COLUMN_MM });
            let head = header.get(c).map_or(0.0, |h| measure("Header", h));
            rows.iter().filter_map(|r| r.get(c)).map(|v| measure("Data", v)).fold(head.max(least), f64::max)
        })
        .collect();
    // A title wider than the columns widens them all alike.
    let short = measure("Title", title) - widths.iter().sum::<f64>();
    if short > 0.0 {
        let each = short / widths.len() as f64;
        widths.iter_mut().for_each(|w| *w += each);
    }
    widths
}

/// Marks in natural order: runs of digits compare as numbers, so D2 comes before D10.
pub(crate) fn natural(a: &str, b: &str) -> Ordering {
    let (x, y) = (runs(a), runs(b));
    for ((x_digits, x_run), (y_digits, y_run)) in x.iter().zip(&y) {
        let order = if *x_digits && *y_digits {
            let (p, q) = (x_run.trim_start_matches('0'), y_run.trim_start_matches('0'));
            p.len().cmp(&q.len()).then_with(|| p.cmp(q))
        } else {
            x_run.cmp(y_run)
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

/// `s` cut into runs of ASCII digits and runs of anything else.
fn runs(s: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut current: Option<bool> = None;
    for (i, c) in s.char_indices() {
        let digit = c.is_ascii_digit();
        if let Some(was) = current
            && was != digit
        {
            out.push((was, &s[start..i]));
            start = i;
        }
        current = Some(digit);
    }
    if let Some(was) = current {
        out.push((was, &s[start..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::natural;

    #[test]
    fn marks_compare_naturally() {
        let mut marks = vec!["D10", "S1", "D2", "D1", "D02a", "D2a"];
        marks.sort_by(|a, b| natural(a, b));
        assert_eq!(marks, ["D1", "D2", "D02a", "D2a", "D10", "S1"]);
    }
}
