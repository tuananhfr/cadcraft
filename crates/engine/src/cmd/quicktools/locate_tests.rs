#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cadcraft_doc::EntityKind;
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::json;

use super::*;

fn rect(s: &mut Session, x0: f64, y0: f64, x1: f64, y1: f64) -> Handle {
    let c = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
    s.add_entity(lwpoly(c.iter().map(|p| PolyVertex::new(*p)).collect(), true)).unwrap()
}

fn count(s: &Session, f: impl Fn(&EntityKind) -> bool) -> usize {
    s.doc().unwrap().model.iter().filter(|e| f(&e.kind)).count()
}

fn min_x_of_polylines(s: &Session) -> Vec<f64> {
    let mut v: Vec<f64> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) => Some(p.vertices.iter().map(|v| v.p.x).fold(f64::INFINITY, f64::min)),
            _ => None,
        })
        .collect();
    v.sort_by(f64::total_cmp);
    v
}

#[test]
fn spans_measure_faces_and_centres_from_the_axis() {
    assert_eq!(spans(0.0, -150.0, 150.0), [(-150.0, 0.0), (0.0, 150.0)]);
    assert_eq!(spans(6000.0, 6050.0, 6350.0), [(6000.0, 6050.0), (6050.0, 6350.0)]);
    assert_eq!(spans(500.0, 100.0, 400.0), [(100.0, 400.0), (400.0, 500.0)]);
    assert_eq!(spans(0.0, 0.0, 300.0), [(0.0, 300.0)]);
    assert_eq!(spans(0.0, 100.0, 100.0), [(0.0, 100.0)]);
    assert!(spans(100.0, 100.0, 100.0).is_empty());
}

#[test]
fn locate_dimensions_columns_and_piles_to_their_nearest_axes() {
    let mut s = Session::new();
    s.execute("axisgrid", &json!({"at": [0, 0], "x": "6000", "y": "5000"})).unwrap();
    // A column on the crossing of axes 1/A, one beside axis 2, and a pile off axis 1.
    let on = rect(&mut s, -150.0, -200.0, 150.0, 200.0);
    let beside = rect(&mut s, 6050.0, 4800.0, 6350.0, 5200.0);
    let pile = s.execute("circle", &json!({"center": [100, 1000], "radius": 150})).unwrap()["handle"].as_str().unwrap().to_string();
    let before = count(&s, |k| matches!(k, EntityKind::Dimension(_)));
    let r = s.execute("locate", &json!({"handles": [on.hex(), beside.hex(), pile]})).unwrap();
    // 2 + 2 for the first column, 2 + 2 for the second, 1 + 1 for the pile.
    assert_eq!(r["dims"], 10, "{r}");
    assert_eq!(r["skipped"], 0);
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Dimension(_))) - before, 10);
    // Without axes there is nothing to measure from.
    let mut bare = Session::new();
    let c = rect(&mut bare, 0.0, 0.0, 300.0, 300.0);
    assert!(bare.execute("locate", &json!({"handles": [c.hex()]})).is_err());
    assert!(s.execute("locate", &json!({"handles": [on.hex()], "axes": "x"})).is_err());
    assert!(s.execute("locate", &json!({"handles": [on.hex()], "offset": -1})).is_err());
}

#[test]
fn locate_runs_at_once_on_a_pickfirst_selection() {
    let mut s = Session::new();
    s.execute("axisgrid", &json!({"at": [0, 0], "x": "6000", "y": "5000"})).unwrap();
    let c = rect(&mut s, -150.0, -150.0, 150.0, 150.0);
    let text = s.execute("text", &json!({"at": [0, 0], "text": "C1", "height": 100})).unwrap()["handle"].as_str().unwrap().to_string();
    s.set_selection(vec![c, Handle::parse_hex(&text).unwrap()]);
    s.cmdline("LOCATE").unwrap();
    assert!(s.log.iter().any(|l| l.contains("Added 4 locating dimensions")), "{:?}", s.log);
    assert!(s.log.iter().any(|l| l.contains("1 objects were left")), "{:?}", s.log);
}

#[test]
fn tankwall_draws_both_faces_and_hatches_between() {
    let mut s = Session::new();
    let o = rect(&mut s, 0.0, 0.0, 4000.0, 3000.0);
    let r = s.execute("tankwall", &json!({"handles": [o.hex()], "thickness": 200})).unwrap();
    assert_eq!(r["walls"], 1);
    assert_eq!(min_x_of_polylines(&s), [-100.0, 0.0, 100.0]);
    let hatch = s.doc().unwrap().model.iter().find_map(|e| match &e.kind {
        EntityKind::Hatch(h) => Some(h.loops.len()),
        _ => None,
    });
    assert_eq!(hatch, Some(2));

    for (side, want) in [("outside", [0.0, 200.0]), ("inside", [-200.0, 0.0])] {
        let mut s = Session::new();
        let o = rect(&mut s, 0.0, 0.0, 4000.0, 3000.0);
        s.execute("tankwall", &json!({"handles": [o.hex()], "thickness": 200, "side": side, "hatch": false})).unwrap();
        assert_eq!(min_x_of_polylines(&s), want, "{side}");
    }
    let mut s = Session::new();
    let l = s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap()["handles"][0].as_str().unwrap().to_string();
    let r = s.execute("tankwall", &json!({"handles": [l]})).unwrap();
    assert_eq!(r["skipped"], 1);
    assert!(s.execute("tankwall", &json!({"handles": [], "thickness": 0})).is_err());
    assert!(s.execute("tankwall", &json!({"handles": [], "side": "up"})).is_err());
}

#[test]
fn tankwall_at_the_command_line() {
    let mut s = Session::new();
    let o = rect(&mut s, 0.0, 0.0, 4000.0, 3000.0);
    s.set_selection(vec![o]);
    for input in ["TANKWALL", "250", "O"] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(min_x_of_polylines(&s), [0.0, 250.0]);
    assert!(s.log.iter().any(|l| l.contains("Drew the walls of 1 outlines")), "{:?}", s.log);
}

#[test]
fn coverslab_lays_a_row_with_hooks_and_a_section() {
    let mut s = Session::new();
    let r = s.execute("coverslab", &json!({"at": [0, 0], "count": 3, "span": 1000, "width": 500, "thickness": 80})).unwrap();
    assert_eq!(r["slabs"], 3);
    // 3 outlines + 6 hooks on plan, the section and its 2 hook bars.
    assert_eq!(r["handles"].as_array().unwrap().len(), 12);
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Circle(_))), 6);
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Hatch(_))), 1);
    let xs = min_x_of_polylines(&s);
    assert!(xs.contains(&510.0) && xs.contains(&1020.0), "{xs:?}");
    for p in
        [json!({"at": [0, 0], "count": 0}), json!({"at": [0, 0], "span": -1}), json!({"at": [0, 0], "width": f64::MAX, "count": 1000}), json!({})]
    {
        assert!(s.execute("coverslab", &p).is_err(), "{p}");
    }
}

#[test]
fn coverslab_at_the_command_line() {
    let mut s = Session::new();
    for input in ["COVERSLAB", "S", "1200x600", "C", "4", "0,0"] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Circle(_))), 8);
    assert!(s.log.iter().any(|l| l.contains("Drew 4 cover slabs")), "{:?}", s.log);
}

#[test]
fn hostile_locate_params_never_panic() {
    let mut s = Session::new();
    let junk = [
        json!(null),
        json!({"handles": ["zz"], "axes": ["zz"], "offset": f64::NAN}),
        json!({"handles": [], "thickness": f64::MAX, "side": "inside"}),
        json!({"at": [0, 0], "count": 1e9, "joint": -1}),
        json!({"at": [f64::MAX, 0], "span": f64::MAX}),
    ];
    for id in ["locate", "tankwall", "coverslab"] {
        for p in &junk {
            let _ = s.execute(id, p);
        }
    }
}
