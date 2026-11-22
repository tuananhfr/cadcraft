//! `arch.apply` sections and elevations generated from the plans.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::EntityKind;
use cadcraft_engine::geom::Vec2;
use common::arch::{apply, apply_err, metric, plan_op, tag_of, tagged};
use serde_json::{Value, json};

/// Three plans side by side: two storeys of one box with a window in the front wall (and a door
/// in the left wall below), and a roof slab with its parapet.
fn box_building(s: &mut Session) {
    let floor = |s: &mut Session, id: &str, level: (&str, f64, Option<f64>), ox: f64, door: bool| {
        let at = |x: f64, y: f64| json!([ox + x, y]);
        let mut ops = vec![
            plan_op(id, level, [ox, 0.0], "arch"),
            json!({"op": "grid", "xs": [ox, ox + 8000.0], "ys": [0, 12000]}),
            json!({"op": "wall", "path": [at(0.0, 0.0), at(8000.0, 0.0), at(8000.0, 12000.0), at(0.0, 12000.0)], "closed": true,
                   "thickness": 220, "justify": "center"}),
            json!({"op": "opening", "type": "window", "at": at(4000.0, 0.0), "width": 1200}),
        ];
        if door {
            ops.push(json!({"op": "opening", "type": "door", "at": at(0.0, 6000.0), "width": 900}));
        }
        ops.push(json!({"op": "slab", "from_walls": true}));
        apply(s, Value::Array(ops));
    };
    floor(s, "A-T1", ("L1", 0.0, Some(3600.0)), 0.0, true);
    floor(s, "A-T2", ("L2", 3600.0, Some(3300.0)), 20000.0, false);
    let ox = 40000.0;
    let ring = json!([[ox, 0.0], [ox + 8000.0, 0.0], [ox + 8000.0, 12000.0], [ox, 12000.0]]);
    apply(
        s,
        json!([
            plan_op("A-R", ("R", 6900.0, Some(900.0)), [ox, 0.0], "arch"),
            {"op": "grid", "xs": [ox, ox + 8000.0], "ys": [0, 12000]},
            {"op": "slab", "boundary": [[ox - 110.0, -110.0], [ox + 8110.0, 12110.0]]},
            {"op": "wall", "path": ring, "closed": true, "thickness": 110, "height": 900},
        ]),
    );
}

fn section_op() -> Value {
    json!({"op": "section", "id": "1-1", "plan": "A-T1", "cut": [[4000, -2000], [4000, 14000]], "look": "left", "at": [0, -30000]})
}

fn sectioned() -> Session {
    let mut s = metric();
    box_building(&mut s);
    apply(&mut s, json!([section_op()]));
    s
}

/// The section-tagged LINEs on `layer`, as their two ends.
fn lines_on(s: &Session, layer: &str) -> Vec<(Vec2, Vec2)> {
    let d = s.doc().unwrap();
    tagged(s, "section")
        .into_iter()
        .filter_map(|h| d.entity(h))
        .filter(|e| e.common.layer == layer)
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect()
}

fn warning<'a>(r: &'a Value, code: &str) -> Option<&'a Value> {
    r["warnings"].as_array().unwrap().iter().find(|w| w["code"] == code)
}

/// The cut rectangles in model space: the bounds of each section-tagged HATCH on the hatch layer.
fn cut_rects(s: &Session) -> Vec<(Vec2, Vec2)> {
    let d = s.doc().unwrap();
    tagged(s, "section")
        .into_iter()
        .filter(|h| d.entity(*h).is_some_and(|e| e.common.layer == "A-SECT-PATT"))
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Hatch(hatch) => {
                let pts: Vec<Vec2> = hatch.loops[0].vertices.iter().map(|v| v.p).collect();
                let lo = pts.iter().fold(pts[0], |a, b| a.min(*b));
                let hi = pts.iter().fold(pts[0], |a, b| a.max(*b));
                Some((lo, hi))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn section_hatches_masonry_and_concrete() {
    let s = sectioned();
    let d = s.doc().unwrap();
    let hatches: Vec<(String, bool)> = tagged(&s, "section")
        .into_iter()
        .filter(|h| d.entity(*h).is_some_and(|e| e.common.layer == "A-SECT-PATT"))
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Hatch(hatch) => Some((hatch.pattern.clone(), hatch.solid)),
            _ => None,
        })
        .collect();
    assert_eq!(hatches.iter().filter(|(p, solid)| p == "ANSI31" && !solid).count(), 8, "{hatches:?}");
    assert_eq!(hatches.iter().filter(|(_, solid)| *solid).count(), 3, "{hatches:?}");
    let tag = tag_of(&s, tagged(&s, "section")[0]).unwrap();
    assert_eq!(tag["id"], "1-1");
    assert_eq!(tag["plan"], "A-T1");
    assert_eq!(tag["look"], "left");
    assert_eq!(tag["depth"], Value::Null);
    assert_eq!(tag["ground"], 0.0);
    assert_eq!(tag["inputs"].as_str().map(str::len), Some(16));
}

#[test]
fn section_cut_outline_of_the_front_wall() {
    let s = sectioned();
    let cut = lines_on(&s, "A-SECT-MCUT");
    for x in [1890.0, 2110.0] {
        let found = cut.iter().any(|(a, b)| {
            let (lo, hi) = (a.y.min(b.y), a.y.max(b.y));
            (a.x - x).abs() < 1e-6 && (b.x - x).abs() < 1e-6 && (lo + 30000.0).abs() < 1e-6 && (hi + 29100.0).abs() < 1e-6
        });
        assert!(found, "no cut line at x {x}: {cut:?}");
    }
}

#[test]
fn no_beyond_line_inside_a_cut() {
    let s = sectioned();
    let rects = cut_rects(&s);
    let beyond = lines_on(&s, "A-SECT-MBND");
    assert!(!beyond.is_empty());
    for (a, b) in beyond {
        let m = a.mid(b);
        let inside = rects.iter().any(|(lo, hi)| m.x > lo.x + 1e-6 && m.x < hi.x - 1e-6 && m.y > lo.y + 1e-6 && m.y < hi.y - 1e-6);
        assert!(!inside, "beyond line {a:?}-{b:?} lies inside a cut");
    }
}

#[test]
fn the_door_beyond_is_drawn() {
    let s = sectioned();
    let (p, q) = (Vec2::new(7550.0, -27800.0), Vec2::new(8450.0, -27800.0));
    let beyond = lines_on(&s, "A-SECT-MBND");
    assert!(beyond.iter().any(|(a, b)| (a.near(p, 1e-6) && b.near(q, 1e-6)) || (a.near(q, 1e-6) && b.near(p, 1e-6))), "{beyond:?}");
}

#[test]
fn section_id_is_unique_unless_replaced() {
    let mut s = sectioned();
    let count = tagged(&s, "section").len();
    let marks = tagged(&s, "section_mark").len();
    let err = apply_err(&mut s, json!([section_op()]));
    assert!(err.contains("already in the drawing"), "{err}");
    let mut again = section_op();
    again["replace"] = json!(true);
    apply(&mut s, json!([again]));
    assert_eq!(tagged(&s, "section").len(), count);
    assert_eq!(tagged(&s, "section_mark").len(), marks);
}

#[test]
fn section_reports_unplaced() {
    let mut s = metric();
    box_building(&mut s);
    apply(&mut s, json!([{"op": "wall", "path": [[100000, 0], [102000, 0]], "thickness": 200}]));
    let r = apply(&mut s, json!([section_op()]));
    let w = warning(&r, "SECTION_UNPLACED").unwrap_or_else(|| panic!("no SECTION_UNPLACED: {r}"));
    assert!(w["message"].as_str().unwrap().contains("1 walls"), "{w}");
}

#[test]
fn section_through_nothing_fails() {
    let mut s = metric();
    box_building(&mut s);
    let mut op = section_op();
    op["cut"] = json!([[50000, 0], [51000, 0]]);
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("crosses no wall"), "{err}");
}

/// The TEXTs tagged `kind`: value, alignment point and layer.
fn texts(s: &Session, kind: &str) -> Vec<(String, Vec2, String)> {
    let d = s.doc().unwrap();
    tagged(s, kind)
        .into_iter()
        .filter_map(|h| d.entity(h))
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.value.clone(), t.align_pt.unwrap_or(t.insert).xy(), e.common.layer.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn levels_are_drawn_and_labelled() {
    let s = sectioned();
    let levels: Vec<f64> = lines_on(&s, "A-LEVL").into_iter().filter(|(a, b)| a.y == b.y).map(|(a, _)| a.y).collect();
    assert_eq!(levels.len(), 4, "{levels:?}");
    for y in [-30000.0, -26400.0, -23100.0, -22200.0] {
        assert!(levels.iter().any(|l| (l - y).abs() < 1e-6), "no level line at y {y}: {levels:?}");
    }
    let values: Vec<String> = texts(&s, "section").into_iter().map(|(v, _, _)| v).collect();
    for label in ["±0.000", "+3.600", "+6.900", "+7.800"] {
        assert!(values.iter().any(|v| v == label), "no level label {label}: {values:?}");
    }
}

/// The level marks among the texts tagged `kind`, sorted.
fn level_labels(s: &Session, kind: &str) -> Vec<String> {
    let mut out: Vec<String> = texts(s, kind)
        .into_iter()
        .map(|(v, _, _)| v)
        .filter(|v| {
            let mut chars = v.chars();
            matches!(chars.next(), Some('±' | '+' | '-')) && chars.next().is_some_and(|c| c.is_ascii_digit())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn the_top_of_the_building_is_marked() {
    let mut s = metric();
    for (id, level, ox) in [("A-T1", ("L1", 0.0, Some(3300.0)), 0.0), ("A-T2", ("L2", 3300.0, Some(3000.0)), 20000.0)] {
        apply(
            &mut s,
            json!([
                plan_op(id, level, [ox, 0.0], "arch"),
                {"op": "wall", "path": [[ox, 0.0], [ox + 8000.0, 0.0], [ox + 8000.0, 12000.0], [ox, 12000.0]], "closed": true, "thickness": 220},
            ]),
        );
    }
    apply(&mut s, json!([section_op(), elevation_op()]));
    for kind in ["section", "elevation"] {
        assert_eq!(level_labels(&s, kind), ["+3.300", "+6.300", "±0.000"], "{kind}");
    }
}

#[test]
fn grid_axes_cross_the_section() {
    let s = sectioned();
    let mut xs: Vec<f64> = lines_on(&s, "A-GRID").into_iter().filter(|(a, b)| a.x == b.x).map(|(a, _)| a.x).collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!(xs.len(), 2, "{xs:?}");
    assert!((xs[0] - 2000.0).abs() < 1e-6 && (xs[1] - 14000.0).abs() < 1e-6, "{xs:?}");
    let mut labels: Vec<String> = texts(&s, "section").into_iter().filter(|(_, _, layer)| layer == "A-GRID").map(|(v, _, _)| v).collect();
    labels.sort();
    assert_eq!(labels, ["A", "B"]);
}

#[test]
fn floor_heights_are_dimensioned() {
    let s = sectioned();
    let d = s.doc().unwrap();
    let mut measured: Vec<f64> = tagged(&s, "section")
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Dimension(dm) => Some((dm.p14.xy().dist(dm.p13.xy()) * 1000.0).round() / 1000.0),
            _ => None,
        })
        .collect();
    measured.sort_by(f64::total_cmp);
    assert_eq!(measured, [3300.0, 3600.0, 6900.0]);
}

#[test]
fn the_title_names_the_section() {
    let s = sectioned();
    assert!(texts(&s, "section").iter().any(|(v, _, _)| v == "MẶT CẮT 1-1"));
}

#[test]
fn the_plan_shows_the_cut() {
    let s = sectioned();
    let d = s.doc().unwrap();
    let heavy = tagged(&s, "section_mark")
        .into_iter()
        .filter_map(|h| d.entity(h))
        .filter(|e| matches!(e.kind, EntityKind::Line(_)) && e.common.lineweight == cadcraft_engine::doc::Lineweight::Mm100(70))
        .count();
    assert_eq!(heavy, 2);
    let labels: Vec<Vec2> = texts(&s, "section_mark").into_iter().filter(|(v, _, _)| v == "1-1").map(|(_, at, _)| at).collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    for end in [Vec2::new(4000.0, -2000.0), Vec2::new(4000.0, 14000.0)] {
        assert!(labels.iter().any(|at| at.dist(end) <= 1000.0), "no label near {end:?}: {labels:?}");
    }
    let tag = tag_of(&s, tagged(&s, "section_mark")[0]).unwrap();
    assert_eq!(tag, json!({"kind": "section_mark", "id": "1-1"}));
}

/// `box_building` with a U stair of 21 risers on `A-T1`: a first run up x 2000 from y 1000 to
/// 3600, a half landing, and a second run down x 1000 to y 1260.
fn with_stair() -> Session {
    let mut s = metric();
    box_building(&mut s);
    apply(&mut s, json!([{"op": "stair", "start": [2000, 1000], "angle": 90, "width": 1000, "landings": [{"at": 11, "turn": 180}], "plan": "A-T1"}]));
    let st = tagged(&s, "stair");
    assert_eq!(tag_of(&s, st[0]).unwrap()["risers"], 21);
    s
}

fn stair_section(cut: Value) -> Session {
    let mut s = with_stair();
    let mut op = section_op();
    op["cut"] = cut;
    apply(&mut s, json!([op]));
    s
}

#[test]
fn a_cut_along_the_first_run_draws_its_steps() {
    let s = stair_section(json!([[2000, -2000], [2000, 14000]]));
    let d = s.doc().unwrap();
    let outlines: Vec<usize> = tagged(&s, "section")
        .into_iter()
        .filter_map(|h| d.entity(h))
        .filter(|e| e.common.layer == "A-SECT-MCUT")
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.closed => Some(p.vertices.len()),
            _ => None,
        })
        .collect();
    assert_eq!(outlines, [24]);
}

#[test]
fn the_second_run_beyond_shows_its_steps() {
    let s = stair_section(json!([[2000, -2000], [2000, 14000]]));
    // The second run spans y 1260 to 3600, so s 3260 to 5600 from the cut's first point.
    let (lo, hi) = (3260.0 - 1e-6, 5600.0 + 1e-6);
    let steps = lines_on(&s, "A-SECT-MBND")
        .into_iter()
        .filter(|(a, b)| {
            let m = a.mid(*b);
            m.x > lo && m.x < hi
        })
        .count();
    assert!(steps >= 20, "{steps}");
}

#[test]
fn a_cut_across_a_run_is_one_band() {
    let s = stair_section(json!([[0, 1100], [8000, 1100]]));
    let bands: Vec<(Vec2, Vec2)> = cut_rects(&s).into_iter().filter(|(lo, hi)| ((hi.x - lo.x) - 1000.0).abs() < 1e-6).collect();
    assert_eq!(bands.len(), 1, "{bands:?}");
    assert!((bands[0].0.x - 1500.0).abs() < 1e-6, "{bands:?}");
}

fn elevation_op() -> Value {
    json!({"op": "elevation", "id": "MD1", "plan": "A-T1", "facing": "south", "at": [0, -60000]})
}

fn elevated() -> Session {
    let mut s = metric();
    box_building(&mut s);
    apply(&mut s, json!([elevation_op()]));
    s
}

/// The elevation-tagged LINEs on `layer`: their two ends and lineweight.
fn elevation_lines(s: &Session, layer: &str) -> Vec<(Vec2, Vec2, cadcraft_engine::doc::Lineweight)> {
    let d = s.doc().unwrap();
    tagged(s, "elevation")
        .into_iter()
        .filter_map(|h| d.entity(h))
        .filter(|e| e.common.layer == layer)
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy(), e.common.lineweight)),
            _ => None,
        })
        .collect()
}

const HEAVY: cadcraft_engine::doc::Lineweight = cadcraft_engine::doc::Lineweight::Mm100(70);

#[test]
fn south_elevation_outline() {
    let s = elevated();
    let outline: Vec<(Vec2, Vec2)> = elevation_lines(&s, "A-ELEV-OTLN").into_iter().filter(|(_, _, w)| *w != HEAVY).map(|(a, b, _)| (a, b)).collect();
    assert!(!outline.is_empty());
    let lo = outline.iter().flat_map(|(a, b)| [*a, *b]).fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, p| m.min(p));
    let hi = outline.iter().flat_map(|(a, b)| [*a, *b]).fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| m.max(p));
    assert!(lo.near(Vec2::new(1000.0, -60120.0), 1e-6) && hi.near(Vec2::new(9220.0, -52200.0), 1e-6), "{lo:?} {hi:?}");
    let tag = tag_of(&s, tagged(&s, "elevation")[0]).unwrap();
    assert_eq!((tag["id"].as_str(), tag["plan"].as_str()), (Some("MD1"), Some("A-T1")), "{tag}");
    assert_eq!(tag["inputs"].as_str().map(str::len), Some(16), "{tag}");
}

#[test]
fn windows_appear_on_both_floors() {
    let s = elevated();
    let edges: Vec<(Vec2, Vec2)> = elevation_lines(&s, "A-ELEV").into_iter().map(|(a, b, _)| (a, b)).collect();
    let has = |p: Vec2, q: Vec2| edges.iter().any(|(a, b)| (a.near(p, 1e-6) && b.near(q, 1e-6)) || (a.near(q, 1e-6) && b.near(p, 1e-6)));
    for (z0, z1) in [(900.0, 2200.0), (4500.0, 5800.0)] {
        let (y0, y1) = (-60000.0 + z0, -60000.0 + z1);
        for (p, q) in [
            (Vec2::new(4510.0, y0), Vec2::new(5710.0, y0)),
            (Vec2::new(4510.0, y1), Vec2::new(5710.0, y1)),
            (Vec2::new(4510.0, y0), Vec2::new(4510.0, y1)),
            (Vec2::new(5710.0, y0), Vec2::new(5710.0, y1)),
        ] {
            assert!(has(p, q), "no window edge {p:?}-{q:?}: {edges:?}");
        }
    }
}

#[test]
fn the_ground_line_is_heavy() {
    let s = elevated();
    let heavy: Vec<(Vec2, Vec2)> = elevation_lines(&s, "A-ELEV-OTLN").into_iter().filter(|(_, _, w)| *w == HEAVY).map(|(a, b, _)| (a, b)).collect();
    assert_eq!(heavy.len(), 1, "{heavy:?}");
    let (p, q) = (Vec2::new(0.0, -60000.0), Vec2::new(10220.0, -60000.0));
    let (a, b) = heavy[0];
    assert!((a.near(p, 1e-6) && b.near(q, 1e-6)) || (a.near(q, 1e-6) && b.near(p, 1e-6)), "{heavy:?}");
}

#[test]
fn elevation_title_uses_the_grid() {
    let s = elevated();
    assert!(texts(&s, "elevation").iter().any(|(v, _, _)| v == "MẶT ĐỨNG TRỤC 1-2"), "{:?}", texts(&s, "elevation"));
    let mut bare = metric();
    apply(
        &mut bare,
        json!([
            plan_op("A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch"),
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 220},
        ]),
    );
    apply(&mut bare, json!([elevation_op()]));
    assert!(texts(&bare, "elevation").iter().any(|(v, _, _)| v == "MẶT ĐỨNG NAM"), "{:?}", texts(&bare, "elevation"));
}

#[test]
fn elevation_ids_are_shared_with_sections() {
    let mut s = elevated();
    let count = tagged(&s, "elevation").len();
    let mut taken = section_op();
    taken["id"] = json!("MD1");
    let err = apply_err(&mut s, json!([taken]));
    assert!(err.contains("an elevation with id `MD1` is already in the drawing"), "{err}");
    let mut again = elevation_op();
    again["replace"] = json!(true);
    apply(&mut s, json!([again]));
    assert_eq!(tagged(&s, "elevation").len(), count);
}

#[test]
fn replacing_an_unknown_view_is_refused() {
    let mut s = sectioned();
    apply(&mut s, json!([elevation_op()]));
    let mut full = section_op();
    full["id"] = json!("SEC_A");
    full["replace"] = json!(true);
    let err = apply_err(&mut s, json!([full]));
    assert!(err.contains("there is no section or elevation `SEC_A` to replace; the views in the drawing are 1-1, MD1"), "{err}");
    let err = apply_err(&mut s, json!([{"op": "elevation", "id": "SEC_A", "replace": true}]));
    assert!(err.contains("there is no section or elevation `SEC_A` to replace; the views in the drawing are 1-1, MD1"), "{err}");
    let mut bare = metric();
    box_building(&mut bare);
    let err = apply_err(&mut bare, json!([{"op": "section", "id": "1-1", "replace": true}]));
    assert!(err.contains("there is no section or elevation `1-1` to replace; the views in the drawing are none"), "{err}");
}

#[test]
fn a_new_view_still_needs_its_fields() {
    let mut s = metric();
    box_building(&mut s);
    let err = apply_err(&mut s, json!([{"op": "section", "id": "1-1", "cut": [[4000, -2000], [4000, 14000]], "at": [0, -30000]}]));
    assert!(err.contains("op 0: missing field `plan`"), "{err}");
    let err = apply_err(&mut s, json!([{"op": "section", "plan": "A-T1", "at": [0, -30000], "replace": true}]));
    assert!(err.contains("op 0: missing field `cut`"), "{err}");
    let err = apply_err(&mut s, json!([{"op": "elevation", "id": "MD1", "plan": "A-T1", "at": [0, -60000]}]));
    assert!(err.contains("op 0: missing field `facing`"), "{err}");
}

/// The fields a redraw keeps from the view's tag.
fn placement(tag: &Value) -> Value {
    json!([tag["plan"], tag["cut"], tag["look"], tag["depth"], tag["at"], tag["ground"], tag["facing"]])
}

fn stale(s: &mut Session) -> Vec<String> {
    let r = s.execute("drawing.check", &json!({"rules": ["SECTION_STALE"]})).unwrap();
    r["findings"].as_array().unwrap().iter().map(|f| f["message"].as_str().unwrap().to_string()).collect()
}

/// Redraw view `id` (`kind`) from its id alone after a window is added to plan `A-T1`: it keeps
/// its cut and place, and is no longer stale.
fn redrawn_by_id(mut s: Session, kind: &str, id: &str) {
    let before = tag_of(&s, tagged(&s, kind)[0]).unwrap();
    let titles: Vec<(String, Vec2, String)> = texts(&s, kind).into_iter().filter(|(v, _, _)| v.starts_with("MẶT")).collect();
    apply(&mut s, json!([{"op": "opening", "type": "window", "at": [2000, 0], "width": 900}]));
    assert_eq!(stale(&mut s).len(), 1, "{:?}", stale(&mut s));
    apply(&mut s, json!([{"op": kind, "id": id, "replace": true}]));
    let after = tag_of(&s, tagged(&s, kind)[0]).unwrap();
    assert_eq!(placement(&after), placement(&before));
    assert_ne!(after["inputs"], before["inputs"]);
    let now: Vec<(String, Vec2, String)> = texts(&s, kind).into_iter().filter(|(v, _, _)| v.starts_with("MẶT")).collect();
    assert_eq!(now, titles);
    assert!(stale(&mut s).is_empty(), "{:?}", stale(&mut s));
}

#[test]
fn a_section_is_redrawn_by_its_id_alone() {
    redrawn_by_id(sectioned(), "section", "1-1");
}

#[test]
fn an_elevation_is_redrawn_by_its_id_alone() {
    redrawn_by_id(elevated(), "elevation", "MD1");
}

#[test]
fn replace_with_a_new_at_moves_the_view() {
    let mut s = sectioned();
    let before = tag_of(&s, tagged(&s, "section")[0]).unwrap();
    let marks = tagged(&s, "section_mark").len();
    let title = |s: &Session| texts(s, "section").into_iter().find(|(v, _, _)| v == "MẶT CẮT 1-1").map(|(_, at, _)| at).unwrap();
    let was = title(&s);
    apply(&mut s, json!([{"op": "section", "id": "1-1", "replace": true, "at": [0, -50000]}]));
    let after = tag_of(&s, tagged(&s, "section")[0]).unwrap();
    assert_eq!(after["at"], json!([0.0, -50000.0]));
    assert_eq!((&after["cut"], &after["plan"], &after["look"]), (&before["cut"], &before["plan"], &before["look"]));
    assert!(title(&s).near(was + Vec2::new(0.0, -20000.0), 1e-6), "{:?} {was:?}", title(&s));
    assert_eq!(tagged(&s, "section_mark").len(), marks);
}
