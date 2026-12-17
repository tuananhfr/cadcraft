//! A structural concept on the user's own floor plan (PI CAD audit delta D03, D06, D07): the
//! columns drawn are read with the spans between them, a concept layout of beams and slab panels
//! is drawn without sizes, the columns it is drawn on are kept exactly, and the check finds a
//! concept beam that rests on nothing.

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::{PolyVertex, Vec2, Vec3};
use std::sync::Arc;

use cadcraft_engine::doc::{Block, Circle, Common, Entity, EntityKind, Handle, Hatch, HatchLoop, Insert, Line, LwPolyline, Space, Text};
use serde_json::{Value, json};

/// The plan's spans, as T2 was said to have them: 8.16 m between axes 1-2-3, 4.63 m between A-B.
const X: [f64; 3] = [0.0, 8160.0, 16320.0];
const Y: [f64; 2] = [0.0, 4630.0];

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn put(s: &mut Session, layer: &str, k: EntityKind) -> Handle {
    let common = Common { layer: layer.into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, k).unwrap()
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(x0, y0, 0.0), b: Vec3::new(x1, y1, 0.0) })
}

fn ring(pts: &[[f64; 2]]) -> Vec<PolyVertex> {
    pts.iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect()
}

fn outline(pts: &[[f64; 2]]) -> EntityKind {
    EntityKind::LwPolyline(LwPolyline { vertices: ring(pts), closed: true, const_width: 0.0, elevation: 0.0, plinegen: false })
}

/// A `w` x `h` rectangle centred on `at`.
fn rect_at(at: [f64; 2], w: f64, h: f64) -> Vec<[f64; 2]> {
    let [x, y] = at;
    vec![[x - w / 2.0, y - h / 2.0], [x + w / 2.0, y - h / 2.0], [x + w / 2.0, y + h / 2.0], [x - w / 2.0, y + h / 2.0]]
}

fn solid(pts: &[[f64; 2]]) -> EntityKind {
    EntityKind::Hatch(Hatch {
        pattern: "SOLID".into(),
        solid: true,
        loops: vec![HatchLoop { vertices: ring(pts), outer: true, sources: Vec::new() }],
        scale: 1.0,
        angle: 0.0,
        associative: false,
        style: 0,
        elevation: 0.0,
        gradient: None,
        origin: Vec2::ZERO,
        background: None,
        pattern_lines: Vec::new(),
    })
}

fn text_at(value: &str, x: f64, y: f64) -> EntityKind {
    EntityKind::Text(Text {
        insert: Vec3::new(x, y, 0.0),
        align_pt: None,
        height: 350.0,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: Default::default(),
        valign: Default::default(),
    })
}

/// A floor like T2: axes 1-3 and A-B on the TRUC layer, a 220 x 400 column at every grid point on
/// KC-COT, the one at B-3 on layer 0 but filled solid, the one at A-1 drawn twice; a round column
/// off the grid, and a column-sized rectangle on a wall layer, which is no column.
fn floor() -> (Session, Vec<Handle>) {
    let mut s = metric();
    for (x, label) in X.iter().zip(["1", "2", "3"]) {
        put(&mut s, "TRUC", line(*x, -1500.0, *x, 6130.0));
        put(&mut s, "TRUC", text_at(label, *x - 100.0, -2400.0));
    }
    for (y, label) in Y.iter().zip(["A", "B"]) {
        put(&mut s, "TRUC", line(-1500.0, *y, 17820.0, *y));
        put(&mut s, "TRUC", text_at(label, -2400.0, *y - 100.0));
    }
    let mut columns = Vec::new();
    for x in X {
        for y in Y {
            let pts = rect_at([x, y], 220.0, 400.0);
            if x == 16320.0 && y == 4630.0 {
                columns.push(put(&mut s, "0", outline(&pts)));
                columns.push(put(&mut s, "0", solid(&pts)));
            } else {
                columns.push(put(&mut s, "KC-COT", outline(&pts)));
            }
        }
    }
    columns.push(put(&mut s, "KC-COT", outline(&rect_at([0.0, 0.0], 220.0, 400.0))));
    columns.push(put(&mut s, "COT", EntityKind::Circle(Circle { center: Vec3::new(25000.0, 2000.0, 0.0), radius: 150.0 })));
    put(&mut s, "A-WALL", outline(&rect_at([30000.0, 0.0], 220.0, 400.0)));
    (s, columns)
}

fn detect(s: &mut Session) -> Value {
    s.execute("drawing.detect", &json!({"kinds": ["columns"]})).unwrap()
}

fn list<'a>(out: &'a Value, key: &str) -> &'a Vec<Value> {
    out[key].as_array().unwrap_or_else(|| panic!("no `{key}` in {out}"))
}

fn at_point<'a>(cols: &'a [Value], x: f64, y: f64) -> &'a Value {
    cols.iter()
        .find(|c| (c["at"][0].as_f64().unwrap() - x).abs() < 1e-6 && (c["at"][1].as_f64().unwrap() - y).abs() < 1e-6)
        .unwrap_or_else(|| panic!("no column at {x}, {y} in {cols:?}"))
}

fn mm_of(spans: &[Value], from: &str, to: &str) -> f64 {
    spans.iter().find(|s| s["from"] == from && s["to"] == to).unwrap_or_else(|| panic!("no span {from} → {to} in {spans:?}"))["mm"].as_f64().unwrap()
}

#[test]
fn columns_are_read_from_the_users_own_drawing_with_their_grid_points() {
    let (mut s, _) = floor();
    let out = detect(&mut s);
    assert_eq!(out["units"], "mm", "{out}");
    assert_eq!(out["frame"], "world");
    let cols = list(&out, "columns");
    assert_eq!(cols.len(), 7, "six on the grid and the round one, never the wall rectangle: {out}");
    let a1 = at_point(cols, 0.0, 0.0);
    assert_eq!(a1["grid"], json!(["A", "1"]));
    assert_eq!(a1["duplicate"], true, "drawn twice: {a1}");
    assert_eq!(a1["handles"].as_array().unwrap().len(), 2);
    let b2 = at_point(cols, 8160.0, 4630.0);
    assert_eq!(b2["shape"], "rect");
    assert_eq!(b2["sizeMm"], json!([220.0, 400.0]), "{b2}");
    assert_eq!(b2["angle"], json!(0.0));
    assert_eq!(b2["layer"], "KC-COT");
    let b3 = at_point(cols, 16320.0, 4630.0);
    assert_eq!(b3["filled"], true, "a solid fill makes a column of an outline on any layer: {b3}");
    assert_eq!(b3["handles"].as_array().unwrap().len(), 2, "its outline and its fill: {b3}");
    let round = at_point(cols, 25000.0, 2000.0);
    assert_eq!(round["shape"], "round");
    assert_eq!(round["sizeMm"], json!([300.0, 300.0]));
    assert_eq!(round["grid"], json!([]));
}

#[test]
fn spans_are_measured_on_the_drawing_not_taken_from_the_chat() {
    let (mut s, _) = floor();
    let out = detect(&mut s);
    let spans = list(&out, "spans");
    assert_eq!(mm_of(spans, "A-1", "A-2"), 8160.0);
    assert_eq!(mm_of(spans, "B-2", "B-3"), 8160.0);
    assert_eq!(mm_of(spans, "A-1", "B-1"), 4630.0);
    assert!(spans.iter().all(|s| s["axis"].is_string()), "{spans:?}");
    let spacing = list(&out, "axisSpacing");
    assert_eq!(mm_of(spacing, "1", "2"), 8160.0);
    assert_eq!(mm_of(spacing, "A", "B"), 4630.0);
}

#[test]
fn the_reading_hash_holds_until_a_column_moves() {
    let (mut s, columns) = floor();
    let first = detect(&mut s);
    assert_eq!(first["geometryHash"], detect(&mut s)["geometryHash"]);
    let b2 = at_point(list(&first, "columns"), 8160.0, 4630.0)["fingerprint"].clone();
    s.execute("move", &json!({"handles": [columns[3].hex()], "delta": [50.0, 0.0]})).unwrap();
    let moved = detect(&mut s);
    assert_ne!(first["geometryHash"], moved["geometryHash"]);
    assert!(list(&moved, "columns").iter().all(|c| c["fingerprint"] != b2), "the moved column reads anew: {moved}");
}

fn handles_of(cols: &[Value]) -> Vec<Value> {
    cols.iter().flat_map(|c| c["handles"].as_array().unwrap().clone()).collect()
}

/// A concept layout on the floor: beams along both rows of axes and across at every axis, one slab
/// panel per bay.
fn concept_ops() -> Value {
    let mut ops = Vec::new();
    for y in Y {
        ops.push(json!({"op": "beam", "concept": true, "path": [[X[0], y], [X[2], y]]}));
    }
    for x in X {
        ops.push(json!({"op": "beam", "concept": true, "path": [[x, Y[0]], [x, Y[1]]]}));
    }
    for w in X.windows(2) {
        ops.push(json!({"op": "slab", "concept": true, "boundary": [[w[0], Y[0]], [w[1], Y[1]]]}));
    }
    json!(ops)
}

#[test]
fn a_concept_layout_keeps_the_columns_and_claims_no_size() {
    let (mut s, _) = floor();
    let before = detect(&mut s);
    let keep = handles_of(list(&before, "columns"));
    let undo_before = s.state().unwrap().undo.len();
    let out = s.execute("arch.apply", &json!({"ops": concept_ops(), "keep": keep})).unwrap();
    let results = out["ops"].as_array().unwrap_or_else(|| panic!("{out}"));
    assert_eq!(results.len(), 7, "{out}");
    assert!(results.iter().all(|r| r["engineering"] == "CONCEPT_ONLY"), "{out}");
    let findings = out["check"]["findings"].as_array().unwrap();
    assert!(!findings.iter().any(|f| f["code"] == "BEAM_UNSUPPORTED"), "every concept beam ends on a drawn column: {out}");
    let after = detect(&mut s);
    assert_eq!(before["geometryHash"], after["geometryHash"], "the columns are as they were");
    assert_eq!(s.state().unwrap().undo.len(), undo_before + 1, "one undo step");
    let doc = s.doc().unwrap();
    assert!(doc.layer("S-CONCEPT").is_some());
    let on_concept: Vec<_> = doc.model.iter().filter(|e| e.common.layer == "S-CONCEPT").collect();
    let labels: Vec<String> = on_concept
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(labels.iter().filter(|t| t.as_str() == "DẦM SƠ BỘ").count(), 5, "{labels:?}");
    assert_eq!(labels.iter().filter(|t| t.as_str() == "Ô SÀN SƠ BỘ").count(), 2, "{labels:?}");
    s.undo().unwrap();
    assert!(!s.doc().unwrap().model.iter().any(|e| e.common.layer == "S-CONCEPT"), "undone in one step");
}

#[test]
fn a_batch_that_would_move_a_kept_column_is_refused_whole() {
    let (mut s, columns) = floor();
    let before = s.doc().unwrap().clone();
    let ops = json!([
        {"op": "beam", "concept": true, "path": [[X[0], Y[0]], [X[1], Y[0]]]},
        {"op": "raw", "command": "move", "params": {"handles": [columns[3].hex()], "delta": [100.0, 0.0]}},
    ]);
    let err = s.execute("arch.apply", &json!({"ops": ops, "keep": [columns[3].hex()]})).unwrap_err().to_string();
    assert!(err.contains("KEEP_CHANGED") && err.contains(&columns[3].hex()), "{err}");
    assert_eq!(*s.doc().unwrap(), before, "nothing was drawn or moved");
    let missing = s.execute("arch.apply", &json!({"ops": concept_ops(), "keep": ["FFFFFF"]})).unwrap_err().to_string();
    assert!(missing.contains("no object FFFFFF"), "{missing}");
}

#[test]
fn concept_members_refuse_a_size() {
    let mut s = metric();
    let beam = json!({"ops": [{"op": "beam", "concept": true, "path": [[0, 0], [5000, 0]], "width": 220, "depth": 400}]});
    let err = s.execute("arch.apply", &beam).unwrap_err().to_string();
    assert!(err.contains("concept beam takes no"), "{err}");
    let slab = json!({"ops": [{"op": "slab", "concept": true, "boundary": [[0, 0], [5000, 4000]], "thickness": 120}]});
    let err = s.execute("arch.apply", &slab).unwrap_err().to_string();
    assert!(err.contains("concept slab takes no"), "{err}");
}

#[test]
fn a_concept_beam_on_nothing_is_found_and_a_beam_on_a_users_column_is_not() {
    let (mut s, _) = floor();
    let ops = json!([
        {"op": "beam", "concept": true, "path": [[X[0], Y[0]], [X[1], Y[0]]]},
        {"op": "beam", "concept": true, "path": [[X[1], 9000.0], [X[2], 9000.0]], "id": "cb9"},
        {"op": "beam", "width": 220, "depth": 400, "path": [[X[0], Y[1]], [X[1], Y[1]]]},
    ]);
    s.execute("arch.apply", &json!({"ops": ops})).unwrap();
    let out = s.execute("drawing.check", &json!({"rules": ["BEAM_UNSUPPORTED"]})).unwrap();
    let findings = out["findings"].as_array().unwrap();
    let messages: Vec<&str> = findings.iter().filter_map(|f| f["message"].as_str()).collect();
    assert_eq!(findings.len(), 2, "both ends of cb9 only: {messages:?}");
    assert!(messages.iter().all(|m| m.contains("concept beam `cb9`")), "{messages:?}");
}

/// A flat-slab schedule of two strips, as pi-core's cad_schedule sends it from a UbotBuild job.
fn flatslab_schedule(at: [f64; 2]) -> Value {
    json!({
        "op": "schedule",
        "kind": "flatslab",
        "at": at,
        "source": {"system": "ubotbuild", "project_id": 7, "jobs": ["job-1"], "calculation_ids": ["calc-1"], "reviewed": false},
        "rows": [
            {"key": "CSA1", "cells": {"h": 250, "width": 3000, "top": "Ø12a200", "bottom": "Ø12a200", "check_top": "104% ĐỦ", "check_bottom": "112% ĐỦ"}},
            {"key": "MSA1", "cells": {"h": 250, "width": 4000, "top": "Ø14a150", "bottom": "Ø12a200", "check_top": "96% THIẾU", "check_bottom": "CT cần xem lại"}, "ok": false},
        ],
    })
}

fn texts_on(s: &Session) -> Vec<String> {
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
fn a_flat_slab_takes_its_thickness_from_the_calculations_schedule() {
    let (mut s, _) = floor();
    s.execute("arch.apply", &json!({"ops": [flatslab_schedule([40000.0, 10000.0])]})).unwrap();
    let texts = texts_on(&s);
    for want in ["BẢNG CỐT THÉP DẢI SÀN PHẲNG", "CSA1", "Ø14a150", "96% THIẾU", "CT cần xem lại"] {
        assert!(texts.iter().any(|t| t == want), "{want} missing from {texts:?}");
    }
    assert!(texts.iter().any(|t| t.contains("job-1") && t.contains("CHƯA được kỹ sư kiểm")), "{texts:?}");
    let keep = handles_of(list(&detect(&mut s), "columns"));
    let slab = json!({"op": "slab", "mark": "CSA1", "boundary": [[X[0], Y[0]], [X[2], Y[1]]]});
    let out = s.execute("arch.apply", &json!({"ops": [slab], "keep": keep})).unwrap();
    assert_eq!(out["ops"][0]["op"], "slab", "{out}");
    assert!(texts_on(&s).iter().any(|t| t == "SÀN CSA1 h=250"), "the panel is labelled with its row's h");
}

#[test]
fn a_slab_mark_needs_its_row_and_no_second_thickness() {
    let (mut s, _) = floor();
    let none = json!({"ops": [{"op": "slab", "mark": "CSA1", "boundary": [[0, 0], [8160, 4630]]}]});
    let err = s.execute("arch.apply", &none).unwrap_err().to_string();
    assert!(err.contains("no flat-slab schedule"), "{err}");
    s.execute("arch.apply", &json!({"ops": [flatslab_schedule([40000.0, 10000.0])]})).unwrap();
    let unknown = json!({"ops": [{"op": "slab", "mark": "X9", "boundary": [[0, 0], [8160, 4630]]}]});
    let err = s.execute("arch.apply", &unknown).unwrap_err().to_string();
    assert!(err.contains("CSA1, MSA1"), "{err}");
    let both = json!({"ops": [{"op": "slab", "mark": "CSA1", "thickness": 200, "boundary": [[0, 0], [8160, 4630]]}]});
    let err = s.execute("arch.apply", &both).unwrap_err().to_string();
    assert!(err.contains("`thickness` or `mark`"), "{err}");
}

fn hatch(pattern: &str, loops: Vec<Vec<PolyVertex>>) -> EntityKind {
    EntityKind::Hatch(Hatch {
        pattern: pattern.into(),
        solid: pattern == "SOLID",
        loops: loops.into_iter().map(|vertices| HatchLoop { vertices, outer: true, sources: Vec::new() }).collect(),
        scale: 1.0,
        angle: 0.0,
        associative: false,
        style: 0,
        elevation: 0.0,
        gradient: None,
        origin: Vec2::ZERO,
        background: None,
        pattern_lines: Vec::new(),
    })
}

/// A quarter of a circle of radius `r` about `c`, from `start` degrees, as a hatch loop.
fn quarter(c: [f64; 2], r: f64, start: f64) -> Vec<PolyVertex> {
    let at = |deg: f64| Vec2::new(c[0] + r * deg.to_radians().cos(), c[1] + r * deg.to_radians().sin());
    // A bulge of tan(90° / 4) draws the quarter arc.
    vec![
        PolyVertex::with_bulge(Vec2::new(c[0], c[1]), 0.0),
        PolyVertex::with_bulge(at(start), (22.5f64).to_radians().tan()),
        PolyVertex::with_bulge(at(start + 90.0), 0.0),
    ]
}

/// T2 as drawn: its columns are rectangles on a structural layer of no column name, hatched with
/// a pattern; its level marks are circles with two quarters filled solid; a wall's end is hatched too.
#[test]
fn hatched_columns_are_read_and_level_marks_and_hatched_walls_are_not() {
    let mut s = metric();
    for (x, label) in X.iter().zip(["1", "2", "3"]) {
        put(&mut s, "A-GRID", line(*x, -1500.0, *x, 6130.0));
        put(&mut s, "A-GRID", text_at(label, *x - 100.0, -2400.0));
    }
    for (y, label) in Y.iter().zip(["A", "B"]) {
        put(&mut s, "A-GRID", line(-1500.0, *y, 17820.0, *y));
        put(&mut s, "A-GRID", text_at(label, -2400.0, *y - 100.0));
    }
    // The columns on axis A hatched one by one, those on B by one hatch of three loops.
    let mut row_b = Vec::new();
    for x in X {
        for y in Y {
            let pts = rect_at([x, y], 250.0, 600.0);
            put(&mut s, "ketcau-4", outline(&pts));
            if y == 0.0 {
                put(&mut s, "ketcau-9", hatch("ANSI31", vec![ring(&pts)]));
            } else {
                row_b.push(ring(&pts));
            }
        }
    }
    put(&mut s, "ketcau-9", hatch("ANSI31", row_b));
    // A floor finish with a column-sized hole: an island, which marks no column.
    let hole = rect_at([6000.0, 3000.0], 300.0, 300.0);
    put(&mut s, "A-FLOOR", outline(&hole));
    put(&mut s, "A-FLOOR", hatch("ANSI37", vec![ring(&rect_at([6000.0, 3000.0], 1200.0, 1200.0)), ring(&hole)]));
    let mark = [4000.0, 2000.0];
    put(&mut s, "A-SYMBOLS", EntityKind::Circle(Circle { center: Vec3::new(mark[0], mark[1], 0.0), radius: 140.0 }));
    put(&mut s, "A-SYMBOLS", hatch("SOLID", vec![quarter(mark, 140.0, 0.0), quarter(mark, 140.0, 180.0)]));
    let wall_end = rect_at([12000.0, 0.0], 220.0, 600.0);
    put(&mut s, "A-WALL", outline(&wall_end));
    put(&mut s, "A-WALL", hatch("ANSI31", vec![ring(&wall_end)]));
    let out = detect(&mut s);
    let cols = list(&out, "columns");
    assert_eq!(cols.len(), 6, "the six hatched columns, not the level mark, the wall's end or the hole: {out}");
    let a1 = at_point(cols, 0.0, 0.0);
    assert_eq!(a1["grid"], json!(["A", "1"]));
    assert_eq!(a1["sizeMm"], json!([250.0, 600.0]));
    assert_eq!(a1["filled"], false, "hatched with a pattern, not filled solid: {a1}");
    assert_eq!(a1["handles"].as_array().unwrap().len(), 2, "its outline and its hatch: {a1}");
    let b3 = at_point(cols, 16320.0, 4630.0);
    assert_eq!(b3["grid"], json!(["B", "3"]), "a loop of the hatch that fills three: {b3}");
    assert_eq!(mm_of(list(&out, "axisSpacing"), "1", "2"), 8160.0);
}

/// T2 keeps its grid and columns in one block: the columns are read inside it, kept by the
/// handles `drawing.detect` gives them, and the reference that shows them is kept with them.
#[test]
fn columns_inside_a_block_are_read_and_kept() {
    let mut s = metric();
    {
        let d = s.doc_mut().unwrap();
        let mut b = Block::new("luoicot");
        for layer in ["A-GRID", "ketcau-4", "ketcau-9"] {
            d.ensure_layer(layer);
        }
        let mut add = |d: &mut cadcraft_engine::doc::Drawing, layer: &str, kind: EntityKind| {
            let handle = d.new_handle();
            b.entities.push(Entity { handle, common: Common { layer: layer.into(), ..Common::default() }, kind });
        };
        for (x, label) in X.iter().zip(["1", "2", "3"]) {
            add(d, "A-GRID", line(*x, -1500.0, *x, 6130.0));
            add(d, "A-GRID", text_at(label, *x - 100.0, -2400.0));
        }
        for (y, label) in Y.iter().zip(["A", "B"]) {
            add(d, "A-GRID", line(-1500.0, *y, 17820.0, *y));
            add(d, "A-GRID", text_at(label, -2400.0, *y - 100.0));
        }
        let mut loops = Vec::new();
        for x in X {
            for y in Y {
                let pts = rect_at([x, y], 250.0, 600.0);
                add(d, "ketcau-4", outline(&pts));
                loops.push(ring(&pts));
            }
        }
        add(d, "ketcau-9", hatch("ANSI31", loops));
        d.blocks.insert("luoicot".into(), Arc::new(b));
    }
    let reference = put(
        &mut s,
        "0",
        EntityKind::Insert(Insert {
            clip: None,
            block: "luoicot".into(),
            insert: Vec3::new(0.0, 0.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
        }),
    );
    assert!(list(&detect(&mut s), "columns").is_empty(), "outside blocks only by default");
    let read = |s: &mut Session| s.execute("drawing.detect", &json!({"kinds": ["columns"], "blocks": true})).unwrap();
    let before = read(&mut s);
    let cols = list(&before, "columns");
    assert_eq!(cols.len(), 6, "{before}");
    assert_eq!(at_point(cols, 8160.0, 4630.0)["grid"], json!(["B", "2"]));
    assert!(cols.iter().all(|c| c["nested"] == true));
    let keep = handles_of(cols);
    let out = s.execute("arch.apply", &json!({"ops": concept_ops(), "keep": keep})).unwrap();
    assert!(out["ops"].as_array().is_some_and(|r| r.len() == 7), "{out}");
    assert_eq!(read(&mut s)["geometryHash"], before["geometryHash"]);
    assert!(s.doc().unwrap().entity(reference).is_some(), "the reference stays");
}

/// The flat-slab table is drawn before the slab panels it counts, as pi-core draws it: its
/// SỐ Ô SÀN cells follow the panels drawn, and erased, in later batches.
#[test]
fn the_flat_slab_table_counts_panels_drawn_after_it() {
    let (mut s, _) = floor();
    // The axes are labelled 1, 2 and 3 too: counted from what the floor holds already.
    let base: Vec<String> = texts_on(&s);
    let count = |s: &Session, n: &str| {
        let all = texts_on(s).iter().filter(|t| t.as_str() == n).count();
        all - base.iter().filter(|t| t.as_str() == n).count()
    };
    s.execute("arch.apply", &json!({"ops": [flatslab_schedule([40000.0, 10000.0])]})).unwrap();
    assert_eq!((count(&s, "0"), count(&s, "1")), (2, 0), "no panel yet");
    let panel = |x0: f64, x1: f64| json!({"op": "slab", "mark": "CSA1", "boundary": [[x0, Y[0]], [x1, Y[1]]]});
    s.execute("arch.apply", &json!({"ops": [panel(X[0], X[1])]})).unwrap();
    assert_eq!((count(&s, "0"), count(&s, "1")), (1, 1), "CSA1 counts its panel, MSA1 none");
    s.execute("arch.apply", &json!({"ops": [panel(X[1], X[2])]})).unwrap();
    assert_eq!((count(&s, "0"), count(&s, "1"), count(&s, "2")), (1, 0, 1), "{:?}", texts_on(&s));
    s.undo().unwrap();
    assert_eq!((count(&s, "0"), count(&s, "1"), count(&s, "2")), (1, 1, 0), "undone with the panel, in one step");
}
