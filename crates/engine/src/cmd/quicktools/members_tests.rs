#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cadcraft_doc::EntityKind;
use serde_json::json;

use super::*;

fn on_layer(s: &Session, layer: &str) -> usize {
    s.doc().unwrap().model.iter().filter(|e| e.common.layer == layer).count()
}

fn count(s: &Session, f: impl Fn(&EntityKind) -> bool) -> usize {
    s.doc().unwrap().model.iter().filter(|e| f(&e.kind)).count()
}

/// The X extent of each closed polyline: (min, max).
fn closed_spans(s: &Session) -> Vec<(f64, f64)> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.closed => {
                let xs = p.vertices.iter().map(|v| v.p.x);
                Some((xs.clone().fold(f64::INFINITY, f64::min), xs.fold(f64::NEG_INFINITY, f64::max)))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn lintel_draws_elevation_bars_links_and_section() {
    let mut s = Session::new();
    s.execute("lintel", &json!({"at": [0, 0], "span": 1200, "bearing": 200, "width": 220, "height": 200})).unwrap();
    assert!(closed_spans(&s).contains(&(-200.0, 1400.0)));
    // 2 bars + 11 links (150 apart from 50 in) on the elevation; the section's link and 4 bars.
    assert_eq!(on_layer(&s, "THEP"), 18);
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Hatch(_))), 1);
    let d = s.doc().unwrap();
    assert_eq!(d.model.iter().filter(|e| e.common.linetype == "HIDDEN").count(), 2);
    assert!(s.execute("lintel", &json!({"at": [0, 0], "height": 50})).is_err());
    assert!(s.execute("lintel", &json!({"at": [0, 0], "span": -1})).is_err());
    assert!(s.execute("lintel", &json!({"span": 1000})).is_err());
}

#[test]
fn padfooting_draws_plan_and_section_with_bars() {
    let mut s = Session::new();
    s.execute("padfooting", &json!({"at": [0, 0]})).unwrap();
    // Plan: footing, lean concrete, column; section: lean, pad, column stub.
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Hatch(_))), 4);
    assert!(closed_spans(&s).contains(&(-900.0, 900.0)));
    assert!(closed_spans(&s).contains(&(-1000.0, 1000.0)));
    // The bar along a, and 9 bars end on 200 apart.
    assert_eq!(on_layer(&s, "THEP"), 10);
    assert!(s.execute("padfooting", &json!({"at": [0, 0], "cx": 2000})).is_err());
}

#[test]
fn pile_layouts_keep_their_spacing() {
    for n in 1..=9 {
        let ps = pile_layout(n, 900.0);
        assert_eq!(ps.len(), n, "{n} piles");
        for (i, a) in ps.iter().enumerate() {
            for b in ps.iter().skip(i + 1) {
                assert!(a.dist(*b) >= 900.0 - 1e-6, "{n} piles: {a:?} {b:?}");
            }
        }
    }
}

#[test]
fn pilecap_draws_cap_piles_and_section() {
    let mut s = Session::new();
    s.execute("pilecap", &json!({"at": [0, 0], "piles": 4, "pile": 300, "spacing": 900, "edge": 300})).unwrap();
    let d = s.doc().unwrap();
    assert_eq!(d.model.iter().filter(|e| e.common.linetype == "HIDDEN").count(), 4);
    assert!(closed_spans(&s).contains(&(-750.0, 750.0)));
    // Two piles show in the section (one behind the other).
    assert_eq!(closed_spans(&s).iter().filter(|(a, b)| (b - a - 300.0).abs() < 1e-9).count(), 4 + 2);
    assert_eq!(on_layer(&s, "THEP"), 2);
    for p in [
        json!({"at": [0, 0], "piles": 10}),
        json!({"at": [0, 0], "piles": 2.5}),
        json!({"at": [0, 0], "spacing": 200}),
        json!({"at": [0, 0], "edge": 100}),
    ] {
        assert!(s.execute("pilecap", &p).is_err(), "{p}");
    }
}

#[test]
fn stripfooting_is_a_slab_with_a_rib() {
    let mut s = Session::new();
    s.execute("stripfooting", &json!({"at": [0, 0]})).unwrap();
    let eight = s.doc().unwrap().model.iter().any(|e| matches!(&e.kind, EntityKind::LwPolyline(p) if p.closed && p.vertices.len() == 8));
    assert!(eight);
    assert!(closed_spans(&s).contains(&(-600.0, 600.0)));
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Hatch(_))), 2);
    assert!(s.execute("stripfooting", &json!({"at": [0, 0], "rib": 1500})).is_err());
}

#[test]
fn stairflight_profile_has_every_step_and_the_landing() {
    let mut s = Session::new();
    s.execute("stairflight", &json!({"at": [0, 0], "steps": 10})).unwrap();
    let d = s.doc().unwrap();
    let outline = d
        .model
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.closed => Some(p.vertices.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(outline.len(), 24);
    let top = outline.iter().map(|v| v.p.y).fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(top, 1500.0);
    let right = outline.iter().map(|v| v.p.x).fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(right, 9.0 * 280.0 + 1200.0);
    assert_eq!(on_layer(&s, "THEP"), 1);
    assert!(s.execute("stairflight", &json!({"at": [0, 0], "landing": 100})).is_err());
    assert!(s.execute("stairflight", &json!({"at": [0, 0], "steps": 0})).is_err());
}

#[test]
fn members_at_the_command_line() {
    let mut s = Session::new();
    for input in ["PADFOOTING", "S", "2000x1500", "0,0"] {
        s.cmdline(input).unwrap();
    }
    assert!(closed_spans(&s).contains(&(-1000.0, 1000.0)));
    assert!(s.log.iter().any(|l| l.contains("Drew the pad footing")), "{:?}", s.log);
    let mut s = Session::new();
    for input in ["PILECAP", "P", "9", "0,0"] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(s.doc().unwrap().model.iter().filter(|e| e.common.linetype == "HIDDEN").count(), 9);
    // A size it cannot draw is reported and the point asked again.
    let mut s = Session::new();
    for input in ["STAIRFLIGHT", "L", "50", "0,0"] {
        s.cmdline(input).unwrap();
    }
    assert!(s.log.iter().any(|l| l.contains("landing is too short")), "{:?}", s.log);
    assert_eq!(count(&s, |_| true), 0);
}

#[test]
fn hostile_member_params_never_panic() {
    let mut s = Session::new();
    let junk = [
        json!(null),
        json!({"at": [0, 0], "span": f64::MAX, "bearing": f64::NAN}),
        json!({"at": [0, 0], "piles": 1e300, "steps": 1e9}),
        json!({"at": [f64::MAX, f64::MAX]}),
        json!({"at": [0, 0], "a": 1e-300, "b": 1e-300, "width": 1e-9, "spacing": 1e-9}),
        json!({"at": [0, 0], "rise": 1e-9, "going": 1e5}),
    ];
    for id in ["lintel", "padfooting", "pilecap", "stripfooting", "stairflight"] {
        for p in &junk {
            let _ = s.execute(id, p);
        }
    }
}
