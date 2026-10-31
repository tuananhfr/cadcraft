//! Fields (UbotCAD V5.8.1 #30) are kept in the DXF file: the texts showing them still follow
//! their objects after the drawing is saved and opened again.

use cadcraft_doc::geom::Vec3;
use cadcraft_doc::{Circle, Common, Drawing, EntityKind, Field, FieldProp, MText, Space};

#[test]
fn fields_survive_a_dxf_round_trip_and_fields_of_erased_texts_are_dropped() {
    let mut d = Drawing::new_metric();
    let c = d.add(&Space::Model, Common::default(), EntityKind::Circle(Circle { center: Vec3::new(1.0, 2.0, 0.0), radius: 3.0 })).unwrap();
    let mtext = |at: f64| {
        EntityKind::MText(MText {
            insert: Vec3::new(at, 0.0, 0.0),
            height: 1.0,
            width: 0.0,
            attach: 1,
            rotation: 0.0,
            style: "Standard".into(),
            contents: "28.27".into(),
            line_spacing: 1.0,
            line_spacing_exact: false,
            columns: None,
        })
    };
    let t = d.add(&Space::Model, Common::default(), mtext(0.0)).unwrap();
    let gone = d.add(&Space::Model, Common::default(), mtext(5.0)).unwrap();
    let f = Field { prefix: "S=\\{x}".into(), suffix: " m²".into(), factor: 1e-6, ..Field::new(c, FieldProp::Area) };
    d.fields.insert(t, f.clone());
    d.fields.insert(gone, Field::new(c, FieldProp::Position));
    d.remove_entity(gone);

    let out = cadcraft_io::write(&d, "x.dxf").unwrap();
    let again = cadcraft_io::read_dxf(&out).unwrap();
    assert_eq!(again.fields.len(), 1);
    assert_eq!(again.fields.get(&t), Some(&f));
    assert!(again.entity(c).is_some());
}
