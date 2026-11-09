//! Saving as DWG says which of another program's custom objects the file leaves out (the DWG
//! writer has no DWG data for them); DXF writes them back as read and reports nothing.
#![cfg(not(target_arch = "wasm32"))]

use cadcraft_io::{SaveOptions, read, write_reported, write_with};

/// A 2018 DXF whose OBJECTS section holds two custom objects of a type no DWG writer knows.
fn foreign() -> cadcraft_doc::Drawing {
    let text = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
                0\nSECTION\n2\nENTITIES\n\
                0\nLINE\n5\n2A\n330\n1F\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n\
                0\nENDSEC\n\
                0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n5\nC\n330\n0\n100\nAcDbDictionary\n3\nACME_DATA\n350\nD\n\
                0\nDICTIONARY\n5\nD\n330\nC\n100\nAcDbDictionary\n3\nW1\n350\n30\n3\nW2\n350\n31\n\
                0\nACME_WIDGET\n5\n30\n330\nD\n100\nAcDbAcmeWidget\n1\nfirst\n\
                0\nACME_WIDGET\n5\n31\n330\nD\n100\nAcDbAcmeWidget\n1\nsecond\n\
                0\nENDSEC\n0\nEOF\n";
    read(text.as_bytes(), "foreign.dxf").unwrap()
}

#[test]
fn dwg_save_lists_custom_objects_it_leaves_out() {
    let d = foreign();
    let (bytes, dropped) = write_reported(&d, "foreign.dwg", &SaveOptions::default()).unwrap();
    assert!(cadcraft_dwg::is_dwg(&bytes));
    assert_eq!(dropped.objects.get("ACME_WIDGET"), Some(&2), "{dropped:?}");
}

#[test]
fn dxf_save_keeps_custom_objects_and_reports_nothing() {
    let d = foreign();
    let (bytes, dropped) = write_reported(&d, "foreign.dxf", &SaveOptions::default()).unwrap();
    assert!(dropped.is_empty(), "{dropped:?}");
    assert_eq!(bytes, write_with(&d, "foreign.dxf", &SaveOptions::default()).unwrap());
    assert!(String::from_utf8_lossy(&bytes).contains("ACME_WIDGET"));
}

#[test]
fn reported_dwg_save_writes_the_same_bytes_as_a_plain_save() {
    let d = foreign();
    let (reported, _) = write_reported(&d, "foreign.dwg", &SaveOptions::default()).unwrap();
    assert_eq!(reported, write_with(&d, "foreign.dwg", &SaveOptions::default()).unwrap());
}

/// A drawing with extended data on a block's BLOCK entity and reactor lists on a LAYER and an LTYPE
/// record, each pointing at an XRECORD the drawing keeps.
fn with_record_data() -> cadcraft_doc::Drawing {
    let text = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
                0\nSECTION\n2\nTABLES\n\
                0\nTABLE\n2\nLTYPE\n5\n6\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
                0\nLTYPE\n5\n16\n102\n{ACAD_REACTORS\n330\n41\n102\n}\n330\n6\n100\nAcDbSymbolTableRecord\n100\nAcDbLinetypeTableRecord\n2\nByBlock\n70\n0\n3\n\n72\n65\n73\n0\n40\n0\n\
                0\nENDTAB\n\
                0\nTABLE\n2\nLAYER\n5\n2\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
                0\nLAYER\n5\n11\n102\n{ACAD_REACTORS\n330\n40\n102\n}\n330\n2\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nWALLS\n70\n0\n62\n1\n6\nContinuous\n\
                0\nENDTAB\n0\nENDSEC\n\
                0\nSECTION\n2\nBLOCKS\n\
                0\nBLOCK\n5\n24\n330\n1D\n100\nAcDbEntity\n8\n0\n100\nAcDbBlockBegin\n2\nDOOR\n70\n0\n10\n0\n20\n0\n30\n0\n3\nDOOR\n1\n\n1001\nACME\n1000\nblock-entity-data\n\
                0\nENDBLK\n5\n25\n330\n1D\n100\nAcDbEntity\n8\n0\n100\nAcDbBlockEnd\n\
                0\nENDSEC\n\
                0\nSECTION\n2\nENTITIES\n0\nENDSEC\n\
                0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n5\nC\n330\n0\n100\nAcDbDictionary\n3\nA1\n350\n40\n3\nA2\n350\n41\n\
                0\nXRECORD\n5\n40\n330\nC\n100\nAcDbXrecord\n280\n1\n1\nx\n\
                0\nXRECORD\n5\n41\n330\nC\n100\nAcDbXrecord\n280\n1\n1\ny\n\
                0\nENDSEC\n0\nEOF\n";
    read(text.as_bytes(), "record-data.dxf").unwrap()
}

#[test]
fn dwg_save_lists_record_data_it_leaves_out() {
    let d = with_record_data();
    let (bytes, dropped) = write_reported(&d, "record-data.dwg", &SaveOptions::default()).unwrap();
    assert!(cadcraft_dwg::is_dwg(&bytes));
    let want: std::collections::BTreeMap<String, usize> =
        [("xdata on BLOCK", 1), ("reactors on LAYER", 1), ("reactors on LTYPE", 1)].map(|(k, n)| (k.to_string(), n)).into();
    assert_eq!(dropped.data, want, "{dropped:?}");
    let (_, dxf) = write_reported(&d, "record-data.dxf", &SaveOptions::default()).unwrap();
    assert!(dxf.is_empty(), "DXF keeps record data: {dxf:?}");
}

#[test]
fn a_new_drawing_reports_no_record_data() {
    let d = cadcraft_doc::Drawing::new_metric();
    let (_, dropped) = write_reported(&d, "new.dwg", &SaveOptions::default()).unwrap();
    assert!(dropped.is_empty(), "{dropped:?}");
}

/// Reactor lists on the table record types `dwg_preserves_or_reports_record_data` did not cover
/// (items 10-15), measured on acadrust 0.6.4 with a DXF -> DWG -> DXF trip of one record each. A
/// LAYER is the control (item 6, known lost); a DWG keeping a type's reactors would make that type's
/// entry in the DWG bridge's lost-reactor types a false loss.
///
/// | #  | Item                 | DWG  |
/// |----|----------------------|------|
/// | 10 | reactor on a STYLE   | LOST |
/// | 11 | reactor on a DIMSTYLE| LOST |
/// | 12 | reactor on an APPID  | LOST |
/// | 13 | reactor on a VIEW    | LOST |
/// | 14 | reactor on a VPORT   | LOST |
/// | 15 | reactor on a UCS     | LOST |
#[test]
fn dwg_drops_reactors_on_every_symbol_table_record_type() {
    const R: &str = "102\n{ACAD_REACTORS\n330\nC\n102\n}\n";
    let records = [
        (
            "LAYER",
            format!("0\nLAYER\n5\n20\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nWALLS\n70\n0\n62\n1\n6\nContinuous\n"),
        ),
        (
            "STYLE",
            format!(
                "0\nSTYLE\n5\n21\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbTextStyleTableRecord\n2\nSTD\n70\n0\n40\n0\n41\n1\n50\n0\n71\n0\n42\n2.5\n3\ntxt\n4\n\n"
            ),
        ),
        ("DIMSTYLE", format!("0\nDIMSTYLE\n105\n22\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbDimStyleTableRecord\n2\nDS\n70\n0\n")),
        ("APPID", format!("0\nAPPID\n5\n23\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbRegAppTableRecord\n2\nMYAPP\n70\n0\n")),
        (
            "VIEW",
            format!(
                "0\nVIEW\n5\n24\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbViewTableRecord\n2\nV1\n70\n0\n40\n10\n10\n0\n20\n0\n41\n10\n11\n0\n21\n0\n31\n1\n12\n0\n22\n0\n42\n50\n43\n0\n44\n0\n50\n0\n72\n0\n71\n0\n"
            ),
        ),
        (
            "VPORT",
            format!(
                "0\nVPORT\n5\n25\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbViewportTableRecord\n2\nVP\n70\n0\n10\n0\n20\n0\n11\n1\n21\n1\n12\n0\n22\n0\n13\n0\n23\n0\n14\n1\n24\n1\n15\n1\n25\n1\n16\n0\n26\n0\n36\n1\n17\n0\n27\n0\n37\n0\n40\n10\n41\n1\n42\n50\n43\n0\n44\n0\n50\n0\n51\n0\n71\n0\n72\n100\n73\n1\n74\n3\n75\n0\n76\n0\n77\n0\n78\n0\n"
            ),
        ),
        (
            "UCS",
            format!(
                "0\nUCS\n5\n26\n{R}330\nF0\n100\nAcDbSymbolTableRecord\n100\nAcDbUCSTableRecord\n2\nU1\n70\n0\n10\n0\n20\n0\n30\n0\n11\n1\n21\n0\n31\n0\n12\n0\n22\n1\n32\n0\n"
            ),
        ),
    ];
    for (kind, record) in records {
        let dxf = format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
             0\nSECTION\n2\nTABLES\n0\nTABLE\n2\n{kind}\n5\nF0\n330\n0\n100\nAcDbSymbolTable\n70\n1\n{record}0\nENDTAB\n0\nENDSEC\n0\nEOF\n"
        );
        let (dwg, _) = cadcraft_dwg::dxf_to_dwg_reported(dxf.as_bytes(), Some("AC1032")).unwrap();
        let back = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
        let tags: Vec<&str> = back.lines().map(str::trim).collect();
        let mut in_record = false;
        let (mut present, mut reactors) = (false, false);
        for pair in tags.chunks(2) {
            if let [code, value] = pair {
                if *code == "0" {
                    in_record = *value == kind;
                    present |= in_record;
                }
                reactors |= in_record && value.starts_with("{ACAD_REACTORS");
            }
        }
        assert!(present, "{kind} record is written back");
        assert!(!reactors, "the DWG keeps reactors on {kind}: add it to the kept types, not the lost ones");
    }
}
