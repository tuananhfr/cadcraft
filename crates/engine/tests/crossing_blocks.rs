//! A crossing box selects a block reference when it touches what the block draws, not when it only
//! falls inside the block's bounding rectangle (UbotCAD V6.5 IN03, feedback #9: a box round one
//! rebar tag also selected the plan and the title block it sits in).

use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Block, Common, Entity, EntityKind, HAlign, Handle, Insert, Line, Space, Text, VAlign};
use cadcraft_engine::geom::{Bounds2, Vec2, Vec3};

fn line(a: (f64, f64), b: (f64, f64)) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })
}

fn insert(block: &str) -> EntityKind {
    EntityKind::Insert(Insert { clip: None,
        block: block.into(),
        insert: Vec3::new(0.0, 0.0, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    })
}

fn define(s: &mut Session, name: &str, kinds: Vec<EntityKind>) {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new(name);
    for k in kinds {
        let h = d.new_handle();
        b.entities.push(Entity::new(h, k));
    }
    d.blocks.insert(name.into(), Arc::new(b));
}

fn text(value: &str, height: f64, x: f64, y: f64) -> EntityKind {
    EntityKind::Text(Text {
        insert: Vec3::new(x, y, 0.0),
        align_pt: None,
        height,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::default(),
        valign: VAlign::default(),
    })
}

fn crossing(s: &Session, lo: (f64, f64), hi: (f64, f64)) -> Vec<Handle> {
    let bx = Bounds2::new(Vec2::new(lo.0, lo.1), Vec2::new(hi.0, hi.1));
    cadcraft_engine::select::select_window(s.doc().unwrap(), &Space::Model, bx, true)
}

#[test]
fn a_crossing_box_inside_a_title_block_selects_only_what_it_touches() {
    let mut s = Session::new();
    // A title block frame round the sheet, and a plan block with two grid lines.
    define(
        &mut s,
        "FRAME",
        vec![
            line((0.0, 0.0), (1000.0, 0.0)),
            line((1000.0, 0.0), (1000.0, 700.0)),
            line((1000.0, 700.0), (0.0, 700.0)),
            line((0.0, 700.0), (0.0, 0.0)),
        ],
    );
    define(&mut s, "PLAN", vec![line((100.0, 100.0), (100.0, 600.0)), line((100.0, 100.0), (900.0, 100.0))]);
    let d = s.doc_mut().unwrap();
    let frame = d.add(&Space::Model, Common::default(), insert("FRAME")).unwrap();
    let plan = d.add(&Space::Model, Common::default(), insert("PLAN")).unwrap();
    // The rebar tag: a line and its label, drawn on their own.
    let tag = d.add(&Space::Model, Common::default(), line((400.0, 400.0), (460.0, 400.0))).unwrap();
    let label = d.add(&Space::Model, Common::default(), text("T5 %%c10a300", 5.0, 400.0, 402.0)).unwrap();

    let mut picked = crossing(&s, (390.0, 395.0), (470.0, 410.0));
    picked.sort();
    let mut expected = vec![tag, label];
    expected.sort();
    assert_eq!(picked, expected, "only the tag: the frame and the plan are not touched");

    // A box over a grid line of the plan, or over the frame's edge, does select that block.
    assert_eq!(crossing(&s, (95.0, 300.0), (105.0, 310.0)), vec![plan]);
    assert_eq!(crossing(&s, (995.0, 300.0), (1005.0, 310.0)), vec![frame]);
    // A window round the whole sheet still selects everything inside it.
    assert_eq!(crossing(&s, (-10.0, -10.0), (1010.0, 710.0)).len(), 4);
}

#[test]
fn a_crossing_box_on_a_block_text_selects_the_block() {
    let mut s = Session::new();
    define(&mut s, "TAG", vec![text("D1.4 (22X25)", 20.0, 0.0, 0.0), line((0.0, -5.0), (500.0, -5.0))]);
    let tag = s.doc_mut().unwrap().add(&Space::Model, Common::default(), insert("TAG")).unwrap();
    // Over the letters, away from the line.
    assert_eq!(crossing(&s, (2.0, 2.0), (30.0, 18.0)), vec![tag]);
    // Inside the block's rectangle but on nothing it draws.
    assert!(crossing(&s, (300.0, 10.0), (310.0, 15.0)).is_empty());
}
