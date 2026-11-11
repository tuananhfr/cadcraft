//! A formula cell of an R2007-or-older table keeps its value in a FIELD that the cell points to
//! (DXF `344`; in DWG, the cell's handle). acadrust read that handle from DWG without making it
//! the cell's field, so the DXF bridge wrote no `344` and the cell showed empty (an LPC steel
//! schedule lost its numbering and weights); and it wrote no handle for a field cell read from
//! DXF, so saving to DWG dropped the link.
#![cfg(not(target_arch = "wasm32"))]

/// A one-row table: a text cell, then a formula cell whose value is in FIELD B1.
fn dxf(version: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\n{version}\n9\n$HANDSEED\n5\n200\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n\
         0\nACAD_TABLE\n5\n90\n8\n0\n100\nAcDbEntity\n100\nAcDbBlockReference\n2\n*T9\n10\n0\n20\n0\n30\n0\n\
         100\nAcDbTable\n91\n1\n92\n2\n141\n800\n142\n3000\n142\n3000\n\
         171\n1\n175\n1\n176\n1\n1\nMass\n\
         171\n1\n175\n1\n176\n1\n344\nB1\n\
         0\nENDSEC\n0\nEOF\n"
    )
}

/// The field handles (`344`) of the table's cells in DXF text.
fn table_fields(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let pairs: Vec<(&str, &str)> = lines.chunks(2).filter_map(|p| Some((*p.first()?, *p.get(1)?))).collect();
    let Some(start) = pairs.iter().position(|p| *p == ("0", "ACAD_TABLE")) else { return Vec::new() };
    pairs[start + 1..].iter().take_while(|p| p.0 != "0").filter(|p| p.0 == "344").map(|p| p.1.to_string()).collect()
}

#[test]
fn a_formula_cell_keeps_its_field_through_an_r2007_and_r2004_dwg() {
    for version in ["AC1021", "AC1018"] {
        let source = dxf(version);
        assert_eq!(table_fields(&source), ["B1"]);
        let dwg = cadcraft_dwg::dxf_to_dwg_as(source.as_bytes(), version).unwrap();
        let back = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
        assert_eq!(table_fields(&back), ["B1"], "{version}: the formula cell's field");
    }
}
