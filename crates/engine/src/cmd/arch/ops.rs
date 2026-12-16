//! The operations of `arch.apply` as callers send them (contract C1). Unknown fields are refused
//! so a misspelt option fails loudly instead of being drawn with its default.

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

pub(crate) use super::locate::Loc;

/// A point `[x, y]` in drawing units.
pub(crate) type Pt = [f64; 2];

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub(crate) enum Op {
    Grid(Grid),
    Wall(Wall),
    Opening(Opening),
    Room(Room),
    Dims(Dims),
    Text(Text),
    Raw(Raw),
    Move(Move),
    Edit(Edit),
    Delete(Delete),
    Adopt(Adopt),
    Level(Level),
    #[serde(rename = "north_arrow")]
    NorthArrow(NorthArrow),
    #[serde(rename = "view_title")]
    ViewTitle(ViewTitle),
    #[serde(rename = "section_mark")]
    SectionMark(SectionMark),
    #[serde(rename = "elevation_mark")]
    ElevationMark(ElevationMark),
    #[serde(rename = "detail_mark")]
    DetailMark(DetailMark),
    Schedule(Schedule),
    Block(Block),
    Plan(Plan),
    Column(Column),
    Beam(Beam),
    Slab(Slab),
    Stair(Stair),
    Fixture(Fixture),
    Lift(Lift),
    Ramp(Ramp),
    Section(Section),
    Elevation(Elevation),
    Footing(Footing),
    #[serde(rename = "mep_point")]
    MepPoint(MepPoint),
    #[serde(rename = "mep_run")]
    MepRun(MepRun),
    Legend(Legend),
}

impl Op {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Op::Grid(_) => "grid",
            Op::Wall(_) => "wall",
            Op::Opening(_) => "opening",
            Op::Room(_) => "room",
            Op::Dims(_) => "dims",
            Op::Text(_) => "text",
            Op::Raw(_) => "raw",
            Op::Move(_) => "move",
            Op::Edit(_) => "edit",
            Op::Delete(_) => "delete",
            Op::Adopt(_) => "adopt",
            Op::Level(_) => "level",
            Op::NorthArrow(_) => "north_arrow",
            Op::ViewTitle(_) => "view_title",
            Op::SectionMark(_) => "section_mark",
            Op::ElevationMark(_) => "elevation_mark",
            Op::DetailMark(_) => "detail_mark",
            Op::Schedule(_) => "schedule",
            Op::Block(_) => "block",
            Op::Plan(_) => "plan",
            Op::Column(_) => "column",
            Op::Beam(_) => "beam",
            Op::Slab(_) => "slab",
            Op::Stair(_) => "stair",
            Op::Fixture(_) => "fixture",
            Op::Lift(_) => "lift",
            Op::Ramp(_) => "ramp",
            Op::Section(_) => "section",
            Op::Elevation(_) => "elevation",
            Op::Footing(_) => "footing",
            Op::MepPoint(_) => "mep_point",
            Op::MepRun(_) => "mep_run",
            Op::Legend(_) => "legend",
        }
    }

    /// What the op's own schema cannot say: an `edit` field the kind does not have, and the fields
    /// a section or elevation needs unless it is redrawn by its id.
    pub(crate) fn check(&self) -> std::result::Result<(), String> {
        match self {
            Op::Edit(e) => e.check(),
            Op::Section(x) => x.required(),
            Op::Elevation(x) => x.required(),
            _ => Ok(()),
        }
    }

    /// The caller's id for the op, echoed in the result.
    pub(crate) fn id(&self) -> Option<&str> {
        match self {
            Op::Grid(g) => g.id.as_deref(),
            Op::Wall(w) => w.id.as_deref(),
            Op::Opening(o) => o.id.as_deref(),
            Op::Room(r) => r.id.as_deref(),
            Op::Move(m) => Some(&m.id),
            Op::Edit(e) => Some(&e.id),
            Op::Delete(d) => Some(&d.id),
            Op::Level(l) => l.id.as_deref(),
            Op::NorthArrow(n) => n.id.as_deref(),
            Op::ViewTitle(v) => v.id.as_deref(),
            Op::SectionMark(m) => m.id.as_deref(),
            Op::ElevationMark(m) => m.id.as_deref(),
            Op::DetailMark(m) => m.id.as_deref(),
            Op::Schedule(s) => s.id.as_deref(),
            Op::Block(b) => b.id.as_deref(),
            Op::Plan(p) => Some(&p.id),
            Op::Column(c) => c.id.as_deref(),
            Op::Beam(b) => b.id.as_deref(),
            Op::Slab(s) => s.id.as_deref(),
            Op::Stair(s) => s.id.as_deref(),
            Op::Fixture(f) => f.id.as_deref(),
            Op::Lift(l) => l.id.as_deref(),
            Op::Ramp(r) => r.id.as_deref(),
            Op::Section(x) => x.id.as_deref(),
            Op::Elevation(x) => x.id.as_deref(),
            Op::Footing(f) => f.id.as_deref(),
            Op::MepPoint(p) => p.id.as_deref(),
            Op::MepRun(r) => r.id.as_deref(),
            _ => None,
        }
    }

    /// Whether the op draws a drafting symbol, a schedule or a block, whose objects carry their own
    /// `symbol` tag and id.
    pub(crate) fn draws_symbol(&self) -> bool {
        matches!(
            self,
            Op::Level(_)
                | Op::NorthArrow(_)
                | Op::ViewTitle(_)
                | Op::SectionMark(_)
                | Op::ElevationMark(_)
                | Op::DetailMark(_)
                | Op::Schedule(_)
                | Op::Block(_)
        )
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grid {
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
    #[serde(default)]
    pub labels_x: Option<Vec<String>>,
    #[serde(default)]
    pub labels_y: Option<Vec<String>>,
    #[serde(default)]
    pub extend: Option<f64>,
    /// Bubble diameter.
    #[serde(default)]
    pub bubble: Option<f64>,
    #[serde(default = "yes")]
    pub dims: bool,
    #[serde(default)]
    pub bubbles: Bubbles,
    #[serde(default)]
    pub id: Option<String>,
}

/// The axis ends that get a bubble, and so the sides that get dimensions: `start` is below and
/// left of the grid, `end` above and right.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Bubbles {
    #[default]
    Both,
    Start,
    End,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wall {
    pub path: Vec<Loc>,
    pub thickness: f64,
    /// An explicit choice for this new wall, without changing neighbouring walls' fills.
    pub fill: Option<bool>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub justify: Justify,
    #[serde(default)]
    pub id: Option<String>,
    /// The plan it stands on; by default the plan whose extent holds its first point.
    #[serde(default)]
    pub plan: Option<String>,
    /// Bottom above the plan's level, and height (`None`: up to the next level), in drawing units.
    #[serde(default)]
    pub base: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
}

/// Where the wall lies relative to its path; `left` and `right` follow the path direction,
/// `inside` and `outside` apply to closed walls only.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Justify {
    #[default]
    Center,
    Left,
    Right,
    Inside,
    Outside,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Opening {
    #[serde(rename = "type")]
    pub kind: OpeningKind,
    pub at: Loc,
    pub width: f64,
    #[serde(default)]
    pub wall: Option<String>,
    #[serde(default)]
    pub hinge: Option<Hinge>,
    #[serde(default)]
    pub side: Option<Side>,
    /// A point on the side a door's leaf opens to; it picks `side` whatever way the wall was drawn.
    #[serde(default)]
    pub into: Option<Loc>,
    /// A point the door's hinge jamb is nearer to; it picks `hinge`.
    #[serde(default)]
    pub hinge_toward: Option<Loc>,
    #[serde(default)]
    pub id: Option<String>,
    /// The opening's tag text (`D1`): a door or window tag is drawn beside it.
    #[serde(default)]
    pub mark: Option<String>,
    /// Drawing units, for the tag's size line and the schedules.
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default)]
    pub sill: Option<f64>,
    /// The top of the opening above the floor, drawing units.
    #[serde(default)]
    pub head: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OpeningKind {
    Door,
    Window,
    /// A doorway or passage without a door or window drawn in it: its jambs only.
    Gap,
}

/// The wall end, along the wall direction, a door hinges at.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Hinge {
    Start,
    End,
}

/// The side of the wall a door swings to.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Side {
    Left,
    Right,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Room {
    pub name: String,
    #[serde(default)]
    pub boundary: Option<Vec<Loc>>,
    #[serde(default)]
    pub pick: Option<Loc>,
    /// Lines added to the pick's walls, not drawn: they close an open passage.
    #[serde(default)]
    pub close: Option<Vec<[Loc; 2]>>,
    #[serde(default)]
    pub text_height: Option<f64>,
    /// A room already drawn with this id is replaced.
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dims {
    pub points: Vec<Loc>,
    /// Signed distance of the dimension line from the points, perpendicular to first → last
    /// (positive to the left of that direction).
    pub offset: f64,
    #[serde(default)]
    pub overall: bool,
    /// Dimension text height in drawing units.
    #[serde(default)]
    pub text_height: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Text {
    pub at: Loc,
    pub text: String,
    #[serde(default)]
    pub height: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Raw {
    pub command: String,
    #[serde(default)]
    pub params: Option<Value>,
}

/// The kinds of object the editing ops name by id.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Wall,
    Opening,
    Room,
    Dims,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Wall => "wall",
            Kind::Opening => "opening",
            Kind::Room => "room",
            Kind::Dims => "dims",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Move {
    #[serde(deserialize_with = "movable")]
    pub kind: Kind,
    pub id: String,
    /// A vector: under `frame: "ucs"` it turns with the UCS, never shifts with its origin.
    pub by: Pt,
}

/// The fields to change, checked against the kind by [`Edit::check`]; their values are checked
/// when the op runs.
#[derive(Debug, Deserialize)]
pub(crate) struct Edit {
    #[serde(deserialize_with = "editable")]
    pub kind: Kind,
    pub id: String,
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

impl Edit {
    fn check(&self) -> std::result::Result<(), String> {
        let known: &[&str] = match self.kind {
            Kind::Wall => &["thickness", "path", "justify", "closed", "fill"],
            Kind::Opening => &["wall", "type", "width", "at", "hinge", "side", "mark", "height", "sill"],
            Kind::Room => &["name", "boundary", "pick", "text_height"],
            Kind::Dims => &[],
        };
        match self.fields.keys().find(|k| !known.contains(&k.as_str())) {
            Some(field) => Err(format!("`{field}` does not apply to a {}", self.kind.name())),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Delete {
    pub kind: Kind,
    pub id: String,
}

/// What `adopt` takes from the user's drawing: the objects at `at` (the nearest within reach) or
/// crossing `window`, of `kinds` (all by default), reading walls on `layers` instead of the wall layers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Adopt {
    #[serde(default)]
    pub at: Option<Loc>,
    #[serde(default)]
    pub window: Option<[Pt; 2]>,
    #[serde(default)]
    pub kinds: Option<Vec<AdoptKind>>,
    #[serde(default)]
    pub layers: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AdoptKind {
    Wall,
    Axis,
    Room,
}

/// A level mark: `value` in drawing units above ±0.000, shown in metres.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Level {
    pub at: Loc,
    pub value: f64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A north arrow; `angle` is the direction of north in degrees counter-clockwise from +x.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NorthArrow {
    pub at: Loc,
    #[serde(default)]
    pub angle: Option<f64>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A view's title; `scale` ("1:N") is the one written under it, else the batch's.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewTitle {
    pub at: Loc,
    pub title: String,
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub scale: Option<String>,
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A section's cut line from `from` to `to`, its heads pointing to the `look` side.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SectionMark {
    pub from: Loc,
    pub to: Loc,
    pub label: String,
    #[serde(default)]
    pub sheet: Option<String>,
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub id: Option<String>,
}

/// The side of the line from → to a section looks toward.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Look {
    #[default]
    Left,
    Right,
}

/// An elevation marker: an arrow for each direction it names a view for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ElevationMark {
    pub at: Loc,
    pub labels: ElevationLabels,
    #[serde(default)]
    pub sheet: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// The elevation seen in each direction, on the drawing's axes.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ElevationLabels {
    #[serde(default)]
    pub up: Option<String>,
    #[serde(default)]
    pub down: Option<String>,
    #[serde(default)]
    pub left: Option<String>,
    #[serde(default)]
    pub right: Option<String>,
}

/// A detail callout at `at`, with a circle `around` the area the detail shows.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DetailMark {
    pub at: Loc,
    pub label: String,
    #[serde(default)]
    pub sheet: Option<String>,
    #[serde(default)]
    pub around: Option<Around>,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Around {
    pub center: Loc,
    pub radius: f64,
}

/// A table whose top-left corner is `at`: of the tagged openings of a door/window `kind` by mark,
/// or of the UbotBuild calculation `rows` of a members/water/electrical `kind`, from `source`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Schedule {
    pub kind: ScheduleKind,
    pub at: Loc,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub source: Option<ScheduleSource>,
    #[serde(default)]
    pub rows: Option<Vec<ScheduleRow>>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ScheduleKind {
    Door,
    Window,
    All,
    Members,
    Water,
    Electrical,
    /// The strips of a UbotBuild flat-slab calculation: thickness and top and bottom bars.
    Flatslab,
}

impl ScheduleKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            ScheduleKind::Door => "door",
            ScheduleKind::Window => "window",
            ScheduleKind::All => "all",
            ScheduleKind::Members => "members",
            ScheduleKind::Water => "water",
            ScheduleKind::Electrical => "electrical",
            ScheduleKind::Flatslab => "flatslab",
        }
    }

    /// Whether the table lists calculation rows rather than the drawing's openings.
    pub(crate) fn of_rows(self) -> bool {
        matches!(self, ScheduleKind::Members | ScheduleKind::Water | ScheduleKind::Electrical | ScheduleKind::Flatslab)
    }
}

/// Where a schedule's rows come from: UbotBuild calculation jobs, or for members the design basis
/// (`jobs` then names the basis), and whether an engineer reviewed them.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScheduleSource {
    pub system: SourceSystem,
    pub project_id: u64,
    pub jobs: Vec<String>,
    pub calculation_ids: Vec<String>,
    pub reviewed: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SourceSystem {
    Ubotbuild,
    /// Member sizes read from the design basis, with no calculation behind them.
    Basis,
}

/// One calculation row: its mark or run reference `key`, its cells, and whether its check passed.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScheduleRow {
    pub key: String,
    pub cells: Map<String, Value>,
    #[serde(default = "yes")]
    pub ok: bool,
}

/// An INSERT of block `name` at `at`, turned `rotation` degrees, its attributes set by tag; at the
/// plot scale unless `scaled` is false, on `layer` or else the symbol layer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Block {
    pub name: String,
    pub at: Loc,
    #[serde(default)]
    pub rotation: Option<f64>,
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
    #[serde(default)]
    pub scaled: Option<bool>,
    #[serde(default)]
    pub layer: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A floor plan: the region `extent` it occupies, its building origin and the level it shows.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub discipline: Discipline,
    pub level: PlanLevel,
    pub origin: Loc,
    pub extent: [Pt; 2],
    /// The plan drawn as this one's background.
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub replace: bool,
}

/// A level as a plan names it: `elevation` above ±0.000 and `height` floor to floor, in drawing
/// units.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanLevel {
    pub id: String,
    pub name: String,
    pub elevation: f64,
    #[serde(default)]
    pub height: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Discipline {
    #[default]
    Arch,
    Structure,
    Water,
    Electrical,
}

impl Discipline {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Discipline::Arch => "arch",
            Discipline::Structure => "structure",
            Discipline::Water => "water",
            Discipline::Electrical => "electrical",
        }
    }
}

/// A column at `at`: a rectangle `[width, depth]` turned `angle` degrees, or a circle `[diameter]`,
/// or the size of the member schedule's row `mark`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Column {
    pub at: Loc,
    #[serde(default)]
    pub size: Option<Vec<f64>>,
    #[serde(default)]
    pub mark: Option<String>,
    #[serde(default)]
    pub shape: Option<ColumnShape>,
    #[serde(default)]
    pub angle: Option<f64>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub base: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ColumnShape {
    Rect,
    Round,
}

/// A beam along `path`, `width` wide and `depth` deep or sized by the member schedule's row `mark`;
/// `top` is its top above where the plan puts beams.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Beam {
    pub path: Vec<Loc>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub depth: Option<f64>,
    #[serde(default)]
    pub mark: Option<String>,
    #[serde(default)]
    pub top: Option<f64>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    /// A concept beam: its path only, no size, on the concept layer.
    #[serde(default)]
    pub concept: bool,
}

/// A slab: `boundary` (two points are a rectangle) or the outer faces of the plan's walls, with `holes`;
/// `top` is its top above the level.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Slab {
    #[serde(default)]
    pub boundary: Option<Vec<Loc>>,
    #[serde(default)]
    pub from_walls: bool,
    #[serde(default)]
    pub holes: Vec<Vec<Loc>>,
    #[serde(default)]
    pub thickness: Option<f64>,
    #[serde(default)]
    pub top: Option<f64>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    /// A concept slab panel: its outline only, no thickness, on the concept layer.
    #[serde(default)]
    pub concept: bool,
    /// A row key of the flat-slab schedule: the slab takes its thickness and is labelled with it.
    #[serde(default)]
    pub mark: Option<String>,
}

/// A stair from the middle of its foot, `start`, going up toward `angle` degrees, `width` wide, with
/// `landings` after the risers they name.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stair {
    pub start: Loc,
    pub angle: f64,
    pub width: f64,
    #[serde(default)]
    pub risers: Option<u32>,
    #[serde(default)]
    pub going: Option<f64>,
    #[serde(default)]
    pub landings: Vec<Landing>,
    #[serde(default)]
    pub show: Option<StairShow>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A landing after riser `at`, the next run turning `turn` degrees (0, 90, -90, 180, -180).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Landing {
    pub at: u32,
    pub turn: f64,
}

/// How a plan sees a stair: on its own floor, cut at the cut plane; from the floor above; or whole.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum StairShow {
    #[default]
    Base,
    Top,
    Full,
}

/// An INSERT of `symbol`, a block of the drawing or else a built-in symbol, at `at` turned `angle` degrees.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fixture {
    pub symbol: String,
    pub at: Loc,
    #[serde(default)]
    pub angle: Option<f64>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// What an MEP point or run carries: water (cold, hot, drain, vent) or electricity (lighting, power).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MepSystem {
    Cold,
    Hot,
    Drain,
    Vent,
    Lighting,
    Power,
}

impl MepSystem {
    pub(crate) fn name(self) -> &'static str {
        match self {
            MepSystem::Cold => "cold",
            MepSystem::Hot => "hot",
            MepSystem::Drain => "drain",
            MepSystem::Vent => "vent",
            MepSystem::Lighting => "lighting",
            MepSystem::Power => "power",
        }
    }
}

/// An MEP symbol: an INSERT of `symbol` (a block of the drawing, else a built-in one) at `at` on its
/// system's layer, with the circuit `ref` or, on sketches only, a free `label` beside it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MepPoint {
    pub system: MepSystem,
    pub symbol: String,
    pub at: Loc,
    #[serde(default)]
    pub angle: Option<f64>,
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// An MEP run along `path` on its system's layer; on water and electrical plans `ref` names the
/// schedule row it is labelled from.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MepRun {
    pub system: MepSystem,
    pub path: Vec<Loc>,
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A legend at `at` of the symbols and run systems `plan` uses.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Legend {
    pub at: Loc,
    #[serde(default)]
    pub plan: Option<String>,
}

/// A lift shaft from its corner `at`, `size` [width, depth] turned `angle` degrees about `at`, its door
/// `door_width` wide in the middle of `door_side`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lift {
    pub at: Loc,
    pub size: [f64; 2],
    #[serde(default)]
    pub angle: Option<f64>,
    #[serde(default)]
    pub door_side: DoorSide,
    #[serde(default)]
    pub door_width: Option<f64>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// The side of a lift shaft its door is on, before the shaft is turned.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DoorSide {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

/// A ramp along its centre line `path`, from the bottom to the top, `width` wide, rising `rise`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ramp {
    pub path: Vec<Loc>,
    pub width: f64,
    pub rise: f64,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A footing centred on `at`, turned `angle` degrees, sized by the member schedule's row `mark`; `top`
/// is its top above the level of its structure plan.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Footing {
    pub at: Loc,
    pub mark: String,
    #[serde(default)]
    pub angle: Option<f64>,
    #[serde(default)]
    pub top: Option<f64>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

/// A section of the building cut along `cut`, given in `plan`'s coordinates, seen toward the `look`
/// side up to `depth` beyond it; level ±0.000 at the cut's first point is drawn at `at`. Redrawing
/// one by its id (`replace`), a field left out keeps the old section's value.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Section {
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub cut: Option<[Loc; 2]>,
    #[serde(default)]
    pub look: Option<Look>,
    #[serde(default)]
    pub depth: Option<f64>,
    #[serde(default)]
    pub at: Option<Loc>,
    #[serde(default)]
    pub ground: Option<f64>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub id: Option<String>,
}

impl Section {
    fn required(&self) -> std::result::Result<(), String> {
        if self.replace && self.id.is_some() {
            return Ok(());
        }
        first_missing(&[("plan", self.plan.is_some()), ("cut", self.cut.is_some()), ("at", self.at.is_some())])
    }
}

/// An elevation of the building's `facing` side, seen from outside; its level ±0.000 at the left end
/// of the view, 1000 mm beyond the building, is drawn at `at`. `plan` gives the grid axes it shows.
/// Redrawing one by its id (`replace`), a field left out keeps the old elevation's value.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Elevation {
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub facing: Option<Facing>,
    #[serde(default)]
    pub at: Option<Loc>,
    #[serde(default)]
    pub ground: Option<f64>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub id: Option<String>,
}

impl Elevation {
    fn required(&self) -> std::result::Result<(), String> {
        if self.replace && self.id.is_some() {
            return Ok(());
        }
        first_missing(&[("plan", self.plan.is_some()), ("facing", self.facing.is_some()), ("at", self.at.is_some())])
    }
}

/// Serde's error for the first field of `fields` (name, given) not given, in its words, so a new
/// view's required fields read as they did when the schema itself required them.
fn first_missing(fields: &[(&str, bool)]) -> std::result::Result<(), String> {
    match fields.iter().find(|(_, given)| !given) {
        Some((name, _)) => Err(format!("missing field `{name}`")),
        None => Ok(()),
    }
}

/// The side of the building an elevation shows, with +y as north.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Facing {
    South,
    North,
    East,
    West,
}

/// A room is redrawn from its walls or its boundary, never moved on its own.
fn movable<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Kind, D::Error> {
    match Kind::deserialize(d)? {
        Kind::Room => Err(D::Error::unknown_variant("room", &["wall", "opening", "dims"])),
        kind => Ok(kind),
    }
}

/// A dimension chain is redrawn from what it measures, never edited.
fn editable<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Kind, D::Error> {
    match Kind::deserialize(d)? {
        Kind::Dims => Err(D::Error::unknown_variant("dims", &["wall", "opening", "room"])),
        kind => Ok(kind),
    }
}

fn yes() -> bool {
    true
}
