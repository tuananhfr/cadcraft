//! Objects of other programs (proxies, AEC walls…) show the picture they carry (proxy graphics),
//! as in AutoCAD: drawn, plotted and counted in the extents, but not selected, since commands
//! can't change them (UbotCAD V5.8.1 feedback #41: lines of an outside drawing were missing).

use cadcraft_engine::doc::{Common, Drawing, EntityKind, RawTag, Space, Unknown};
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_engine::render::{self, Options};

fn rec(kind: u32, data: Vec<u8>) -> Vec<u8> {
    let mut v = ((data.len() + 8) as u32).to_le_bytes().to_vec();
    v.extend_from_slice(&kind.to_le_bytes());
    v.extend(data);
    v
}

fn f(vs: &[f64]) -> Vec<u8> {
    vs.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A wall from an architecture program: a red 10 × 2 outline with the 92/310 groups DXF has.
fn wall() -> EntityKind {
    let mut outline = 5u32.to_le_bytes().to_vec();
    outline.extend(f(&[0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0]));
    let body = [rec(14, 1u32.to_le_bytes().to_vec()), rec(6, outline)].concat();
    let mut m = ((body.len() + 8) as u32).to_le_bytes().to_vec();
    m.extend(2u32.to_le_bytes());
    m.extend(body);
    let hex: String = m.iter().map(|b| format!("{b:02X}")).collect();
    let mut tags = vec![RawTag { code: 8, value: "0".into() }, RawTag { code: 92, value: m.len().to_string() }];
    tags.extend(hex.as_bytes().chunks(254).map(|c| RawTag { code: 310, value: String::from_utf8_lossy(c).into() }));
    EntityKind::Unknown(Unknown { dxf_type: "AEC_WALL".into(), tags })
}

#[test]
fn a_proxy_draws_its_picture_and_counts_in_the_extents() {
    let mut d = Drawing::new_imperial();
    let h = d.add(&Space::Model, Common::default(), wall()).unwrap();

    let list = render::build(&d, &Space::Model, &Options::default());
    let mine: Vec<_> = list.prims.iter().filter(|p| p.handle == h).collect();
    assert!(!mine.is_empty(), "the wall is drawn");
    assert!(mine.iter().all(|p| p.color == cadcraft_engine::doc::color::Rgb(255, 0, 0)), "in its own red");
    let drawn = Bounds2::from_points(mine.iter().flat_map(|p| list.points(p).iter().copied()));
    assert_eq!((drawn.min, drawn.max), (Vec2::new(0.0, 0.0), Vec2::new(10.0, 2.0)));

    let ext = d.extents(&Space::Model);
    assert_eq!((ext.min, ext.max), (Vec2::new(0.0, 0.0), Vec2::new(10.0, 2.0)));
    assert!(cadcraft_engine::cmd::file::not_shown(&d).is_empty(), "OPEN no longer says it isn't drawn");
}

#[test]
fn a_proxy_is_not_selected() {
    let mut d = Drawing::new_imperial();
    d.add(&Space::Model, Common::default(), wall()).unwrap();
    let all = Bounds2::new(Vec2::new(-5.0, -5.0), Vec2::new(20.0, 20.0));
    assert!(cadcraft_engine::select::select_window(&d, &Space::Model, all, false).is_empty());
    assert!(cadcraft_engine::select::select_window(&d, &Space::Model, all, true).is_empty());
    assert_eq!(cadcraft_engine::select::pick(&d, &Space::Model, Vec2::new(5.0, 0.0), 0.5), None);
}

#[test]
fn a_proxy_without_a_picture_is_still_reported() {
    let mut d = Drawing::new_imperial();
    let bare = EntityKind::Unknown(Unknown { dxf_type: "ACAD_PROXY_ENTITY".into(), tags: vec![RawTag { code: 8, value: "0".into() }] });
    d.add(&Space::Model, Common::default(), bare).unwrap();
    assert_eq!(cadcraft_engine::cmd::file::not_shown(&d).into_iter().collect::<Vec<_>>(), [("ACAD_PROXY_ENTITY".to_string(), 1)]);
}

#[test]
fn an_arc_dimension_draws_its_block_not_its_placeholder() {
    // Saved by a program without the class, its proxy graphics are a box naming the class;
    // AutoCAD draws the dimension's block.
    let mut d = Drawing::new_imperial();
    let mut blk = cadcraft_engine::doc::Block::new("*D7");
    let line = EntityKind::Line(cadcraft_engine::doc::Line {
        a: cadcraft_engine::geom::Vec3::new(1.0, 1.0, 0.0),
        b: cadcraft_engine::geom::Vec3::new(4.0, 3.0, 0.0),
    });
    blk.entities.push(cadcraft_engine::doc::Entity { handle: d.new_handle(), common: Common::default(), kind: line });
    d.blocks.insert("*D7".into(), std::sync::Arc::new(blk));
    let EntityKind::Unknown(mut u) = wall() else { unreachable!() };
    u.dxf_type = "ARC_DIMENSION".into();
    u.tags.extend(
        [("100", "AcDbDimension"), ("2", "*D7"), ("100", "AcDbArcDimension")].map(|(c, v)| RawTag { code: c.parse().unwrap(), value: v.into() }),
    );
    let h = d.add(&Space::Model, Common::default(), EntityKind::Unknown(u)).unwrap();

    let list = render::build(&d, &Space::Model, &Options::default());
    let drawn = Bounds2::from_points(list.prims.iter().filter(|p| p.handle == h).flat_map(|p| list.points(p).iter().copied()));
    assert_eq!((drawn.min, drawn.max), (Vec2::new(1.0, 1.0), Vec2::new(4.0, 3.0)), "the block, not the outline");
    let ext = d.extents(&Space::Model);
    assert_eq!((ext.min, ext.max), (Vec2::new(1.0, 1.0), Vec2::new(4.0, 3.0)));
    assert!(cadcraft_engine::cmd::file::not_shown(&d).is_empty());
}
