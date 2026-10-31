//! What customer drawings opened from AutoCAD lost or moved on the way through UbotCAD (UbotBuild
//! interop run, 2026-10-31): leader arrowheads named only by a DSTYLE override, dimension blocks
//! that AutoCAD draws shifted by the dimension's group 12, title blocks of attribute definitions
//! counted in the extents, and TrueType styles given their family as a font file.

use cadcraft_doc::{EntityKind, Space};

/// Group pairs to DXF text.
fn dxf(pairs: &[(i32, &str)]) -> String {
    pairs.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect()
}

/// The value after group `code` in the first record of type `kind` named `name` (group 2), or in
/// the first record of that type when `name` is empty.
fn group_of(text: &str, kind: &str, name: &str, code: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let pairs: Vec<(&str, &str)> = lines.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect();
    let mut i = 0;
    while i < pairs.len() {
        if pairs[i] == ("0", kind) {
            let end = pairs[i + 1..].iter().position(|p| p.0 == "0").map_or(pairs.len(), |n| i + 1 + n);
            let rec = &pairs[i + 1..end];
            if name.is_empty() || rec.contains(&("2", name)) {
                return rec.iter().find(|p| p.0 == code).map(|p| p.1.to_string());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

#[test]
fn a_leader_arrowhead_named_by_its_override_is_written_with_the_leader() {
    // A standard arrowhead block nothing inserts: the read leaves it for the writer to make, which
    // must then make it for the leader whose DSTYLE override (DIMLDRBLK, 341) names it.
    let text = dxf(&[
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "BLOCK_RECORD"),
        (5, "1"),
        (70, "1"),
        (0, "BLOCK_RECORD"),
        (5, "1A"),
        (330, "1"),
        (100, "AcDbSymbolTableRecord"),
        (100, "AcDbBlockTableRecord"),
        (2, "_DOTSMALL"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (5, "1B"),
        (330, "1A"),
        (8, "0"),
        (2, "_DOTSMALL"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (3, "_DOTSMALL"),
        (0, "ENDBLK"),
        (5, "1C"),
        (330, "1A"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LEADER"),
        (5, "30"),
        (8, "0"),
        (100, "AcDbEntity"),
        (100, "AcDbLeader"),
        (3, "Standard"),
        (71, "1"),
        (76, "2"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (10, "10"),
        (20, "10"),
        (30, "0"),
        (1001, "ACAD"),
        (1000, "DSTYLE"),
        (1002, "{"),
        (1070, "341"),
        (1005, "1A"),
        (1002, "}"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let d = cadcraft_io::read_dxf(text.as_bytes()).unwrap();
    let out = cadcraft_io::write_dxf(&d);
    let record = group_of(&out, "BLOCK_RECORD", "_DOTSMALL", "5").expect("the arrowhead's block record is written");
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let at = lines.windows(2).position(|w| w == ["1070", "341"]).expect("the leader keeps its override");
    assert_eq!((lines[at + 2], lines[at + 3]), ("1005", record.as_str()), "the override names the written block, not 0");
}

#[test]
fn a_dimension_block_is_drawn_where_its_dimension_inserts_it() {
    // A dimension copied into a block by AutoCAD keeps its old geometry in its `*D` block and
    // group 12, the shift AutoCAD draws that block with, back to its points.
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "*D1"),
        (70, "1"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (3, "*D1"),
        (0, "LINE"),
        (8, "0"),
        (10, "1100"),
        (20, "500"),
        (30, "0"),
        (11, "1130"),
        (21, "500"),
        (31, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "DIMENSION"),
        (8, "0"),
        (100, "AcDbEntity"),
        (100, "AcDbDimension"),
        (2, "*D1"),
        (10, "130"),
        (20, "0"),
        (30, "0"),
        (11, "115"),
        (21, "0"),
        (31, "0"),
        (12, "-1000"),
        (22, "-500"),
        (32, "0"),
        (70, "32"),
        (3, "Standard"),
        (100, "AcDbAlignedDimension"),
        (13, "100"),
        (23, "0"),
        (33, "0"),
        (14, "130"),
        (24, "0"),
        (34, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let d = cadcraft_io::read_dxf(text.as_bytes()).unwrap();
    let line = d.block("*D1").unwrap().entities.iter().find_map(|e| match &e.kind {
        EntityKind::Line(l) => Some((l.a, l.b)),
        _ => None,
    });
    let (a, b) = line.expect("the block keeps its line");
    assert_eq!((a.x, a.y, b.x, b.y), (100.0, 0.0, 130.0, 0.0));
    let ext = d.extents(&Space::Model);
    assert!(ext.max.x < 200.0 && ext.min.y > -100.0, "{ext:?}");
}

#[test]
fn attribute_definitions_and_empty_attributes_do_not_count_in_the_extents() {
    // A title block of attribute definitions alone, inserted far off with empty values: AutoCAD
    // draws nothing there, and ZOOM Extents leaves it out.
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "TITLE"),
        (70, "2"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (3, "TITLE"),
        (0, "ATTDEF"),
        (8, "0"),
        (10, "750"),
        (20, "0"),
        (30, "0"),
        (40, "250"),
        (1, ""),
        (3, "Name"),
        (2, "NAME"),
        (70, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LINE"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "100"),
        (21, "100"),
        (31, "0"),
        (0, "INSERT"),
        (8, "0"),
        (66, "1"),
        (2, "TITLE"),
        (10, "5000"),
        (20, "5000"),
        (30, "0"),
        (0, "ATTRIB"),
        (8, "0"),
        (10, "5750"),
        (20, "5000"),
        (30, "0"),
        (40, "250"),
        (1, ""),
        (2, "NAME"),
        (70, "0"),
        (0, "SEQEND"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let d = cadcraft_io::read_dxf(text.as_bytes()).unwrap();
    let ext = d.extents(&Space::Model);
    assert_eq!((ext.min.x, ext.min.y, ext.max.x, ext.max.y), (0.0, 0.0, 100.0, 100.0));
}

#[test]
fn a_style_named_by_its_truetype_family_alone_keeps_no_font_file() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "STYLE"),
        (70, "1"),
        (0, "STYLE"),
        (5, "40"),
        (100, "AcDbSymbolTableRecord"),
        (100, "AcDbTextStyleTableRecord"),
        (2, "Vn Time"),
        (70, "0"),
        (40, "0"),
        (41, "1"),
        (50, "0"),
        (71, "0"),
        (42, "1"),
        (3, ""),
        (4, ""),
        (1001, "ACAD"),
        (1000, ".VnTime"),
        (1071, "16777250"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let d = cadcraft_io::read_dxf(text.as_bytes()).unwrap();
    let st = d.text_styles.iter().find(|s| s.name == "Vn Time").unwrap();
    assert_eq!((st.font.as_str(), st.family.as_str()), (".VnTime", ".VnTime"), "it draws in its family");
    let out = cadcraft_io::write_dxf(&d);
    assert_eq!(group_of(&out, "STYLE", "Vn Time", "3").as_deref(), Some(""), "no family passed off as a font file");
    let back = cadcraft_io::read_dxf(out.as_bytes()).unwrap();
    assert_eq!(back.text_styles.iter().find(|s| s.name == "Vn Time").map(|s| s.font.as_str()), Some(".VnTime"));
}

#[test]
fn a_table_block_is_in_the_tables_own_axes() {
    // AutoCAD draws a table's `*T` block at the table's insertion point: geometry written in the
    // WCS put a table far from the origin twice as far in the DWG (G02's ZOOM Extents).
    let mut d = cadcraft_doc::Drawing::new_metric();
    let cell = |s: &str| cadcraft_doc::TableCell { text: s.into(), ..Default::default() };
    let t = cadcraft_doc::Table {
        insert: cadcraft_geom::Vec3::new(500_000.0, 1_000_000.0, 0.0),
        col_widths: vec![900.0, 2200.0],
        row_heights: vec![800.0, 800.0],
        cells: vec![vec![cell("A"), cell("B")], vec![cell("1"), cell("2")]],
        ..cadcraft_doc::Table::default()
    };
    d.add(&Space::Model, cadcraft_doc::Common::default(), EntityKind::Table(t)).unwrap();
    let out = cadcraft_io::write_dxf(&d);
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let pairs: Vec<(&str, &str)> = lines.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect();
    let start = (0..pairs.len())
        .find(|&i| pairs[i] == ("0", "BLOCK") && pairs[i + 1..].iter().take_while(|p| p.0 != "0").any(|p| *p == ("2", "*T1")))
        .expect("the table's block is written");
    let end = start + pairs[start..].iter().position(|p| *p == ("0", "ENDBLK")).unwrap();
    let ys: Vec<f64> = pairs[start..end].iter().filter(|p| p.0 == "20" || p.0 == "21").filter_map(|p| p.1.parse().ok()).collect();
    assert!(!ys.is_empty());
    assert!(ys.iter().all(|y| y.abs() <= 1600.0), "{ys:?}");
}

#[test]
fn a_table_from_autocad_shows_its_title_style_fixed_heights_and_fields() {
    // G02's schedule: its style's cell types come data, title, header; its text styles fix the
    // height (250, 500) over the style's 0.18; and a cell shows a formula field's value.
    let text = dxf(&[
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "STYLE"),
        (70, "2"),
        (0, "STYLE"),
        (5, "40"),
        (100, "AcDbSymbolTableRecord"),
        (100, "AcDbTextStyleTableRecord"),
        (2, "Small"),
        (70, "0"),
        (40, "250"),
        (41, "1"),
        (3, "txt"),
        (0, "STYLE"),
        (5, "41"),
        (100, "AcDbSymbolTableRecord"),
        (100, "AcDbTextStyleTableRecord"),
        (2, "Big"),
        (70, "0"),
        (40, "500"),
        (41, "1"),
        (3, "txt"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "ACAD_TABLE"),
        (5, "90"),
        (8, "0"),
        (100, "AcDbEntity"),
        (100, "AcDbBlockReference"),
        (2, "*T9"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (100, "AcDbTable"),
        (342, "A1"),
        (91, "2"),
        (92, "2"),
        (141, "800"),
        (141, "800"),
        (142, "3000"),
        (142, "3000"),
        (171, "1"),
        (175, "2"),
        (176, "1"),
        (1, "Schedule"),
        (171, "1"),
        (175, "1"),
        (176, "1"),
        (171, "1"),
        (175, "1"),
        (176, "1"),
        (1, "Mass"),
        (171, "1"),
        (175, "1"),
        (176, "1"),
        (344, "B1"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "OBJECTS"),
        (0, "DICTIONARY"),
        (5, "C"),
        (100, "AcDbDictionary"),
        (3, "ACAD_TABLESTYLE"),
        (350, "D"),
        (0, "DICTIONARY"),
        (5, "D"),
        (100, "AcDbDictionary"),
        (3, "Standard"),
        (350, "A1"),
        (0, "TABLESTYLE"),
        (5, "A1"),
        (100, "AcDbTableStyle"),
        (3, "Standard"),
        (40, "60"),
        (41, "60"),
        (280, "0"),
        (281, "0"),
        (7, "Small"),
        (140, "0.18"),
        (7, "Big"),
        (140, "0.25"),
        (7, "Small"),
        (140, "0.18"),
        (0, "FIELD"),
        (5, "B1"),
        (100, "AcDbField"),
        (1, "_text"),
        (2, r"%<\_FldIdx 0>%"),
        (90, "1"),
        (360, "B2"),
        (301, ""),
        (0, "FIELD"),
        (5, "B2"),
        (100, "AcDbField"),
        (1, "AcExpr"),
        (2, r"\AcExpr (2*2.417)"),
        (301, "4.834"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let d = cadcraft_io::read_dxf(text.as_bytes()).unwrap();
    let out = cadcraft_io::write_dxf(&d);
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let pairs: Vec<(&str, &str)> = lines.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect();
    // Each MTEXT of the table's block: (contents, height, style).
    let mut texts = Vec::new();
    let mut in_table = false;
    for (i, p) in pairs.iter().enumerate() {
        if *p == ("0", "BLOCK") {
            in_table = pairs[i + 1..].iter().take_while(|p| p.0 != "0").any(|p| p.0 == "2" && p.1.starts_with("*T"));
        } else if *p == ("0", "MTEXT") && in_table {
            let rec: Vec<&(&str, &str)> = pairs[i + 1..].iter().take_while(|p| p.0 != "0").collect();
            let get = |code: &str| rec.iter().find(|p| p.0 == code).map(|p| p.1.to_string()).unwrap_or_default();
            texts.push((get("1"), get("40").parse::<f64>().unwrap_or(0.0), get("7")));
        }
    }
    texts.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        texts,
        [
            ("4.834".to_string(), 250.0, "Small".to_string()),
            ("Mass".to_string(), 250.0, "Small".to_string()),
            ("Schedule".to_string(), 500.0, "Big".to_string())
        ]
    );
}
