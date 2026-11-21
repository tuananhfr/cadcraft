//! The layer each kind of drawn object goes on: the caller's `layers` parameter, else the
//! standard's layer for the role, else a default per role; created with the role's colour,
//! linetype and lineweight only when something is drawn on it.

use cadcraft_doc::color::Color;
use cadcraft_doc::library::standard_linetypes_for;
use cadcraft_doc::{Common, Drawing, Layer, Lineweight};
use serde::Deserialize;

use super::standard::Standard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Grid,
    Wall,
    WallFill,
    Door,
    Window,
    Room,
    Dims,
    Text,
    Symbol,
    Table,
}

impl Role {
    const ALL: [Role; 10] =
        [Role::Grid, Role::Wall, Role::WallFill, Role::Door, Role::Window, Role::Room, Role::Dims, Role::Text, Role::Symbol, Role::Table];

    /// The role's keys in the standard's `layers`: pi-core names the cut-wall fill `hatch`.
    fn standard_keys(self) -> &'static [&'static str] {
        match self {
            Role::WallFill => &["wall_fill", "hatch"],
            Role::Grid => &["grid"],
            Role::Wall => &["wall"],
            Role::Door => &["door"],
            Role::Window => &["window"],
            Role::Room => &["room"],
            Role::Dims => &["dims"],
            Role::Text => &["text"],
            Role::Symbol => &["symbol"],
            Role::Table => &["table"],
        }
    }

    /// Name, colour, linetype and lineweight (1/100 mm) of the role's layer when the batch creates it.
    fn default_layer(self) -> (&'static str, u8, &'static str, u16) {
        match self {
            Role::Grid => ("A-GRID", 1, "CENTER", 18),
            Role::Wall => ("A-WALL", 7, "Continuous", 50),
            Role::WallFill => ("A-WALL-PATT", 8, "Continuous", 9),
            Role::Door => ("A-DOOR", 2, "Continuous", 25),
            Role::Window => ("A-WIND", 4, "Continuous", 25),
            Role::Room => ("A-ROOM", 6, "Continuous", 25),
            Role::Dims => ("A-DIMS", 3, "Continuous", 18),
            Role::Text => ("A-ANNO", 3, "Continuous", 25),
            Role::Symbol => ("A-SYMB", 3, "Continuous", 18),
            Role::Table => ("A-TABL", 7, "Continuous", 18),
        }
    }
}

/// The `layers` parameter: role → layer name.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayerNames {
    grid: Option<String>,
    wall: Option<String>,
    wall_fill: Option<String>,
    door: Option<String>,
    window: Option<String>,
    room: Option<String>,
    dims: Option<String>,
    text: Option<String>,
    symbol: Option<String>,
    table: Option<String>,
}

impl LayerNames {
    fn get(&self, role: Role) -> Option<&String> {
        match role {
            Role::Grid => self.grid.as_ref(),
            Role::Wall => self.wall.as_ref(),
            Role::WallFill => self.wall_fill.as_ref(),
            Role::Door => self.door.as_ref(),
            Role::Window => self.window.as_ref(),
            Role::Room => self.room.as_ref(),
            Role::Dims => self.dims.as_ref(),
            Role::Text => self.text.as_ref(),
            Role::Symbol => self.symbol.as_ref(),
            Role::Table => self.table.as_ref(),
        }
    }
}

/// The layer of each role, and whether the standard named it.
pub(crate) struct Layers {
    names: Vec<(Role, String, bool)>,
}

impl Layers {
    pub(crate) fn new(given: &LayerNames, standard: Option<&Standard>) -> std::result::Result<Self, String> {
        let mut names = Vec::with_capacity(Role::ALL.len());
        for role in Role::ALL {
            let entry = match (given.get(role), standard.and_then(|s| role.standard_keys().iter().find_map(|k| s.layer(k)))) {
                (Some(n), _) if valid_name(n) => (role, n.trim().to_string(), false),
                (Some(n), _) => return Err(format!("`layers`: {n:?} is not a valid layer name")),
                (None, Some(n)) if valid_name(n) => (role, n.trim().to_string(), true),
                (None, Some(n)) => return Err(format!("`standard.layers`: {n:?} is not a valid layer name")),
                (None, None) => (role, role.default_layer().0.to_string(), false),
            };
            names.push(entry);
        }
        Ok(Layers { names })
    }

    pub(crate) fn name(&self, role: Role) -> &str {
        self.names.iter().find(|(r, ..)| *r == role).map_or_else(|| role.default_layer().0, |(_, n, _)| n.as_str())
    }

    /// The same layers with `role` on `name`.
    pub(crate) fn with(&self, role: Role, name: &str) -> Layers {
        let names = self.names.iter().map(|(r, n, s)| if *r == role { (*r, name.to_string(), false) } else { (*r, n.clone(), *s) }).collect();
        Layers { names }
    }

    /// The standard's layer for `role` when the drawing lacks it, so it is about to be created
    /// with the role's defaults.
    pub(crate) fn standard_missing(&self, doc: &Drawing, role: Role) -> Option<&str> {
        let (_, name, _) = self.names.iter().find(|(r, _, from_standard)| *r == role && *from_standard)?;
        doc.layer(name).is_none().then_some(name.as_str())
    }

    /// Properties for a new object of `role`: its layer (created when missing, with the role's
    /// colour, linetype and lineweight) and everything else ByLayer, so the layer decides how it looks.
    pub(crate) fn common(&self, doc: &mut Drawing, role: Role) -> Common {
        let name = self.name(role);
        let layer = match doc.layer(name) {
            // The table's spelling: layer names compare without case.
            Some(l) => l.name.clone(),
            None => {
                let (_, color, linetype, lineweight) = role.default_layer();
                if doc.linetype(linetype).is_none()
                    && let Some(lt) = standard_linetypes_for(doc).into_iter().find(|l| l.name.eq_ignore_ascii_case(linetype))
                {
                    doc.linetypes.push(lt);
                }
                doc.layers.push(Layer {
                    name: name.to_string(),
                    color: Color::Index(color),
                    linetype: linetype.to_string(),
                    lineweight: Lineweight::Mm100(lineweight),
                    ..Layer::default()
                });
                name.to_string()
            }
        };
        Common { layer, ..Common::default() }
    }
}

/// The rule LAYER applies to new names.
pub(crate) fn valid_name(n: &str) -> bool {
    !n.trim().is_empty() && n.len() <= 255 && !n.chars().any(|c| c.is_control() || "<>/\\\":;?*|,=`".contains(c))
}
