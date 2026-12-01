//! Linetypes laid along lines, circles and closed polylines where AutoCAD 2025 plots them
//! (acadiso.lin CENTER: 31.75, -6.35, 6.35, -6.35).

use cadcraft_doc::{Circle, Common, Drawing, EntityKind, Line, Linetype, LwPolyline, Space};
use cadcraft_geom::{PolyVertex, Vec2, Vec3};
use cadcraft_render::{Kind, Options, build};

fn drawing(kind: EntityKind) -> Drawing {
    let mut d = Drawing::new_metric();
    d.linetypes.push(Linetype::simple("CENTER", "", &[31.75, -6.35, 6.35, -6.35]));
    d.add(&Space::Model, Common { linetype: "CENTER".into(), ..Default::default() }, kind).unwrap();
    d
}

/// The dashes drawn, as polylines in drawing order.
fn dashes(d: &Drawing) -> Vec<Vec<Vec2>> {
    let l = build(d, &Space::Model, &Options::default());
    l.prims.iter().filter(|p| p.kind == Kind::Polyline).map(|p| l.points(p).to_vec()).collect()
}

fn length(pts: &[Vec2]) -> f64 {
    pts.windows(2).map(|w| w[0].dist(w[1])).sum()
}

#[test]
fn a_line_starts_and_ends_with_the_same_dash() {
    // 180 = 3 × 50.8 + 27.6: AutoCAD draws end dashes of 29.83 (measured), (31.75 + 27.6) / 2.
    let d = dashes(&drawing(EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(180.0, 0.0, 0.0) })));
    assert_eq!(d.len(), 7);
    assert!((length(&d[0]) - 29.675).abs() < 1e-6 && (length(&d[6]) - 29.675).abs() < 1e-6);
    assert!((d[2][0].x - 48.725).abs() < 1e-6, "{:?}", d[2]);
    // Shorter than the pattern: solid.
    let d = dashes(&drawing(EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(40.0, 0.0, 0.0) })));
    assert_eq!(d.len(), 1);
    assert!((length(&d[0]) - 40.0).abs() < 1e-9);
}

#[test]
fn a_circle_holds_whole_patterns_from_angle_zero() {
    // 2π × 34.77 = 218.47 = 4.3 patterns: AutoCAD draws 4 of 54.62, the first from angle 0.
    let d = dashes(&drawing(EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 34.77 })));
    assert_eq!(d.len(), 8);
    assert!(d[0][0].dist(Vec2::new(34.77, 0.0)) < 1e-6, "{:?}", d[0][0]);
    let arc = |pts: &[Vec2]| length(pts);
    assert!((arc(&d[0]) - 34.14).abs() < 0.05, "{}", arc(&d[0]));
}

#[test]
fn a_closed_plinegen_polyline_starts_at_its_second_vertex() {
    // 40 × 30, closed, PLINEGEN: 140 = 3 patterns of 46.67; AutoCAD starts the long dash at the
    // second vertex (40, 0).
    let p = LwPolyline {
        vertices: [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)].iter().map(|&(x, y)| PolyVertex::new(Vec2::new(x, y))).collect(),
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: true,
    };
    let d = dashes(&drawing(EntityKind::LwPolyline(p)));
    assert_eq!(d.len(), 6);
    assert!(d[0][0].dist(Vec2::new(40.0, 0.0)) < 1e-9, "{:?}", d[0]);
    assert!((length(&d[0]) - 31.75 * 140.0 / 152.4).abs() < 1e-6, "{}", length(&d[0]));
}
