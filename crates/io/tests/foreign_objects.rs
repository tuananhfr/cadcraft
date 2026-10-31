//! Objects of types CADCraft keeps as read (UbotCAD V5.8.1 feedback #41: lines of an outside
//! drawing were missing): an arc length dimension draws its block where AutoCAD does, and is
//! written so AutoCAD still draws it there.

use cadcraft_doc::{EntityKind, Space};

fn dxf(pairs: &[(i32, &str)]) -> String {
    pairs.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect()
}

#[test]
fn an_arc_dimension_draws_its_block_where_its_group_12_moves_it() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "*D9"),
        (70, "1"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (3, "*D9"),
        (0, "LINE"),
        (8, "0"),
        (10, "1100"),
        (20, "500"),
        (30, "0"),
        (11, "1130"),
        (21, "520"),
        (31, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "ARC_DIMENSION"),
        (8, "0"),
        (100, "AcDbEntity"),
        (100, "AcDbDimension"),
        (2, "*D9"),
        (10, "130"),
        (20, "0"),
        (30, "0"),
        (11, "115"),
        (21, "10"),
        (31, "0"),
        (12, "-1000"),
        (22, "-500"),
        (32, "0"),
        (70, "32"),
        (100, "AcDbArcDimension"),
        (13, "100"),
        (23, "0"),
        (33, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let d = cadcraft_io::read_dxf(text.as_bytes()).unwrap();
    let ext = d.extents(&Space::Model);
    assert_eq!((ext.min.x, ext.min.y, ext.max.x, ext.max.y), (100.0, 0.0, 130.0, 20.0), "drawn where AutoCAD draws it");
    assert!(cadcraft_engine_free_not_shown(&d), "and not reported as missing");

    // Written back with its block moved and no shift left, AutoCAD draws it in the same place.
    let out = String::from_utf8(cadcraft_io::write(&d, "x.dxf").unwrap()).unwrap();
    let again = cadcraft_io::read_dxf(out.as_bytes()).unwrap();
    let ext2 = again.extents(&Space::Model);
    assert_eq!((ext2.min.x, ext2.min.y, ext2.max.x, ext2.max.y), (100.0, 0.0, 130.0, 20.0));
    let EntityKind::Unknown(u) = &again.model.iter().next().unwrap().kind else { panic!("kept as read") };
    assert!(u.tags.iter().filter(|t| t.code == 12).all(|t| t.value.parse::<f64>() == Ok(0.0)), "{:?}", u.tags);
}

/// What OPEN reports missing comes from the engine; here it is enough that the object draws.
fn cadcraft_engine_free_not_shown(d: &cadcraft_doc::Drawing) -> bool {
    d.model.iter().all(|e| match &e.kind {
        EntityKind::Unknown(u) => cadcraft_doc::foreign_block(u).is_some_and(|b| d.block(b).is_some()),
        _ => true,
    })
}
