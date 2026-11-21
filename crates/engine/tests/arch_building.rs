//! `arch.apply` building ops: plans with their levels, and the elements drawn on them.

mod common;

use cadcraft_engine::doc::{EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use common::arch::{apply, apply_err, metric, plan_op, tag_of, tagged};
use serde_json::{Value, json};

fn a_t1() -> Value {
    json!({
        "op": "plan", "id": "A-T1",
        "level": {"id": "L1", "name": "Tầng 1", "elevation": 0, "height": 3600},
        "origin": [0, 0], "extent": [[-3000, -3000], [11000, 15000]],
    })
}

/// The value and alignment point of the TEXT `h`.
fn text_at(s: &cadcraft_engine::Session, h: Handle) -> (String, Vec2, f64) {
    let d = s.doc().unwrap();
    let EntityKind::Text(t) = &d.entity(h).unwrap().kind else { panic!("not a TEXT") };
    (t.value.clone(), t.align_pt.unwrap_or(t.insert).xy(), t.height)
}

fn warned(r: &Value, code: &str) -> bool {
    r["warnings"].as_array().unwrap().iter().any(|w| w["code"] == code)
}

#[test]
fn plan_draws_its_title_and_tags_it() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let titles = tagged(&s, "plan");
    assert_eq!(titles.len(), 1);
    let tag = tag_of(&s, titles[0]).unwrap();
    assert_eq!(tag["id"], "A-T1");
    assert_eq!(tag["discipline"], "arch");
    assert_eq!(tag["origin"], json!([0.0, 0.0]));
    assert_eq!(tag["level"]["height"], 3600.0);
    assert_eq!(tag["base"], Value::Null);
    let (value, at, _) = text_at(&s, titles[0]);
    assert_eq!(value, "MẶT BẰNG TẦNG 1");
    assert!(at.near(Vec2::new(4000.0, -4000.0), 1e-9), "{at:?}");
}

#[test]
fn plans_of_one_level_must_agree() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let other = json!({
        "op": "plan", "id": "S-T1", "discipline": "structure",
        "level": {"id": "L1", "name": "Tầng 1", "elevation": 100, "height": 3600},
        "origin": [20000, 0], "extent": [[17000, -3000], [31000, 15000]],
    });
    let err = apply_err(&mut s, json!([other]));
    assert!(err.contains("level `L1` is at elevation 0 in plan `A-T1`"), "{err}");
}

#[test]
fn two_levels_at_one_elevation_are_refused() {
    let mut s = metric();
    apply(&mut s, json!([plan_op("A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch")]));
    let err = apply_err(&mut s, json!([plan_op("A-T2", ("L2", 0.0, Some(3300.0)), [20000.0, 0.0], "arch")]));
    assert!(err.contains("are both at elevation 0"), "{err}");
}

#[test]
fn a_plan_id_is_unique_unless_replaced() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let err = apply_err(&mut s, json!([a_t1()]));
    assert!(err.contains("already in the drawing"), "{err}");
    let mut again = a_t1();
    again["replace"] = json!(true);
    again["title"] = json!("MB TẦNG TRỆT");
    apply(&mut s, json!([again]));
    let titles = tagged(&s, "plan");
    assert_eq!(titles.len(), 1);
    assert_eq!(text_at(&s, titles[0]).0, "MB TẦNG TRỆT");
}

#[test]
fn overlapping_extents_warn() {
    let mut s = metric();
    apply(&mut s, json!([a_t1()]));
    let r = apply(&mut s, json!([plan_op("A-T2", ("L2", 3600.0, Some(3300.0)), [10000.0, 0.0], "arch")]));
    assert!(warned(&r, "PLAN_OVERLAP"), "{r}");
}

#[test]
fn profile_lists_the_plans() {
    let mut s = metric();
    let empty = s.execute("drawing.profile", &json!({})).unwrap();
    assert!(empty.get("building").is_none(), "{empty}");
    apply(&mut s, json!([a_t1()]));
    let p = s.execute("drawing.profile", &json!({})).unwrap();
    let first = &p["building"]["plans"][0];
    assert_eq!(first["id"], "A-T1");
    assert_eq!(first["elevation"], 0.0);
    assert_eq!(first["height"], 3600.0);
}

#[test]
fn plan_title_scales_with_units() {
    let mut s = metric();
    s.doc_mut().unwrap().header.set_i64("INSUNITS", 6);
    let metres = json!({
        "op": "plan", "id": "A-T1",
        "level": {"id": "L1", "name": "Tầng 1", "elevation": 0, "height": 3.6},
        "origin": [0, 0], "extent": [[-3, -3], [11, 15]],
    });
    apply(&mut s, json!([metres]));
    let (_, _, height) = text_at(&s, tagged(&s, "plan")[0]);
    assert!((height - 0.5).abs() < 1e-12, "{height}");
}
