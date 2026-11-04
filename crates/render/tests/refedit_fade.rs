//! In-place reference editing fades everything outside the working set (UbotCAD V6.5 IN06/PV02,
//! feedback #8: REFEDIT drew the block being edited and the rest of the drawing equally bright).

use std::collections::HashSet;
use std::sync::Arc;

use cadcraft_doc::{Common, Drawing, EntityKind, Line, Space};
use cadcraft_geom::Vec3;
use cadcraft_render::{FADE_PERCENT, Options, build};

fn line(y: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(0.0, y, 0.0), b: Vec3::new(10.0, y, 0.0) })
}

#[test]
fn objects_outside_the_working_set_are_faded() {
    let mut d = Drawing::new_metric();
    let working = d.add(&Space::Model, Common::default(), line(0.0)).unwrap();
    let other = d.add(&Space::Model, Common::default(), line(1.0)).unwrap();
    let opts = Options { fade_except: Some(Arc::new(HashSet::from([working]))), ..Default::default() };
    let list = build(&d, &Space::Model, &opts);
    let of = |h| list.prims.iter().filter(|p| p.handle == h).map(|p| p.transparency).collect::<Vec<_>>();
    assert_eq!(of(working), vec![0]);
    assert_eq!(of(other), vec![FADE_PERCENT]);
    // Without an edit going on nothing is faded, whatever transparency display says.
    let plain = build(&d, &Space::Model, &Options::default());
    assert!(plain.prims.iter().all(|p| p.transparency == 0));
}
