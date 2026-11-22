//! The built-in fixture symbols (design §6.3): sanitary, water and electrical symbols drawn in mm
//! around their insertion point, defined as blocks `PICORE_<NAME>` the first time one is used, so
//! plans work without a block library.

use std::sync::Arc;

use cadcraft_doc::color::Color;
use cadcraft_doc::{Block, Common, Drawing, Entity, EntityKind, Lineweight, LwPolyline};
use cadcraft_geom::{PolyVertex, Vec2};

use super::joins::line;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code, reason = "no op groups symbols by family yet; the table records it with each symbol")]
pub(crate) enum Family {
    Sanitary,
    Water,
    Electrical,
}

/// One drawn piece, in mm: `Line([x0, y0, x1, y1])`, `Circle([cx, cy, r])`,
/// `Arc([cx, cy, r, start°, end°])` counter-clockwise, `Rect([x0, y0, x1, y1])` by two corners.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Prim {
    Line([f64; 4]),
    Circle([f64; 3]),
    Arc([f64; 5]),
    Rect([f64; 4]),
}

#[derive(Debug)]
pub(crate) struct Symbol {
    pub name: &'static str,
    pub legend: &'static str,
    #[allow(dead_code, reason = "no op groups symbols by family yet; the table records it with each symbol")]
    pub family: Family,
    pub prims: &'static [Prim],
}

use Family::{Electrical, Sanitary, Water};
use Prim::{Arc as A, Circle as C, Line as L, Rect as R};

/// Wall-mounted symbols stand on the x axis (the wall face) and reach into +y; the others are
/// centred on the insertion point.
const SYMBOLS: [Symbol; 16] = [
    Symbol {
        name: "wc",
        legend: "Bồn cầu",
        family: Sanitary,
        prims: &[R([-250.0, 0.0, 250.0, 200.0]), L([-150.0, 200.0, -150.0, 330.0]), L([150.0, 200.0, 150.0, 330.0]), C([0.0, 480.0, 200.0])],
    },
    Symbol {
        name: "lavabo",
        legend: "Chậu rửa mặt",
        family: Sanitary,
        prims: &[R([-300.0, 0.0, 300.0, 450.0]), C([0.0, 250.0, 160.0]), C([0.0, 60.0, 25.0])],
    },
    Symbol {
        name: "shower",
        legend: "Vòi sen",
        family: Sanitary,
        prims: &[R([-450.0, 0.0, 450.0, 900.0]), L([-450.0, 0.0, 450.0, 900.0]), L([450.0, 0.0, -450.0, 900.0]), C([0.0, 450.0, 50.0])],
    },
    Symbol {
        name: "kitchen_sink",
        legend: "Chậu rửa bếp",
        family: Sanitary,
        prims: &[R([-500.0, 0.0, 500.0, 500.0]), R([-450.0, 60.0, -30.0, 450.0]), R([30.0, 60.0, 450.0, 450.0]), C([0.0, 30.0, 20.0])],
    },
    Symbol {
        name: "bathtub",
        legend: "Bồn tắm",
        family: Sanitary,
        prims: &[R([-850.0, 0.0, 850.0, 750.0]), R([-780.0, 70.0, 780.0, 680.0]), C([-650.0, 375.0, 30.0])],
    },
    Symbol {
        name: "urinal",
        legend: "Tiểu nam",
        family: Sanitary,
        prims: &[L([-200.0, 0.0, 200.0, 0.0]), A([0.0, 0.0, 200.0, 0.0, 180.0]), C([0.0, 110.0, 25.0])],
    },
    Symbol {
        name: "floor_drain",
        legend: "Phễu thu sàn",
        family: Water,
        prims: &[R([-75.0, -75.0, 75.0, 75.0]), C([0.0, 0.0, 50.0]), L([-50.0, 0.0, 50.0, 0.0]), L([0.0, -50.0, 0.0, 50.0])],
    },
    Symbol { name: "water_point", legend: "Điểm cấp nước", family: Water, prims: &[C([0.0, 0.0, 75.0]), L([0.0, -75.0, 0.0, 75.0])] },
    Symbol {
        name: "light",
        legend: "Đèn trần",
        family: Electrical,
        prims: &[C([0.0, 0.0, 150.0]), L([-106.066, -106.066, 106.066, 106.066]), L([-106.066, 106.066, 106.066, -106.066])],
    },
    Symbol {
        name: "light_wall",
        legend: "Đèn tường",
        family: Electrical,
        prims: &[L([-150.0, 0.0, 150.0, 0.0]), A([0.0, 0.0, 150.0, 0.0, 180.0]), L([0.0, 0.0, 0.0, 150.0])],
    },
    Symbol {
        name: "socket",
        legend: "Ổ cắm đôi",
        family: Electrical,
        prims: &[L([-120.0, 0.0, 120.0, 0.0]), A([0.0, 0.0, 120.0, 0.0, 180.0]), L([-40.0, 113.137, -40.0, 220.0]), L([40.0, 113.137, 40.0, 220.0])],
    },
    Symbol {
        name: "switch",
        legend: "Công tắc đơn",
        family: Electrical,
        prims: &[C([0.0, 0.0, 60.0]), L([42.426, 42.426, 180.0, 180.0]), L([180.0, 180.0, 230.0, 130.0])],
    },
    Symbol {
        name: "switch_2",
        legend: "Công tắc đôi",
        family: Electrical,
        prims: &[C([0.0, 0.0, 60.0]), L([42.426, 42.426, 180.0, 180.0]), L([180.0, 180.0, 230.0, 130.0]), L([130.0, 130.0, 180.0, 80.0])],
    },
    Symbol { name: "panel", legend: "Tủ điện", family: Electrical, prims: &[R([-300.0, 0.0, 300.0, 200.0]), L([-300.0, 200.0, 300.0, 0.0])] },
    Symbol {
        name: "fan",
        legend: "Quạt trần",
        family: Electrical,
        prims: &[C([0.0, 0.0, 100.0]), L([0.0, 100.0, 0.0, 600.0]), L([-86.603, -50.0, -519.615, -300.0]), L([86.603, -50.0, 519.615, -300.0])],
    },
    Symbol { name: "riser", legend: "Ống đứng", family: Water, prims: &[C([0.0, 0.0, 100.0]), L([-70.711, -70.711, 70.711, 70.711])] },
];

/// The built-in symbol names, as the error for an unknown symbol lists them.
pub(crate) const NAMES: &str =
    "wc, lavabo, shower, kitchen_sink, bathtub, urinal, floor_drain, water_point, light, light_wall, socket, switch, switch_2, panel, fan, riser";

pub(crate) fn find(name: &str) -> Option<&'static Symbol> {
    SYMBOLS.iter().find(|s| s.name == name)
}

/// The block of `s`, defined in `doc` on its first use; returns its name. The pieces lie on layer
/// `0` and take colour, linetype and lineweight from the INSERT.
pub(crate) fn ensure_block(doc: &mut Drawing, s: &Symbol) -> String {
    let name = format!("PICORE_{}", s.name.to_uppercase());
    if let Some(blk) = doc.block(&name) {
        return blk.name.clone();
    }
    let mut blk = Block::new(&name);
    for prim in s.prims {
        let common = Common { color: Color::ByBlock, linetype: "ByBlock".into(), lineweight: Lineweight::ByBlock, ..Common::default() };
        blk.entities.push(Entity { handle: doc.new_handle(), common, kind: piece(prim) });
    }
    doc.blocks.insert(name.clone(), Arc::new(blk));
    name
}

fn piece(prim: &Prim) -> EntityKind {
    let p = |x: f64, y: f64| Vec2::new(x, y);
    match *prim {
        Prim::Line([x0, y0, x1, y1]) => line(p(x0, y0), p(x1, y1)),
        Prim::Circle([x, y, r]) => EntityKind::Circle(cadcraft_doc::Circle { center: p(x, y).to3(0.0), radius: r }),
        Prim::Arc([x, y, r, a0, a1]) => {
            EntityKind::Arc(cadcraft_doc::Arc { center: p(x, y).to3(0.0), radius: r, start: a0.to_radians(), end: a1.to_radians() })
        }
        Prim::Rect([x0, y0, x1, y1]) => EntityKind::LwPolyline(LwPolyline {
            vertices: [p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)].into_iter().map(PolyVertex::new).collect(),
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use cadcraft_geom::Bounds2;

    use super::*;

    /// Every point a piece reaches, arcs sampled each degree.
    fn extent(s: &Symbol) -> Bounds2 {
        let mut b = Bounds2::EMPTY;
        for prim in s.prims {
            match *prim {
                Prim::Line([x0, y0, x1, y1]) | Prim::Rect([x0, y0, x1, y1]) => {
                    b.add(Vec2::new(x0, y0));
                    b.add(Vec2::new(x1, y1));
                }
                Prim::Circle([x, y, r]) => {
                    b.add(Vec2::new(x - r, y - r));
                    b.add(Vec2::new(x + r, y + r));
                }
                Prim::Arc([x, y, r, a0, a1]) => {
                    let sweep = (a1 - a0).rem_euclid(360.0);
                    for i in 0..=sweep.ceil() as u32 {
                        b.add(Vec2::polar(Vec2::new(x, y), r, (a0 + f64::from(i).min(sweep)).to_radians()));
                    }
                }
            }
        }
        b
    }

    #[test]
    fn sixteen_symbols_with_legends() {
        let names: Vec<&str> = SYMBOLS.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "wc",
                "lavabo",
                "shower",
                "kitchen_sink",
                "bathtub",
                "urinal",
                "floor_drain",
                "water_point",
                "light",
                "light_wall",
                "socket",
                "switch",
                "switch_2",
                "panel",
                "fan",
                "riser"
            ]
        );
        assert_eq!(NAMES, names.join(", "));
        for s in &SYMBOLS {
            assert!(!s.legend.is_empty(), "{}", s.name);
            let b = extent(s);
            assert!(b.width() > 0.0 && b.height() > 0.0, "{}: {b:?}", s.name);
            assert!(b.width() <= 2000.0 && b.height() <= 2000.0, "{}: {b:?}", s.name);
        }
    }

    #[test]
    fn a_block_is_defined_once() {
        let mut d = Drawing::default();
        let wc = find("wc").unwrap();
        assert_eq!(ensure_block(&mut d, wc), "PICORE_WC");
        let n = d.block("PICORE_WC").unwrap().entities.len();
        assert_eq!(n, wc.prims.len());
        assert_eq!(ensure_block(&mut d, wc), "PICORE_WC");
        assert_eq!(d.blocks.len(), 1 + Drawing::default().blocks.len());
    }
}
