//! A data link keeps its linked objects and its data map, in AutoCAD's layout. AutoCAD's DXF has
//! `94` count, a `330` per linked object, the `360` hard owner, then the `305 CUSTOMDATA` map
//! (count, then a key and a value each). Its DWG has the same, with bit 8 of the option set when
//! the map follows (10 in DWG for the 2 of the DXF). acadrust read a string after each linked
//! object and no map: it lost the map, and on a link to tables it ran off the record (the drawing
//! then failed to read). It also wrote the option without the bit and the map, so AutoCAD rejected
//! the DWG (ErrorStatus 53).
#![cfg(not(target_arch = "wasm32"))]

/// AutoCAD's form: two linked objects and an Excel link's three map values.
const AUTOCAD: &str = "\
1\nAcExcel\n300\n\n301\nData Link\n302\nlinks.xlsx!Sheet1\n90\n2\n91\n68943873\n92\n1\n\
170\n2025\n171\n11\n172\n28\n173\n9\n174\n49\n175\n1\n176\n0\n177\n5\n93\n0\n304\n\n\
94\n2\n330\n41\n330\n42\n360\n43\n305\nCUSTOMDATA\n1\nDATAMAP_BEGIN\n90\n3\n\
300\nACEXCEL_CONNECTION_STRING\n301\nDATAMAP_VALUE\n93\n0\n90\n4\n1\nlinks.xlsx!Sheet1\n94\n0\n300\n\n302\n\n304\nACVALUE_END\n\
300\nACEXCEL_SOURCEDATE\n301\nDATAMAP_VALUE\n93\n2\n90\n8\n92\n16\n310\nE9070B0005001C001000300015000000\n94\n0\n300\n\n302\n\n304\nACVALUE_END\n\
300\nACEXCEL_UPDATEOPTIONS\n301\nDATAMAP_VALUE\n93\n0\n90\n1\n91\n68943873\n94\n0\n300\n\n302\n\n304\nACVALUE_END\n\
309\nDATAMAP_END\n";

/// What older acadrust wrote for a link read from a DWG with a map: the DWG option, no map, the
/// hard owner last.
const OLD: &str = "\
1\nAcExcel\n300\n\n301\nData Link\n302\nlinks.xlsx!Sheet1\n90\n10\n91\n68943873\n92\n1\n\
170\n2025\n171\n11\n172\n28\n173\n9\n174\n49\n175\n1\n176\n0\n177\n5\n93\n0\n304\n\n\
94\n0\n305\nCUSTOMDATA\n1\nDATAMAP_BEGIN\n309\nDATAMAP_END\n360\n43\n";

/// A DXF declaring `version` with the link `body` (its AcDbDataLink groups) and the objects it
/// refers to.
fn dxf(version: &str, body: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\n{version}\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
         0\nSECTION\n2\nOBJECTS\n\
         0\nDICTIONARY\n5\nC\n330\n0\n100\nAcDbDictionary\n281\n1\n3\nACAD_DATALINK\n350\n3F\n3\nA\n350\n41\n3\nB\n350\n42\n\
         0\nDICTIONARY\n5\n3F\n330\nC\n100\nAcDbDictionary\n281\n1\n3\nLINK\n350\n40\n\
         0\nDATALINK\n5\n40\n330\n3F\n100\nAcDbDataLink\n{body}\
         0\nXRECORD\n5\n41\n330\nC\n100\nAcDbXrecord\n280\n1\n1\nfirst\n\
         0\nXRECORD\n5\n42\n330\nC\n100\nAcDbXrecord\n280\n1\n1\nsecond\n\
         0\nXRECORD\n5\n43\n330\n40\n100\nAcDbXrecord\n280\n1\n1\nowned\n\
         0\nENDSEC\n0\nEOF\n"
    )
}

/// The (code, value) pairs of DXF text.
fn pairs(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    lines.chunks(2).filter_map(|p| Some((p.first()?.to_string(), p.get(1)?.to_string()))).collect()
}

/// The link's groups after its `100 AcDbDataLink`.
fn link(text: &str) -> Vec<(String, String)> {
    let p = pairs(text);
    let Some(start) = p.iter().position(|(c, v)| c == "0" && v == "DATALINK") else { return Vec::new() };
    let rest: Vec<_> = p[start + 1..].iter().take_while(|(c, _)| c != "0").cloned().collect();
    let Some(body) = rest.iter().position(|(c, v)| c == "100" && v == "AcDbDataLink") else { return Vec::new() };
    rest[body + 1..].to_vec()
}

fn read_write(text: &str) -> String {
    let doc = acadrust::DxfReader::from_reader(std::io::Cursor::new(text.as_bytes().to_vec())).and_then(|r| r.read()).unwrap();
    String::from_utf8(acadrust::DxfWriter::new(&doc).write_to_vec().unwrap()).unwrap()
}

#[test]
fn dxf_is_written_as_autocad_has_it() {
    let expected = link(&dxf("AC1032", AUTOCAD));
    assert_eq!(link(&read_write(&dxf("AC1032", AUTOCAD))), expected);
}

/// Through DWG of each version from 2007 on, back to DXF: the same link, from either form.
#[test]
fn dwg_keeps_links_and_data_map() {
    let expected = link(&dxf("AC1032", AUTOCAD));
    for version in ["AC1021", "AC1024", "AC1027", "AC1032"] {
        let dwg = cadcraft_dwg::dxf_to_dwg_as(dxf("AC1032", AUTOCAD).as_bytes(), version).unwrap();
        let text = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
        assert_eq!(link(&text), expected, "DWG {version}");
    }
    // The old form has lost its links and map; its option is the DXF one again.
    let dwg = cadcraft_dwg::dxf_to_dwg_as(dxf("AC1032", OLD).as_bytes(), "AC1032").unwrap();
    let text = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
    let old = link(&text);
    assert!(old.contains(&("90".into(), "2".into())) && old.contains(&("360".into(), "43".into())), "{old:?}");
}

/// The DWG bridge's R2000 DXF carries the map as it was read (in the R2007 form).
#[test]
fn bridge_dxf_keeps_the_data_map() {
    let dwg = cadcraft_dwg::dxf_to_dwg_as(dxf("AC1015", AUTOCAD).as_bytes(), "AC1032").unwrap();
    let text = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
    assert_eq!(link(&text), link(&dxf("AC1032", AUTOCAD)));
}
