//! The operations of `arch.apply` as callers send them (contract C1). Unknown fields are refused
//! so a misspelt option fails loudly instead of being drawn with its default.

use serde::Deserialize;
use serde_json::Value;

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
    Delete(Delete),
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
            Op::Delete(_) => "delete",
        }
    }

    /// The caller's id for the op, echoed in the result.
    pub(crate) fn id(&self) -> Option<&str> {
        match self {
            Op::Grid(g) => g.id.as_deref(),
            Op::Wall(w) => w.id.as_deref(),
            Op::Opening(o) => o.id.as_deref(),
            Op::Room(r) => r.id.as_deref(),
            Op::Delete(d) => Some(&d.id),
            _ => None,
        }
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
    pub path: Vec<Pt>,
    pub thickness: f64,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub justify: Justify,
    #[serde(default)]
    pub id: Option<String>,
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
    pub at: Pt,
    pub width: f64,
    #[serde(default)]
    pub wall: Option<String>,
    #[serde(default)]
    pub hinge: Option<Hinge>,
    #[serde(default)]
    pub side: Option<Side>,
    /// A point on the side a door's leaf opens to; it picks `side` whatever way the wall was drawn.
    #[serde(default)]
    pub into: Option<Pt>,
    /// A point the door's hinge jamb is nearer to; it picks `hinge`.
    #[serde(default)]
    pub hinge_toward: Option<Pt>,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OpeningKind {
    Door,
    Window,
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
    pub boundary: Option<Vec<Pt>>,
    #[serde(default)]
    pub pick: Option<Pt>,
    /// Lines added to the pick's walls, not drawn: they close an open passage.
    #[serde(default)]
    pub close: Option<Vec<[Pt; 2]>>,
    #[serde(default)]
    pub text_height: Option<f64>,
    /// A room already drawn with this id is replaced.
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dims {
    pub points: Vec<Pt>,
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
    pub at: Pt,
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
pub(crate) struct Delete {
    pub kind: Kind,
    pub id: String,
}

fn yes() -> bool {
    true
}
