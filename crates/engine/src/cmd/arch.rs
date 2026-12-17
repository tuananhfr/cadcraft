//! ARCH.APPLY: a batch of architectural drawing operations (grids, walls, openings, rooms,
//! dimensions, text, drafting symbols, schedules, blocks and raw engine commands) applied as one
//! command for agents. The batch is all or nothing, and it is one undo step.

mod adopt;
mod agent;
mod attach;
mod background;
mod basis;
mod beam;
mod calc_schedule;
mod check;
mod column;
mod context;
mod detect;
mod dims;
mod elevation;
mod fill;
mod fixture;
mod fixture_symbols;
pub(crate) mod follow;
mod footing;
mod grid;
mod joins;
mod layers;
mod legend;
mod lift;
mod locate;
mod loops;
mod marks;
mod member;
mod mep;
mod modify;
pub(crate) mod names;
mod opening;
mod ops;
mod place;
mod plan;
mod ramp;
mod raw;
mod rebuild;
mod report;
mod room;
mod schedule;
mod section;
mod slab;
mod stair;
mod stair_layout;
mod standard;
mod styles;
mod symbol;
mod tag;
mod text;
mod units;
pub(crate) mod wall;
mod wall_share;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use cadcraft_doc::{AgentRegion, DimKind, Drawing, Entity, EntityKind, Handle, Space, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2, shoelace};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use agent::RegionSpec;
pub(crate) use agent::agent_section;
pub use agent::{AgentSummary, agent_summary};
use fill::WallFill;
use layers::LayerNames;
pub(crate) use layers::{Layers, Role};
use locate::FrameName;
pub use marks::level_text;
use ops::{Op, Pt, Raw};
pub(crate) use plan::{building_section, plans};
use standard::{Scale, Standard};
pub(crate) use styles::ensure_vn;
use styles::{StyleNames, Styles};
pub(crate) use tag::is_adopted;
pub(crate) use units::model_per_paper_mm;

use super::{CommandSpec, bad};
use crate::undoctl::UndoCtl;
use crate::{EngineError, Result, Session, Snapshot};

const ID: &str = "arch.apply";

const PARAMS: &str = "{ops: [{op: grid|wall|opening|room|dims|text|raw|move|edit|delete|adopt|level|north_arrow|view_title|section_mark|elevation_mark|detail_mark|schedule|block|plan|column|beam|footing|slab|stair|fixture|mep_point|mep_run|legend|lift|ramp|section|elevation, ...}] (1 to 500; all or nothing, one undo step; \
                      opening: {..., mark?: 1 to 16 characters (a door or window tag beside it, reading the mark and width x height \
                      in mm), height?, sill?, head? (above the floor: sill 900 mm for a window, else 0; head 2200 mm, or sill + height)}; \
                      wall: {..., fill?: bool (this new wall only; an explicit batch wall_fill overrides it), plan?: plan id (default the plan whose extent holds its first point), base?: its bottom above \
                      the level (default 0), height? (default up to the next level)}; \
                      move: {kind: wall|opening|dims, id, by: [dx, dy]}; \
                      edit: {kind: wall, id, thickness?, path?, justify?, closed?, fill? (this wall only)} | {kind: opening, id, wall? (with at to rehost), type?, width?, at?, hinge?, side?, mark?, height?, sill?} | \
                      {kind: room, id, name?, boundary?, pick?, text_height?}; \
                      delete: {kind: wall|opening|room|dims, id}; \
                      adopt: {at?: [x, y] | window?: [[x0,y0],[x1,y1]], kinds?: [wall|axis|room], layers?: [layer names]} \
                      (the user's walls there redrawn in place as arch.apply walls; their labelled upright and level \
                      axes tagged as one new grid, ids g<n>:<label>; their room names inside closed loops of walls tagged \
                      as rooms, the loop as boundary; axes and texts stay as drawn); \
                      level: {at, value (drawing units above +-0.000, shown in metres: 3300 as +3.300), name?: 1 to 60 characters, id?}; \
                      north_arrow: {at, angle?: degrees counter-clockwise from +x (default 90), id?}; \
                      view_title: {at (its left end), title: 1 to 120 characters, number?: up to 8, scale?: \"1:N\" (default the batch's), \
                      ref?: up to 16, id?}; \
                      section_mark: {from, to (the cut line), label: 1 to 8 characters, sheet?: up to 16, look?: left|right (the side of \
                      from -> to the section looks toward, default left), id?} (a head at each end, its arrow to the look side); \
                      elevation_mark: {at, labels: {up?, down?, left?, right?: 1 to 8 characters} (at least one; an arrow for each), \
                      sheet?: up to 16, id?}; \
                      detail_mark: {at (the callout), label: 1 to 8 characters, sheet?: up to 16, around?: {center: [x, y], radius} \
                      (a circle round the detailed area, led to the callout), id?} \
                      (a symbol drawn from the standard's block, else a built-in one; an id another symbol has is refused); \
                      schedule: {kind: door|window|all, at (its top-left corner), id?} (a TABLE of the tagged openings by mark: \
                      mark, width x height in mm, count, an empty spec column; unmarked ones on rows marked with a dash; its id as a symbol's); \
                      schedule (from cad_schedule only): {kind: members|water|electrical|flatslab, at (its top-left corner), plan?: plan id (default the plan \
                      holding `at`), source: {system: \"ubotbuild\" | \"basis\" (basis: members only, project_id may be 0, jobs names the \
                      basis; concrete, rebar, element and module may be left out), project_id, jobs: [id], calculation_ids: [id], \
                      reviewed: bool}, rows: [{key, cells: \
                      {...}, ok? (default true)}] (1 to 500, keys unique, cells up to 200 characters; members: member column|beam|footing, b and h \
                      (rect column, beam) or d (round column) or B, L and H (footing) in mm, concrete, rebar, element, module; water: system \
                      cold|hot|drain|vent, label, note?; electrical: system lighting|power, label, points?, note?; flatslab: one row per strip of a UbotBuild flat-slab job, h and width? in mm, \
                      top, bottom (bars, Ø12a200), check_top, check_bottom (provided/required as UbotBuild reports it)), replace?: bool, id?} (a ruled \
                      table of lines and texts on the table layer, its title, header, one row per key and a note naming the jobs and whether an \
                      engineer checked them; the members' count column counts the columns, beams and footings drawn with that mark; ids bt<n>); \
                      block: {name (a block the drawing has; the standard's blocks are added to it when pi-core applies the standard), \
                      at (its insertion point), rotation?: degrees, attributes?: {TAG: value}, scaled?: bool (default true: \
                      times the plot scale, for blocks drawn at paper size), layer?: layer name (default the symbol layer; \
                      created when missing), id?} (its id as a symbol's); \
                      plan: {id, level: {id, name, elevation, height?: floor to floor} (drawing units; plans naming one level id \
                      must give it the same values, and two level ids never share an elevation), origin: [x, y] (the plan's \
                      building 0,0), extent: [[x0,y0],[x1,y1]] (the region it takes; objects drawn later without `plan` belong to \
                      the plan holding their first point), discipline?: arch|structure|water|electrical (default arch), \
                      title?: 1 line (default MẶT BẰNG and the level name), base?: plan id, replace?: bool (an existing id is \
                      refused unless true)} (its title centred under the extent); \
                      column: {at, size: [width, depth] | [diameter] | mark: a member schedule key (exactly one; a structure plan \
                      takes only mark, the size its row gives), shape?: rect|round (default rect; one size value is round), \
                      angle?: degrees, plan?: plan id (default the plan holding `at`), base?, height?, id?} (an outline and a solid fill, \
                      on the structure column layer on a structure plan, and the mark beside its upper-right corner; the walls under \
                      it are cut at its outline; ids c<n>); \
                      beam: {path: [[x, y], [x, y]] (its centre line), width and depth | mark: a member schedule key (a structure plan \
                      takes only mark), top?: its top above the beam level of the plan (default 0), plan?: plan id (default the plan \
                      holding the first point), id?} (two hidden side lines on the beam layer and, with mark, the label `D1 (220x400)` \
                      along it; ids d<n>; concept?: true: a concept beam, `path` only (no width, depth, mark or top): one dashed \
                      centre line on the concept layer S-CONCEPT labelled DẦM SƠ BỘ, a layout for the engineer with no size; \
                      ids cb<n>, result engineering: CONCEPT_ONLY); \
                      footing: {at: its centre, mark: a member schedule key, angle?: degrees, top?: its top above the plan's level \
                      (default 0), plan?: a structure plan id (default the plan holding `at`), id?} (its B x L outline and a cross on \
                      the footing layer and the mark, sized and deep as its row gives; ids m<n>); \
                      slab: {boundary?: [[x, y], ...] (two points are a rectangle) | from_walls?: true (the outer faces of the plan's \
                      walls), holes?: [[[x, y], ...], ...], thickness? (default 120 mm), top?: its top above the level (default 0), \
                      plan?: plan id (default the plan holding the first point; with from_walls, the plan of the last wall drawn), \
                      id?} (at most 400 points; the outline on the slab layer, which does not plot on an architecture plan, or on \
                      S-SLAB on a structure plan; each hole dashed and crossed; ids s<n>; concept?: true: a concept slab panel, no \
                      thickness or top: its outline and holes on S-CONCEPT labelled Ô SÀN SƠ BỘ; ids cs<n>, result engineering: \
                      CONCEPT_ONLY; mark?: a row key of the flatslab schedule instead of thickness: the slab takes its row's h and is \
                      labelled SÀN <mark> h=<h> inside); \
                      stair: {start: the middle of its foot, angle: degrees up the first run, width, risers? (default the rise to the \
                      next level, or the level's height, over 175 mm, rounded up), going? (default 260 mm), landings?: [{at: the riser \
                      it follows, turn: 0|90|-90|180|-180}], show?: base|top|full (default base: cut 1200 mm above the floor, the \
                      treads above it hidden; top: seen from the floor above), plan?: plan id (default the plan holding `start`), id?} \
                      (runs, landings, a line per riser, the walk line with its arrow and LÊN or XUỐNG; ids st<n>); \
                      fixture: {symbol: a block the drawing has, else a built-in one: wc, lavabo, shower, kitchen_sink, bathtub, \
                      urinal, floor_drain, water_point, light, light_wall, socket, switch, switch_2, panel, fan, riser, at, angle?: \
                      degrees, plan?: plan id (default the plan holding `at`), id?} (one INSERT on the fixture layer, a built-in \
                      symbol at its real size; ids f<n>); \
                      mep_point: {system: cold|hot|drain|vent|lighting|power, symbol (as fixture's), at, angle?: degrees, ref?: a \
                      schedule key (a circuit) written beside it, label?: up to 64 characters (sketches only: refused on water and \
                      electrical plans), plan?: plan id (default the plan holding `at`), id?} (one INSERT on the system's layer; \
                      ids e<n>); \
                      mep_run: {system, path: [[x, y], ...], ref?: a key of the plan's water or electrical schedule (required on \
                      those plans), plan?: plan id (default the plan holding the first point), id?} (a polyline on the system's \
                      layer; on a water or electrical plan labelled `<key> — <label>` from the row along its longest segment, a \
                      drain with a flow arrow; water plans take cold, hot, drain and vent, electrical plans lighting and power; \
                      ids o<n>); \
                      legend: {at (its top-left corner), plan?: plan id (default the plan holding `at`)} (a title CHÚ THÍCH and one \
                      row per symbol of the plan's fixtures and MEP points, then per run system it uses: the symbol, or a 1000 mm \
                      line on the system's layer, and its name, rows at least 600 mm apart); \
                      lift: {at: the shaft's corner, size: [width, depth], angle?: degrees about `at`, door_side?: \
                      bottom|top|left|right (default bottom), door_width? (default 800 mm), plan?: plan id (default the plan \
                      holding `at`), id?} (the shaft, its diagonals, a heavy door line and THANG MÁY; ids tm<n>); \
                      ramp: {path: [[x, y], [x, y]] (its centre line, bottom to top), width, rise, plan?: plan id (default the plan \
                      holding the first point), id?} (its outline, an arrow up and its slope i = p%; ids dc<n>); \
                      section: {plan: plan id (`cut` is in its coordinates), cut: [[x, y], [x, y]] (the cut line), look?: left|right \
                      (the side of the cut line's first -> last point it looks toward, default left), depth?: how far beyond the cut \
                      it shows (default all), at: [x, y] (where level +-0.000 meets the cut's first point), ground?: the ground \
                      elevation (default the lowest architecture level's), replace?: bool (an existing id is refused unless true; \
                      then that section is drawn again), id?} (from the plans' tagged walls, openings, columns, beams, slabs and stairs \
                      (a flight cut along its run shows its steps; stairs hide nothing): \
                      what the cut crosses outlined and hatched, masonry ANSI31 and concrete solid, what lies beyond in thin lines \
                      with hidden parts removed; window glass is opaque; level lines with their marks, the plan's grid axes it \
                      crosses, a chain of floor heights, the title MẶT CẮT and its id, and a section head at each end of the cut \
                      on the plan; ids mc<n>); \
                      elevation: {plan: plan id (the grid axes it shows), facing: south|north|east|west (the side drawn, +y is north), \
                      at: [x, y] (where level +-0.000 meets the view's left end, 1000 mm beyond the building), ground?: the ground \
                      elevation (default the lowest architecture level's), replace?: bool, id?} (the building seen from that side with \
                      hidden parts removed, its outline and a heavy ground line, level lines, the plan's grid axes, a chain of floor \
                      heights and the title MẶT ĐỨNG TRỤC <first>-<last>, else MẶT ĐỨNG and the side; ids md<n>, shared with sections)), \
                      scale?: \"1:N\" (default: the drawing's CANNOSCALE unless 1:1, else 1:100; default sizes are paper mm at this scale, \
                      and CANNOSCALE becomes it), \
                      layers?: {grid?, wall?, wall_fill?, door?, window?, room?, dims?, text?, symbol?, table? (or schedule?), plan?, \
                      column?, struct_column?, beam?, slab?, stair?, lift?, ramp?, footing?, fixture?, furniture?, mark?, background?, \
                      section_cut?, section_hatch?, section_beyond?, elevation_outline?, elevation?, level?, water_cold?, water_hot?, \
                      drain?, vent?, lighting?, power?, concept?: layer name}, \
                      wall_fill?: \"solid\" (default) | \"none\" | hatch pattern name (cut walls around the batch are filled again; \
                      adopted walls stay unfilled unless wall_fill is given), \
                      styles?: {text?: text style name (default PICORE-VN, Arial, added when missing), \
                      dims?: dimension style name (default PICORE-VN, ticks and no trailing zeros, added when missing)}, \
                      region?: {name: 1 to 40 characters, label?: up to 80 characters, origin: [x, y], size: [width, height]} \
                      (the part of the drawing the batch draws in: kept in the drawing by name, replaced when the name is \
                      known, and set on every object the batch's non-raw ops draw), \
                      frame?: world|ucs, grid_window?: [[x0,y0],[x1,y1]], \
                      standard?: {id, layers?: {role: layer name}, text_style?, dim_styles?: [{scale: \"1:N\", name}], \
                      text_mm?: {text?, room?, title?, tag?}, symbols?: {door_tag?|window_tag?|level?|north?|view_title?|section_head?|elevation?|detail?: \
                      {block, attributes: {field: attribute tag} (door and window tags: mark, size; level: value, name; view_title: number, \
                      title, scale, ref; section_head (drawn arrow up, turned to the look side): label, sheet; elevation: up, down, left, \
                      right, sheet; detail: label, sheet), scaled?}}, schedules?: {door?|window?|all?: {title, header: [4 texts]}}, \
                      formats?: {view_title_scale?: the scale line with {n} for N}, check?: drawing.check's standard, for the batch's check} \
                      (set by pi-core; layers and styles given above win), \
                      keep?: [handles] (up to 5,000 objects the batch must leave exactly as they are, such as the columns \
                      drawing.detect lists, those inside blocks too, each kept with every reference that shows it: a batch that would change or erase one is refused whole with KEEP_CHANGED)}";

/// The most ops one batch takes.
const MAX_OPS: usize = 500;

/// The largest coordinate or size taken, in drawing units: anything bigger is a mistake, and it
/// would overflow the arithmetic that follows.
pub(crate) const LIMIT: f64 = 1e9;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(ID, "Architectural Batch", run).params(PARAMS).runs_post_passes(), check::spec(), basis::spec(), detect::spec()]
}

/// Something the batch did that the caller should know about; it never stops the batch.
pub(crate) struct Warning {
    pub code: &'static str,
    pub op: usize,
    pub message: String,
}

/// What a non-raw op builds on: the batch's copy of the drawing, the layers by role, the text and
/// dimension styles, the plot scale, the standard, the batch's warnings, the text boxes measured
/// so far and the op's index in the batch.
/// The op sets `id` to the id of the wall, opening or room it made, given or generated, and puts
/// in `facts` what else its result reports.
pub(crate) struct Ctx<'a> {
    pub doc: &'a mut Drawing,
    pub layers: &'a Layers,
    pub styles: &'a Styles,
    /// The batch's plot scale: a default size is given in paper millimetres.
    pub scale: Scale,
    pub standard: Option<&'a Standard>,
    pub warnings: &'a mut Vec<Warning>,
    pub texts: &'a mut place::TextBoxes,
    pub op: usize,
    pub id: Option<String>,
    pub facts: Map<String, Value>,
    /// Where the op took walls out or drew them again: the wall fills there are redrawn and the
    /// batch's check covers it, though nothing the op left may lie there.
    pub swept: Bounds2,
    /// The drawing before the AI turn, when deleting what it held needs the user's approval.
    pub guard: Option<&'a Drawing>,
}

impl Ctx<'_> {
    /// Add `kind` to model space on the layer of `role`.
    pub(crate) fn add(&mut self, role: Role, kind: EntityKind) -> Result<Handle> {
        self.warn_missing_layer(role);
        let common = self.layers.common(self.doc, role);
        Ok(self.doc.add(&Space::Model, common, kind)?)
    }

    /// Add `kind` like [`Ctx::add`], tagged as an arch object of `tag_kind` with `data`.
    pub(crate) fn add_tagged(&mut self, role: Role, kind: EntityKind, tag_kind: &str, data: &Value) -> Result<Handle> {
        self.warn_missing_layer(role);
        let mut common = self.layers.common(self.doc, role);
        tag::tag(&mut common, tag_kind, data);
        Ok(self.doc.add(&Space::Model, common, kind)?)
    }

    pub(crate) fn warn(&mut self, code: &'static str, message: impl Into<String>) {
        self.warnings.push(Warning { code, op: self.op, message: message.into() });
    }

    fn warn_missing_layer(&mut self, role: Role) {
        let layers = self.layers;
        if let Some(name) = layers.standard_missing(self.doc, role) {
            self.warn(
                "STANDARD_LAYER_MISSING",
                format!("layer `{name}` of the standard is not in the drawing; it was created with arch.apply's defaults"),
            );
        }
    }

    /// The same batch drawing in `layers`, so a redrawn object goes back on the layer it was on.
    pub(crate) fn on_layers<'b>(&'b mut self, layers: &'b Layers) -> Ctx<'b> {
        Ctx {
            doc: &mut *self.doc,
            layers,
            styles: self.styles,
            scale: self.scale.clone(),
            standard: self.standard,
            warnings: &mut *self.warnings,
            texts: &mut *self.texts,
            op: self.op,
            id: None,
            facts: Map::new(),
            swept: Bounds2::EMPTY,
            guard: self.guard,
        }
    }
}

/// An op that draws into the batch's copy of the drawing; returns the objects it made.
pub(crate) trait Build {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>>;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    ops: Vec<Value>,
    #[serde(default)]
    scale: Option<String>,
    #[serde(default)]
    layers: LayerNames,
    #[serde(default)]
    styles: StyleNames,
    #[serde(default)]
    wall_fill: Option<WallFill>,
    #[serde(default)]
    region: Option<RegionSpec>,
    #[serde(default)]
    frame: FrameName,
    #[serde(default)]
    grid_window: Option<[Pt; 2]>,
    #[serde(default)]
    standard: Option<Standard>,
    #[serde(default)]
    keep: Vec<String>,
}

/// A parsed batch: its ops, the layers by role, the N of the plot scale given, the styles named,
/// how cut walls are filled (`None`: not given), the region it draws in, the frame its points are
/// given in, the window that picks among repeated axis names and the standard it draws by.
struct Batch {
    ops: Vec<Op>,
    layers: Layers,
    scale: Option<u32>,
    styles: StyleNames,
    wall_fill: Option<WallFill>,
    region: Option<AgentRegion>,
    frame: FrameName,
    grid_window: Option<[Vec2; 2]>,
    standard: Option<Standard>,
    /// Objects the batch must leave exactly as they are: the columns a structural layout is drawn on.
    keep: Vec<Handle>,
}

/// The most objects one batch may keep.
const MAX_KEEP: usize = 5000;

fn parse(p: &Value) -> Result<Batch> {
    let params = Params::deserialize(p).map_err(|e| invalid(e.to_string()))?;
    if params.ops.is_empty() || params.ops.len() > MAX_OPS {
        return Err(invalid(format!("`ops` needs 1 to {MAX_OPS} operations")));
    }
    let scale = params
        .scale
        .as_deref()
        .map(|t| super::standard::parse_scale(t).ok_or_else(|| invalid("`scale` must be \"1:N\" with N from 1 to 100000")))
        .transpose()?;
    if let Some(standard) = &params.standard {
        standard.check()?;
    }
    if let Some(fill) = &params.wall_fill {
        fill.check()?;
    }
    let region = params.region.map(RegionSpec::check).transpose()?;
    let grid_window = params.grid_window.map(|[a, b]| Ok::<_, EngineError>([point("grid_window", a)?, point("grid_window", b)?])).transpose()?;
    if params.keep.len() > MAX_KEEP {
        return Err(invalid(format!("`keep` takes at most {MAX_KEEP} handles")));
    }
    let keep = params
        .keep
        .iter()
        .map(|h| Handle::parse_hex(h).ok_or_else(|| invalid(format!("`keep`: {h:?} is not a handle"))))
        .collect::<Result<Vec<_>>>()?;
    let ops = params
        .ops
        .iter()
        .enumerate()
        .map(|(i, v)| {
            Op::deserialize(v).map_err(|e| e.to_string()).and_then(|op| op.check().map(|()| op)).map_err(|e| invalid(format!("op {i}: {e}")))
        })
        .collect::<Result<_>>()?;
    Ok(Batch {
        ops,
        layers: Layers::new(&params.layers, params.standard.as_ref()).map_err(invalid)?,
        scale,
        styles: params.styles,
        wall_fill: params.wall_fill,
        region,
        frame: params.frame,
        grid_window,
        standard: params.standard,
        keep,
    })
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let mut batch = parse(p)?;
    let entry = Entry::take(s)?;
    let scale = Scale::pick(&entry.doc, batch.scale);
    let grid_skip = batch.standard.as_ref().and_then(Standard::grid_skip);
    locate::resolve(&entry.doc, &mut batch.ops, batch.frame, batch.grid_window, scale.k, grid_skip)?;
    let (before, uid, editing) = (entry.doc.clone(), entry.uid, entry.editing);
    if let Some(h) = batch.keep.iter().find(|h| kept_object(&before, **h).is_none()) {
        return Err(invalid(format!("`keep`: the drawing has no object {}", h.hex())));
    }
    // A column drawn inside a block is kept with every reference that shows it.
    let nested: Vec<Handle> = batch.keep.iter().copied().filter(|h| before.entity(*h).is_none()).collect();
    batch.keep.extend(references_showing(&before, &nested).into_iter().filter(|r| !batch.keep.contains(r)).collect::<Vec<_>>());
    let applied = apply(s, &entry, &batch, &scale).and_then(|a| kept(&before, &tab(s, uid)?.doc, &batch.keep).map(|()| a));
    entry.restore(s, applied.is_err());
    let applied = applied?;
    // The passes `execute` runs after other commands, run before the check: it then describes
    // the dimensions, hatches and constraints as the user will see them.
    if s.state().is_ok_and(|st| st.block_edit.is_some()) == editing {
        s.after_edit(Some(&before), Some(uid), true);
    }
    Ok(outcome(&tab(s, uid)?.doc, applied, &scale.name, batch.standard.as_ref()))
}

/// A kept object: in a space, or in a block's definition (a column `drawing.detect` read with
/// `blocks`, whose handle is its definition's).
fn kept_object(d: &Drawing, h: Handle) -> Option<&Entity> {
    d.entity(h).or_else(|| d.blocks.values().find_map(|b| b.entities.get(h))).map(|e| &**e)
}

/// The references in model space and the layouts that show any of the block objects `nested`,
/// directly or through blocks inside blocks.
fn references_showing(d: &Drawing, nested: &[Handle]) -> Vec<Handle> {
    if nested.is_empty() {
        return Vec::new();
    }
    let mut holding: BTreeSet<&str> = d.blocks.values().filter(|b| nested.iter().any(|h| b.entities.contains(*h))).map(|b| b.name.as_str()).collect();
    // Each pass adds the blocks that insert one already held; a chain is at most as deep as there are blocks.
    for _ in 0..d.blocks.len() {
        let more: Vec<&str> = d
            .blocks
            .values()
            .filter(|b| !holding.contains(b.name.as_str()))
            .filter(|b| b.entities.iter().any(|e| matches!(&e.kind, EntityKind::Insert(i) if holding.contains(i.block.as_str()))))
            .map(|b| b.name.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        holding.extend(more);
    }
    d.model
        .iter()
        .chain(d.layouts.iter().flat_map(|l| l.entities.iter()))
        .filter(|e| matches!(&e.kind, EntityKind::Insert(i) if holding.contains(i.block.as_str())))
        .map(|e| e.handle)
        .collect()
}

/// Every kept object still there exactly as it was, else the batch is refused whole.
fn kept(before: &Drawing, after: &Drawing, keep: &[Handle]) -> Result<()> {
    let changed: Vec<String> = keep.iter().filter(|h| kept_object(after, **h) != kept_object(before, **h)).map(|h| h.hex()).collect();
    if changed.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = changed.iter().take(10).map(String::as_str).collect();
    let more = if changed.len() > shown.len() { format!(" and {} more", changed.len() - shown.len()) } else { String::new() };
    Err(invalid(format!(
        "KEEP_CHANGED: the batch would change or erase {} kept object(s) ({}{more}); nothing was drawn. Draw around them, or ask the user before changing them",
        changed.len(),
        shown.join(", ")
    )))
}

/// The tab as the batch found it (Decision 3).
pub(crate) struct Entry {
    uid: u64,
    editing: bool,
    doc: Arc<Drawing>,
    selection: Vec<Handle>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    undo_ctl: UndoCtl,
}

impl Entry {
    pub(crate) fn take(s: &Session) -> Result<Self> {
        let st = s.state()?;
        Ok(Entry {
            uid: st.uid,
            editing: st.block_edit.is_some(),
            doc: st.doc.clone(),
            selection: st.selection.clone(),
            undo: st.undo.clone(),
            redo: st.redo.clone(),
            undo_ctl: st.undo_ctl.clone(),
        })
    }

    /// Raw ops record undo steps of their own, but the batch is one step, recorded by `execute`
    /// for the whole command: the history goes back either way. A failed batch puts back the
    /// drawing and selection too.
    pub(crate) fn restore(self, s: &mut Session, failed: bool) {
        if failed && let Some(i) = s.docs.iter().position(|d| d.uid == self.uid) {
            s.active = i;
        }
        let Some(st) = s.docs.iter_mut().find(|d| d.uid == self.uid) else { return };
        st.undo = self.undo;
        st.redo = self.redo;
        st.undo_ctl = self.undo_ctl;
        if failed {
            st.doc = self.doc;
            st.selection = self.selection;
        }
    }
}

enum Step<'a> {
    Build(&'a dyn Build),
    Raw(&'a Raw),
}

fn step(op: &Op) -> Step<'_> {
    match op {
        Op::Grid(o) => Step::Build(o),
        Op::Wall(o) => Step::Build(o),
        Op::Opening(o) => Step::Build(o),
        Op::Room(o) => Step::Build(o),
        Op::Dims(o) => Step::Build(o),
        Op::Text(o) => Step::Build(o),
        Op::Raw(o) => Step::Raw(o),
        Op::Move(o) => Step::Build(o),
        Op::Edit(o) => Step::Build(o),
        Op::Delete(o) => Step::Build(o),
        Op::Adopt(o) => Step::Build(o),
        Op::Level(o) => Step::Build(o),
        Op::NorthArrow(o) => Step::Build(o),
        Op::ViewTitle(o) => Step::Build(o),
        Op::SectionMark(o) => Step::Build(o),
        Op::ElevationMark(o) => Step::Build(o),
        Op::DetailMark(o) => Step::Build(o),
        Op::Schedule(o) => Step::Build(o),
        Op::Block(o) => Step::Build(o),
        Op::Plan(o) => Step::Build(o),
        Op::Column(o) => Step::Build(o),
        Op::Beam(o) => Step::Build(o),
        Op::Slab(o) => Step::Build(o),
        Op::Stair(o) => Step::Build(o),
        Op::Fixture(o) => Step::Build(o),
        Op::Lift(o) => Step::Build(o),
        Op::Ramp(o) => Step::Build(o),
        Op::Section(o) => Step::Build(o),
        Op::Elevation(o) => Step::Build(o),
        Op::Footing(o) => Step::Build(o),
        Op::MepPoint(o) => Step::Build(o),
        Op::MepRun(o) => Step::Build(o),
        Op::Legend(o) => Step::Build(o),
    }
}

/// What the ops of a batch made, where they took walls out or redrew them, the wall fills drawn
/// after them, and what the caller should hear about.
struct Applied {
    results: Vec<Made>,
    swept: Bounds2,
    warnings: Vec<Warning>,
    fills: Vec<Handle>,
}

fn apply(s: &mut Session, entry: &Entry, batch: &Batch, scale: &Scale) -> Result<Applied> {
    let Batch { ops, layers, styles: names, wall_fill, region, standard, .. } = batch;
    let mut warnings: Vec<Warning> = units_warning(&entry.doc).into_iter().collect();
    let guard = crate::remote::turn_base(tab(s, entry.uid)?);
    // Built ops go into one copy of the drawing; it is put in place before a raw op so the raw
    // command sees them, and at the end.
    let mut work: Option<Drawing> = None;
    let mut texts = place::TextBoxes::default();
    // Resolved on the first built op, so a batch of raw ops adds no style.
    let mut batch_styles: Option<Styles> = None;
    let mut results = Vec::with_capacity(ops.len());
    let mut swept = Bounds2::EMPTY;
    for (i, op) in ops.iter().enumerate() {
        let mut made_id = None;
        let mut facts = Map::new();
        let handles = match step(op) {
            Step::Build(b) => {
                if work.is_none() {
                    work = Some(tab(s, entry.uid)?.doc.as_ref().clone());
                }
                let Some(doc) = work.as_mut() else { return Err(EngineError::NoDocument) };
                if batch_styles.is_none() {
                    // The next batch and the sheet's viewports then agree with this one.
                    if let Some(n) = scale.denominator() {
                        super::standard::make_current(doc, n);
                    }
                    let resolved = styles::resolve(doc, names, standard.as_ref(), scale.k)?;
                    if let Some(message) = resolved.replaced_warning() {
                        warnings.push(Warning { code: "TEXT_STYLE_FALLBACK", op: i, message });
                    }
                    warnings.extend(resolved.notes.iter().map(|(code, message)| Warning { code, op: i, message: message.clone() }));
                    batch_styles = Some(resolved);
                }
                let Some(styles) = batch_styles.as_ref() else { return Err(EngineError::NoDocument) };
                let mut cx = Ctx {
                    // Per op, since a raw op before it may have changed the drawing's units.
                    scale: scale.on(doc),
                    doc,
                    layers,
                    styles,
                    standard: standard.as_ref(),
                    warnings: &mut warnings,
                    texts: &mut texts,
                    op: i,
                    id: None,
                    facts: Map::new(),
                    swept: Bounds2::EMPTY,
                    guard: guard.as_deref(),
                };
                let handles = b.build(&mut cx).map_err(|e| failed(i, op, e))?;
                made_id = cx.id;
                facts = cx.facts;
                swept = swept.union(&cx.swept);
                handles
            }
            Step::Raw(raw) => {
                if let Some(d) = work.take() {
                    tab_mut(s, entry.uid)?.doc = Arc::new(d);
                }
                let handles = raw::run(s, raw).map_err(|e| failed(i, op, e))?;
                // A raw command may restyle or edit texts in place.
                texts = place::TextBoxes::default();
                if s.state()?.uid != entry.uid {
                    return Err(failed(i, op, invalid("the command switched to another drawing")));
                }
                handles
            }
        };
        let mut result = json!({"op": op.name()});
        if let Some(id) = made_id.as_deref().or(op.id()) {
            result["id"] = json!(id);
        }
        if let Some(o) = result.as_object_mut() {
            o.extend(facts);
        }
        let wall = if matches!(op, Op::Wall(_)) { made_id } else { None };
        results.push(Made { result, handles, wall });
    }
    let mut fills = Vec::new();
    // Only built ops draw walls and openings, and they resolved the styles.
    if let Some(styles) = batch_styles.as_ref() {
        let made = results.iter().flat_map(|m| m.handles.iter());
        let area = match &work {
            Some(d) => fill::area(d, made),
            None => fill::area(&tab(s, entry.uid)?.doc, made),
        }
        .union(&swept);
        if !area.is_empty() {
            if work.is_none() {
                work = Some(tab(s, entry.uid)?.doc.as_ref().clone());
            }
            let Some(doc) = work.as_mut() else { return Err(EngineError::NoDocument) };
            let op = ops.len().saturating_sub(1);
            let mut cx = Ctx {
                scale: scale.on(doc),
                doc,
                layers,
                styles,
                standard: standard.as_ref(),
                warnings: &mut warnings,
                texts: &mut texts,
                op,
                id: None,
                facts: Map::new(),
                swept: Bounds2::EMPTY,
                guard: guard.as_deref(),
            };
            // Adopted walls keep the user's look: no fill unless a batch asks for one.
            let bare = if wall_fill.is_some() { BTreeSet::new() } else { fill::unfilled(cx.doc) };
            fills = fill::refresh(&mut cx, area, wall_fill.as_ref().unwrap_or(&WallFill::default()), &bare, wall_fill.is_some())?;
        }
    }
    let st = tab_mut(s, entry.uid)?;
    if let Some(d) = work.take() {
        st.doc = Arc::new(d);
    }
    // A schedule drawn before the members or slab panels it counts shows them now.
    let counts = calc_schedule::recount(&st.doc);
    if !counts.is_empty() {
        let doc = Arc::make_mut(&mut st.doc);
        for (h, n) in counts {
            doc.modify_entity(h, |e| {
                if let EntityKind::Text(t) = &mut e.kind {
                    t.value = n;
                }
            })?;
        }
    }
    // A raw command may have made another layer current; the batch leaves CLAYER as it was.
    let clayer = entry.doc.header.str("CLAYER", "0");
    if st.doc.header.str("CLAYER", "0") != clayer {
        Arc::make_mut(&mut st.doc).header.set_str("CLAYER", &clayer);
    }
    // After the raw ops, which may erase or move what built ops drew.
    if region.is_some() || ops.iter().any(|op| !matches!(op, Op::Raw(_))) {
        agent::record(Arc::make_mut(&mut st.doc), region.as_ref(), ops, &mut results)?;
    }
    Ok(Applied { results, swept, warnings, fills })
}

/// The result of a finished batch on the drawing `doc` it left. Its check looks only at the
/// batch's own objects in its bbox: the user's earlier work there is not the agent's to fix.
fn outcome(doc: &Drawing, applied: Applied, scale: &str, standard: Option<&Standard>) -> Value {
    let results = settle(doc, applied.results);
    let batch: HashSet<Handle> = results.iter().flat_map(|m| m.handles.iter().copied()).collect();
    let bbox = batch.iter().filter_map(|h| doc.entity(*h)).fold(applied.swept, |b, e| b.union(&covers(doc, e)));
    let check = if bbox.is_empty() {
        json!({"findings": [], "checked": 0})
    } else {
        let by = standard.and_then(|st| st.check_standard.as_ref());
        check::check(doc, &check::Scope::batch(bbox, batch), &check::Rule::ALL, check::ROOM_MIN_M2, by, report::CHECK_LIMIT, false)
    };
    report::result(results, bbox, &applied.warnings, &applied.fills, check, scale, standard.map(|st| st.id.as_str()))
}

/// An op's result before the batch is settled; `wall` is the id of the wall a wall op drew.
struct Made {
    result: Value,
    handles: Vec<Handle>,
    wall: Option<String>,
}

/// The handles each op reports once the batch is done. A later op may cut or split a wall drawn
/// earlier in the batch, so a wall op reports its wall's lines as they end up; every op also
/// reports what else it made or changed that is still there and is not a line of those walls.
/// A closed wall op also reports its faces, so the caller can compare them with the sizes asked.
fn settle(doc: &Drawing, results: Vec<Made>) -> Vec<Made> {
    let walls: BTreeSet<String> = results.iter().filter_map(|m| m.wall.clone()).collect();
    let mut lines: BTreeMap<String, Vec<Handle>> = BTreeMap::new();
    let mut shapes = BTreeMap::new();
    if !walls.is_empty() {
        for f in wall::wall_faces(doc).into_iter().filter(|f| walls.contains(&f.wall)) {
            lines.entry(f.wall).or_default().push(f.handle);
        }
        shapes = wall::shapes(doc);
    }
    let owned: HashSet<Handle> = lines.values().flatten().copied().collect();
    results
        .into_iter()
        .map(|mut m| {
            if let Some(faces) = m.wall.as_ref().and_then(|id| shapes.get(id)).and_then(face_boxes) {
                m.result["faces"] = faces;
            }
            let mut seen = HashSet::new();
            let own = m.wall.as_ref().and_then(|id| lines.get(id)).cloned().unwrap_or_default();
            let others = m.handles.into_iter().filter(|h| doc.entity(*h).is_some() && !owned.contains(h));
            m.handles = own.into_iter().chain(others).filter(|h| seen.insert(*h)).collect();
            m
        })
        .collect()
}

/// The bounding boxes of a closed wall's two face loops; the inner face encloses the smaller area.
fn face_boxes(shape: &wall::Shape) -> Option<Value> {
    if !shape.closed {
        return None;
    }
    let (l, r) = shape.offsets();
    let mut loops = [l, r].map(|off| shape.face(off));
    loops.sort_by(|a, b| ring_area(b).total_cmp(&ring_area(a)));
    let [outer, inner] = loops.map(|face| {
        let b = Bounds2::from_points(face.iter().flat_map(|(a, b)| [*a, *b]));
        json!([[thousandth(b.min.x), thousandth(b.min.y)], [thousandth(b.max.x), thousandth(b.max.y)]])
    });
    Some(json!({"outer": outer, "inner": inner}))
}

fn ring_area(face: &[(Vec2, Vec2)]) -> f64 {
    shoelace(&face.iter().map(|(a, _)| *a).collect::<Vec<_>>()).abs()
}

/// `v` rounded to 0.001, without a negative zero.
fn thousandth(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0 + 0.0
}

fn tab(s: &Session, uid: u64) -> Result<&crate::DocState> {
    s.docs.iter().find(|d| d.uid == uid).ok_or(EngineError::NoDocument)
}

fn tab_mut(s: &mut Session, uid: u64) -> Result<&mut crate::DocState> {
    s.docs.iter_mut().find(|d| d.uid == uid).ok_or(EngineError::NoDocument)
}

/// What an entity covers. A dimension has no geometry of its own until it is drawn, so it
/// covers its definition points and the ends of its dimension line.
fn covers(d: &Drawing, e: &Entity) -> Bounds2 {
    match &e.kind {
        EntityKind::Dimension(dm) => {
            let (p1, p2, at) = (dm.p13.xy(), dm.p14.xy(), dm.defpt.xy());
            let mut b = Bounds2::from_points([p1, p2, at]);
            if let DimKind::Linear { rotation } = dm.kind {
                let along = Vec2::from_angle(rotation);
                b.add(at + along * (p1 - at).dot(along));
                b.add(at + along * (p2 - at).dot(along));
            }
            b
        }
        _ => entity_bounds(d, e, 0),
    }
}

/// A unitless drawing (INSUNITS 0) is drawn on as millimetres; the caller hears how sure that is.
fn units_warning(d: &Drawing) -> Option<Warning> {
    if d.header.i64("INSUNITS", 0) != 0 {
        return None;
    }
    let ext = d.extents(&Space::Model);
    let message = if ext.is_empty() {
        "The drawing has no units (INSUNITS 0) and is empty; values are taken as millimetres."
    } else if ext.width().max(ext.height()) >= 1000.0 {
        "The drawing has no units (INSUNITS 0); its size suggests millimetres, so values are taken as millimetres."
    } else {
        "The drawing has no units (INSUNITS 0) and is under 1000 units across, so its units are unknown; values are taken \
         as millimetres."
    };
    Some(Warning { code: "UNITS_ASSUMED", op: 0, message: message.into() })
}

/// Name the failing op; the batch has been undone by the time the caller reads this.
fn failed(i: usize, op: &Op, e: EngineError) -> EngineError {
    let why = match e {
        // pi-core asks the user for approval on this text, so it stays whole.
        EngineError::Other(msg) if crate::remote::is_guard(&msg) => return EngineError::Other(msg),
        EngineError::BadParams { cmd, msg } if cmd == ID => msg,
        other => other.to_string(),
    };
    invalid(format!("op {i} ({}) failed, nothing was drawn: {why}", op.name()))
}

pub(crate) fn invalid(msg: impl Into<String>) -> EngineError {
    bad(ID, msg)
}

/// A point within [`LIMIT`].
pub(crate) fn point(field: &str, [x, y]: Pt) -> Result<Vec2> {
    if x.is_finite() && y.is_finite() && x.abs() <= LIMIT && y.abs() <= LIMIT {
        Ok(Vec2::new(x, y))
    } else {
        Err(invalid(format!("`{field}` holds a point beyond ±{LIMIT:e}")))
    }
}

pub(crate) fn positive(field: &str, v: f64) -> Result<f64> {
    if v.is_finite() && v > 0.0 && v <= LIMIT { Ok(v) } else { Err(invalid(format!("`{field}` must be a positive number up to {LIMIT:e}"))) }
}

pub(crate) fn non_negative(field: &str, v: f64) -> Result<f64> {
    if (0.0..=LIMIT).contains(&v) { Ok(v) } else { Err(invalid(format!("`{field}` must be zero or a positive number up to {LIMIT:e}"))) }
}
