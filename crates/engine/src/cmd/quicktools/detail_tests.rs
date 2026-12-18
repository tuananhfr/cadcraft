#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cadcraft_doc::EntityKind;
use serde_json::json;

use super::*;

fn polylines(s: &Session) -> Vec<Vec<Vec2>> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) => Some(p.vertices.iter().map(|v| v.p).collect()),
            _ => None,
        })
        .collect()
}

fn add_text(s: &mut Session, value: &str, at: [f64; 2]) -> String {
    s.execute("text", &json!({"text": value, "at": at, "height": 250})).unwrap()["handle"].as_str().unwrap().to_string()
}

fn texts(s: &Session) -> Vec<String> {
    let mut v: Vec<String> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

#[test]
fn opening_is_its_outline_crossed_by_its_diagonals() {
    let mut s = Session::new();
    let r = s.execute("opening", &json!({"from": [1000, 800], "to": [0, 0], "layer": "LO"})).unwrap();
    assert_eq!(r["handles"].as_array().unwrap().len(), 3);
    let p = polylines(&s);
    assert_eq!(p, [vec![Vec2::new(0.0, 0.0), Vec2::new(1000.0, 0.0), Vec2::new(1000.0, 800.0), Vec2::new(0.0, 800.0)]]);
    let d = s.doc().unwrap();
    assert!(d.model.iter().all(|e| e.common.layer == "LO"));
    assert_eq!(d.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).count(), 2);
    let one = s.execute("opening", &json!({"from": [0, 0], "to": [1, 1], "cross": "one"})).unwrap();
    assert_eq!(one["handles"].as_array().unwrap().len(), 2);
    assert!(s.execute("opening", &json!({"from": [0, 0], "to": [5, 0]})).is_err());
    assert!(s.execute("opening", &json!({"from": [0, 0], "to": [5, 5], "cross": "zigzag"})).is_err());
}

#[test]
fn opening_at_the_command_line_keeps_going_until_enter() {
    let mut s = Session::new();
    for input in ["OPENING", "C", "None", "0,0", "600,600", "1000,0", "1400,300", ""] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(polylines(&s).len(), 2);
    assert_eq!(s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).count(), 0);
    assert!(s.log.iter().any(|l| l.contains("Drew 2 openings")), "{:?}", s.log);
}

#[test]
fn boxculvert_draws_walls_haunched_cells_and_hatch() {
    let mut s = Session::new();
    let r = s
        .execute("boxculvert", &json!({"at": [0, 0], "width": 2000, "height": 1500, "wall": 250, "bottom": 300, "haunch": 150, "cells": 2}))
        .unwrap();
    assert_eq!(r["handles"].as_array().unwrap().len(), 3);
    let p = polylines(&s);
    // Outside: 2 × 2000 + 2 × 250 + 250 between the cells; 300 + 1500 + 250 (top follows the wall).
    assert_eq!(p[0], [Vec2::new(-2375.0, 0.0), Vec2::new(2375.0, 0.0), Vec2::new(2375.0, 2050.0), Vec2::new(-2375.0, 2050.0)]);
    // The left cell: 8 corners, haunches of 150 at 45°.
    assert_eq!(p[1].len(), 8);
    assert_eq!(p[1][0], Vec2::new(-2125.0 + 150.0, 300.0));
    assert_eq!(p[1][7], Vec2::new(-2125.0, 450.0));
    // The right cell starts past the middle wall.
    assert_eq!(p[2][7], Vec2::new(125.0, 450.0));
    let d = s.doc().unwrap();
    let hatch = d.model.iter().find_map(|e| match &e.kind {
        EntityKind::Hatch(h) => Some(h.clone()),
        _ => None,
    });
    let hatch = hatch.expect("a concrete hatch");
    assert_eq!(hatch.pattern, "AR-CONC");
    assert_eq!(hatch.loops.len(), 3);
}

#[test]
fn boxculvert_refuses_impossible_sections() {
    let mut s = Session::new();
    for p in [
        json!({"at": [0, 0], "haunch": 1000}),
        json!({"at": [0, 0], "cells": 0}),
        json!({"at": [0, 0], "cells": 21}),
        json!({"at": [0, 0], "wall": -1}),
        json!({"at": [0, 0], "width": f64::MAX, "cells": 20}),
        json!({"width": 1000}),
    ] {
        assert!(s.execute("boxculvert", &p).is_err(), "{p}");
    }
    let r = s.execute("boxculvert", &json!({"at": [0, 0], "haunch": 0, "hatch": false})).unwrap();
    assert!(r.get("hatch").is_none());
    assert_eq!(polylines(&s)[1].len(), 4);
}

#[test]
fn boxculvert_at_the_command_line() {
    let mut s = Session::new();
    for input in ["BOXCULVERT", "S", "3000x2500", "T", "300,300,350", "C", "2", "0,0"] {
        s.cmdline(input).unwrap();
    }
    let p = polylines(&s);
    assert_eq!(p.len(), 3);
    assert_eq!(p[0][2], Vec2::new(3450.0, 3150.0));
    assert!(s.log.iter().any(|l| l.contains("Drew a box culvert section 6900 x 3150")), "{:?}", s.log);
    assert_eq!(thicknesses("250"), Some((250.0, 250.0, 250.0)));
    assert_eq!(thicknesses("250,300"), None);
}

#[test]
fn circle2block_makes_one_block_per_diameter() {
    let mut s = Session::new();
    let mut hs = Vec::new();
    for (c, r) in [([0.0, 0.0], 150.0), ([1000.0, 0.0], 150.0), ([2000.0, 0.0], 200.0)] {
        hs.push(s.execute("circle", &json!({"center": c, "radius": r})).unwrap()["handle"].as_str().unwrap().to_string());
    }
    let r = s.execute("circle2block", &json!({"handles": hs})).unwrap();
    assert_eq!(r["replaced"], 3);
    assert_eq!(r["blocks"], json!(["COC_D300", "COC_D400"]));
    let d = s.doc().unwrap();
    assert_eq!(d.model.iter().filter(|e| matches!(e.kind, EntityKind::Circle(_))).count(), 0);
    let inserts: Vec<_> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) => Some((i.block.clone(), i.insert.xy())),
            _ => None,
        })
        .collect();
    assert_eq!(inserts.len(), 3);
    assert!(inserts.contains(&("COC_D300".to_string(), Vec2::new(1000.0, 0.0))));
    let blk = d.block("COC_D400").unwrap();
    assert!(blk.entities.iter().any(|e| matches!(&e.kind, EntityKind::Circle(c) if c.radius == 200.0 && e.common.layer == "0")));
    // COUNT sees them as blocks now.
    let c = s.execute("countlist", &json!({})).unwrap();
    assert!(c.to_string().contains("COC_D300"), "{c}");
}

#[test]
fn circle2block_with_a_name_scales_one_block_to_each_circle() {
    let mut s = Session::new();
    let mut hs = Vec::new();
    for r in [100.0, 200.0] {
        hs.push(s.execute("circle", &json!({"center": [r * 10.0, 0], "radius": r})).unwrap()["handle"].as_str().unwrap().to_string());
    }
    let r = s.execute("circle2block", &json!({"handles": hs, "name": "PILE"})).unwrap();
    assert_eq!(r["blocks"], json!(["PILE"]));
    let scales: Vec<f64> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) => Some(i.scale.x),
            _ => None,
        })
        .collect();
    assert_eq!(scales, [1.0, 2.0]);
    assert!(s.execute("circle2block", &json!({"handles": [], "name": "a<b"})).is_err());
}

#[test]
fn elevation_values_are_read_and_rewritten() {
    assert_eq!(shifted("+3.600", 0.5).as_deref(), Some("+4.100"));
    assert_eq!(shifted("CĐ +3.600 (sàn)", -3.6).as_deref(), Some("CĐ ±0.000 (sàn)"));
    assert_eq!(shifted("%%p0.000", -1.2).as_deref(), Some("-1.200"));
    assert_eq!(shifted("%%p0.000", 0.0).as_deref(), Some("%%p0.000"));
    assert_eq!(shifted("±0.000", 3.3).as_deref(), Some("+3.300"));
    assert_eq!(shifted("-1,50", 0.25).as_deref(), Some("-1,25"));
    assert_eq!(shifted("3.600", 1.0).as_deref(), Some("4.600"));
    assert_eq!(shifted("TẦNG 2", 1.0), None);
    assert_eq!(shifted("", 1.0), None);
    assert_eq!(level("EL. −2.450").map(|l| l.value), Some(-2.45));
}

#[test]
fn elevcopy_copies_the_mark_with_its_new_value() {
    let mut s = Session::new();
    s.cmdline("(setvar \"INSUNITS\" 4)").unwrap();
    let t = add_text(&mut s, "+3.600", [0.0, 0.0]);
    let t2 = t.clone();
    let tri = s.execute("line", &json!({"points": [[0, 0], [200, 200]]})).unwrap()["handles"][0].as_str().unwrap().to_string();
    let r = s.execute("elevcopy", &json!({"handles": [t2, tri], "from": [0, 0], "to": [[0, 3300], [0, -3600], [500, -4800]]})).unwrap();
    assert_eq!(r["copies"], 3);
    assert_eq!(r["changed"], 3);
    assert_eq!(texts(&s), ["+3.600", "+6.900", "-1.200", "±0.000"]);
    assert_eq!(s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).count(), 4);
    let r = s.execute("elevcopy", &json!({"handles": [t], "from": [0, 0], "to": [[0, 1]], "perMetre": 0})).unwrap_err();
    assert!(r.to_string().contains("perMetre"));
}

#[test]
fn elevcopy_at_the_command_line() {
    let mut s = Session::new();
    let t = add_text(&mut s, "±0.000", [0.0, 0.0]);
    s.set_selection(vec![cadcraft_doc::Handle::parse_hex(&t).unwrap()]);
    for input in ["ELEVCOPY", "0,0", "0,3600", "0,7200", ""] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(texts(&s), ["+3.600", "+7.200", "±0.000"]);
    assert!(s.log.iter().any(|l| l.contains("Made 2 copies, 2 elevations updated")), "{:?}", s.log);
}

#[test]
fn hostile_detail_params_never_panic() {
    let mut s = Session::new();
    let junk = [
        json!(null),
        json!({"from": [0, 0], "to": [f64::MAX, f64::MAX]}),
        json!({"from": [0, 0], "to": "x"}),
        json!({"at": [0, 0], "cells": -3, "haunch": f64::NAN}),
        json!({"handles": ["zz"], "name": ""}),
        json!({"from": [0, 0], "to": [[0, 1e308]], "perMetre": 1e-308}),
    ];
    for id in ["opening", "boxculvert", "circle2block", "elevcopy"] {
        for p in &junk {
            let _ = s.execute(id, p);
        }
    }
    for t in ["9", ".5", "1.", "+", "%%p", "1.2.3", "٣.٥", "+1e308.5", "99999999999999999999999.9"] {
        let _ = shifted(t, 1e308);
        let _ = level(t);
    }
}
