//! DRAWING.DETECT: the walls and grid axes of a drawing `arch.apply` did not draw, read from the
//! user's layers, lines and labels, so pi-core can work on a customer's plan. Read-only.

mod axes;
pub(crate) mod columns;
mod layers;
mod pieces;
mod rooms;
mod walls;

use cadcraft_doc::Handle;
use cadcraft_geom::{Bounds2, Vec2};
use cadcraft_render::paper::insunits_mm;
use serde_json::{Map, Value, json};

pub(crate) use axes::{Axis, axes};
pub(crate) use layers::wall_layers;
pub(crate) use pieces::{Mass, Piece, Source, edited_walls, pieces};
pub(crate) use rooms::{Room, room_labels, rooms};
pub(crate) use walls::{Found, Gap, Hint, Tagged, tagged, units_per_mm, walls};

use crate::cmd::inquiry::budget::{Budget, READ_LIMIT};
use crate::cmd::inquiry::profile::units_name;
use crate::cmd::{CommandSpec, bad, point_value};
use crate::{Result, Session};

const ID: &str = "drawing.detect";

const PARAMS: &str = "{kinds?: [walls | axes | rooms | columns] (default walls, axes and rooms), units?: mm|cm|m|in|ft (read-only override when verified dimensions contradict INSUNITS; the drawing is not changed), window?: [[x0,y0],[x1,y1]] (crossing), \
                      layers?: [layer names] (the wall layers to read instead of those named for walls: WALL or TUONG, \
                      any case or accent), blocks?: bool (also inside block references), limit? (default 100, max 500 \
                      per list), cursor? (the previous page's next)} → {wallLayers: [names], walls: [{id (arch.apply's, \
                      else null), source: arch | rect | pair, layer, thickness, path: [[x,y],…] (centre line), gaps: [{at, \
                      width, hint: door | window | open}] (pieces merged across them), handles, nested}], masses: \
                      [{layer, bbox, area (m²), handles}] (closed wall outlines that are no rectangle), axes: [{id \
                      (arch.apply grid axes: grid id and label, e.g. g1:B; else null), label (the text or attribute of \
                      1-3 characters nearest past either end, within 1,500 mm; else null), a, b, layer, handle, nested}] \
                      (lines of 3,000 mm or more in a centre-line linetype, CENTER*, DASHDOT*, PHANTOM* or \
                      ACAD_ISO04W100-ACAD_ISO10W100, or on a layer named GRID, TRUC or AXIS; never HIDDEN* or DASHED*), \
                      rooms: [{id (arch.apply's, else null), name, at, area (m², holes taken out), areaText (the S=… or \
                      …m2 text in the same loop, else null), boundary}] (texts of 2 or more letters, no number, level mark \
                      or area, inside a closed loop of the wall layers' lines, closed across wall gaps and openings; else a \
                      room name, as labels lists them, alone in a closed polyline on any layer but the wall, axis and \
                      dimension layers, the outline its boundary and area), \
                      labels: [{text, at}] (with rooms: every text naming a room, P.NGỦ, PHÒNG, BẾP, WC, VỆ SINH, KHÁCH, ĂN, \
                      SẢNH, KHO, GARA, BAN CÔNG or LOGIA, any case or accent, loop or not; the tagged rooms' left out), \
                      columns: [{id (arch.apply's, else null), source: arch | outline | circle | hatch, shape: rect | round, at, \
                      size: [width along angle, depth] (a round column's diameter twice), sizeMm, angle (degrees, 0 to 90), layer, \
                      grid: [axis labels it stands on, letters first], fingerprint (its shape, place, size, angle and layer: \
                      unchanged while the column is), filled, duplicate (another outline lies on it), handles, nested}] (closed \
                      rectangles and circles 150 to 1,500 mm a side on a layer named COT, CỘT, COL, COLS or COLUMN, or covered \
                      by a solid fill on any layer or a patterned hatch on any layer but a wall's; solid fills of that size on a column layer; the columns arch.apply drew; sorted by place), \
                      spans: [{axis, from, to (grid points, else fingerprints), length, mm}] (centre to centre, neighbouring columns \
                      on each labelled axis), axisSpacing: [{from, to, length, mm}] (neighbouring parallel labelled axes), units, \
                      mmPerUnit, frame: world, geometryHash (of the columns and labelled axes: a plan made on this reading names it), \
                      next?, dropped?}: lists sorted by layer, then position; a page ends early before 20,000 bytes";

const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 500;

/// Room for the keys around the lists.
const FRAME: usize = 100;

pub(super) fn spec() -> CommandSpec {
    CommandSpec::new(ID, "Detect in Drawing", run).params(PARAMS).noundo()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Walls,
    Axes,
    Rooms,
    Columns,
}

struct Params {
    units: Option<(&'static str, i64)>,
    kinds: Vec<Kind>,
    window: Option<Bounds2>,
    layers: Option<Vec<String>>,
    blocks: bool,
    limit: usize,
    cursor: usize,
}

impl Params {
    fn parse(p: &Value) -> Result<Self> {
        let none = json!({});
        let p = if p.is_null() { &none } else { p };
        let Some(fields) = p.as_object() else { return Err(bad(ID, "the parameters must be an object")) };
        if let Some(k) = fields.keys().find(|k| !["kinds", "units", "window", "layers", "blocks", "limit", "cursor"].contains(&k.as_str())) {
            return Err(bad(ID, format!("unknown parameter `{k}`")));
        }
        let units = given(p, "units")
            .map(|v| match v.as_str() {
                Some("mm") => Ok(("mm", 4)),
                Some("cm") => Ok(("cm", 5)),
                Some("m") => Ok(("m", 6)),
                Some("in") => Ok(("in", 1)),
                Some("ft") => Ok(("ft", 2)),
                _ => Err(bad(ID, "`units` must be mm, cm, m, in or ft")),
            })
            .transpose()?;
        Ok(Params { units, kinds: kinds(p)?, window: window(p)?, layers: names(p)?, blocks: blocks(p)?, limit: limit(p)?, cursor: cursor(p)? })
    }
}

fn given<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    p.get(key).filter(|v| !v.is_null())
}

const KINDS_MESSAGE: &str = "`kinds` must be a list of walls, axes, rooms and columns";

fn kinds(p: &Value) -> Result<Vec<Kind>> {
    let Some(v) = given(p, "kinds") else { return Ok(vec![Kind::Walls, Kind::Axes, Kind::Rooms]) };
    let list = v.as_array().ok_or_else(|| bad(ID, KINDS_MESSAGE))?;
    list.iter()
        .map(|k| match k.as_str() {
            Some("walls") => Ok(Kind::Walls),
            Some("axes") => Ok(Kind::Axes),
            Some("rooms") => Ok(Kind::Rooms),
            Some("columns") => Ok(Kind::Columns),
            _ => Err(bad(ID, KINDS_MESSAGE)),
        })
        .collect()
}

fn window(p: &Value) -> Result<Option<Bounds2>> {
    given(p, "window")
        .map(|w| {
            let corners: Option<Vec<Vec2>> = w.as_array().filter(|a| a.len() == 2).and_then(|a| a.iter().map(point_value).collect());
            match corners.as_deref() {
                Some([a, b]) => Ok(Bounds2::new(*a, *b)),
                _ => Err(bad(ID, "`window` must be two corner points [[x0, y0], [x1, y1]]")),
            }
        })
        .transpose()
}

fn names(p: &Value) -> Result<Option<Vec<String>>> {
    given(p, "layers")
        .map(|v| {
            let list = v.as_array().ok_or_else(|| bad(ID, "`layers` must be a list of layer names"))?;
            list.iter().map(|n| n.as_str().map(str::to_string).ok_or_else(|| bad(ID, "`layers` must be a list of layer names"))).collect()
        })
        .transpose()
}

fn blocks(p: &Value) -> Result<bool> {
    given(p, "blocks").map_or(Ok(false), |v| v.as_bool().ok_or_else(|| bad(ID, "`blocks` must be true or false")))
}

fn limit(p: &Value) -> Result<usize> {
    given(p, "limit").map_or(Ok(DEFAULT_LIMIT), |v| {
        v.as_u64().map(|n| usize::try_from(n).unwrap_or(MAX_LIMIT).clamp(1, MAX_LIMIT)).ok_or_else(|| bad(ID, "`limit` must be a whole number"))
    })
}

fn cursor(p: &Value) -> Result<usize> {
    given(p, "cursor")
        .map_or(Ok(0), |v| v.as_str().and_then(|s| s.parse().ok()).ok_or_else(|| bad(ID, "`cursor` must be the `next` of a previous page")))
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let params = Params::parse(p)?;
    let original = s.doc()?;
    // Legacy millimetre plans often retain the imperial template's INSUNITS. Only an explicit,
    // verified override changes detection tolerances, on a copy; never rewrite the source header.
    let overridden = params.units.map(|(_, code)| {
        let mut copy = original.clone();
        copy.header.set_i64("INSUNITS", code);
        copy
    });
    let d = overridden.as_ref().unwrap_or(original);
    let mut page = Page::new(&params);
    if let Some((name, _)) = params.units {
        page.fixed("unitsOverride", json!(name));
    }
    let wanted = |k: Kind| params.kinds.contains(&k);
    let layers = if wanted(Kind::Walls) || wanted(Kind::Rooms) { wall_layers(d, params.layers.as_deref()) } else { Vec::new() };
    // Merged before the window cuts them, so a wall crossing its edge keeps its gaps.
    let (found, mut masses) = if layers.is_empty() { (Vec::new(), Vec::new()) } else { pieces(d, &layers, None, params.blocks) };
    let found = walls(found, d);
    if wanted(Kind::Walls) {
        let band = |path: &[Vec2], t: f64| Bounds2::from_points(path.iter().copied()).expand(t / 2.0);
        let mut listed: Vec<Listed> = found
            .iter()
            .filter(|w| params.window.is_none_or(|win| band(&w.path, w.thickness).intersects(&win)))
            .map(found_json)
            .chain(tagged(d, &layers, params.window).iter().map(tagged_json))
            .collect();
        masses.retain(|m| params.window.is_none_or(|win| m.bbox.intersects(&win)));
        listed.sort_by(|p, q| p.layer.cmp(&q.layer).then(by_place(p.first, q.first)).then(by_place(p.last, q.last)));
        masses.sort_by(|p, q| p.layer.cmp(&q.layer).then(by_place(p.bbox.min, q.bbox.min)).then(by_place(p.bbox.max, q.bbox.max)));
        page.fixed("wallLayers", json!(layers));
        page.list("walls", listed.into_iter().map(|w| w.json).collect());
        page.list("masses", masses.iter().map(mass_json).collect());
    }
    if params.kinds.contains(&Kind::Axes) {
        let mut found = axes(d, params.window);
        found.retain(|a| params.blocks || !a.nested);
        found.sort_by(|p, q| p.layer.cmp(&q.layer).then(by_place(p.a, q.a)).then(by_place(p.b, q.b)));
        page.list("axes", found.iter().map(axis_json).collect());
    }
    if wanted(Kind::Rooms) {
        let mut listed = rooms(d, &found, &layers, params.window);
        listed.sort_by(|p, q| by_place(p.at, q.at));
        page.list("rooms", listed.iter().map(room_json).collect());
        let mut labels = room_labels(d, params.window);
        labels.sort_by(|p, q| by_place(p.at, q.at));
        page.list("labels", labels.iter().map(|l| json!({"text": l.text, "at": point_json(l.at)})).collect());
    }
    if wanted(Kind::Columns) {
        list_columns(d, &params, &mut page);
    }
    Ok(page.finish())
}

/// The columns, the spans measured between them and between the axes, the units they are in and
/// the hash of what was read.
fn list_columns(d: &cadcraft_doc::Drawing, params: &Params, page: &mut Page) {
    let mm_per_unit = insunits_mm(d.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let mm = 1.0 / mm_per_unit;
    let mut grid = axes(d, None);
    grid.retain(|a| params.blocks || !a.nested);
    let cols = columns::columns(d, params.window, params.blocks);
    let span_json = |s: &columns::Span| {
        let mut v = json!({"from": s.from, "to": s.to, "length": num(s.length), "mm": num(s.length * mm_per_unit)});
        if let Some(axis) = &s.axis {
            v["axis"] = json!(axis);
        }
        v
    };
    page.fixed("units", json!(units_name(d)));
    page.fixed("mmPerUnit", json!(mm_per_unit));
    page.fixed("frame", json!("world"));
    page.fixed("geometryHash", json!(columns::geometry_hash(&cols, &grid)));
    let spans: Vec<Value> = columns::column_spans(&cols, &grid, mm).iter().map(span_json).collect();
    let spacing: Vec<Value> = columns::axis_spacing(&grid).iter().map(span_json).collect();
    let listed: Vec<Value> = cols
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "source": c.source,
                "shape": match c.shape { columns::Shape::Rect => "rect", columns::Shape::Round => "round" },
                "at": point_json(c.at),
                "size": [num(c.size[0]), num(c.size[1])],
                "sizeMm": [num(c.size[0] * mm_per_unit), num(c.size[1] * mm_per_unit)],
                "angle": num(c.angle),
                "layer": c.layer,
                "grid": columns::grid_of(c, &grid, mm),
                "fingerprint": c.fingerprint(),
                "filled": c.filled,
                "duplicate": c.duplicate,
                "handles": hexes(&c.handles),
                "nested": c.nested,
            })
        })
        .collect();
    page.list("columns", listed);
    page.list("spans", spans);
    page.list("axisSpacing", spacing);
}

fn by_place(p: Vec2, q: Vec2) -> std::cmp::Ordering {
    p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y))
}

/// The result being built: every list cut to one page at the same cursor, then fitted, in order,
/// to [`READ_LIMIT`].
struct Page {
    out: Map<String, Value>,
    limit: usize,
    cursor: usize,
    used: usize,
    cut: bool,
    dropped: usize,
}

impl Page {
    fn new(params: &Params) -> Self {
        Page { out: Map::new(), limit: params.limit, cursor: params.cursor, used: FRAME, cut: false, dropped: 0 }
    }

    fn fixed(&mut self, key: &str, v: Value) {
        self.used = self.used.saturating_add(key.len() + v.to_string().len() + 4);
        self.out.insert(key.into(), v);
    }

    fn list(&mut self, key: &str, all: Vec<Value>) {
        self.cut |= self.cursor.saturating_add(self.limit) < all.len();
        let mut items: Vec<Value> = all.into_iter().skip(self.cursor).take(self.limit).collect();
        self.dropped += Budget::new(READ_LIMIT).fit(&mut items, self.used.saturating_add(key.len() + 4));
        self.fixed(key, json!(items));
    }

    fn finish(mut self) -> Value {
        if self.cut {
            self.out.insert("next".into(), json!(self.cursor.saturating_add(self.limit).to_string()));
        }
        if self.dropped > 0 {
            self.out.insert("dropped".into(), json!(self.dropped));
        }
        Value::Object(self.out)
    }
}

/// Coordinates and lengths to three decimals: enough for drawing units, and short.
fn num(v: f64) -> Value {
    if v.is_finite() { json!((v * 1000.0).round() / 1000.0) } else { Value::Null }
}

fn point_json(p: Vec2) -> Value {
    json!([num(p.x), num(p.y)])
}

fn hexes(handles: &[Handle]) -> Value {
    json!(handles.iter().map(|h| h.hex()).collect::<Vec<_>>())
}

/// A wall item with what it sorts by.
struct Listed {
    layer: String,
    first: Vec2,
    last: Vec2,
    json: Value,
}

fn found_json(w: &Found) -> Listed {
    let mut handles: Vec<Handle> = Vec::new();
    for h in w.pieces.iter().flat_map(|p| &p.handles) {
        if !handles.contains(h) {
            handles.push(*h);
        }
    }
    let (source, nested) = w.pieces.first().map_or(("pair", false), |p| (p.source.name(), p.nested));
    let gaps: Vec<Value> = w.gaps.iter().map(|g| json!({"at": point_json(g.at), "width": num(g.width), "hint": g.hint.name()})).collect();
    let json = json!({
        "id": null,
        "source": source,
        "layer": w.layer,
        "thickness": num(w.thickness),
        "path": [point_json(w.path[0]), point_json(w.path[1])],
        "gaps": gaps,
        "handles": hexes(&handles),
        "nested": nested,
    });
    Listed { layer: w.layer.clone(), first: w.path[0], last: w.path[1], json }
}

fn tagged_json(w: &Tagged) -> Listed {
    let json = json!({
        "id": w.id,
        "source": "arch",
        "layer": w.layer,
        "thickness": num(w.thickness),
        "path": w.path.iter().map(|p| point_json(*p)).collect::<Vec<_>>(),
        "gaps": [],
        "handles": hexes(&w.handles),
        "nested": false,
    });
    let first = w.path.first().copied().unwrap_or(Vec2::ZERO);
    Listed { layer: w.layer.clone(), first, last: w.path.last().copied().unwrap_or(first), json }
}

fn axis_json(a: &Axis) -> Value {
    json!({
        "id": a.id,
        "label": a.label,
        "a": point_json(a.a),
        "b": point_json(a.b),
        "layer": a.layer,
        "handle": a.handle.hex(),
        "nested": a.nested,
    })
}

fn room_json(r: &Room) -> Value {
    json!({
        "id": r.id,
        "name": r.name,
        "at": point_json(r.at),
        "area": r.area.map_or(Value::Null, num),
        "areaText": r.area_text,
        "boundary": r.boundary.as_ref().map(|b| b.iter().map(|p| point_json(*p)).collect::<Vec<_>>()),
    })
}

fn mass_json(m: &Mass) -> Value {
    json!({
        "layer": m.layer,
        "bbox": [point_json(m.bbox.min), point_json(m.bbox.max)],
        "area": num(m.area),
        "handles": hexes(&m.handles),
    })
}
