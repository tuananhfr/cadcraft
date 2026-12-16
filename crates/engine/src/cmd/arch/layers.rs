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
    Plan,
    Column,
    StructColumn,
    Beam,
    Slab,
    Stair,
    Lift,
    Ramp,
    Footing,
    Fixture,
    Furniture,
    Mark,
    Background,
    SectionCut,
    SectionHatch,
    SectionBeyond,
    ElevationOutline,
    Elevation,
    LevelLine,
    WaterCold,
    WaterHot,
    Drain,
    Vent,
    Lighting,
    Power,
    /// Concept members: a layout without sizes, for the engineer.
    Concept,
}

impl Role {
    const ALL: [Role; 36] = [
        Role::Grid,
        Role::Wall,
        Role::WallFill,
        Role::Door,
        Role::Window,
        Role::Room,
        Role::Dims,
        Role::Text,
        Role::Symbol,
        Role::Table,
        Role::Plan,
        Role::Column,
        Role::StructColumn,
        Role::Beam,
        Role::Slab,
        Role::Stair,
        Role::Lift,
        Role::Ramp,
        Role::Footing,
        Role::Fixture,
        Role::Furniture,
        Role::Mark,
        Role::Background,
        Role::SectionCut,
        Role::SectionHatch,
        Role::SectionBeyond,
        Role::ElevationOutline,
        Role::Elevation,
        Role::LevelLine,
        Role::WaterCold,
        Role::WaterHot,
        Role::Drain,
        Role::Vent,
        Role::Lighting,
        Role::Power,
        Role::Concept,
    ];

    /// The role's keys in the standard's `layers`: pi-core names the cut-wall fill `hatch`, and a
    /// member schedule is drawn as a table.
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
            Role::Table => &["table", "schedule"],
            Role::Plan => &["plan"],
            Role::Column => &["column"],
            Role::StructColumn => &["struct_column"],
            Role::Beam => &["beam"],
            Role::Slab => &["slab"],
            Role::Stair => &["stair"],
            Role::Lift => &["lift"],
            Role::Ramp => &["ramp"],
            Role::Footing => &["footing"],
            Role::Fixture => &["fixture"],
            Role::Furniture => &["furniture"],
            Role::Mark => &["mark"],
            Role::Background => &["background"],
            Role::SectionCut => &["section_cut"],
            Role::SectionHatch => &["section_hatch"],
            Role::SectionBeyond => &["section_beyond"],
            Role::ElevationOutline => &["elevation_outline"],
            Role::Elevation => &["elevation"],
            Role::LevelLine => &["level"],
            Role::WaterCold => &["water_cold"],
            Role::WaterHot => &["water_hot"],
            Role::Drain => &["drain"],
            Role::Vent => &["vent"],
            Role::Lighting => &["lighting"],
            Role::Power => &["power"],
            Role::Concept => &["concept"],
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
            Role::Plan => ("A-ANNO-TTLB", 7, "Continuous", 35),
            Role::Column => ("A-COLS", 7, "Continuous", 50),
            Role::StructColumn => ("S-COLS", 7, "Continuous", 50),
            Role::Beam => ("S-BEAM", 6, "HIDDEN", 25),
            Role::Slab => ("A-SLAB", 8, "Continuous", 18),
            Role::Stair => ("A-FLOR-STRS", 2, "Continuous", 25),
            Role::Lift => ("A-FLOR-EVTR", 5, "Continuous", 25),
            Role::Ramp => ("A-FLOR-RAMP", 2, "Continuous", 25),
            Role::Footing => ("S-FNDN", 3, "Continuous", 35),
            Role::Fixture => ("P-SANR-FIXT", 4, "Continuous", 18),
            Role::Furniture => ("I-FURN", 8, "Continuous", 18),
            Role::Mark => ("S-ANNO", 3, "Continuous", 25),
            Role::Background => ("A-BKGD", 8, "Continuous", 13),
            Role::SectionCut => ("A-SECT-MCUT", 7, "Continuous", 50),
            Role::SectionHatch => ("A-SECT-PATT", 8, "Continuous", 9),
            Role::SectionBeyond => ("A-SECT-MBND", 8, "Continuous", 18),
            Role::ElevationOutline => ("A-ELEV-OTLN", 7, "Continuous", 50),
            Role::Elevation => ("A-ELEV", 8, "Continuous", 18),
            Role::LevelLine => ("A-LEVL", 1, "CENTER", 18),
            Role::WaterCold => ("P-DOMW-CWTR", 4, "Continuous", 35),
            Role::WaterHot => ("P-DOMW-HWTR", 1, "Continuous", 35),
            Role::Drain => ("P-SANR", 30, "DASHED", 35),
            Role::Vent => ("P-VENT", 3, "HIDDEN", 25),
            Role::Lighting => ("E-LITE", 2, "Continuous", 25),
            Role::Power => ("E-POWR", 6, "Continuous", 25),
            Role::Concept => ("S-CONCEPT", 30, "DASHED", 25),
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
    /// Another name for `table`.
    schedule: Option<String>,
    plan: Option<String>,
    column: Option<String>,
    struct_column: Option<String>,
    beam: Option<String>,
    slab: Option<String>,
    stair: Option<String>,
    lift: Option<String>,
    ramp: Option<String>,
    footing: Option<String>,
    fixture: Option<String>,
    furniture: Option<String>,
    mark: Option<String>,
    background: Option<String>,
    section_cut: Option<String>,
    section_hatch: Option<String>,
    section_beyond: Option<String>,
    elevation_outline: Option<String>,
    elevation: Option<String>,
    level: Option<String>,
    water_cold: Option<String>,
    water_hot: Option<String>,
    drain: Option<String>,
    vent: Option<String>,
    lighting: Option<String>,
    power: Option<String>,
    concept: Option<String>,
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
            Role::Table => self.table.as_ref().or(self.schedule.as_ref()),
            Role::Plan => self.plan.as_ref(),
            Role::Column => self.column.as_ref(),
            Role::StructColumn => self.struct_column.as_ref(),
            Role::Beam => self.beam.as_ref(),
            Role::Slab => self.slab.as_ref(),
            Role::Stair => self.stair.as_ref(),
            Role::Lift => self.lift.as_ref(),
            Role::Ramp => self.ramp.as_ref(),
            Role::Footing => self.footing.as_ref(),
            Role::Fixture => self.fixture.as_ref(),
            Role::Furniture => self.furniture.as_ref(),
            Role::Mark => self.mark.as_ref(),
            Role::Background => self.background.as_ref(),
            Role::SectionCut => self.section_cut.as_ref(),
            Role::SectionHatch => self.section_hatch.as_ref(),
            Role::SectionBeyond => self.section_beyond.as_ref(),
            Role::ElevationOutline => self.elevation_outline.as_ref(),
            Role::Elevation => self.elevation.as_ref(),
            Role::LevelLine => self.level.as_ref(),
            Role::WaterCold => self.water_cold.as_ref(),
            Role::WaterHot => self.water_hot.as_ref(),
            Role::Drain => self.drain.as_ref(),
            Role::Vent => self.vent.as_ref(),
            Role::Lighting => self.lighting.as_ref(),
            Role::Power => self.power.as_ref(),
            Role::Concept => self.concept.as_ref(),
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
                ensure_linetype(doc, linetype);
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

/// Copy linetype `name` from the library into the drawing when the drawing lacks it.
pub(crate) fn ensure_linetype(doc: &mut Drawing, name: &str) {
    if doc.linetype(name).is_none()
        && let Some(lt) = standard_linetypes_for(doc).into_iter().find(|l| l.name.eq_ignore_ascii_case(name))
    {
        doc.linetypes.push(lt);
    }
}

/// The rule LAYER applies to new names.
pub(crate) fn valid_name(n: &str) -> bool {
    !n.trim().is_empty() && n.len() <= 255 && !n.chars().any(|c| c.is_control() || "<>/\\\":;?*|,=`".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_roles_carry_linetype_and_lineweight() {
        let layers = Layers::new(&LayerNames::default(), None).unwrap();
        let mut doc = Drawing::default();
        layers.common(&mut doc, Role::Beam);
        let beam = doc.layer("S-BEAM").unwrap();
        assert_eq!(beam.linetype, "HIDDEN");
        assert_eq!(beam.lineweight, Lineweight::Mm100(25));
        assert_eq!(beam.color, Color::Index(6));
        assert!(doc.linetype("HIDDEN").is_some());
    }
}
