//! Helpers shared by the `arch.apply` tests.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Handle, RawTag};
use serde_json::{Value, json};

/// Runs `arch.apply` and returns its result. `ops` is the op list, or the whole parameter object
/// (`{ops, layers}`).
pub fn apply(s: &mut Session, ops: Value) -> Value {
    let params = if ops.is_array() { json!({ "ops": ops }) } else { ops };
    s.execute("arch.apply", &params).unwrap_or_else(|e| panic!("arch.apply failed: {e}"))
}

/// A session holding one new metric drawing.
pub fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

/// The `plan` op of [`plan`]: its extent reaches from 3000 left of and below `origin` to 15000
/// right of and above it.
pub fn plan_op(id: &str, (level, elevation, height): (&str, f64, Option<f64>), origin: [f64; 2], discipline: &str) -> Value {
    let [x, y] = origin;
    json!({
        "op": "plan", "id": id, "discipline": discipline,
        "level": {"id": level, "name": level, "elevation": elevation, "height": height},
        "origin": origin,
        "extent": [[x - 3000.0, y - 3000.0], [x + 15000.0, y + 15000.0]],
    })
}

/// Declares plan `id` of `level` (id, elevation, height) at `origin`.
pub fn plan(s: &mut Session, id: &str, level: (&str, f64, Option<f64>), origin: [f64; 2], discipline: &str) {
    apply(s, json!([plan_op(id, level, origin, discipline)]));
}

/// The member schedule `bt1` of rows C1 (column 220x300), D1 (beam 220x400) and M1 (footing
/// 1500x1500x500, failing its check), as pi-core's `cad_schedule` sends it.
pub fn member_schedule() -> Value {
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

/// Runs `arch.apply`, which must fail and leave the drawing and its undo history as they were;
/// returns the error text.
pub fn apply_err(s: &mut Session, ops: Value) -> String {
    let params = if ops.is_array() { json!({ "ops": ops }) } else { ops };
    let (count, undo) = (s.doc().unwrap().model.len(), s.state().unwrap().undo.len());
    let err = match s.execute("arch.apply", &params) {
        Ok(r) => panic!("arch.apply should fail: {r}"),
        Err(e) => e.to_string(),
    };
    assert_eq!(s.doc().unwrap().model.len(), count, "the failed batch changed the drawing: {err}");
    assert_eq!(s.state().unwrap().undo.len(), undo, "the failed batch changed the undo history: {err}");
    err
}

/// Model-space entities whose `PICORE_ARCH` tag has this `kind`.
pub fn tagged(s: &Session, kind: &str) -> Vec<Handle> {
    let d = s.doc().unwrap();
    d.model.iter().filter(|e| tag_kind(&e.common.xdata).as_deref() == Some(kind)).map(|e| e.handle).collect()
}

/// The whole `PICORE_ARCH` tag of an entity, `kind` included.
pub fn tag_of(s: &Session, h: Handle) -> Option<Value> {
    tag_json(&s.doc().unwrap().entity(h)?.common.xdata)
}

fn tag_kind(xdata: &[RawTag]) -> Option<String> {
    tag_json(xdata)?.get("kind")?.as_str().map(str::to_string)
}

pub fn tag_json(xdata: &[RawTag]) -> Option<Value> {
    let at = xdata.iter().position(|t| t.code == 1001 && t.value == "PICORE_ARCH")?;
    let text: String = xdata[at + 1..].iter().take_while(|t| t.code != 1001).filter(|t| t.code == 1000).map(|t| t.value.as_str()).collect();
    serde_json::from_str::<Value>(&text).ok()
}
