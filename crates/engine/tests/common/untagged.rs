//! A synthetic plan drawn the way customers draw: no `PICORE_ARCH` tags, walls as paired lines,
//! axes ending at bubble blocks and room names as plain texts.

use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{Attrib, Block, Circle, Common, Entity, EntityKind, HAlign, Handle, Insert, Line, Space, Text, VAlign};

/// The bubble block every axis ends at: a 400 mm circle and the attribute `SO` for its label.
pub const BUBBLE: &str = "BLOCK TRỤC";
pub const BUBBLE_RADIUS: f64 = 400.0;

pub fn put(s: &mut Session, layer: &str, kind: EntityKind) -> Handle {
    let d = s.doc_mut().unwrap();
    d.ensure_layer(layer);
    d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind).unwrap()
}

pub fn line(a: [f64; 2], b: [f64; 2]) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) })
}

/// A text of `value` with its left baseline at `at`, or centred on it.
pub fn text(value: &str, at: [f64; 2], centred: bool) -> Text {
    let p = Vec3::new(at[0], at[1], 0.0);
    Text {
        insert: p,
        align_pt: centred.then_some(p),
        height: 300.0,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: if centred { HAlign::Center } else { HAlign::Left },
        valign: if centred { VAlign::Middle } else { VAlign::Baseline },
    }
}

fn attrib(tag: &str, text: Text) -> Attrib {
    Attrib {
        tag: tag.into(),
        text,
        invisible: false,
        constant: false,
        prompt: String::new(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
        field: None,
    }
}

/// Defines block `name` from `kinds`, all on layer 0.
pub fn define(s: &mut Session, name: &str, kinds: Vec<EntityKind>) {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new(name);
    for kind in kinds {
        let handle = d.new_handle();
        b.entities.push(Entity { handle, common: Common::default(), kind });
    }
    d.blocks.insert(name.into(), Arc::new(b));
}

/// An insert of [`BUBBLE`] centred at `at` on `layer`, its attribute reading `label`.
pub fn bubble(s: &mut Session, layer: &str, label: &str, at: [f64; 2]) -> Handle {
    if s.doc().unwrap().block(BUBBLE).is_none() {
        let circle = EntityKind::Circle(Circle { center: Vec3::new(0.0, 0.0, 0.0), radius: BUBBLE_RADIUS });
        define(s, BUBBLE, vec![circle, EntityKind::AttDef(attrib("SO", text("?", [0.0, 0.0], true)))]);
    }
    let insert = Insert {
        block: BUBBLE.into(),
        insert: Vec3::new(at[0], at[1], 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: vec![attrib("SO", text(label, at, true))],
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    };
    put(s, layer, EntityKind::Insert(insert))
}

/// The two-room plan: 220 mm walls as paired lines on `TUONG` round two 4 x 5 m rooms (axes 1 and
/// 2 at x = 0 and 8000, the party wall at x = 4000, axes A and B at y = 0 and 5000); the four
/// axes on `TRUC`, each ending at a [`BUBBLE`] on its top or left; the room names `P. NGỦ` and
/// `BẾP` inside the rooms and `BAN CÔNG` below the plan, outside its walls.
pub fn two_room_plan(s: &mut Session) {
    let wall = |s: &mut Session, a: [f64; 2], b: [f64; 2]| put(s, "TUONG", line(a, b));
    let ring = |s: &mut Session, [x0, y0, x1, y1]: [f64; 4]| {
        for (a, b) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
            wall(s, a, b);
        }
    };
    ring(s, [-110.0, -110.0, 8110.0, 5110.0]);
    ring(s, [110.0, 110.0, 3890.0, 4890.0]);
    ring(s, [4110.0, 110.0, 7890.0, 4890.0]);
    let reach = BUBBLE_RADIUS;
    for (label, x) in [("1", 0.0), ("2", 8000.0)] {
        put(s, "TRUC", line([x, -1000.0], [x, 6500.0 - reach]));
        bubble(s, "TRUC", label, [x, 6500.0]);
    }
    for (label, y) in [("A", 0.0), ("B", 5000.0)] {
        put(s, "TRUC", line([-1900.0 + reach, y], [9000.0, y]));
        bubble(s, "TRUC", label, [-1900.0, y]);
    }
    for (name, at) in [("P. NGỦ", [1200.0, 2500.0]), ("BẾP", [5500.0, 2500.0]), ("BAN CÔNG", [3000.0, -900.0])] {
        put(s, "TEXT", EntityKind::Text(text(name, at, false)));
    }
}
