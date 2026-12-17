//! Schedules of UbotBuild calculation rows (design §5.2): the member, water or electrical table,
//! drawn as lines and texts so it looks the same in every viewer and export. Each key text is
//! tagged with its row, which members and runs on discipline plans read their sizes from; the
//! rows come only from pi-core's `cad_schedule`. A member table may instead hold the design
//! basis's sizes when UbotBuild has no member calculation; it then claims no check.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_doc::{BlockBounds, Drawing, Entity, EntityKind, HAlign, Handle, VAlign, entity_bounds_cached};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Map, Value, json};

use super::joins::line;
use super::ops::{Schedule, ScheduleKind, ScheduleRow, ScheduleSource, SourceSystem};
use super::plan::PlanRec;
use super::tag::{self, read_tag};
use super::text::{label, single_line};
use super::{Ctx, Role, beam, column, footing, invalid, place, plan, slab, units};
use crate::Result;

/// What every entity of the table but its key texts is tagged as.
pub(crate) const KIND: &str = "schedule";

/// What a row's key text is tagged as.
pub(crate) const ROW_KIND: &str = "schedule_row";

const MAX_ROWS: usize = 500;
const MAX_CHARS: usize = 200;

const TEXT_MM: f64 = 250.0;
const ROW_MM: f64 = 600.0;
const PAD_MM: f64 = 150.0;

/// The field of a count cell's tag naming the row it counts: a member table's number of members,
/// a flat-slab table's number of slab panels, recounted after every batch.
const COUNT_OF: &str = "count_of";

/// How far right of everything drawn the free spot an overlap error offers lies.
const FREE_GAP_MM: f64 = 2000.0;

/// Names an overlap error lists before counting the rest.
const NAMED: usize = 5;

/// What a basis row writes for a cell it does not have.
const NONE: &str = "—";

/// A row of a schedule as its key text's tag holds it.
#[derive(Clone, Debug)]
pub(crate) struct RowRec {
    pub cells: Map<String, Value>,
}

/// Draw the schedule `op` of calculation rows; the op is checked whole before anything is drawn.
pub(super) fn build(op: &Schedule, cx: &mut Ctx) -> Result<Vec<Handle>> {
    let kind = op.kind;
    let at = op.at.point("at")?;
    let (Some(source), Some(rows)) = (op.source.as_ref(), op.rows.as_ref()) else {
        return Err(invalid(format!("a {} schedule needs `source` and `rows`; cad_schedule sends them", kind.name())));
    };
    check_source(source, kind)?;
    let basis = source.system == SourceSystem::Basis;
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return Err(invalid(format!("`rows` needs 1 to {MAX_ROWS} rows")));
    }
    let mut keys = BTreeSet::new();
    let mut table = Vec::with_capacity(rows.len());
    for row in rows {
        if row.key.trim().is_empty() || row.key.chars().count() > MAX_CHARS || row.key.chars().any(char::is_control) {
            return Err(invalid(format!("a row `key` must be 1 to {MAX_CHARS} characters on one line")));
        }
        if !keys.insert(row.key.as_str()) {
            return Err(invalid(format!("row key `{}` is given twice", row.key)));
        }
        if let Some((cell, _)) = row.cells.iter().find(|(_, v)| text_of(v).is_some_and(|t| t.chars().count() > MAX_CHARS)) {
            return Err(invalid(format!("row `{}`: `{cell}` is longer than {MAX_CHARS} characters", row.key)));
        }
        table.push(cells(cx.doc, kind, row, basis)?);
    }
    let on_plan = plan::plan_for(cx.doc, op.plan.as_deref(), at)?;
    let on = on_plan.as_ref().map(|p| p.id.clone());

    let mut taken = tag::ids(cx.doc, KIND);
    if op.replace
        && let Some(id) = op.id.as_deref()
        && taken.remove(id)
    {
        erase(cx.doc, id);
    }
    let id = tag::new_id(op.id.as_deref(), "bt", &taken, KIND)?;
    let data = json!({"id": id, "kind_of": kind.name(), "plan": on, "source": source});
    let row_tags: Vec<Value> =
        rows.iter().map(|r| json!({"schedule": id, "table": kind.name(), "key": r.key, "row": r.cells, "ok": r.ok, "plan": on})).collect();
    let layout = layout(cx, kind, &table, source);
    check_clear(cx.doc, kind, at, &layout.extent(at), on_plan.as_ref())?;
    let made = draw(cx, at, &layout, &table, source, &data, &row_tags)?;
    cx.id = Some(id);
    Ok(made)
}

/// The rows of the schedules of `table` in the drawing, by key; a key in two schedules reads from
/// the one drawn later.
pub(crate) fn rows(doc: &Drawing, table: ScheduleKind) -> BTreeMap<String, RowRec> {
    collect(doc, table, None)
}

/// The rows of the schedules of `table` drawn for plan `plan`, by key, as [`rows`] reads them.
pub(crate) fn rows_of_plan(doc: &Drawing, table: ScheduleKind, plan: &str) -> BTreeMap<String, RowRec> {
    collect(doc, table, Some(plan))
}

fn collect(doc: &Drawing, table: ScheduleKind, plan: Option<&str>) -> BTreeMap<String, RowRec> {
    let mut out = BTreeMap::new();
    for e in doc.model.iter() {
        if !matches!(e.kind, EntityKind::Text(_)) {
            continue;
        }
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        if kind != ROW_KIND || data.get("table").and_then(Value::as_str) != Some(table.name()) {
            continue;
        }
        if plan.is_some_and(|p| data.get("plan").and_then(Value::as_str) != Some(p)) {
            continue;
        }
        let (Some(key), Some(Value::Object(cells))) = (data.get("key").and_then(Value::as_str), data.get("row")) else {
            continue;
        };
        out.insert(key.to_string(), RowRec { cells: cells.clone() });
    }
    out
}

fn check_source(source: &ScheduleSource, kind: ScheduleKind) -> Result<()> {
    let basis = source.system == SourceSystem::Basis;
    if basis && kind != ScheduleKind::Members {
        return Err(invalid(format!("a {} schedule needs UbotBuild rows", kind.name())));
    }
    // A basis has no UbotBuild project behind it.
    if !basis && source.project_id == 0 {
        return Err(invalid("`source.project_id` must be 1 or more"));
    }
    if source.jobs.is_empty() {
        return Err(invalid("`source.jobs` needs at least one job"));
    }
    if source.jobs.iter().chain(&source.calculation_ids).any(|j| j.chars().count() > MAX_CHARS) {
        return Err(invalid(format!("`source` holds a job or calculation id longer than {MAX_CHARS} characters")));
    }
    Ok(())
}

/// The texts of `row`'s cells under its kind's header, checked against the cells that kind needs;
/// a `basis` row needs only its member and sizes.
fn cells(doc: &Drawing, kind: ScheduleKind, row: &ScheduleRow, basis: bool) -> Result<Vec<String>> {
    let key = row.key.as_str();
    let text = |cell: &str| -> Result<String> {
        row.cells.get(cell).and_then(text_of).filter(|t| !t.trim().is_empty()).ok_or_else(|| invalid(format!("row `{key}` needs `{cell}`")))
    };
    let optional = |cell: &str| row.cells.get(cell).and_then(text_of).unwrap_or_default();
    let length = |cell: &str| -> Result<String> {
        let v = row.cells.get(cell).filter(|v| !v.is_null()).ok_or_else(|| invalid(format!("row `{key}` needs `{cell}`")))?;
        match length_of(v) {
            Some(mm) => Ok(mm_text(mm)),
            None => Err(invalid(format!("row `{key}`: `{cell}` must be a length in mm above 0"))),
        }
    };
    match kind {
        ScheduleKind::Members => {
            let member = text("member")?;
            let (name, section) = match member.as_str() {
                "column" if row.cells.get("d").is_some_and(|v| !v.is_null()) => ("Cột", format!("Ø{}", length("d")?)),
                "column" => ("Cột", format!("{}x{}", length("b")?, length("h")?)),
                "beam" => ("Dầm", format!("{}x{}", length("b")?, length("h")?)),
                "footing" => ("Móng", format!("{}x{}x{}", length("B")?, length("L")?, length("H")?)),
                _ => return Err(invalid(format!("row `{key}`: `member` must be column, beam or footing"))),
            };
            let (concrete, rebar, check) = if basis {
                let or_none = |cell: &str| Some(optional(cell)).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| NONE.to_string());
                (or_none("concrete"), or_none("rebar"), NONE)
            } else {
                text("element")?;
                text("module")?;
                (text("concrete")?, text("rebar")?, if row.ok { "ĐẠT" } else { "KHÔNG ĐẠT" })
            };
            let count = count(doc, &member, key);
            Ok(vec![key.to_string(), name.to_string(), section, concrete, rebar, count.to_string(), check.to_string()])
        }
        ScheduleKind::Water => {
            let system = match text("system")?.as_str() {
                "cold" => "Cấp nước lạnh",
                "hot" => "Cấp nước nóng",
                "drain" => "Thoát nước",
                "vent" => "Thông hơi",
                _ => return Err(invalid(format!("row `{key}`: `system` must be cold, hot, drain or vent"))),
            };
            Ok(vec![key.to_string(), system.to_string(), text("label")?, optional("note")])
        }
        ScheduleKind::Electrical => {
            let system = match text("system")?.as_str() {
                "lighting" => "Chiếu sáng",
                "power" => "Ổ cắm, động lực",
                _ => return Err(invalid(format!("row `{key}`: `system` must be lighting or power"))),
            };
            Ok(vec![key.to_string(), system.to_string(), text("label")?, optional("points"), optional("note")])
        }
        ScheduleKind::Flatslab => {
            let width = match row.cells.get("width").filter(|v| !v.is_null()) {
                Some(_) => length("width")?,
                None => NONE.to_string(),
            };
            let slabs = slab::slabs(doc).iter().filter(|s| s.mark.as_deref() == Some(key)).count();
            Ok(vec![
                key.to_string(),
                length("h")?,
                width,
                text("top")?,
                text("bottom")?,
                text("check_top")?,
                text("check_bottom")?,
                slabs.to_string(),
            ])
        }
        ScheduleKind::Door | ScheduleKind::Window | ScheduleKind::All => Err(invalid("a door or window schedule has no rows")),
    }
}

/// How many members of `member` kind in the drawing carry `mark`.
fn count(doc: &Drawing, member: &str, mark: &str) -> usize {
    let marked = |m: &Option<String>| m.as_deref() == Some(mark);
    match member {
        "column" => column::columns(doc).iter().filter(|c| marked(&c.mark)).count(),
        "beam" => beam::beams(doc).iter().filter(|b| marked(&b.mark)).count(),
        "footing" => footing::footings(doc).iter().filter(|f| f.mark == mark).count(),
        _ => 0,
    }
}

/// A cell as text: a string as given, a number as written.
fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A length cell in mm, a number or a numeric text, above 0.
pub(crate) fn length_of(v: &Value) -> Option<f64> {
    let mm = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    (mm.is_finite() && mm > 0.0 && mm <= super::LIMIT).then_some(mm)
}

/// A length in mm as a schedule writes it: whole millimetres without decimals.
pub(crate) fn mm_text(mm: f64) -> String {
    if (mm - mm.round()).abs() < 1e-9 { format!("{}", mm.round()) } else { format!("{mm}") }
}

fn title(kind: ScheduleKind) -> &'static str {
    match kind {
        ScheduleKind::Water => "BẢNG THỐNG KÊ CẤP THOÁT NƯỚC",
        ScheduleKind::Electrical => "BẢNG THỐNG KÊ ĐIỆN",
        ScheduleKind::Flatslab => "BẢNG CỐT THÉP DẢI SÀN PHẲNG",
        _ => "BẢNG THỐNG KÊ CẤU KIỆN",
    }
}

fn header(kind: ScheduleKind) -> &'static [&'static str] {
    match kind {
        ScheduleKind::Water => &["KÝ HIỆU", "HỆ", "ĐƯỜNG ỐNG", "GHI CHÚ"],
        ScheduleKind::Electrical => &["KÝ HIỆU", "MẠCH", "DÂY / CB", "SỐ ĐIỂM", "GHI CHÚ"],
        ScheduleKind::Flatslab => &["DẢI", "h (mm)", "BỀ RỘNG (mm)", "THÉP TRÊN", "THÉP DƯỚI", "KIỂM TRA TRÊN", "KIỂM TRA DƯỚI", "SỐ Ô SÀN"],
        _ => &["KÝ HIỆU", "CẤU KIỆN", "TIẾT DIỆN (mm)", "BÊ TÔNG", "CỐT THÉP", "SỐ LƯỢNG", "KIỂM TRA"],
    }
}

/// The note under the table: where the rows come from and whether an engineer checked them.
fn note(source: &ScheduleSource) -> String {
    let jobs = source.jobs.join(", ");
    if source.system == SourceSystem::Basis {
        format!("Kích thước từ cơ sở thiết kế {jobs}; chưa có kết quả tính, CHƯA được kỹ sư kiểm.")
    } else if source.reviewed {
        format!("Số liệu từ UbotBuild job {jobs}; đã được kỹ sư kiểm.")
    } else {
        format!("Số liệu từ UbotBuild job {jobs}; tính bằng máy, CHƯA được kỹ sư kiểm.")
    }
}

/// A table's column widths and sizes, measured before it is drawn.
struct Layout {
    kind: ScheduleKind,
    widths: Vec<f64>,
    total: f64,
    height: f64,
    row_h: f64,
    pad: f64,
    lines: usize,
    /// The note's box with its top-left corner at the origin.
    note: Bounds2,
}

impl Layout {
    fn bottom(&self, at: Vec2) -> f64 {
        at.y - self.row_h * self.lines as f64
    }

    /// The box the table and its note take with the table's top-left corner at `at`.
    fn extent(&self, at: Vec2) -> Bounds2 {
        let corner = Vec2::new(at.x, self.bottom(at) - self.pad);
        let note = if self.note.is_empty() { self.note } else { Bounds2 { min: self.note.min + corner, max: self.note.max + corner } };
        Bounds2::new(at, Vec2::new(at.x + self.total, self.bottom(at))).union(&note)
    }
}

/// The columns of `table` under its kind's header and title, each as wide as its widest text.
fn layout(cx: &mut Ctx, kind: ScheduleKind, table: &[Vec<String>], source: &ScheduleSource) -> Layout {
    let mm = |cx: &Ctx, v: f64| units::mm(cx.doc, v);
    let (height, row_h, pad) = (mm(cx, TEXT_MM), mm(cx, ROW_MM), mm(cx, PAD_MM));
    let header = header(kind);
    let width_of = |cx: &mut Ctx, value: &str| {
        let t = label(cx, Vec2::ZERO, value, height, HAlign::Left, VAlign::Baseline);
        let b = place::text_box(cx.doc, &t);
        if b.is_empty() { value.chars().count() as f64 * 0.7 * height } else { b.width() }
    };
    let mut widths: Vec<f64> = Vec::with_capacity(header.len());
    for (c, head) in header.iter().enumerate() {
        let mut w = width_of(cx, head);
        for row in table {
            w = w.max(width_of(cx, &row[c]));
        }
        widths.push(w + 2.0 * pad);
    }
    // A title wider than the columns widens them all alike.
    let short = width_of(cx, title(kind)) + 2.0 * pad - widths.iter().sum::<f64>();
    if short > 0.0 {
        let each = short / widths.len() as f64;
        widths.iter_mut().for_each(|w| *w += each);
    }
    // Measured without `label`, which would warn a second time about the note's style.
    let note = single_line(cx.doc, cx.styles, Vec2::ZERO, &note(source), height, HAlign::Left, VAlign::Top);
    let note = place::text_box(cx.doc, &note);
    Layout { kind, total: widths.iter().sum(), widths, height, row_h, pad, lines: table.len() + 2, note }
}

/// Refuses a table whose box `extent` at `at` overlaps a plan or anything drawn, offering the
/// top-left corner right of everything drawn, level with the top of the table's plan `on`.
fn check_clear(doc: &Drawing, kind: ScheduleKind, at: Vec2, extent: &Bounds2, on: Option<&PlanRec>) -> Result<()> {
    let plans = plan::ordered(doc);
    let mut drawn = plans.iter().fold(Bounds2::EMPTY, |b, p| b.union(&p.extent));
    let hit_plans: Vec<&PlanRec> = plans.iter().filter(|p| overlaps(&p.extent, extent)).collect();
    let mut names: Vec<String> = hit_plans.iter().map(|p| format!("plan `{}`", p.id)).collect();
    let mut unnamed = 0;
    let mut blocks = BlockBounds::default();
    for e in doc.model.iter().filter(|e| doc.is_visible(e)) {
        let b = entity_bounds_cached(doc, e, 0, &mut blocks);
        drawn = drawn.union(&b);
        // A plan named already stands for what lies inside it.
        if !overlaps(&b, extent) || hit_plans.iter().any(|p| p.extent.contains_box(&b)) {
            continue;
        }
        match object_name(e) {
            Some(name) if !names.contains(&name) => names.push(name),
            Some(_) => {}
            None => unnamed += 1,
        }
    }
    if names.is_empty() && unnamed == 0 {
        return Ok(());
    }
    let rest = unnamed + names.len().saturating_sub(NAMED);
    names.truncate(NAMED);
    let mut what = names.join(", ");
    if rest > 0 {
        let and = if what.is_empty() { "" } else { " and " };
        what.push_str(&format!("{and}{rest} other object{}", if rest == 1 { "" } else { "s" }));
    }
    let top = on.map_or(drawn.max.y, |p| p.extent.max.y);
    let free = Vec2::new(drawn.max.x + units::mm(doc, FREE_GAP_MM), top);
    Err(invalid(format!(
        "the {} schedule is {} × {} and at [{}, {}] it overlaps {what}; put `at` at [{}, {}]",
        kind.name(),
        num(extent.width()),
        num(extent.height()),
        num(at.x),
        num(at.y),
        num(free.x),
        num(free.y)
    )))
}

/// How an overlap error names a tagged object: a schedule row by its table.
fn object_name(e: &Entity) -> Option<String> {
    let (kind, data) = read_tag(&e.common)?;
    let (kind, id) = if kind == ROW_KIND { (KIND, data.get("schedule")) } else { (kind.as_str(), data.get("id")) };
    Some(format!("{kind} `{}`", id?.as_str()?))
}

/// Whether two boxes share some area; touching edges do not count.
fn overlaps(a: &Bounds2, b: &Bounds2) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// A value for a message, to a thousandth, without a negative zero.
fn num(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0 + 0.0
}

/// The table from its top-left corner `at` as `layout` measured it: title, header and one row per
/// key, ruled, and the note under it. Key texts carry their row's tag, the rest `data`.
fn draw(
    cx: &mut Ctx,
    at: Vec2,
    layout: &Layout,
    table: &[Vec<String>],
    source: &ScheduleSource,
    data: &Value,
    row_tags: &[Value],
) -> Result<Vec<Handle>> {
    let Layout { kind, ref widths, total, height, row_h, pad, lines, .. } = *layout;
    let (header, title) = (header(kind), title(kind));
    let bottom = layout.bottom(at);
    let mut made = Vec::new();

    let mut rule = |cx: &mut Ctx, a: Vec2, b: Vec2| -> Result<()> {
        made.push(cx.add_tagged(Role::Table, line(a, b), KIND, data)?);
        Ok(())
    };
    for i in 0..=lines {
        let y = at.y - row_h * i as f64;
        rule(cx, Vec2::new(at.x, y), Vec2::new(at.x + total, y))?;
    }
    rule(cx, at, Vec2::new(at.x, bottom))?;
    rule(cx, Vec2::new(at.x + total, at.y), Vec2::new(at.x + total, bottom))?;
    let mut x = at.x;
    // Inner rules stop under the title, which spans the table.
    for w in &widths[..widths.len() - 1] {
        x += w;
        rule(cx, Vec2::new(x, at.y - row_h), Vec2::new(x, bottom))?;
    }

    let mut put = |cx: &mut Ctx, at: Vec2, value: &str, h: HAlign, v: VAlign, (kind, tag): (&str, &Value)| -> Result<()> {
        let t = label(cx, at, value, height, h, v);
        made.push(cx.add_tagged(Role::Table, EntityKind::Text(t), kind, tag)?);
        Ok(())
    };
    put(cx, Vec2::new(at.x + total / 2.0, at.y - row_h / 2.0), title, HAlign::Center, VAlign::Middle, (KIND, data))?;
    let head: Vec<String> = header.iter().map(|h| h.to_string()).collect();
    let rows = std::iter::once((&head, None)).chain(table.iter().zip(row_tags).map(|(r, t)| (r, Some(t))));
    for (i, (cells, row_tag)) in rows.enumerate() {
        let y = at.y - row_h * (i as f64 + 1.5);
        let mut x = at.x;
        for (c, value) in cells.iter().enumerate() {
            let centre = Vec2::new(x + widths[c] / 2.0, y);
            x += widths[c];
            if value.is_empty() {
                continue;
            }
            let counted = row_tag.filter(|_| Some(c) == count_column(kind)).map(|t| count_tag(data, t));
            let tag = match (c, row_tag, &counted) {
                (0, Some(t), _) => (ROW_KIND, t),
                (_, _, Some(count)) => (KIND, count),
                _ => (KIND, data),
            };
            put(cx, centre, value, HAlign::Center, VAlign::Middle, tag)?;
        }
    }
    put(cx, Vec2::new(at.x, bottom - pad), &note(source), HAlign::Left, VAlign::Top, (KIND, data))?;
    Ok(made)
}

/// The column of a table that counts what is drawn by its rows.
fn count_column(kind: ScheduleKind) -> Option<usize> {
    match kind {
        ScheduleKind::Members => Some(5),
        ScheduleKind::Flatslab => Some(7),
        _ => None,
    }
}

/// A count cell's tag: the table's, with the row it counts and, in a member table, the member kind.
fn count_tag(data: &Value, row_tag: &Value) -> Value {
    let mut tag = data.clone();
    tag[COUNT_OF] = row_tag["key"].clone();
    if let Some(member) = row_tag["row"].get("member") {
        tag["member"] = member.clone();
    }
    tag
}

/// The count cells whose number no longer matches the drawing, with the number they should
/// show: members or slab panels drawn, or erased, after the table.
pub(crate) fn recount(doc: &Drawing) -> Vec<(Handle, String)> {
    let mut slabs: Option<Vec<slab::SlabRec>> = None;
    let mut out = Vec::new();
    for e in doc.model.iter() {
        let EntityKind::Text(t) = &e.kind else { continue };
        let Some((kind, data)) = read_tag(&e.common) else { continue };
        let Some(key) = data.get(COUNT_OF).and_then(Value::as_str).filter(|_| kind == KIND) else { continue };
        let n = match data.get("kind_of").and_then(Value::as_str) {
            Some("flatslab") => slabs.get_or_insert_with(|| slab::slabs(doc)).iter().filter(|s| s.mark.as_deref() == Some(key)).count(),
            Some("members") => count(doc, data.get("member").and_then(Value::as_str).unwrap_or_default(), key),
            _ => continue,
        };
        let n = n.to_string();
        if t.value != n {
            out.push((e.handle, n));
        }
    }
    out
}

/// Remove schedule `id` and its rows.
fn erase(doc: &mut Drawing, id: &str) {
    let old: Vec<Handle> = doc
        .model
        .iter()
        .filter(|e| {
            read_tag(&e.common).is_some_and(|(kind, data)| {
                (kind == KIND && data.get("id").and_then(Value::as_str) == Some(id))
                    || (kind == ROW_KIND && data.get("schedule").and_then(Value::as_str) == Some(id))
            })
        })
        .map(|e| e.handle)
        .collect();
    for h in old {
        doc.remove_entity(h);
    }
}
