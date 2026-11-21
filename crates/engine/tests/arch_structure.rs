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
