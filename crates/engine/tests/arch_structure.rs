//! `arch.apply` structure and MEP plans: schedules of UbotBuild calculation rows, members drawn by
//! their mark, footings.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::EntityKind;
use common::arch::{apply, apply_err, metric, plan, tag_of, tagged};
use serde_json::{Value, json};

fn member_schedule() -> Value {
    json!({
        "op": "schedule", "id": "bt1", "kind": "members", "at": [20000, 0],
        "source": {"system": "ubotbuild", "project_id": 7, "jobs": ["123"], "calculation_ids": ["c-1"], "reviewed": false},
        "rows": [
            {"key": "C1", "cells": {"member": "column", "b": 220, "h": 300, "concrete": "B20", "rebar": "4Ø16", "element": "C1", "module": "M-COL"}, "ok": true},
            {"key": "D1", "cells": {"member": "beam", "b": 220, "h": 400, "concrete": "B20", "rebar": "3Ø18", "element": "D1", "module": "M10"}, "ok": true},
            {"key": "M1", "cells": {"member": "footing", "B": 1500, "L": 1500, "H": 500, "concrete": "B20", "rebar": "Ø12a150", "element": "M1", "module": "M01"}, "ok": false},
        ],
    })
}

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
    let refused = "sizes on a structure plan come from the member schedule; draw the schedule with cad_schedule and give `mark`";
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
