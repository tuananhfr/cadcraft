//! DRAWING.DETECT: the walls of a drawing `arch.apply` did not draw, read from the user's layers
//! and lines, so pi-core can work on a customer's plan. Read-only.

mod layers;
mod pieces;

use cadcraft_doc::Handle;
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Map, Value, json};

pub(crate) use layers::wall_layers;
pub(crate) use pieces::{Mass, Piece, pieces};

use crate::cmd::inquiry::budget::{Budget, READ_LIMIT};
use crate::cmd::{CommandSpec, bad, point_value};
use crate::{Result, Session};

const ID: &str = "drawing.detect";

const PARAMS: &str = "{kinds?: [walls | axes | rooms] (default all), window?: [[x0,y0],[x1,y1]] (crossing), \
                      layers?: [layer names] (the wall layers to read instead of those named for walls: WALL or TUONG, \
                      any case or accent), blocks?: bool (also inside block references), limit? (default 100, max 500 \
                      per list), cursor? (the previous page's next)} → {wallLayers: [names], walls: [{id: null, source: \
                      rect | pair, layer, thickness, path: [[x,y],[x,y]] (centre line), gaps, handles, nested}], masses: \
                      [{layer, bbox, area (m²), handles}] (closed wall outlines that are no rectangle), next?, dropped?}: \
                      lists sorted by layer, then position; a page ends early before 20,000 bytes";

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
}

struct Params {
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
        if let Some(k) = fields.keys().find(|k| !["kinds", "window", "layers", "blocks", "limit", "cursor"].contains(&k.as_str())) {
            return Err(bad(ID, format!("unknown parameter `{k}`")));
        }
        Ok(Params { kinds: kinds(p)?, window: window(p)?, layers: names(p)?, blocks: blocks(p)?, limit: limit(p)?, cursor: cursor(p)? })
    }
}

fn given<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    p.get(key).filter(|v| !v.is_null())
}

fn kinds(p: &Value) -> Result<Vec<Kind>> {
    let Some(v) = given(p, "kinds") else { return Ok(vec![Kind::Walls, Kind::Axes, Kind::Rooms]) };
    let list = v.as_array().ok_or_else(|| bad(ID, "`kinds` must be a list of walls, axes and rooms"))?;
    list.iter()
        .map(|k| match k.as_str() {
            Some("walls") => Ok(Kind::Walls),
            Some("axes") => Ok(Kind::Axes),
            Some("rooms") => Ok(Kind::Rooms),
            _ => Err(bad(ID, "`kinds` must be a list of walls, axes and rooms")),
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
    let d = s.doc()?;
    let mut page = Page::new(&params);
    if params.kinds.contains(&Kind::Walls) {
        let layers = wall_layers(d, params.layers.as_deref());
        let (mut walls, mut masses) = pieces(d, &layers, params.window, params.blocks);
        walls.sort_by(|p, q| p.layer.cmp(&q.layer).then(by_place(p.a, q.a)).then(by_place(p.b, q.b)));
        masses.sort_by(|p, q| p.layer.cmp(&q.layer).then(by_place(p.bbox.min, q.bbox.min)).then(by_place(p.bbox.max, q.bbox.max)));
        page.fixed("wallLayers", json!(layers));
        page.list("walls", walls.iter().map(wall_json).collect());
        page.list("masses", masses.iter().map(mass_json).collect());
    }
    Ok(page.finish())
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

fn wall_json(p: &Piece) -> Value {
    json!({
        "id": null,
        "source": p.source.name(),
        "layer": p.layer,
        "thickness": num(p.thickness),
        "path": [point_json(p.a), point_json(p.b)],
        "gaps": [],
        "handles": hexes(&p.handles),
        "nested": p.nested,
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
