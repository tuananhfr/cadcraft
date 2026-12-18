//! A SAFE text model (`.f2k`, or the `.$sf` SAFE saves beside its `.fdb`) opened as a Ubot box plan ("Mặt bằng bố trí
//! hộp Ubot"): the slabs, drop panels, stiff areas, openings, columns, walls and beams of the model, and the Ubot boxes
//! laid on every slab of type `Slab` clear of all the rest. The layout is computed, never guessed: the solid zones are
//! the model's own (its drop panels and stiff areas), the box is LPC's 520 × 520 lid at a 640 pitch (a 120 rib, LPC's
//! "Ø8 a640×640"), and the grid is centred on the slabs' box as UbotSlab's `place_boxes` centres it. What the reader
//! could not use is listed in the drawing's read notes, and the plan says it is a draft for the engineer to check.
//!
//! The tables are CSI's text database: `TABLE:  "NAME"` then rows of `Key=Value` (a value with spaces is quoted, a row
//! may continue on the next line after ` _`). Only the tables named here are read; the rest of the file is ignored.

use std::collections::{BTreeMap, HashMap};

use cadcraft_doc::geom::{PolyVertex, Vec2, Vec3};
use cadcraft_doc::{Block, Common, Drawing, Entity, EntityKind, HAlign, Insert, Layer, Line, LwPolyline, Space, Text, VAlign};

use crate::{IoError, Result};

/// The box: LPC's lid is 520 × 520 mm.
pub const BOX_MM: f64 = 520.0;
/// The grid pitch: box plus a 120 mm rib.
pub const PITCH_MM: f64 = 640.0;
/// The block the boxes are references to; LPC's TUB12/TUB34 swap UB-1 … UB-4 in place.
pub const BOX_BLOCK: &str = "UB-1";

const MAX_TEXT: usize = 64 << 20;
const MAX_ROWS: usize = 2_000_000;
const MAX_AREA_POINTS: usize = 20_000;
const MAX_BOXES: usize = 200_000;
/// How far a box's rib may overlap a slab edge or a solid zone and still count as touching it.
const TOUCH: f64 = 1.0;
/// A coordinate beyond 10 000 km is a wrong unit or a broken file.
const MAX_MM: f64 = 1.0e10;

const L_SLAB: &str = "UBOT-SAN";
const L_DROP: &str = "UBOT-MU-COT";
const L_STIFF: &str = "UBOT-VUNG-CUNG";
const L_HOLE: &str = "UBOT-LO-MO";
const L_COLUMN: &str = "UBOT-COT";
const L_WALL: &str = "UBOT-VACH";
const L_BEAM: &str = "UBOT-DAM";
const L_BOX: &str = "UBOT";
const L_NOTE: &str = "UBOT-GHI-CHU";

/// Whether `bytes` named `name` is a SAFE text model: by its extension, or by a SAFE program line and a point table.
pub fn is_safe_text(bytes: &[u8], name: &str) -> bool {
    let ext = crate::ext(name);
    if ext == "f2k" || ext == "$sf" {
        return true;
    }
    // A DXF never holds `TABLE:  "`; looking at the head first keeps other reads from scanning the whole file.
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    if !head.contains("TABLE:") {
        return false;
    }
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_TEXT)]);
    text.contains("TABLE:  \"OBJECT GEOMETRY - POINT COORDINATES\"") && text.contains("ProgramName=\"SAFE")
}

type Row = HashMap<String, String>;

/// The rows of every table, by table name.
fn tables(text: &str) -> Result<BTreeMap<String, Vec<Row>>> {
    let mut out: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut rows = 0usize;
    let mut pending = String::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        if let Some(stripped) = line.strip_suffix(" _") {
            pending.push_str(stripped);
            pending.push(' ');
            continue;
        }
        let whole = if pending.is_empty() { line.to_string() } else { std::mem::take(&mut pending) + line };
        let trimmed = whole.trim();
        if let Some(rest) = trimmed.strip_prefix("TABLE:") {
            let name = rest.trim().trim_matches('"').to_string();
            out.entry(name.clone()).or_default();
            current = Some(name);
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("END TABLE DATA") {
            continue;
        }
        let Some(name) = &current else { continue };
        let row = fields(trimmed);
        if row.is_empty() {
            continue;
        }
        rows += 1;
        if rows > MAX_ROWS {
            return Err(IoError::Format(format!("SAFE: more than {MAX_ROWS} table rows")));
        }
        out.entry(name.clone()).or_default().push(row);
    }
    Ok(out)
}

/// `Key=Value` pairs of one row; a quoted value keeps its spaces.
fn fields(line: &str) -> Row {
    let mut row = Row::new();
    let mut rest = line;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().rsplit(char::is_whitespace).next().unwrap_or("").to_string();
        let after = &rest[eq + 1..];
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            match quoted.find('"') {
                Some(end) => (&quoted[..end], &quoted[end + 1..]),
                None => (quoted, ""),
            }
        } else {
            let end = after.find(char::is_whitespace).unwrap_or(after.len());
            (&after[..end], &after[end..])
        };
        if !key.is_empty() {
            row.insert(key, value.to_string());
        }
        rest = next;
    }
    row
}

fn get<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.get(key).map(String::as_str)
}

fn num(row: &Row, key: &str) -> Option<f64> {
    get(row, key).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
}

/// Millimetres per model length unit, from `CurrUnits="lb, in, F"`.
fn unit_mm(t: &BTreeMap<String, Vec<Row>>) -> Result<(f64, String)> {
    let units = t.get("PROGRAM CONTROL").and_then(|rows| rows.first()).and_then(|r| get(r, "CurrUnits")).unwrap_or("").to_string();
    let length = units.split(',').nth(1).map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
    let mm = match length.as_str() {
        "mm" => 1.0,
        "cm" => 10.0,
        "m" => 1000.0,
        "in" => 25.4,
        "ft" => 304.8,
        _ => return Err(IoError::Format(format!("SAFE: the model's length unit is not known (CurrUnits=\"{units}\")"))),
    };
    Ok((mm, units))
}

type Poly = Vec<Vec2>;

#[derive(Default)]
struct Model {
    slabs: Vec<(Poly, String)>,
    drops: Vec<Poly>,
    stiff: Vec<Poly>,
    holes: Vec<Poly>,
    columns: Vec<Poly>,
    walls: Vec<Poly>,
    beams: Vec<Poly>,
    thickness: BTreeMap<String, f64>,
    notes: Vec<String>,
}

fn band(a: Vec2, b: Vec2, width: f64) -> Poly {
    let d = b - a;
    let len = d.len();
    if len.is_nan() || len <= 0.0 {
        return Vec::new();
    }
    let n = Vec2::new(-d.y / len, d.x / len) * (width / 2.0);
    vec![a + n, b + n, b - n, a - n]
}

fn model(t: &BTreeMap<String, Vec<Row>>) -> Result<Model> {
    let (mm, _) = unit_mm(t)?;
    let table = |name: &str| t.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let mut m = Model::default();
    let mut points: HashMap<String, Vec3> = HashMap::new();
    for r in table("OBJECT GEOMETRY - POINT COORDINATES") {
        let (Some(id), Some(x), Some(y)) = (get(r, "Point"), num(r, "GlobalX"), num(r, "GlobalY")) else { continue };
        let p = Vec3::new(x * mm, y * mm, num(r, "GlobalZ").unwrap_or(0.0) * mm);
        if p.x.abs() > MAX_MM || p.y.abs() > MAX_MM || p.z.abs() > MAX_MM {
            return Err(IoError::Format(format!("SAFE: point {id} is out of range")));
        }
        points.insert(id.to_string(), p);
    }
    if points.is_empty() {
        return Err(IoError::Format("SAFE: the model has no points (OBJECT GEOMETRY - POINT COORDINATES)".into()));
    }
    // An area's points may run over several rows of the same area.
    let mut areas: Vec<(String, Vec<String>)> = Vec::new();
    for r in table("OBJECT GEOMETRY - AREAS 01 - GENERAL") {
        let Some(id) = get(r, "Area") else { continue };
        let mut ids: Vec<(usize, String)> =
            r.iter().filter_map(|(k, v)| k.strip_prefix("Point").and_then(|n| n.parse::<usize>().ok()).map(|n| (n, v.clone()))).collect();
        ids.sort();
        match areas.last_mut() {
            Some((last, list)) if last == id => list.extend(ids.into_iter().map(|(_, v)| v)),
            _ => areas.push((id.to_string(), ids.into_iter().map(|(_, v)| v).collect())),
        }
        if areas.last().is_some_and(|(_, l)| l.len() > MAX_AREA_POINTS) {
            return Err(IoError::Format(format!("SAFE: area {id} has more than {MAX_AREA_POINTS} points")));
        }
    }
    let kind: HashMap<&str, &str> = table("SLAB PROPERTIES 01 - GENERAL").iter().filter_map(|r| Some((get(r, "Slab")?, get(r, "Type")?))).collect();
    for r in table("SLAB PROPERTIES 02 - SOLID SLABS") {
        if let (Some(s), Some(th)) = (get(r, "Slab"), num(r, "Thickness")) {
            m.thickness.insert(s.to_string(), th * mm);
        }
    }
    let assigned: HashMap<&str, (&str, &str)> = table("SLAB PROPERTY ASSIGNMENTS")
        .iter()
        .filter_map(|r| Some((get(r, "Area")?, (get(r, "SlabProp").unwrap_or("None"), get(r, "OpeningType").unwrap_or("None")))))
        .collect();
    let wall_thick: HashMap<&str, f64> = table("WALL PROPERTIES").iter().filter_map(|r| Some((get(r, "Wall")?, num(r, "Thickness")? * mm))).collect();
    let walls: HashMap<&str, &str> = table("WALL PROPERTY ASSIGNMENTS").iter().filter_map(|r| Some((get(r, "Area")?, get(r, "WallProp")?))).collect();
    let mut missing_points = 0usize;
    for (id, ids) in &areas {
        let pts: Vec<Vec3> = ids.iter().filter_map(|p| points.get(p).copied()).collect();
        if pts.len() != ids.len() {
            missing_points += 1;
            continue;
        }
        if let Some(prop) = walls.get(id.as_str()) {
            // A wall is a vertical area: its two plan points, as thick as its property.
            let mut plan: Vec<Vec2> = Vec::new();
            for p in &pts {
                let q = Vec2::new(p.x, p.y);
                if plan.iter().all(|o| o.dist(q) > 1.0) {
                    plan.push(q);
                }
            }
            match (plan.as_slice(), wall_thick.get(prop)) {
                ([a, b], Some(w)) => m.walls.push(band(*a, *b, *w)),
                _ => m.notes.push(format!("vách {id} không đọc được hình chiếu bằng, không vẽ")),
            }
            continue;
        }
        let poly: Poly = pts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
        if poly.len() < 3 {
            continue;
        }
        let (prop, opening) = assigned.get(id.as_str()).copied().unwrap_or(("None", "None"));
        if opening != "None" {
            m.holes.push(poly);
            continue;
        }
        match kind.get(prop).copied() {
            Some("Slab") => m.slabs.push((poly, prop.to_string())),
            Some("Drop") => m.drops.push(poly),
            Some("Stiff") => m.stiff.push(poly),
            // Mats, footings and areas with no slab property get no boxes; drawn as solid concrete.
            Some(_) => m.stiff.push(poly),
            None => m.notes.push(format!("ô sàn {id} không có thuộc tính sàn ({prop}), coi là bê tông đặc")),
        }
    }
    if missing_points > 0 {
        m.notes.push(format!("{missing_points} ô sàn/vách tham chiếu điểm không có trong mô hình, bỏ qua"));
    }
    let lines: HashMap<&str, (&str, &str)> = table("OBJECT GEOMETRY - LINES 01 - GENERAL")
        .iter()
        .filter_map(|r| Some((get(r, "Line")?, (get(r, "PointI")?, get(r, "PointJ")?))))
        .collect();
    let plan = |id: &str| -> Option<(Vec2, Vec2)> {
        let (i, j) = lines.get(id)?;
        let (a, b) = (points.get(*i)?, points.get(*j)?);
        Some((Vec2::new(a.x, a.y), Vec2::new(b.x, b.y)))
    };
    let mut widths: HashMap<&str, f64> = HashMap::new();
    for r in table("BEAM PROPERTIES 02 - RECTANGULAR BEAM") {
        if let Some(b) = get(r, "Beam") {
            let w = num(r, "WidthTop").unwrap_or(0.0).max(num(r, "WidthBot").unwrap_or(0.0)) * mm;
            widths.insert(b, w);
        }
    }
    let mut unknown_beams = 0usize;
    for r in table("BEAM PROPERTY ASSIGNMENTS") {
        let (Some(id), Some(prop)) = (get(r, "Line"), get(r, "BeamProp")) else { continue };
        let Some((a, b)) = plan(id) else { continue };
        let w = widths.get(prop).copied().filter(|w| *w > 0.0).unwrap_or_else(|| {
            unknown_beams += 1;
            0.0
        });
        let poly = band(a, b, w);
        if !poly.is_empty() {
            m.beams.push(poly);
        }
    }
    if unknown_beams > 0 {
        m.notes.push(format!("{unknown_beams} dầm không phải tiết diện chữ nhật: vẽ theo trục, chưa trừ bề rộng"));
    }
    let mut sections: HashMap<&str, (f64, f64)> = HashMap::new();
    for r in table("COLUMN PROPERTIES 02 - RECTANGULAR") {
        if let (Some(c), Some(d2), Some(d3)) = (get(r, "Column"), num(r, "SecDim2"), num(r, "SecDim3")) {
            sections.insert(c, (d2 * mm, d3 * mm));
        }
    }
    let mut round: HashMap<&str, f64> = HashMap::new();
    for r in table("COLUMN PROPERTIES 03 - CIRCULAR") {
        if let (Some(c), Some(d)) = (get(r, "Column"), num(r, "Diameter")) {
            round.insert(c, d * mm);
        }
    }
    let angle: HashMap<&str, f64> = table("COLUMN LOCAL AXES").iter().filter_map(|r| Some((get(r, "Line")?, num(r, "Angle")?))).collect();
    let mut unknown_columns = 0usize;
    for r in table("COLUMN PROPERTY ASSIGNMENTS") {
        let (Some(id), Some(prop)) = (get(r, "Line"), get(r, "ColProp")) else { continue };
        let Some((at, _)) = plan(id) else { continue };
        if let Some((d2, d3)) = sections.get(prop) {
            let a = angle.get(id).copied().unwrap_or(0.0).to_radians();
            let (c, s) = (a.cos(), a.sin());
            let corners = [(-d2 / 2.0, -d3 / 2.0), (d2 / 2.0, -d3 / 2.0), (d2 / 2.0, d3 / 2.0), (-d2 / 2.0, d3 / 2.0)];
            m.columns.push(corners.iter().map(|(u, v)| Vec2::new(at.x + u * c - v * s, at.y + u * s + v * c)).collect());
        } else if let Some(d) = round.get(prop) {
            m.columns.push(
                (0..24)
                    .map(|i| {
                        at + Vec2::new(
                            d / 2.0 * (i as f64 * std::f64::consts::TAU / 24.0).cos(),
                            d / 2.0 * (i as f64 * std::f64::consts::TAU / 24.0).sin(),
                        )
                    })
                    .collect(),
            );
        } else {
            unknown_columns += 1;
        }
    }
    if unknown_columns > 0 {
        m.notes.push(format!("{unknown_columns} cột có tiết diện chưa đọc được, không vẽ"));
    }
    if m.slabs.is_empty() {
        return Err(IoError::Format("SAFE: the model has no slab of type Slab to lay Ubot boxes on".into()));
    }
    Ok(m)
}

type Rect = (f64, f64, f64, f64);

fn bbox(p: &[Vec2]) -> Rect {
    p.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |(a, b, c, d), q| (a.min(q.x), b.min(q.y), c.max(q.x), d.max(q.y)))
}

/// The polygon's edges, the closing one included.
fn edges(poly: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    poly.iter().copied().zip(poly.iter().copied().cycle().skip(1))
}

fn inside_poly(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    for (a, b) in edges(poly) {
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

fn cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    o(a, b, c) * o(a, b, d) < 0.0 && o(c, d, a) * o(c, d, b) < 0.0
}

fn corners(r: Rect) -> [Vec2; 4] {
    [Vec2::new(r.0, r.1), Vec2::new(r.2, r.1), Vec2::new(r.2, r.3), Vec2::new(r.0, r.3)]
}

fn edges_cross(r: Rect, poly: &[Vec2]) -> bool {
    let c = corners(r);
    edges(&c).any(|(a, b)| edges(poly).any(|(p, q)| cross(a, b, p, q)))
}

fn rect_inside(r: Rect, poly: &[Vec2]) -> bool {
    corners(r).iter().all(|p| inside_poly(*p, poly))
        && !edges_cross(r, poly)
        && !poly.iter().any(|p| p.x > r.0 && p.x < r.2 && p.y > r.1 && p.y < r.3)
}

fn rect_hits(r: Rect, poly: &[Vec2], b: Rect) -> bool {
    if b.0 >= r.2 || b.2 <= r.0 || b.1 >= r.3 || b.3 <= r.1 {
        return false;
    }
    corners(r).iter().any(|p| inside_poly(*p, poly)) || poly.iter().any(|p| p.x > r.0 && p.x < r.2 && p.y > r.1 && p.y < r.3) || edges_cross(r, poly)
}

/// The boxes laid on the model: their lower-left corners, and how many on each slab property.
struct Layout {
    boxes: Vec<Vec2>,
    per_slab: BTreeMap<String, usize>,
}

fn layout(m: &Model) -> Result<Layout> {
    let rib = PITCH_MM - BOX_MM;
    let all: Vec<Vec2> = m.slabs.iter().flat_map(|(p, _)| p.iter().copied()).collect();
    let (x0, y0, x1, y1) = bbox(&all);
    let along = |a: f64, b: f64| -> Vec<f64> {
        let n = ((b - a) / PITCH_MM + 1e-9).floor().max(0.0);
        let start = a + (b - a - n * PITCH_MM) / 2.0 + rib / 2.0;
        (0..n as usize).map(|i| start + i as f64 * PITCH_MM).collect()
    };
    let (xs, ys) = (along(x0, x1), along(y0, y1));
    if xs.len().saturating_mul(ys.len()) > MAX_BOXES {
        return Err(IoError::Format(format!("SAFE: more than {MAX_BOXES} box places; check the model's units")));
    }
    let obstacles: Vec<(&Poly, Rect)> = m
        .drops
        .iter()
        .chain(&m.stiff)
        .chain(&m.holes)
        .chain(&m.columns)
        .chain(&m.walls)
        .chain(&m.beams)
        .filter(|p| p.len() >= 3)
        .map(|p| (p, bbox(p)))
        .collect();
    let mut boxes = Vec::new();
    let mut per_slab: BTreeMap<String, usize> = BTreeMap::new();
    for &y in &ys {
        for &x in &xs {
            // The box with half a rib round it: concrete stays between a box and anything solid.
            // Less a millimetre, so a rib that just reaches a slab edge or a drop panel counts as clear of it.
            let grown = (x - rib / 2.0 + TOUCH, y - rib / 2.0 + TOUCH, x + BOX_MM + rib / 2.0 - TOUCH, y + BOX_MM + rib / 2.0 - TOUCH);
            let Some((_, prop)) = m.slabs.iter().find(|(p, _)| rect_inside(grown, p)) else { continue };
            if obstacles.iter().any(|(p, b)| rect_hits(grown, p, *b)) {
                continue;
            }
            boxes.push(Vec2::new(x, y));
            *per_slab.entry(prop.clone()).or_default() += 1;
        }
    }
    Ok(Layout { boxes, per_slab })
}

fn poly_entity(points: &[Vec2]) -> EntityKind {
    EntityKind::LwPolyline(LwPolyline {
        vertices: points.iter().map(|p| PolyVertex::new(*p)).collect(),
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    })
}

fn text(at: Vec2, height: f64, value: String) -> EntityKind {
    EntityKind::Text(Text {
        insert: Vec3::new(at.x, at.y, 0.0),
        align_pt: None,
        height,
        value,
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::Left,
        valign: VAlign::Baseline,
    })
}

fn add(d: &mut Drawing, layer: &str, kind: EntityKind) -> Result<()> {
    let common = Common { layer: layer.into(), ..Common::default() };
    d.add(&Space::Model, common, kind).map(|_| ()).map_err(|e| IoError::Format(e.to_string()))
}

/// Read a SAFE text model as a Ubot box plan.
pub fn read(bytes: &[u8], name: &str) -> Result<Drawing> {
    if bytes.len() > MAX_TEXT {
        return Err(IoError::Format(format!("SAFE: the file is larger than {} MiB", MAX_TEXT >> 20)));
    }
    let source = String::from_utf8_lossy(bytes);
    let t = tables(&source)?;
    let program = t.get("PROGRAM CONTROL").and_then(|r| r.first()).and_then(|r| get(r, "ProgramName")).unwrap_or("");
    if !program.to_ascii_uppercase().starts_with("SAFE") {
        return Err(IoError::Format(format!("not a SAFE text model (ProgramName=\"{program}\")")));
    }
    let (_, units) = unit_mm(&t)?;
    let m = model(&t)?;
    let lay = layout(&m)?;
    let mut d = Drawing::new_metric();
    for (layer, color) in [(L_SLAB, 7), (L_DROP, 3), (L_STIFF, 1), (L_HOLE, 6), (L_COLUMN, 2), (L_WALL, 5), (L_BEAM, 4), (L_BOX, 8), (L_NOTE, 7)] {
        if !d.layers.iter().any(|l| l.name == layer) {
            d.layers.push(Layer { name: layer.into(), color: cadcraft_doc::color::Color::Index(color), ..Layer::default() });
        }
    }
    // UB-1 as LPC draws it: the 520 lid with 20 mm chamfers, its base point the middle of its top edge.
    let half = BOX_MM / 2.0;
    let c = 20.0;
    let outline = [
        Vec2::new(-half + c, 0.0),
        Vec2::new(half - c, 0.0),
        Vec2::new(half, -c),
        Vec2::new(half, -BOX_MM + c),
        Vec2::new(half - c, -BOX_MM),
        Vec2::new(-half + c, -BOX_MM),
        Vec2::new(-half, -BOX_MM + c),
        Vec2::new(-half, -c),
    ];
    let mut block = Block::new(BOX_BLOCK);
    let h = d.new_handle();
    block.entities.push(Entity { handle: h, common: Common { layer: "0".into(), ..Common::default() }, kind: poly_entity(&outline) });
    d.blocks.insert(BOX_BLOCK.into(), std::sync::Arc::new(block));
    for (p, _) in &m.slabs {
        add(&mut d, L_SLAB, poly_entity(p))?;
    }
    for p in &m.drops {
        add(&mut d, L_DROP, poly_entity(p))?;
    }
    for p in &m.stiff {
        add(&mut d, L_STIFF, poly_entity(p))?;
    }
    for p in &m.holes {
        add(&mut d, L_HOLE, poly_entity(p))?;
        let (a, b, c, e) = bbox(p);
        add(&mut d, L_HOLE, EntityKind::Line(Line { a: Vec3::new(a, b, 0.0), b: Vec3::new(c, e, 0.0) }))?;
        add(&mut d, L_HOLE, EntityKind::Line(Line { a: Vec3::new(a, e, 0.0), b: Vec3::new(c, b, 0.0) }))?;
    }
    for p in &m.columns {
        add(&mut d, L_COLUMN, poly_entity(p))?;
    }
    for p in &m.walls {
        add(&mut d, L_WALL, poly_entity(p))?;
    }
    for p in &m.beams {
        add(&mut d, L_BEAM, poly_entity(p))?;
    }
    for b in &lay.boxes {
        let insert = Insert {
            block: BOX_BLOCK.into(),
            insert: Vec3::new(b.x + half, b.y + BOX_MM, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        add(&mut d, L_BOX, EntityKind::Insert(insert))?;
    }
    let all: Vec<Vec2> = m.slabs.iter().flat_map(|(p, _)| p.iter().copied()).collect();
    let (_, _, x1, y1) = bbox(&all);
    // Only the file's own name: a path on this PC never goes into a drawing that is shared.
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = std::path::Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut lines = vec![
        (400.0, format!("MẶT BẰNG BỐ TRÍ HỘP UBOT – {stem}")),
        (250.0, format!("Nguồn: {file} ({program}, đơn vị {units}), bố trí tính tự động")),
        (250.0, format!("Hộp {BOX_MM:.0}×{BOX_MM:.0} mm, bước {PITCH_MM:.0} mm (sườn {:.0} mm)", PITCH_MM - BOX_MM)),
    ];
    for (prop, n) in &lay.per_slab {
        let th = m.thickness.get(prop).map(|t| format!(" dày {t:.0} mm")).unwrap_or_default();
        lines.push((250.0, format!("Sàn {prop}{th}: {n} hộp")));
    }
    lines.push((250.0, format!("Tổng: {} hộp", lay.boxes.len())));
    lines.push((
        250.0,
        format!(
            "Vùng đặc theo mô hình: {} mũ cột, {} vùng cứng, {} lỗ mở, {} cột, {} vách, {} dầm",
            m.drops.len(),
            m.stiff.len(),
            m.holes.len(),
            m.columns.len(),
            m.walls.len(),
            m.beams.len()
        ),
    ));
    lines.push((250.0, "BẢN NHÁP: kỹ sư kiểm vị trí hộp, vùng đặc và sườn biên trước khi phát hành.".into()));
    let mut y = y1;
    for (height, value) in lines {
        y -= height * 1.8;
        add(&mut d, L_NOTE, text(Vec2::new(x1 + 2000.0, y), height, value))?;
    }
    d.read_notes = m.notes.iter().map(|n| format!("SAFE: {n}")).collect();
    Ok(d)
}

#[cfg(test)]
mod tests;
