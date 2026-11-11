//! DIMLINEAR / DIMALIGNED "select object" (DLI, Enter, pick): the picked piece is dimensioned,
//! whatever kind of object it is part of.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use serde_json::json;

fn near(a: Vec2, b: Vec2) -> bool {
    a.dist(b) < 1e-6
}

/// DLI, Enter, a pick at `pick`, the dimension line at `at`: the two extension line origins.
fn dli_pick(s: &mut Session, cmd: &str, pick: &str, at: &str) -> (Vec2, Vec2) {
    s.cmdline(cmd).unwrap();
    s.cmdline("").unwrap();
    assert!(s.prompt_text().contains("Select object to dimension"), "{}", s.prompt_text());
    s.cmdline(pick).unwrap();
    s.cmdline(at).unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    let d = s.doc().unwrap();
    match &d.entity(s.last_dim.unwrap()).unwrap().kind {
        EntityKind::Dimension(dm) => (dm.p13.xy(), dm.p14.xy()),
        k => panic!("not a dimension: {k:?}"),
    }
}

fn same_pair((a, b): (Vec2, Vec2), p: Vec2, q: Vec2) -> bool {
    (near(a, p) && near(b, q)) || (near(a, q) && near(b, p))
}

#[test]
fn a_polyline_side_is_the_one_picked() {
    let mut s = Session::new();
    s.execute("pline", &json!({ "points": [[0, 0], [10, 0], [10, 4], [0, 4]], "closed": true })).unwrap();
    let r = dli_pick(&mut s, "dli", "10,2", "13,2");
    assert!(same_pair(r, Vec2::new(10.0, 0.0), Vec2::new(10.0, 4.0)), "{r:?}");
    let r = dli_pick(&mut s, "dli", "0,1", "-3,1");
    assert!(same_pair(r, Vec2::new(0.0, 4.0), Vec2::new(0.0, 0.0)), "the closing side: {r:?}");
    let r = dli_pick(&mut s, "dimaligned", "5,4", "5,6");
    assert!(same_pair(r, Vec2::new(10.0, 4.0), Vec2::new(0.0, 4.0)), "{r:?}");
}

#[test]
fn a_line_and_a_circle_still_work() {
    let mut s = Session::new();
    s.cmdline("line 0,0 6,0").unwrap();
    s.cmdline("").unwrap();
    let r = dli_pick(&mut s, "dli", "3,0", "3,-1");
    assert!(same_pair(r, Vec2::new(0.0, 0.0), Vec2::new(6.0, 0.0)), "{r:?}");
    s.execute("circle", &json!({ "center": [20, 0], "radius": 2 })).unwrap();
    let r = dli_pick(&mut s, "dli", "22,0", "20,4");
    assert!(same_pair(r, Vec2::new(18.0, 0.0), Vec2::new(22.0, 0.0)), "{r:?}");
}

#[test]
fn the_json_form_takes_the_side_nearest_a_pick_point() {
    let mut s = Session::new();
    let pl = s.execute("pline", &json!({ "points": [[0, 0], [10, 0], [10, 4]] })).unwrap();
    let h = pl["handle"].as_str().unwrap().to_string();
    let r = s.execute("dimlinear", &json!({ "object": h, "pick": [10, 3], "at": [12, 2] })).unwrap();
    let d = s.doc().unwrap();
    let EntityKind::Dimension(dm) = &d.entity(Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap()).unwrap().kind else { panic!() };
    assert!(same_pair((dm.p13.xy(), dm.p14.xy()), Vec2::new(10.0, 0.0), Vec2::new(10.0, 4.0)), "{dm:?}");
}
