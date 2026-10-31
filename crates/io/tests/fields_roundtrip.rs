//! Fields (UbotCAD V5.8.1 #30) are kept in the DXF file — CADCraft's own, on texts and block
//! attributes — and AutoCAD's object property and formula fields are read as live fields.

use cadcraft_doc::geom::Vec3;
use cadcraft_doc::{Circle, Common, Drawing, EntityKind, Field, FieldNode, FieldProp, MText, NumFormat, SELF, Space};

fn mtext(at: f64) -> EntityKind {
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
}

#[test]
fn fields_survive_a_dxf_round_trip_and_fields_of_erased_texts_are_dropped() {
    let mut d = Drawing::new_metric();
    let c = d.add(&Space::Model, Common::default(), EntityKind::Circle(Circle { center: Vec3::new(1.0, 2.0, 0.0), radius: 3.0 })).unwrap();
    let t = d.add(&Space::Model, Common::default(), mtext(0.0)).unwrap();
    let gone = d.add(&Space::Model, Common::default(), mtext(5.0)).unwrap();
    let format = NumFormat { prefix: "S=\\{x}".into(), suffix: " m²".into(), factor: 1e-6, precision: Some(3), ..NumFormat::default() };
    let f = Field::simple(c, FieldProp::Area, format);
    d.fields.insert(t, f.clone());
    d.fields.insert(gone, Field::simple(c, FieldProp::Position, NumFormat::default()));
    d.remove_entity(gone);

    let out = cadcraft_io::write(&d, "x.dxf").unwrap();
    let again = cadcraft_io::read_dxf(&out).unwrap();
    assert_eq!(again.fields.len(), 1);
    let read = again.fields.get(&t).unwrap();
    assert_eq!((&read.template, &read.nodes), (&f.template, &f.nodes));
    assert_eq!(read.shown, "28.27", "what the text shows when read");
}

#[test]
fn version_1_fields_are_still_read() {
    let mut d = Drawing::new_metric();
    let c = d.add(&Space::Model, Common::default(), EntityKind::Circle(Circle { center: Vec3::new(1.0, 2.0, 0.0), radius: 3.0 })).unwrap();
    let t = d.add(&Space::Model, Common::default(), mtext(0.0)).unwrap();
    let out = String::from_utf8(cadcraft_io::write(&d, "x.dxf").unwrap()).unwrap();
    // Version 1 as the first build with FIELD wrote it, in the named object dictionary.
    let payload =
        format!(r#"{{"version":1,"fields":[{{"text":{},"object":{},"prop":"y","precision":1,"factor":1.0,"prefix":"Y=","suffix":""}}]}}"#, t.0, c.0);
    let out = with_xrecord(&out, "CADCRAFT_FIELDS", &payload);
    let again = cadcraft_io::read_dxf(out.as_bytes()).unwrap();
    let f = again.fields.get(&t).expect("read");
    let [FieldNode::Prop { object, prop: FieldProp::Position, format }] = &f.nodes[..] else { panic!("{f:?}") };
    assert_eq!((*object, format.coords, format.precision, format.prefix.as_str()), (c, 2, Some(1), "Y="));
}

/// `dxf` with an XRECORD `key` holding `text` added to the named object dictionary.
fn with_xrecord(dxf: &str, key: &str, text: &str) -> String {
    let lines: Vec<&str> = dxf.lines().collect();
    // The named object dictionary is the first DICTIONARY of the OBJECTS section.
    let objects = lines.iter().position(|l| l.trim() == "OBJECTS").unwrap();
    let dict = objects + lines[objects..].iter().position(|l| l.trim() == "DICTIONARY").unwrap();
    let handle = lines[dict + 2].trim().to_string();
    let entry_at = dict + lines[dict..].iter().position(|l| l.trim() == "AcDbDictionary").unwrap() + 1;
    let mut out: Vec<String> = lines[..entry_at].iter().map(|s| s.to_string()).collect();
    out.extend(["  3".into(), key.into(), "350".into(), "FFFF0".into()]);
    // Before the "0 ENDSEC" closing the section.
    let end = lines.iter().rposition(|l| l.trim() == "ENDSEC").unwrap() - 1;
    out.extend(lines[entry_at..end].iter().map(|s| s.to_string()));
    out.extend(["  0", "XRECORD", "  5", "FFFF0", "330"].iter().map(|s| s.to_string()));
    out.push(handle);
    out.extend(["100", "AcDbXrecord", "280", "1", "  1"].iter().map(|s| s.to_string()));
    out.push(text.into());
    out.extend(lines[end..].iter().map(|s| s.to_string()));
    out.join("\n")
}

#[test]
fn autocad_level_mark_fields_become_live() {
    // A level mark as AutoCAD saves it: the attribute's extension dictionary holds ACAD_FIELD, a
    // dictionary with the field `TEXT` "+%<\_FldIdx 0>%", whose child is a formula of the height
    // of the block's own insertion point.
    let p = |pairs: &[(i32, &str)]| pairs.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect::<String>();
    let mut s = String::new();
    s += &p(&[(0, "SECTION"), (2, "BLOCKS"), (0, "BLOCK"), (8, "0"), (2, "LEVEL"), (70, "2"), (10, "0"), (20, "0"), (30, "0"), (3, "LEVEL")]);
    s += &p(&[(0, "ATTDEF"), (8, "0"), (10, "0"), (20, "0"), (30, "0"), (40, "250"), (1, "0.000"), (3, "Level"), (2, "H"), (70, "0")]);
    s += &p(&[(0, "ENDBLK"), (0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")]);
    s += &p(&[(0, "INSERT"), (5, "A1"), (8, "0"), (66, "1"), (2, "LEVEL"), (10, "100"), (20, "3500"), (30, "0")]);
    s += &p(&[
        (0, "ATTRIB"),
        (5, "A2"),
        (102, "{ACAD_XDICTIONARY"),
        (360, "B1"),
        (102, "}"),
        (330, "A1"),
        (8, "0"),
        (10, "100"),
        (20, "3500"),
        (30, "0"),
        (40, "250"),
        (1, "+3.400"),
        (2, "H"),
        (70, "0"),
    ]);
    s += &p(&[(0, "SEQEND"), (8, "0"), (0, "ENDSEC"), (0, "SECTION"), (2, "OBJECTS")]);
    s += &p(&[(0, "DICTIONARY"), (5, "C"), (330, "0"), (100, "AcDbDictionary"), (281, "1")]);
    s += &p(&[(0, "DICTIONARY"), (5, "B1"), (330, "A2"), (100, "AcDbDictionary"), (280, "1"), (281, "1"), (3, "ACAD_FIELD"), (360, "B2")]);
    s += &p(&[
        (0, "DICTIONARY"),
        (5, "B2"),
        (102, "{ACAD_REACTORS"),
        (330, "B1"),
        (102, "}"),
        (330, "B1"),
        (100, "AcDbDictionary"),
        (280, "1"),
        (281, "1"),
        (3, "TEXT"),
        (360, "B3"),
    ]);
    s += &p(&[(0, "FIELD"), (5, "B3"), (330, "B2"), (100, "AcDbField"), (1, "_text"), (2, "+%<\\_FldIdx 0>%"), (90, "1"), (360, "B4"), (97, "0")]);
    s += &p(&[
        (0, "FIELD"),
        (5, "B4"),
        (330, "B3"),
        (100, "AcDbField"),
        (1, "AcExpr"),
        (2, "\\AcExpr (%<\\_FldIdx 0>%) \\f \"%lu2%pr3%ct8[0.001]\""),
        (90, "1"),
        (360, "B5"),
    ]);
    s += &p(&[
        (0, "FIELD"),
        (5, "B5"),
        (330, "B4"),
        (100, "AcDbField"),
        (1, "AcObjProp"),
        (2, "\\AcObjProp Object(%<\\_ObjIdx 0>%).InsertionPoint \\f \"%lu2%pt2\""),
        (90, "0"),
        (97, "1"),
        (331, "A1"),
    ]);
    s += &p(&[(0, "ENDSEC"), (0, "EOF")]);
    let d = cadcraft_io::read_dxf(s.as_bytes()).unwrap();
    let e = d.model.iter().next().unwrap();
    let EntityKind::Insert(i) = &e.kind else { panic!() };
    let f = i.attribs[0].field.as_ref().expect("a live field");
    assert_eq!(f.template, "+%<\\_FldIdx 0>%");
    assert_eq!(f.shown, "+3.400");
    let [FieldNode::Expr { expr, nodes, format }] = &f.nodes[..] else { panic!("{f:?}") };
    assert_eq!((expr.as_str(), format.precision, format.factor), ("(%<\\_FldIdx 0>%)", Some(3), 0.001));
    let [FieldNode::Prop { object, prop: FieldProp::Position, format }] = &nodes[..] else { panic!("{nodes:?}") };
    assert_eq!((*object, format.coords), (SELF, 2), "the block's own insertion point, its Y");

    // Saved by CADCraft, the field stays.
    let again = cadcraft_io::read_dxf(&cadcraft_io::write(&d, "x.dxf").unwrap()).unwrap();
    let EntityKind::Insert(i2) = &again.model.iter().next().unwrap().kind else { panic!() };
    assert_eq!(i2.attribs[0].field.as_ref().map(|f| &f.nodes), Some(&f.nodes));
}
