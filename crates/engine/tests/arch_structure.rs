//! `arch.apply` structure and MEP plans: schedules of UbotBuild calculation rows, members drawn by
//! their mark, footings.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, entity_bounds};
use cadcraft_engine::geom::Bounds2;
use common::arch::{apply, apply_err, member_schedule, metric, plan, plan_op, tag_of, tagged};
use serde_json::{Value, json};

/// Plan `S-T2` (structure, level L2 at 3600, 3300 high) and the member schedule `bt1` beside it.
fn members(s: &mut Session) {
    plan(s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    apply(s, json!([member_schedule()]));
}

/// The values of the TEXTs in model space.
fn texts(s: &Session) -> Vec<String> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn member_schedule_draws_rows_and_tags_them() {
    let mut s = metric();
    members(&mut s);
    let rows = tagged(&s, "schedule_row");
    assert_eq!(rows.len(), 3);
    let tag = tag_of(&s, rows[0]).unwrap();
    assert_eq!((tag["schedule"].as_str(), tag["table"].as_str(), tag["key"].as_str()), (Some("bt1"), Some("members"), Some("C1")), "{tag}");
    assert_eq!(tag["row"]["h"], 300, "{tag}");
    assert_eq!(tag["ok"], true, "{tag}");
    let values = texts(&s);
    for text in ["220x300", "1500x1500x500", "Dầm", "KHÔNG ĐẠT", "BẢNG THỐNG KÊ CẤU KIỆN"] {
        assert!(values.iter().any(|v| v == text), "no TEXT {text}: {values:?}");
    }
    assert!(values.iter().any(|v| v.contains("CHƯA được kỹ sư kiểm")), "{values:?}");
    let rest = tag_of(&s, tagged(&s, "schedule")[0]).unwrap();
    assert_eq!((rest["id"].as_str(), rest["kind_of"].as_str()), (Some("bt1"), Some("members")), "{rest}");
    assert_eq!(rest["source"]["jobs"], json!(["123"]), "{rest}");
}

#[test]
fn member_rows_need_their_sizes() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    let mut op = member_schedule();
    op["rows"][0]["cells"].as_object_mut().unwrap().remove("h");
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("row `C1` needs `h`"), "{err}");
}

#[test]
fn schedule_keys_are_unique() {
    let mut s = metric();
    let mut op = member_schedule();
    op["rows"][1]["key"] = json!("C1");
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("row key `C1` is given twice"), "{err}");
}

#[test]
fn schedule_replace_redraws() {
    let mut s = metric();
    members(&mut s);
    let mut op = member_schedule();
    op["replace"] = json!(true);
    op["rows"].as_array_mut().unwrap().pop();
    apply(&mut s, json!([op]));
    assert_eq!(tagged(&s, "schedule_row").len(), 2);
    let values = texts(&s);
    assert!(!values.iter().any(|v| v == "M1" || v == "1500x1500x500" || v == "Móng"), "{values:?}");
}

/// The table's size and the free `at` an overlap error gives: "is {w} × {h} and … put `at` at [x, y]".
fn overlap_parts(err: &str) -> (f64, f64, [f64; 2]) {
    let between = |from: &str, to: &str| -> &str {
        let start = err.find(from).unwrap_or_else(|| panic!("no `{from}` in {err}")) + from.len();
        let len = err[start..].find(to).unwrap_or_else(|| panic!("no `{to}` after `{from}` in {err}"));
        &err[start..start + len]
    };
    let num = |t: &str| t.trim().parse::<f64>().unwrap_or_else(|_| panic!("`{t}` is not a number in {err}"));
    let (w, h) = (num(between("schedule is ", " × ")), num(between(" × ", " and at ")));
    let free = between("put `at` at [", "]");
    let (x, y) = free.split_once(',').unwrap_or_else(|| panic!("no point in {err}"));
    (w, h, [num(x), num(y)])
}

/// The box of everything the schedules drew.
fn schedule_extent(s: &Session) -> Bounds2 {
    let d = s.doc().unwrap();
    tagged(s, "schedule")
        .into_iter()
        .chain(tagged(s, "schedule_row"))
        .fold(Bounds2::EMPTY, |b, h| b.union(&entity_bounds(d, d.entity(h).unwrap(), 0)))
}

#[test]
fn a_schedule_over_a_plan_is_refused_and_told_a_free_spot() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    let mut op = member_schedule();
    op["at"] = json!([0, 10000]);
    op["plan"] = json!("S-T2");
    let err = apply_err(&mut s, json!([op.clone()]));
    assert!(err.contains("the members schedule is "), "{err}");
    // Right of the plan's extent (15000) plus 2000, level with the plan's top.
    assert!(err.contains(" and at [0, 10000] it overlaps plan `S-T2`; put `at` at [17000, 15000]"), "{err}");
    let (w, h, free) = overlap_parts(&err);
    op["at"] = json!(free);
    apply(&mut s, json!([op]));
    let drawn = schedule_extent(&s);
    assert!((drawn.min.x - 17000.0).abs() < 1e-6 && (drawn.max.y - 15000.0).abs() < 1e-6, "{drawn:?}");
    assert!((drawn.width() - w).abs() < 0.01 && (drawn.height() - h).abs() < 0.01, "{drawn:?} is not {w} × {h}");
}

#[test]
fn a_schedule_over_another_table_is_refused_but_replacing_that_table_is_not() {
    let mut s = metric();
    apply(&mut s, json!([member_schedule()]));
    let mut other = member_schedule();
    other["id"] = json!("bt2");
    other["at"] = json!([21000, -1000]);
    let err = apply_err(&mut s, json!([other]));
    assert!(err.contains(" and at [21000, -1000] it overlaps schedule `bt1`; put `at` at ["), "{err}");
    // The same rows make a table of the same size: right of bt1 plus 2000, level with its top.
    let (w, _, free) = overlap_parts(&err);
    assert!((free[0] - (20000.0 + w + 2000.0)).abs() < 0.01 && free[1] == 0.0, "{err}");
    let mut moved = member_schedule();
    moved["replace"] = json!(true);
    moved["at"] = json!([21000, -1000]);
    apply(&mut s, json!([moved]));
    assert_eq!(tagged(&s, "schedule_row").len(), 3);
    let drawn = schedule_extent(&s);
    assert!((drawn.min.x - 21000.0).abs() < 1e-6 && (drawn.max.y + 1000.0).abs() < 1e-6, "{drawn:?}");
}

#[test]
fn water_schedule_header() {
    let mut s = metric();
    let mut op = member_schedule();
    op["kind"] = json!("water");
    op["rows"] = json!([{"key": "CN1", "cells": {"system": "cold", "label": "PPR Ø25"}}]);
    apply(&mut s, json!([op]));
    let values = texts(&s);
    for text in ["BẢNG THỐNG KÊ CẤP THOÁT NƯỚC", "PPR Ø25"] {
        assert!(values.iter().any(|v| v == text), "no TEXT {text}: {values:?}");
    }
}

/// The TEXTs in model space: value, layer and placement point.
fn placed_texts(s: &Session) -> Vec<(String, String, [f64; 2])> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => {
                let at = t.align_pt.unwrap_or(t.insert);
                Some((t.value.clone(), e.common.layer.clone(), [at.x, at.y]))
            }
            _ => None,
        })
        .collect()
}

/// The lower-left and upper-right corners of the closed polyline tagged `kind`.
fn outline_bounds(s: &Session, kind: &str) -> [[f64; 2]; 2] {
    let d = s.doc().unwrap();
    let outline = tagged(s, kind)
        .into_iter()
        .find_map(|h| match &d.entity(h)?.kind {
            EntityKind::LwPolyline(p) => Some(p.vertices.iter().map(|v| v.p).collect::<Vec<_>>()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {kind} outline"));
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in outline {
        lo = [lo[0].min(p.x), lo[1].min(p.y)];
        hi = [hi[0].max(p.x), hi[1].max(p.y)];
    }
    [lo, hi]
}

#[test]
fn a_column_by_mark_takes_its_size() {
    let mut s = metric();
    members(&mut s);
    apply(&mut s, json!([{"op": "column", "mark": "C1", "at": [0, 0], "plan": "S-T2"}]));
    assert_eq!(outline_bounds(&s, "column"), [[-110.0, -150.0], [110.0, 150.0]]);
    let texts = placed_texts(&s);
    assert!(texts.iter().any(|(v, layer, _)| v == "C1" && layer == "S-ANNO"), "{texts:?}");
    let tag = tag_of(&s, tagged(&s, "column")[0]).unwrap();
    assert_eq!(tag["mark"], "C1", "{tag}");
    assert_eq!(tag["size"], json!([220.0, 300.0]), "{tag}");
}

#[test]
fn unknown_mark_lists_the_marks() {
    let mut s = metric();
    members(&mut s);
    let err = apply_err(&mut s, json!([{"op": "column", "mark": "C9", "at": [0, 0], "plan": "S-T2"}]));
    assert!(err.contains("mark `C9` is not in the member schedule; the marks there are C1, D1, M1"), "{err}");
}

#[test]
fn a_beam_mark_on_a_column_is_refused() {
    let mut s = metric();
    members(&mut s);
    let err = apply_err(&mut s, json!([{"op": "column", "mark": "D1", "at": [0, 0], "plan": "S-T2"}]));
    assert!(err.contains("mark `D1` is a beam, not a column"), "{err}");
}

#[test]
fn no_schedule_says_draw_it_first() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    let err = apply_err(&mut s, json!([{"op": "column", "mark": "C1", "at": [0, 0], "plan": "S-T2"}]));
    assert!(err.contains("the drawing has no member schedule; draw it with cad_schedule first"), "{err}");
}

#[test]
fn a_size_on_a_structure_plan_is_refused() {
    let mut s = metric();
    members(&mut s);
    let refused = "sizes on a structure plan come from the member schedule; draw it with cad_schedule (source basis when UbotBuild has no member calculation) and give `mark`";
    let err = apply_err(&mut s, json!([{"op": "column", "size": [220, 220], "at": [0, 0], "plan": "S-T2"}]));
    assert!(err.contains(refused), "{err}");
    let err = apply_err(&mut s, json!([{"op": "beam", "path": [[0, 0], [6000, 0]], "width": 220, "depth": 400, "plan": "S-T2"}]));
    assert!(err.contains(refused), "{err}");
}

#[test]
fn beam_by_mark_is_labelled() {
    let mut s = metric();
    members(&mut s);
    apply(&mut s, json!([{"op": "beam", "mark": "D1", "path": [[0, 0], [6000, 0]], "plan": "S-T2"}]));
    let texts = placed_texts(&s);
    assert!(texts.iter().any(|(v, layer, _)| v == "D1 (220x400)" && layer == "S-ANNO"), "{texts:?}");
    let tag = tag_of(&s, tagged(&s, "beam")[0]).unwrap();
    assert_eq!((tag["mark"].as_str(), tag["width"].as_f64(), tag["depth"].as_f64()), (Some("D1"), Some(220.0), Some(400.0)), "{tag}");
}

#[test]
fn footing_by_mark() {
    let mut s = metric();
    members(&mut s);
    plan(&mut s, "S-MONG", ("M", -1500.0, Some(1500.0)), [0.0, 0.0], "structure");
    apply(&mut s, json!([{"op": "footing", "mark": "M1", "at": [0, 0], "plan": "S-MONG"}]));
    assert_eq!(outline_bounds(&s, "footing"), [[-750.0, -750.0], [750.0, 750.0]]);
    let d = s.doc().unwrap();
    let cross = tagged(&s, "footing").into_iter().filter(|h| matches!(d.entity(*h).unwrap().kind, EntityKind::Line(_))).count();
    assert_eq!(cross, 2);
    let texts = placed_texts(&s);
    assert!(texts.iter().any(|(v, layer, _)| v == "M1" && layer == "S-ANNO"), "{texts:?}");
    let tag = tag_of(&s, tagged(&s, "footing")[0]).unwrap();
    assert_eq!((tag["mark"].as_str(), tag["plan"].as_str(), tag["depth"].as_f64()), (Some("M1"), Some("S-MONG"), Some(500.0)), "{tag}");
    assert_eq!(tag["size"], json!([1500.0, 1500.0]), "{tag}");
}

#[test]
fn footing_only_on_structure_plans() {
    let mut s = metric();
    plan(&mut s, "A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch");
    apply(&mut s, json!([member_schedule()]));
    let err = apply_err(&mut s, json!([{"op": "footing", "mark": "M1", "at": [0, 0], "plan": "A-T1"}]));
    assert!(err.contains("a footing goes on a structure plan"), "{err}");
}

#[test]
fn schedule_counts_members() {
    let mut s = metric();
    members(&mut s);
    let columns: Vec<Value> =
        [[0, 0], [4000, 0], [0, 4000], [4000, 4000]].iter().map(|at| json!({"op": "column", "mark": "C1", "at": at, "plan": "S-T2"})).collect();
    apply(&mut s, Value::Array(columns));
    let mut op = member_schedule();
    op["replace"] = json!(true);
    apply(&mut s, json!([op]));
    let texts = placed_texts(&s);
    // The row's key text stands on the table layer, the columns' marks on S-ANNO.
    let key = texts.iter().find(|(v, layer, _)| v == "C1" && layer != "S-ANNO").unwrap_or_else(|| panic!("{texts:?}"));
    assert!(texts.iter().any(|(v, _, at)| v == "4" && (at[1] - key.2[1]).abs() < 1e-6), "{texts:?}");
}

/// Plan `A-T1` (L1 at 0) with a closed 8000 x 12000 box of 220 walls, a window in its bottom wall
/// and a grid on the box's corners.
fn arch_box(s: &mut Session) {
    plan(s, "A-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "arch");
    apply(
        s,
        json!([
            {"op": "wall", "path": [[0, 0], [8000, 0], [8000, 12000], [0, 12000]], "closed": true, "thickness": 220},
            {"op": "opening", "type": "window", "at": [4000, 0], "width": 1200},
            {"op": "grid", "xs": [0, 8000], "ys": [0, 12000]},
        ]),
    );
}

/// The structure plan `S-T1` of level L1 at `[40000, 0]` over the background of `A-T1`.
fn structure_over_box(replace: bool) -> Value {
    let mut op = plan_op("S-T1", ("L1", 0.0, Some(3600.0)), [40000.0, 0.0], "structure");
    op["base"] = json!("A-T1");
    if replace {
        op["replace"] = json!(true);
    }
    op
}

/// The LINEs on `layers`, as rounded end points sorted within each line, the whole list sorted.
fn lines_on(s: &Session, layers: &[&str], shift: f64, within: Option<[[f64; 2]; 2]>) -> Vec<[i64; 4]> {
    let round = |v: f64| (v * 1000.0).round() as i64;
    let mut out: Vec<[i64; 4]> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| layers.contains(&e.common.layer.as_str()))
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a, l.b)),
            _ => None,
        })
        .filter(|(a, b)| within.is_none_or(|[lo, hi]| [a, b].iter().all(|p| p.x >= lo[0] && p.x <= hi[0] && p.y >= lo[1] && p.y <= hi[1])))
        .map(|(a, b)| {
            let (p, q) = ([round(a.x + shift), round(a.y)], [round(b.x + shift), round(b.y)]);
            if p <= q { [p[0], p[1], q[0], q[1]] } else { [q[0], q[1], p[0], p[1]] }
        })
        .collect();
    out.sort();
    out
}

const BOX_EXTENT: [[f64; 2]; 2] = [[-3000.0, -3000.0], [15000.0, 15000.0]];
const ARCH_LAYERS: [&str; 3] = ["A-WALL", "A-WIND", "A-GRID"];

#[test]
fn a_structure_plan_copies_the_arch_background() {
    let mut s = metric();
    arch_box(&mut s);
    // A dimension on a copied layer, as a user may have put one.
    apply(&mut s, json!({"ops": [{"op": "dims", "points": [[0, 0], [8000, 0]], "offset": -1500}], "layers": {"dims": "A-WALL"}}));
    let walls = tagged(&s, "wall").len();
    apply(&mut s, json!([structure_over_box(false)]));
    let copied = lines_on(&s, &["A-BKGD"], 0.0, None);
    let source = lines_on(&s, &ARCH_LAYERS, 40000.0, Some(BOX_EXTENT));
    assert!(!copied.is_empty());
    assert_eq!(copied, source);
    assert_eq!(tagged(&s, "wall").len(), walls);
    let d = s.doc().unwrap();
    // A copied dimension would keep the original's block and show it at the old place.
    let dims = d.model.iter().filter(|e| e.common.layer == "A-BKGD" && matches!(e.kind, EntityKind::Dimension(_))).count();
    assert_eq!(dims, 0, "no DIMENSION on A-BKGD");
    let background = d.layer("A-BKGD").unwrap();
    assert_eq!((background.color, background.transparency), (cadcraft_engine::doc::color::Color::Index(8), 30));
    let tag = tag_of(&s, tagged(&s, "background")[0]).unwrap();
    assert_eq!(tag, json!({"kind": "background", "plan": "S-T1"}));
}

#[test]
fn background_does_not_join() {
    let mut s = metric();
    arch_box(&mut s);
    apply(&mut s, json!([structure_over_box(false)]));
    let before = lines_on(&s, &["A-BKGD"], 0.0, None);
    apply(&mut s, json!([{"op": "wall", "path": [[39000, 6000], [49000, 6000]], "thickness": 220, "plan": "S-T1"}]));
    assert_eq!(lines_on(&s, &["A-BKGD"], 0.0, None), before);
}

#[test]
fn replacing_the_plan_refreshes_the_background() {
    let mut s = metric();
    arch_box(&mut s);
    apply(&mut s, json!([structure_over_box(false)]));
    let first = tagged(&s, "background").len();
    apply(&mut s, json!([{"op": "opening", "type": "window", "at": [4000, 12000], "width": 1200}]));
    apply(&mut s, json!([structure_over_box(true)]));
    assert!(tagged(&s, "background").len() > first);
    let copied = lines_on(&s, &["A-BKGD"], 0.0, None);
    assert_eq!(copied, lines_on(&s, &ARCH_LAYERS, 40000.0, Some(BOX_EXTENT)));
    let mut unique = copied.clone();
    unique.dedup();
    assert_eq!(unique.len(), copied.len(), "duplicated background lines");
}

#[test]
fn base_must_be_arch() {
    let mut s = metric();
    plan(&mut s, "S-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "structure");
    let mut op = plan_op("E-T1", ("L1", 0.0, Some(3600.0)), [40000.0, 0.0], "electrical");
    op["base"] = json!("S-T1");
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("`base` must name an arch plan"), "{err}");
}

#[test]
fn a_later_turn_refreshes_the_background_without_approval() {
    let mut s = metric();
    arch_box(&mut s);
    apply(&mut s, json!([structure_over_box(false)]));
    let first = tagged(&s, "background");
    // A new AI turn: what the earlier turns drew is now held by the erase guard's snapshot.
    s.ai_group_touch("s").unwrap();
    cadcraft_engine::remote::with_remote_input(|| s.execute("arch.apply", &json!({"ops": [structure_over_box(true)]}))).unwrap();
    let now = tagged(&s, "background");
    assert_eq!(now.len(), first.len());
    assert!(now.iter().all(|h| !first.contains(h)), "the old copies are gone");
}

/// Plan `E-T1` (electrical) at the origin and plan `N-T1` (water) at `[40000, 0]`, both of level
/// L1, and the water schedule `bt2` of `N-T1`: CN1 cold `PPR Ø25`, TN1 drain `uPVC Ø90 i=2%`.
fn mep_plans(s: &mut Session) {
    plan(s, "E-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "electrical");
    plan(s, "N-T1", ("L1", 0.0, Some(3600.0)), [40000.0, 0.0], "water");
    let mut op = member_schedule();
    op["id"] = json!("bt2");
    op["kind"] = json!("water");
    op["plan"] = json!("N-T1");
    op["at"] = json!([80000, 0]);
    op["rows"] = json!([
        {"key": "CN1", "cells": {"system": "cold", "label": "PPR Ø25"}},
        {"key": "TN1", "cells": {"system": "drain", "label": "uPVC Ø90 i=2%"}},
    ]);
    apply(s, json!([op]));
}

#[test]
fn a_light_on_its_layer() {
    let mut s = metric();
    mep_plans(&mut s);
    apply(&mut s, json!([{"op": "mep_point", "system": "lighting", "symbol": "light", "at": [2000, 2000]}]));
    let d = s.doc().unwrap();
    let points = tagged(&s, "mep_point");
    let inserts: Vec<(String, String)> = points
        .iter()
        .filter_map(|h| {
            let e = d.entity(*h)?;
            match &e.kind {
                EntityKind::Insert(i) => Some((i.block.clone(), e.common.layer.clone())),
                _ => None,
            }
        })
        .collect();
    assert_eq!(inserts, [("PICORE_LIGHT".to_string(), "E-LITE".to_string())]);
    let tag = tag_of(&s, points[0]).unwrap();
    assert_eq!((tag["system"].as_str(), tag["plan"].as_str(), tag["id"].as_str()), (Some("lighting"), Some("E-T1"), Some("e1")), "{tag}");
}

#[test]
fn a_water_run_needs_ref() {
    let mut s = metric();
    mep_plans(&mut s);
    let err = apply_err(&mut s, json!([{"op": "mep_run", "system": "cold", "path": [[40000, 0], [43000, 0]]}]));
    assert!(err.contains("a run on a water plan needs `ref`"), "{err}");
}

#[test]
fn the_run_label_comes_from_the_row() {
    let mut s = metric();
    mep_plans(&mut s);
    apply(&mut s, json!([{"op": "mep_run", "system": "cold", "path": [[0, 0], [3000, 0], [3000, 1000]], "ref": "CN1", "plan": "N-T1"}]));
    let d = s.doc().unwrap();
    let run = tagged(&s, "mep_run");
    assert!(
        run.iter().any(|h| d.entity(*h).is_some_and(|e| matches!(e.kind, EntityKind::LwPolyline(_)) && e.common.layer == "P-DOMW-CWTR")),
        "no run polyline on P-DOMW-CWTR"
    );
    let label = run
        .iter()
        .find_map(|h| match &d.entity(*h)?.kind {
            EntityKind::Text(t) if t.value == "CN1 — PPR Ø25" => Some(t.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no run label: {:?}", placed_texts(&s)));
    let at = label.align_pt.unwrap_or(label.insert);
    assert!((at.x - 1500.0).abs() <= 300.0, "{at:?}");
    assert!(label.rotation.abs() < 1e-9, "{}", label.rotation);
    let ref_err = apply_err(&mut s, json!([{"op": "mep_run", "system": "cold", "path": [[0, 0], [3000, 0]], "ref": "CN9", "plan": "N-T1"}]));
    assert!(ref_err.contains("ref `CN9` is not in the water schedule; the keys there are CN1, TN1"), "{ref_err}");
    let system_err = apply_err(&mut s, json!([{"op": "mep_run", "system": "drain", "path": [[0, 0], [3000, 0]], "ref": "CN1", "plan": "N-T1"}]));
    assert!(system_err.contains("ref `CN1` is a cold row, not drain"), "{system_err}");
}

#[test]
fn a_drain_run_has_a_flow_arrow() {
    let mut s = metric();
    mep_plans(&mut s);
    apply(&mut s, json!([{"op": "mep_run", "system": "drain", "path": [[40000, 0], [40000, 4000]], "ref": "TN1"}]));
    let d = s.doc().unwrap();
    let arrows = tagged(&s, "mep_run").into_iter().filter(|h| matches!(&d.entity(*h).unwrap().kind, EntityKind::Hatch(h) if h.solid)).count();
    assert_eq!(arrows, 1);
}

#[test]
fn the_system_must_fit_the_plan() {
    let mut s = metric();
    mep_plans(&mut s);
    let err = apply_err(&mut s, json!([{"op": "mep_point", "system": "lighting", "symbol": "light", "at": [42000, 2000], "plan": "N-T1"}]));
    assert!(err.contains("system `lighting` does not go on a water plan"), "{err}");
}

#[test]
fn free_labels_are_refused_on_discipline_plans() {
    let mut s = metric();
    mep_plans(&mut s);
    let err = apply_err(
        &mut s,
        json!([{"op": "mep_point", "system": "lighting", "symbol": "light", "at": [2000, 2000], "label": "2x40W", "plan": "E-T1"}]),
    );
    assert!(err.contains("free labels are not allowed on water and electrical plans; use `ref`"), "{err}");
}

/// The values of the TEXTs tagged `legend`.
fn legend_texts(s: &Session) -> Vec<String> {
    let d = s.doc().unwrap();
    tagged(s, "legend")
        .into_iter()
        .filter_map(|h| match &d.entity(h)?.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn legend_lists_what_the_plan_uses() {
    let mut s = metric();
    mep_plans(&mut s);
    apply(
        &mut s,
        json!([
            {"op": "mep_point", "system": "lighting", "symbol": "light", "at": [2000, 2000]},
            {"op": "mep_point", "system": "lighting", "symbol": "light", "at": [5000, 2000]},
            {"op": "mep_point", "system": "power", "symbol": "socket", "at": [4000, 2000]},
            {"op": "mep_point", "system": "cold", "symbol": "water_point", "at": [42000, 2000]},
        ]),
    );
    apply(&mut s, json!([{"op": "legend", "at": [10000, 10000]}]));
    let texts = legend_texts(&s);
    for text in ["CHÚ THÍCH", "Đèn trần", "Ổ cắm đôi"] {
        assert!(texts.iter().any(|v| v == text), "no legend TEXT {text}: {texts:?}");
    }
    assert!(!texts.iter().any(|v| v == "Điểm cấp nước"), "{texts:?}");
    let d = s.doc().unwrap();
    let legend = tagged(&s, "legend");
    let inserts = legend.iter().filter(|h| matches!(d.entity(**h).unwrap().kind, EntityKind::Insert(_))).count();
    assert_eq!(inserts, 2);
    assert_eq!(tag_of(&s, legend[0]).unwrap(), json!({"kind": "legend", "plan": "E-T1"}));
}

#[test]
fn legend_lists_run_systems() {
    let mut s = metric();
    mep_plans(&mut s);
    apply(&mut s, json!([{"op": "mep_run", "system": "cold", "path": [[40000, 0], [43000, 0]], "ref": "CN1"}]));
    apply(&mut s, json!([{"op": "legend", "at": [52000, 10000], "plan": "N-T1"}]));
    assert!(legend_texts(&s).iter().any(|v| v == "Ống cấp nước lạnh"), "{:?}", legend_texts(&s));
    let d = s.doc().unwrap();
    let samples: Vec<f64> = tagged(&s, "legend")
        .into_iter()
        .filter_map(|h| {
            let e = d.entity(h)?;
            match &e.kind {
                EntityKind::Line(l) if e.common.layer == "P-DOMW-CWTR" => Some(l.a.xy().dist(l.b.xy())),
                _ => None,
            }
        })
        .collect();
    assert_eq!(samples.len(), 1, "{samples:?}");
    assert!((samples[0] - 1000.0).abs() < 1e-6, "{samples:?}");
}

#[test]
fn legend_on_an_empty_plan_fails() {
    let mut s = metric();
    mep_plans(&mut s);
    let err = apply_err(&mut s, json!([{"op": "legend", "at": [10000, 10000], "plan": "E-T1"}]));
    assert!(err.contains("nothing on plan `E-T1` to list"), "{err}");
    let err = apply_err(&mut s, json!([{"op": "legend", "at": [100000, 100000]}]));
    assert!(err.contains("give the `plan` whose symbols to list"), "{err}");
}

#[test]
fn legend_rows_fit_their_symbols() {
    let mut s = metric();
    mep_plans(&mut s);
    apply(
        &mut s,
        json!([
            {"op": "fixture", "symbol": "bathtub", "at": [2000, 2000], "plan": "E-T1"},
            {"op": "fixture", "symbol": "wc", "at": [6000, 2000], "plan": "E-T1"},
        ]),
    );
    apply(&mut s, json!([{"op": "legend", "at": [10000, 10000]}]));
    let d = s.doc().unwrap();
    let mut rows: Vec<(f64, f64)> = tagged(&s, "legend")
        .into_iter()
        .filter_map(|h| {
            let e = d.entity(h)?;
            matches!(e.kind, EntityKind::Insert(_)).then(|| cadcraft_engine::doc::entity_bounds(d, e, 0))
        })
        .map(|b| (b.min.y, b.max.y))
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    assert!(rows[0].0 > rows[1].1, "the bathtub row overlaps the next: {rows:?}");
}

/// The member schedule `bt1` from the design basis: sizes only, as pi-core's `cad_schedule` sends
/// them when UbotBuild has no member calculation.
fn basis_schedule() -> Value {
    json!({
        "op": "schedule", "id": "bt1", "kind": "members", "at": [20000, 0],
        "source": {"system": "basis", "project_id": 0, "jobs": ["structure v3"], "calculation_ids": [], "reviewed": false},
        "rows": [
            {"key": "C1", "cells": {"member": "column", "b": 250, "h": 400}, "ok": true},
            {"key": "D1", "cells": {"member": "beam", "b": 220, "h": 450, "concrete": "B25"}, "ok": true},
        ],
    })
}

#[test]
fn a_basis_member_schedule_draws_dashes_for_what_it_lacks() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    apply(&mut s, json!([basis_schedule()]));
    let values = texts(&s);
    for text in ["250x400", "220x450", "B25", "Cột", "Dầm"] {
        assert!(values.iter().any(|v| v == text), "no TEXT {text}: {values:?}");
    }
    // C1 lacks concrete and rebar, D1 rebar; neither has a check: 3 + 2 cells of `—`.
    assert_eq!(values.iter().filter(|v| *v == "—").count(), 5, "{values:?}");
    assert!(!values.iter().any(|v| v == "ĐẠT" || v == "KHÔNG ĐẠT"), "{values:?}");
    let note = "Kích thước từ cơ sở thiết kế structure v3; chưa có kết quả tính, CHƯA được kỹ sư kiểm.";
    assert!(values.iter().any(|v| v == note), "{values:?}");
    let rest = tag_of(&s, tagged(&s, "schedule")[0]).unwrap();
    assert_eq!(rest["source"]["system"], "basis", "{rest}");
}

#[test]
fn a_column_by_mark_takes_its_size_from_the_basis_schedule() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    apply(&mut s, json!([basis_schedule()]));
    apply(&mut s, json!([{"op": "column", "mark": "C1", "at": [0, 0], "plan": "S-T2"}]));
    assert_eq!(outline_bounds(&s, "column"), [[-125.0, -200.0], [125.0, 200.0]]);
    let tag = tag_of(&s, tagged(&s, "column")[0]).unwrap();
    assert_eq!(tag["mark"], "C1", "{tag}");
}

#[test]
fn a_basis_water_schedule_is_refused() {
    let mut s = metric();
    plan(&mut s, "N-T1", ("L1", 0.0, Some(3600.0)), [0.0, 0.0], "water");
    let mut op = basis_schedule();
    op["kind"] = json!("water");
    op["rows"] = json!([{"key": "CN1", "cells": {"system": "cold", "label": "PPR D25"}}]);
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("a water schedule needs UbotBuild rows"), "{err}");
}

#[test]
fn a_ubotbuild_schedule_still_needs_a_project() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    let mut op = member_schedule();
    op["source"]["project_id"] = json!(0);
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("`source.project_id` must be 1 or more"), "{err}");
}

#[test]
fn a_basis_schedule_needs_its_reference() {
    let mut s = metric();
    plan(&mut s, "S-T2", ("L2", 3600.0, Some(3300.0)), [0.0, 0.0], "structure");
    let mut op = basis_schedule();
    op["source"]["jobs"] = json!([]);
    let err = apply_err(&mut s, json!([op]));
    assert!(err.contains("`source.jobs` needs at least one job"), "{err}");
}
