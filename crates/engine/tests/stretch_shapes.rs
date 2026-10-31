//! STRETCH as AutoCAD does it (UbotCAD V5.8.1 feedback #28 "STRETCH doesn't work"): objects
//! selected before the command stretch with the crossing window that selected them; arcs move
//! the ends inside and keep their height; hatch, spline and 3D polyline vertices inside move.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Common, EntityKind, Handle, Polyline3d, Space};
use cadcraft_engine::geom::{Spline, Vec2, Vec3};
use serde_json::{Value, json};

fn handle(v: &Value) -> Handle {
    let h = v["handles"][0].as_str().or_else(|| v["handle"].as_str()).unwrap();
    Handle::parse_hex(h).unwrap()
}

fn kind(s: &Session, h: Handle) -> EntityKind {
    s.doc().unwrap().entity(h).unwrap().kind.clone()
}

fn near(p: Vec2, x: f64, y: f64) -> bool {
    (p.x - x).abs() < 1e-9 && (p.y - y).abs() < 1e-9
}

fn line_ends(s: &Session, h: Handle) -> (Vec2, Vec2) {
    match kind(s, h) {
        EntityKind::Line(l) => (l.a.xy(), l.b.xy()),
        k => panic!("not a line: {k:?}"),
    }
}

#[test]
fn objects_selected_by_a_crossing_window_before_the_command_stretch() {
    let mut s = Session::new();
    let h = handle(&s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap());
    // Right to left: a crossing window over the right end.
    s.idle_click(Vec2::new(12.0, 1.0), false).unwrap();
    s.idle_click(Vec2::new(8.0, -1.0), false).unwrap();
    assert_eq!(s.selection(), vec![h]);
    s.script("STRETCH\n0,0\n5,0\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    let (a, b) = line_ends(&s, h);
    assert!(near(a, 0.0, 0.0) && near(b, 15.0, 0.0), "{a:?} {b:?}");
}

#[test]
fn an_object_picked_before_the_command_moves_whole() {
    let mut s = Session::new();
    let h = handle(&s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap());
    s.idle_click(Vec2::new(5.0, 0.0), false).unwrap();
    assert_eq!(s.selection(), vec![h]);
    s.script("STRETCH\n0,0\n5,0\n").unwrap();
    let (a, b) = line_ends(&s, h);
    assert!(near(a, 5.0, 0.0) && near(b, 15.0, 0.0), "{a:?} {b:?}");
}

#[test]
fn an_arc_moves_the_end_inside_and_keeps_its_height() {
    let mut s = Session::new();
    // A quarter from (10, 0) to (0, 10) about the origin: height 10·(1 − cos 45°) over its chord.
    let h = handle(&s.execute("arc", &json!({ "center": [0, 0], "radius": 10, "start": 0, "end": 90 })).unwrap());
    s.execute("stretch", &json!({ "window": [[8, -2], [12, 2]], "delta": [5, 0] })).unwrap();
    let EntityKind::Arc(a) = kind(&s, h) else { panic!() };
    let g = cadcraft_engine::geom::Arc::new(a.center.xy(), a.radius, a.start, a.end);
    assert!(near(g.start_point(), 15.0, 0.0) && near(g.end_point(), 0.0, 10.0), "{g:?}");
    let height = a.radius * (1.0 - (g.sweep() / 2.0).cos());
    assert!((height - 10.0 * (1.0 - std::f64::consts::FRAC_PI_4.cos())).abs() < 1e-9, "{height}");

    // An arc whose centre alone is inside stays.
    let before = kind(&s, h);
    s.execute("stretch", &json!({ "window": [[-1, -1], [1, 1]], "delta": [5, 0] })).unwrap();
    assert_eq!(kind(&s, h), before);
}

#[test]
fn hatch_spline_and_3d_polyline_vertices_inside_move() {
    let mut s = Session::new();
    let r = handle(&s.execute("rectang", &json!({ "p1": [0, 0], "p2": [10, 10] })).unwrap());
    let hatch = handle(&s.execute("hatch", &json!({ "handles": [r.hex()], "associative": false })).unwrap());
    s.execute("erase", &json!({ "handles": [r.hex()] })).unwrap();
    let spline =
        Spline { degree: 1, knots: vec![0.0, 0.0, 1.0, 1.0], control: vec![Vec2::new(0.0, 20.0), Vec2::new(10.0, 20.0)], ..Default::default() };
    let d = s.doc_mut().unwrap();
    let sp = d.add(&Space::Model, Common::default(), EntityKind::Spline(spline)).unwrap();
    let pl = d
        .add(
            &Space::Model,
            Common::default(),
            EntityKind::Polyline3d(Polyline3d { points: vec![Vec3::new(0.0, 30.0, 0.0), Vec3::new(10.0, 30.0, 5.0)], closed: false }),
        )
        .unwrap();

    // A window over the right side of everything.
    s.execute("stretch", &json!({ "window": [[8, -1], [12, 31]], "delta": [5, 0] })).unwrap();
    let EntityKind::Hatch(hh) = kind(&s, hatch) else { panic!() };
    let xs: Vec<f64> = hh.loops[0].vertices.iter().map(|v| v.p.x).collect();
    assert!(xs.iter().all(|x| *x == 0.0 || *x == 15.0) && xs.contains(&15.0) && xs.contains(&0.0), "{xs:?}");
    let EntityKind::Spline(spl) = kind(&s, sp) else { panic!() };
    assert_eq!(spl.control, vec![Vec2::new(0.0, 20.0), Vec2::new(15.0, 20.0)]);
    let EntityKind::Polyline3d(p) = kind(&s, pl) else { panic!() };
    assert_eq!(p.points, vec![Vec3::new(0.0, 30.0, 0.0), Vec3::new(15.0, 30.0, 5.0)]);

    // Wholly inside, the hatch moves.
    s.execute("stretch", &json!({ "window": [[-1, -1], [16, 11]], "delta": [0, 3] })).unwrap();
    let EntityKind::Hatch(hh) = kind(&s, hatch) else { panic!() };
    assert!(hh.loops[0].vertices.iter().all(|v| v.p.y == 3.0 || v.p.y == 13.0));
}
