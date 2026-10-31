//! UCS (UbotCAD V5.8.1 feedback #26 "user coordinate system"): typed coordinates, ortho, the grid
//! and snap follow the current UCS; UCS World/Origin/Z/OBject/Previous and named coordinate
//! systems work from the command line and the parametric command, are undone, and are kept in
//! the drawing file.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Space};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::snap::tracking::CursorQuery;
use cadcraft_engine::ucs;
use serde_json::json;

fn last_line(s: &Session) -> (Vec2, Vec2) {
    let d = s.doc().unwrap();
    let l = d.model.iter().filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some((l.a.xy(), l.b.xy())) } else { None }).last();
    l.expect("a line")
}

fn near(a: Vec2, b: Vec2) -> bool {
    a.near(b, 1e-9)
}

fn typed(s: &mut Session, lines: &[&str]) {
    for l in lines {
        s.cmdline(l).unwrap();
    }
}

#[test]
fn typed_points_are_measured_in_the_ucs() {
    let mut s = Session::new();
    // A new origin, then a point on the new X axis: the UCS turned 90°.
    typed(&mut s, &["ucs", "100,50", "100,60"]);
    let f = s.ucs();
    assert!(near(f.origin, Vec2::new(100.0, 50.0)) && (f.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "{f:?}");
    typed(&mut s, &["line", "0,0", "10,0", ""]);
    let (a, b) = last_line(&s);
    assert!(near(a, Vec2::new(100.0, 50.0)) && near(b, Vec2::new(100.0, 60.0)), "{a:?} {b:?}");
    // Relative and polar entries run along the UCS's axes; `*` gives world coordinates.
    typed(&mut s, &["line", "0,0", "@0,10", "@5<0", ""]);
    let (a, b) = last_line(&s);
    assert!(near(a, Vec2::new(90.0, 50.0)) && near(b, Vec2::new(90.0, 55.0)), "{a:?} {b:?}");
    typed(&mut s, &["line", "*0,0", "*@10,0", ""]);
    let (a, b) = last_line(&s);
    assert!(near(a, Vec2::ZERO) && near(b, Vec2::new(10.0, 0.0)), "{a:?} {b:?}");
    // ID reports UCS coordinates.
    let r = s.execute("id", &json!({ "at": [100, 60] })).unwrap();
    assert!(r["message"].as_str().unwrap().starts_with("X = 10"), "{r}");
    // Previous goes back to the World; undo brings the UCS back.
    typed(&mut s, &["ucs", "p"]);
    assert!(s.ucs().is_world());
    s.execute("undo", &json!({})).unwrap();
    assert!(!s.ucs().is_world());
    typed(&mut s, &["ucs", ""]);
    assert!(s.ucs().is_world(), "Enter at the first prompt is World");
}

#[test]
fn z_rotation_object_and_named_coordinate_systems() {
    let mut s = Session::new();
    typed(&mut s, &["ucs", "z", "30"]);
    assert!((s.ucs().angle.to_degrees() - 30.0).abs() < 1e-9);
    typed(&mut s, &["ucs", "na", "s", "Mat bang"]);
    assert_eq!(ucs::current_name(s.doc().unwrap(), &Space::Model), "Mat bang");
    let r = s.execute("line", &json!({ "points": [[10, 10], [20, 20]] })).unwrap();
    let h = r["handles"][0].as_str().unwrap().to_string();
    s.execute("ucs", &json!({ "option": "object", "handle": h })).unwrap();
    let f = s.ucs();
    assert!(near(f.origin, Vec2::new(10.0, 10.0)) && (f.angle.to_degrees() - 45.0).abs() < 1e-9, "{f:?}");
    let r = s.execute("ucs", &json!({ "option": "restore", "name": "mat BANG" })).unwrap();
    assert_eq!(r["name"], "Mat bang");
    assert!((r["angle"].as_f64().unwrap() - 30.0).abs() < 1e-9);
    assert!(s.execute("ucs", &json!({ "option": "restore", "name": "none" })).is_err());
    let list = s.execute("ucs", &json!({ "option": "list" })).unwrap();
    assert!(list["message"].as_str().unwrap().contains("Mat bang"), "{list}");
    s.execute("ucs", &json!({ "option": "delete", "name": "Mat bang" })).unwrap();
    assert!(s.doc().unwrap().ucss.is_empty());
    assert_eq!(s.execute("ucs", &json!({})).unwrap()["name"], "*WORLD*");
    assert!(s.execute("ucs", &json!({ "option": "object", "handle": "FFFFFF" })).is_err());
}

#[test]
fn ortho_grid_snap_and_polar_tracking_follow_the_ucs() {
    let mut s = Session::new();
    s.execute("ucs", &json!({ "option": "z", "angle": 30 })).unwrap();
    s.settings.osmode = 0;
    s.settings.polarmode = false;
    s.settings.otrack = false;
    s.settings.orthomode = true;
    let q = CursorQuery { base: Some(Vec2::ZERO), deferred: false, corner: false, aperture: 1e-6, tol: 1e-6, now: 0.0, shift: false };
    // A cursor a little off the UCS's X axis lands on it.
    let x = Vec2::from_angle(30f64.to_radians());
    let p = s.snap_cursor(x * 10.0 + x.perp() * 0.5, &q).point;
    assert!(near(p, x * 10.0), "{p:?}");
    // Grid snap: the grid's lines run along the UCS's axes from its origin.
    s.settings.orthomode = false;
    s.settings.snapmode = true;
    s.execute("setvar", &json!({ "name": "SNAPUNIT", "value": [1, 1] })).unwrap();
    s.execute("ucs", &json!({ "option": "origin", "origin": [0.3, 0.3] })).unwrap();
    let f = s.ucs();
    let want = f.to_world(Vec2::new(2.0, 1.0));
    let q = CursorQuery { base: None, ..q };
    let p = s.snap_cursor(want + Vec2::new(0.1, -0.1), &q).point;
    assert!(near(p, want), "{p:?} {want:?}");
    // Polar tracking at 90° steps measures from the UCS's X axis.
    s.settings.snapmode = false;
    s.settings.polarmode = true;
    let q = CursorQuery { base: Some(f.origin), tol: 0.5, aperture: 1e-6, ..q };
    let along = f.to_world(Vec2::new(0.0, 8.0));
    let p = f.to_local(s.snap_cursor(along + Vec2::new(0.2, 0.1), &q).point);
    assert!(p.x.abs() < 1e-9 && (p.y - 8.0).abs() < 0.3, "{p:?}");
}

#[test]
fn the_ucs_is_saved_with_the_drawing() {
    let mut s = Session::new();
    s.execute("ucs", &json!({ "option": "origin", "origin": [5, 5], "xPoint": [5, 15] })).unwrap();
    s.execute("ucs", &json!({ "option": "save", "name": "Truc A" })).unwrap();
    for name in ["x.dxf", "x.dwg"] {
        let bytes = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
        let back = cadcraft_io::read(&bytes, name).unwrap();
        let f = ucs::current(&back, &Space::Model);
        assert!(near(f.origin, Vec2::new(5.0, 5.0)) && (f.angle.to_degrees() - 90.0).abs() < 1e-9, "{name}: {f:?}");
        // A DWG keeps the current UCS's name as a handle the DWG writer leaves empty.
        if name.ends_with(".dxf") {
            assert_eq!(ucs::current_name(&back, &Space::Model), "Truc A");
        }
        assert_eq!(back.ucss.len(), 1, "{name}");
        assert!(ucs::current(&back, &Space::Paper("Layout1".into())).is_world(), "{name}");
    }
}
