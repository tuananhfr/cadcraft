//! XCLIP: clipping block references to a boundary (rectangular, polygonal, from a polyline,
//! inverted), its options, how it draws, picks, measures and saves.

use std::sync::Arc;

use cadcraft_engine::doc::geom::{Vec2, Vec3};
use cadcraft_engine::doc::{Block, Common, Entity, EntityKind, Handle, Insert, Line, Space};
use cadcraft_engine::render::{self, Kind};
use cadcraft_engine::{Input, Session};
use serde_json::json;

fn line(a: (f64, f64), b: (f64, f64)) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })
}

/// Block BAR: a horizontal line from (0,0) to (10,0); one reference at `at`, turned by `rot`.
fn bar(at: (f64, f64), rot: f64) -> (Session, Handle) {
    let mut s = Session::new();
    let d = s.doc_mut().unwrap();
    let mut b = Block::new("BAR");
    let h = d.new_handle();
    b.entities.push(Entity::new(h, line((0.0, 0.0), (10.0, 0.0))));
    d.blocks.insert("BAR".into(), Arc::new(b));
    let ins = Insert {
        clip: None,
        block: "BAR".into(),
        insert: Vec3::new(at.0, at.1, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: rot,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    };
    let r = d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).unwrap();
    (s, r)
}

fn clip_of(s: &Session, h: Handle) -> Option<cadcraft_engine::doc::XClip> {
    match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::Insert(i) => i.clip.clone(),
        _ => None,
    }
}

/// Total length of the lines drawn in model space, without the clip frame (XCLIPFRAME 0).
fn drawn_length(s: &mut Session) -> f64 {
    s.doc_mut().unwrap().header.set_i64("XCLIPFRAME", 0);
    let list = render::build(s.doc().unwrap(), &Space::Model, &render::Options::default());
    list.prims
        .iter()
        .filter(|p| p.kind == Kind::Polyline)
        .map(|p| list.points(p).windows(2).map(|w| w[0].dist(w[1])).sum::<f64>())
        .sum()
}

#[test]
fn a_rectangular_clip_hides_what_lies_outside_and_follows_the_reference() {
    let (mut s, r) = bar((100.0, 0.0), 0.0);
    assert!((drawn_length(&mut s) - 10.0).abs() < 1e-9);
    s.execute("xclip", &json!({ "handles": [r.hex()], "corners": [[102, -5], [106, 5]] })).unwrap();
    let c = clip_of(&s, r).expect("clipped");
    assert!(c.rectangular && c.enabled && !c.inverted);
    // The boundary is kept in the block's own coordinates.
    let b = cadcraft_engine::geom::Bounds2::from_points(c.boundary.iter().copied());
    assert!(b.min.near(Vec2::new(2.0, -5.0), 1e-9) && b.max.near(Vec2::new(6.0, 5.0), 1e-9), "{b:?}");
    assert!((drawn_length(&mut s) - 4.0).abs() < 1e-9, "{}", drawn_length(&mut s));
    // Extents shrink to what shows.
    let ext = s.doc().unwrap().extents(&Space::Model);
    assert!((ext.min.x - 102.0).abs() < 1e-6 && (ext.max.x - 106.0).abs() < 1e-6, "{ext:?}");
    // Moving the reference moves the clip with it.
    s.execute("move", &json!({ "handles": [r.hex()], "from": [0, 0], "to": [0, 50] })).unwrap();
    assert!((drawn_length(&mut s) - 4.0).abs() < 1e-9);
    assert_eq!(clip_of(&s, r).unwrap().boundary, c.boundary);
}

#[test]
fn off_on_delete_and_generate_polyline() {
    let (mut s, r) = bar((0.0, 0.0), 0.0);
    s.execute("xclip", &json!({ "handles": [r.hex()], "points": [[1, -1], [4, -1], [4, 1], [1, 1]] })).unwrap();
    assert!((drawn_length(&mut s) - 3.0).abs() < 1e-9);
    s.execute("xclip", &json!({ "handles": [r.hex()], "mode": "off" })).unwrap();
    assert!((drawn_length(&mut s) - 10.0).abs() < 1e-9);
    s.execute("xclip", &json!({ "handles": [r.hex()], "mode": "on" })).unwrap();
    assert!((drawn_length(&mut s) - 3.0).abs() < 1e-9);
    let made = s.execute("xclip", &json!({ "handles": [r.hex()], "mode": "polyline" })).unwrap();
    let ph = Handle::parse_hex(made["handles"][0].as_str().unwrap()).unwrap();
    assert!(matches!(s.doc().unwrap().entity(ph).unwrap().kind, EntityKind::LwPolyline(_)));
    s.doc_mut().unwrap().remove_entity(ph);
    s.execute("xclip", &json!({ "handles": [r.hex()], "mode": "delete" })).unwrap();
    assert!(clip_of(&s, r).is_none());
    assert!((drawn_length(&mut s) - 10.0).abs() < 1e-9);
}

#[test]
fn an_inverted_clip_hides_the_inside() {
    let (mut s, r) = bar((0.0, 0.0), 0.0);
    s.execute("xclip", &json!({ "handles": [r.hex()], "corners": [[2, -1], [5, 1]], "invert": true })).unwrap();
    assert!(clip_of(&s, r).unwrap().inverted);
    assert!((drawn_length(&mut s) - 7.0).abs() < 1e-9, "{}", drawn_length(&mut s));
}

#[test]
fn a_turned_reference_clips_in_world_coordinates() {
    // BAR turned 90°: the line runs up the Y axis from (0,0) to (0,10).
    let (mut s, r) = bar((0.0, 0.0), std::f64::consts::FRAC_PI_2);
    s.execute("xclip", &json!({ "handles": [r.hex()], "corners": [[-1, 3], [1, 8]] })).unwrap();
    assert!((drawn_length(&mut s) - 5.0).abs() < 1e-9, "{}", drawn_length(&mut s));
}

#[test]
fn the_frame_shows_unless_xclipframe_is_zero() {
    let (mut s, r) = bar((0.0, 0.0), 0.0);
    s.execute("xclip", &json!({ "handles": [r.hex()], "corners": [[1, -1], [4, 1]] })).unwrap();
    s.doc_mut().unwrap().header.set_i64("XCLIPFRAME", 2);
    let list = render::build(s.doc().unwrap(), &Space::Model, &render::Options::default());
    assert_eq!(list.prims.len(), 2, "the clipped line and the frame");
}

#[test]
fn clips_survive_dxf_and_dwg() {
    let (mut s, r) = bar((100.0, 20.0), 0.5);
    s.execute("xclip", &json!({ "handles": [r.hex()], "points": [[101, 20], [106, 20], [106, 30], [101, 26]] })).unwrap();
    let (_, r2) = bar((0.0, 0.0), 0.0);
    let _ = r2;
    let want = clip_of(&s, r).unwrap();
    let before = drawn_length(&mut s);
    for name in ["a.dxf", "a.dwg"] {
        let bytes = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
        let back = cadcraft_io::read(&bytes, name).unwrap();
        let ins = back.model.iter().find_map(|e| match &e.kind {
            EntityKind::Insert(i) => Some(i.clone()),
            _ => None,
        });
        let got = ins.and_then(|i| i.clip).unwrap_or_else(|| panic!("{name}: clip lost"));
        assert_eq!(got.boundary.len(), want.boundary.len(), "{name}");
        for (a, b) in got.boundary.iter().zip(&want.boundary) {
            assert!(a.near(*b, 1e-6), "{name}: {a:?} vs {b:?}");
        }
        let mut t = Session::new();
        *t.doc_mut().unwrap() = back;
        assert!((drawn_length(&mut t) - before).abs() < 1e-6, "{name}");
    }
}

#[test]
fn an_inverted_clip_survives_dxf_and_dwg() {
    let (mut s, r) = bar((0.0, 0.0), 0.0);
    s.execute("xclip", &json!({ "handles": [r.hex()], "corners": [[2, -1], [5, 1]], "invert": true })).unwrap();
    for name in ["a.dxf", "a.dwg"] {
        let bytes = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
        let back = cadcraft_io::read(&bytes, name).unwrap();
        let clip = back.model.iter().find_map(|e| match &e.kind {
            EntityKind::Insert(i) => i.clip.clone(),
            _ => None,
        });
        assert!(clip.is_some_and(|c| c.inverted && c.boundary.len() == 4), "{name}: read back as an inverted clip");
        let mut t = Session::new();
        *t.doc_mut().unwrap() = back;
        assert!((drawn_length(&mut t) - 7.0).abs() < 1e-6, "{name}: {}", drawn_length(&mut t));
    }
}

#[test]
fn xclip_typed_at_the_command_line() {
    let (mut s, r) = bar((0.0, 0.0), 0.0);
    s.set_selection(Vec::new());
    s.start("xclip").unwrap();
    s.input(Input::Pick(vec![r])).unwrap();
    s.input(Input::Enter).unwrap();
    // Enter: New boundary; Enter: Rectangular.
    s.input(Input::Enter).unwrap();
    s.input(Input::Enter).unwrap();
    s.input(Input::Point(Vec2::new(1.0, -1.0))).unwrap();
    s.input(Input::Point(Vec2::new(4.0, 1.0))).unwrap();
    assert!(clip_of(&s, r).is_some());
    assert!((drawn_length(&mut s) - 3.0).abs() < 1e-9);
    // Again: an old boundary is asked about; Invert, then a polygon.
    s.set_selection(Vec::new());
    s.start("xclip").unwrap();
    s.input(Input::Pick(vec![r])).unwrap();
    s.input(Input::Enter).unwrap();
    s.input(Input::Keyword("New boundary".into())).unwrap();
    s.input(Input::Keyword("Yes".into())).unwrap();
    s.input(Input::Keyword("Invert clip".into())).unwrap();
    s.input(Input::Keyword("Polygonal".into())).unwrap();
    for (x, y) in [(2.0, -1.0), (5.0, -1.0), (5.0, 1.0), (2.0, 1.0)] {
        s.input(Input::Point(Vec2::new(x, y))).unwrap();
    }
    s.input(Input::Enter).unwrap();
    assert!(clip_of(&s, r).unwrap().inverted);
    assert!((drawn_length(&mut s) - 7.0).abs() < 1e-9, "{}", drawn_length(&mut s));
    // OFF.
    s.set_selection(Vec::new());
    s.start("xclip").unwrap();
    s.input(Input::Pick(vec![r])).unwrap();
    s.input(Input::Enter).unwrap();
    s.input(Input::Keyword("OFF".into())).unwrap();
    assert!(!clip_of(&s, r).unwrap().enabled);
}

/// Three clipped references for the AutoCAD check (`docs/master-v2/oracle/xclip.lsp`): written
/// to `UBOTCAD_XCLIP_ORACLE_DIR` as DWG and DXF when it is set.
#[test]
fn oracle_files_for_autocad() {
    let Ok(dir) = std::env::var("UBOTCAD_XCLIP_ORACLE_DIR") else { return };
    let (mut s, a) = bar((100.0, 0.0), 0.0);
    s.execute("xclip", &json!({ "handles": [a.hex()], "corners": [[102, -5], [106, 5]] })).unwrap();
    let mut add = |at: (f64, f64), rot: f64| {
        let ins = Insert {
            clip: None,
            block: "BAR".into(),
            insert: Vec3::new(at.0, at.1, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: rot,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
        };
        s.doc_mut().unwrap().add(&Space::Model, Common::default(), EntityKind::Insert(ins)).unwrap()
    };
    let b = add((0.0, 50.0), std::f64::consts::FRAC_PI_2);
    let c = add((200.0, 0.0), 0.0);
    s.execute("xclip", &json!({ "handles": [b.hex()], "points": [[-1, 53], [1, 53], [1, 58], [-1, 56]] })).unwrap();
    s.execute("xclip", &json!({ "handles": [c.hex()], "corners": [[202, -1], [205, 1]], "invert": true })).unwrap();
    for name in ["ubot-xclip.dwg", "ubot-xclip.dxf"] {
        std::fs::write(format!("{dir}/{name}"), cadcraft_io::write(s.doc().unwrap(), name).unwrap()).unwrap();
    }
    // The same drawing without clips (the control).
    s.execute("xclip", &json!({ "handles": [a.hex(), b.hex(), c.hex()], "mode": "delete" })).unwrap();
    for name in ["ubot-noclip.dwg", "ubot-noclip.dxf"] {
        std::fs::write(format!("{dir}/{name}"), cadcraft_io::write(s.doc().unwrap(), name).unwrap()).unwrap();
    }
}

/// Reads AutoCAD's own clips (`acad-xclip.dwg`, made by `oracle/xclip.lsp`) when
/// `UBOTCAD_XCLIP_ORACLE_DIR` is set: what shows matches AutoCAD.
#[test]
fn oracle_reads_autocad_clips() {
    let Ok(dir) = std::env::var("UBOTCAD_XCLIP_ORACLE_DIR") else { return };
    let Ok(bytes) = std::fs::read(format!("{dir}/acad-xclip.dwg")) else { return };
    let d = cadcraft_io::read(&bytes, "acad-xclip.dwg").unwrap();
    let mut report = String::new();
    for e in d.model.iter() {
        if let EntityKind::Insert(i) = &e.kind {
            report.push_str(&format!("{:?} {:?}\n", i.insert, i.clip));
        }
    }
    std::fs::write(format!("{dir}/acad-xclip-ubot.txt"), &report).unwrap();
    let mut t = Session::new();
    *t.doc_mut().unwrap() = d;
    // Rectangle 102..106 (4), polygon on the turned bar 53..57 (4), inverted 202..205 (10 - 3).
    let len = drawn_length(&mut t);
    assert!((len - 15.0).abs() < 1e-6, "{len}\n{report}");
}
