//! V6.7.4 CLIP402/CLIP405: references must follow imported block definitions.
use std::sync::Arc;

use cadcraft_doc::{Block, Common, Drawing, Entity, EntityKind, Insert, Line, MLeader};
use cadcraft_engine::Session;
use cadcraft_geom::Vec3;
use serde_json::json;

fn drawing(length: f64) -> Drawing {
    let mut d = Drawing::new_metric();
    let mut b = Block::new("*U1");
    b.anonymous = true;
    b.entities.push(Entity {
        handle: d.new_handle(),
        common: Common::default(),
        kind: EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(length, 0.0, 0.0) }),
    });
    d.blocks.insert(b.name.clone(), Arc::new(b));
    d
}

fn reference(name: &str) -> Insert {
    Insert { clip: None,
        block: name.into(),
        insert: Vec3::ZERO,
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: vec![],
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    }
}

fn assert_source_geometry(d: &Drawing, name: &str) {
    assert_ne!(name.to_ascii_uppercase(), "*U1", "must not use the destination's unrelated block");
    let b = d.block(name).unwrap();
    assert!(matches!(&b.entities.iter().next().unwrap().kind, EntityKind::Line(l) if l.b.x == 12.0));
    let original = d.block("*U1").unwrap();
    assert!(matches!(&original.entities.iter().next().unwrap().kind, EntityKind::Line(l) if l.b.x == 99.0));
}

fn run_case(leader: bool) {
    let mut source = drawing(12.0);
    let kind = if leader {
        EntityKind::MLeader(MLeader {
            leaders: vec![vec![Vec3::new(-5.0, 0.0, 0.0)]],
            landing: Vec3::ZERO,
            dogleg: 1.0,
            text: None,
            style: "Standard".into(),
            arrow_size: 1.0,
            spline: false,
            block: Some(reference("*U1")),
        })
    } else {
        EntityKind::Insert(reference("*u1"))
    };
    let h = source.add(&cadcraft_doc::Space::Model, Common::default(), kind).unwrap();
    let mut s = Session::empty();
    s.open_drawing(source, "source", None);
    s.execute("copybase", &json!({"base":[0,0],"handles":[h.hex()]})).unwrap();
    s.open_drawing(drawing(99.0), "destination", None);
    let before = s.state().unwrap().doc.clone();
    s.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
    let check = |d: &Drawing| {
        let e = d.model.iter().next().unwrap();
        let name = match &e.kind {
            EntityKind::Insert(i) => &i.block,
            EntityKind::MLeader(m) => &m.block.as_ref().unwrap().block,
            _ => panic!("unexpected pasted entity"),
        };
        assert_source_geometry(d, name);
    };
    check(s.doc().unwrap());
    for extension in ["dxf", "dwg"] {
        let name = format!("clipboard-v674.{extension}");
        let bytes = cadcraft_io::write(s.doc().unwrap(), &name).unwrap();
        check(&cadcraft_io::read(&bytes, &name).unwrap());
    }
    s.execute("u", &json!({})).unwrap();
    assert_eq!(&*s.state().unwrap().doc, &*before);
    s.execute("redo", &json!({})).unwrap();
    check(s.doc().unwrap());
}

#[test]
fn mixed_case_insert_collision_preserves_geometry_roundtrip_and_undo() {
    run_case(false);
}

#[test]
fn mleader_block_collision_preserves_geometry_roundtrip_and_undo() {
    run_case(true);
}
