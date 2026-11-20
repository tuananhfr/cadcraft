//! The layer each kind of drawn object goes on: a default per role, renamed by the caller's
//! `layers` parameter, and created with the role's colour, linetype and lineweight only when
//! something is drawn on it.

use cadcraft_doc::color::Color;
use cadcraft_doc::library::standard_linetypes_for;
use cadcraft_doc::{Common, Drawing, Layer, Lineweight};
use serde::Deserialize;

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
}

impl Role {
    const ALL: [Role; 8] = [Role::Grid, Role::Wall, Role::WallFill, Role::Door, Role::Window, Role::Room, Role::Dims, Role::Text];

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
        }
    }
}

pub(crate) struct Layers {
    names: Vec<(Role, String)>,
}

impl Layers {
    pub(crate) fn new(given: &LayerNames) -> std::result::Result<Self, String> {
        let mut names = Vec::with_capacity(Role::ALL.len());
        for role in Role::ALL {
            let name = match given.get(role) {
                Some(n) if valid_name(n) => n.trim().to_string(),
                Some(n) => return Err(format!("`layers`: {n:?} is not a valid layer name")),
                None => role.default_layer().0.to_string(),
            };
            names.push((role, name));
        }
        Ok(Layers { names })
    }

    pub(crate) fn name(&self, role: Role) -> &str {
        self.names.iter().find(|(r, _)| *r == role).map_or_else(|| role.default_layer().0, |(_, n)| n.as_str())
    }

    /// The same layers with `role` on `name`.
    pub(crate) fn with(&self, role: Role, name: &str) -> Layers {
        let names = self.names.iter().map(|(r, n)| (*r, if *r == role { name.to_string() } else { n.clone() })).collect();
        Layers { names }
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
fn valid_name(n: &str) -> bool {
    !n.trim().is_empty() && n.len() <= 255 && !n.chars().any(|c| c.is_control() || "<>/\\\":;?*|,=`".contains(c))
}
