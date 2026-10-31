//! The user coordinate system (UCS, UbotCAD V5.8.1 #26): where typed coordinates are measured from
//! and which way ortho, polar tracking, the grid and snap run. CADCraft draws in the plan, so a
//! UCS here is an origin and the direction of its X axis in the XY plane, kept in the drawing as
//! AutoCAD does (UCSORG, UCSXDIR, UCSYDIR and UCSNAME; PUCS… in a layout's paper space). One
//! tilted out of the plan reads as its projection.

use cadcraft_doc::{Drawing, HVal, Space, Ucs};
use cadcraft_geom::Vec2;

/// How many earlier coordinate systems UCS Previous goes back through, as AutoCAD.
pub const MAX_PREVIOUS: usize = 10;

/// A coordinate system in the plan: its origin and its X axis's angle from world +X (radians).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub origin: Vec2,
    pub angle: f64,
}

impl Frame {
    /// The World Coordinate System.
    pub const WORLD: Frame = Frame { origin: Vec2::ZERO, angle: 0.0 };

    /// The frame with origin `origin` whose X axis points along `x_dir`; world-aligned when the
    /// direction is too short to read.
    pub fn along(origin: Vec2, x_dir: Vec2) -> Frame {
        let angle = if x_dir.is_finite() && x_dir.len() > 1e-12 { x_dir.angle() } else { 0.0 };
        Frame { origin, angle }
    }
    pub fn is_world(&self) -> bool {
        let a = cadcraft_geom::norm_angle(self.angle);
        self.origin.near(Vec2::ZERO, 1e-12) && (a < 1e-12 || a > std::f64::consts::TAU - 1e-12)
    }
    /// A point given in this frame, in world coordinates.
    pub fn to_world(&self, p: Vec2) -> Vec2 {
        self.origin + p.rotate(self.angle)
    }
    /// A world point in this frame's coordinates.
    pub fn to_local(&self, p: Vec2) -> Vec2 {
        (p - self.origin).rotate(-self.angle)
    }
    /// The frame's X and Y axes as world directions.
    pub fn axes(&self) -> [Vec2; 2] {
        let x = Vec2::from_angle(self.angle);
        [x, x.perp()]
    }
    /// The frame as a named UCS table entry.
    pub fn named(&self, name: &str) -> Ucs {
        let [x, y] = self.axes();
        Ucs { name: name.to_string(), origin: self.origin.to3(0.0), x_axis: x.to3(0.0), y_axis: y.to3(0.0) }
    }
    /// A named UCS read in the plan.
    pub fn of_named(u: &Ucs) -> Frame {
        let o = u.origin.xy();
        Frame::along(if o.is_finite() { o } else { Vec2::ZERO }, u.x_axis.xy())
    }
}

/// The header variable `name` of `space`'s UCS: `UCSORG` for model space, `PUCSORG` for paper.
fn var(space: &Space, name: &str) -> String {
    if space.is_paper() { format!("P{name}") } else { name.to_string() }
}

/// The current UCS of `space` in `d`.
pub fn current(d: &Drawing, space: &Space) -> Frame {
    let point = |n: &str| d.header.point(&var(space, n)).map(|p| p.xy()).filter(|p| p.is_finite());
    Frame::along(point("UCSORG").unwrap_or(Vec2::ZERO), point("UCSXDIR").unwrap_or(Vec2::X))
}

/// The name of `space`'s current UCS: empty when it is unnamed (the World, or one set without
/// saving it).
pub fn current_name(d: &Drawing, space: &Space) -> String {
    d.header.str(&var(space, "UCSNAME"), "")
}

/// Make `f` the current UCS of `space`, named `name` (empty: unnamed).
pub fn set_current(d: &mut Drawing, space: &Space, f: Frame, name: &str) {
    let [x, y] = f.axes();
    d.header.set(&var(space, "UCSORG"), HVal::Point(f.origin.to3(0.0)));
    d.header.set(&var(space, "UCSXDIR"), HVal::Point(x.to3(0.0)));
    d.header.set(&var(space, "UCSYDIR"), HVal::Point(y.to3(0.0)));
    d.header.set(&var(space, "UCSNAME"), HVal::Str(name.to_string()));
}

/// The named UCS `name` (case-insensitive).
pub fn find<'a>(d: &'a Drawing, name: &str) -> Option<&'a Ucs> {
    d.ucss.iter().find(|u| u.name.eq_ignore_ascii_case(name.trim()))
}

/// Whether `name` can name a UCS: not empty, not `*WORLD*`-style, and only characters a symbol
/// table name takes.
pub fn valid_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.chars().count() <= 255 && !n.contains(['<', '>', '/', '\\', '"', ':', ';', '?', '*', '|', ',', '=', '`'])
}

impl crate::Session {
    /// The UCS of the space commands act on.
    pub fn ucs(&self) -> Frame {
        self.state().map(|st| current(&st.doc, &st.edit_space())).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_turn_points_both_ways() {
        let f = Frame { origin: Vec2::new(10.0, 5.0), angle: std::f64::consts::FRAC_PI_2 };
        let w = f.to_world(Vec2::new(3.0, 0.0));
        assert!(w.near(Vec2::new(10.0, 8.0), 1e-9), "{w:?}");
        assert!(f.to_local(w).near(Vec2::new(3.0, 0.0), 1e-9));
        assert!(Frame::WORLD.is_world());
        assert!(!f.is_world());
        assert!(Frame::of_named(&f.named("A")).to_world(Vec2::X).near(f.to_world(Vec2::X), 1e-9));
    }

    #[test]
    fn the_ucs_lives_in_the_header_per_space() {
        let mut d = Drawing::new_metric();
        assert!(current(&d, &Space::Model).is_world());
        let f = Frame { origin: Vec2::new(1.0, 2.0), angle: 0.5 };
        set_current(&mut d, &Space::Model, f, "A");
        let g = current(&d, &Space::Model);
        assert!(g.origin.near(f.origin, 1e-12) && (g.angle - 0.5).abs() < 1e-12);
        assert_eq!(current_name(&d, &Space::Model), "A");
        assert!(current(&d, &Space::Paper("Layout1".into())).is_world());
    }
}
