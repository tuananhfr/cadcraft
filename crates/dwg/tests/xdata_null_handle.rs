//! Extended data with a null handle (`1005 0`, as AutoCAD writes it in block records' ACAUTHENVIRON
//! data) keeps its value through the bridge. acadrust used to drop it, leaving the application with
//! no values, and its DWG writer wrote such an application with size 0, the end-of-data marker:
//! AutoCAD then rejected the whole DWG (ErrorStatus 53).
#![cfg(not(target_arch = "wasm32"))]

/// Two lines; the first carries `xdata` (groups from 1001 on), the second starts at (7,8).
fn dxf(xdata: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
         0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nAPPID\n5\n9\n330\n0\n100\nAcDbSymbolTable\n70\n3\n\
         0\nAPPID\n5\n12\n330\n9\n100\nAcDbSymbolTableRecord\n100\nAcDbRegAppTableRecord\n2\nACAD\n70\n0\n\
         0\nAPPID\n5\n13\n330\n9\n100\nAcDbSymbolTableRecord\n100\nAcDbRegAppTableRecord\n2\nACAUTHENVIRON\n70\n0\n\
         0\nAPPID\n5\n14\n330\n9\n100\nAcDbSymbolTableRecord\n100\nAcDbRegAppTableRecord\n2\nUBB_NEXT\n70\n0\n\
         0\nENDTAB\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n\
         0\nLINE\n5\n2A\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n{xdata}\
         0\nLINE\n5\n2B\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n7\n20\n8\n30\n0\n11\n9\n21\n9\n31\n0\n\
         0\nENDSEC\n0\nEOF\n"
    )
}

/// The (code, value) pairs of DXF text.
fn pairs(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    lines.chunks(2).filter_map(|p| Some((p.first()?.to_string(), p.get(1)?.to_string()))).collect()
}

/// The groups that follow `1001 app` in DXF text, up to the next application or object.
fn app_values(text: &str, app: &str) -> Option<Vec<(String, String)>> {
    let p = pairs(text);
    let at = p.iter().position(|(c, v)| c == "1001" && v == app)?;
    Some(p.iter().skip(at + 1).take_while(|(c, _)| c != "1001" && c != "0").cloned().collect())
}

#[test]
fn null_xdata_handle_is_written() {
    let doc =
        acadrust::DxfReader::from_reader(std::io::Cursor::new(dxf("1001\nACAUTHENVIRON\n1005\n0\n").into_bytes())).and_then(|r| r.read()).unwrap();
    let text = String::from_utf8(acadrust::DxfWriter::new(&doc).write_to_vec().unwrap()).unwrap();
    assert_eq!(app_values(&text, "ACAUTHENVIRON"), Some(vec![("1005".to_string(), "0".to_string())]));
}

/// Through DXF → DWG → DXF, with the null handle and with an application that has no values (as
/// DXF from older acadrust has it): the next application's data and the next entity survive.
#[test]
fn dwg_keeps_what_follows_an_empty_application() {
    for empty in ["1005\n0\n", ""] {
        let xdata = format!("1001\nACAUTHENVIRON\n{empty}1001\nUBB_NEXT\n1000\nkept\n");
        let dwg = cadcraft_dwg::dxf_to_dwg(dxf(&xdata).as_bytes()).unwrap();
        let text = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
        assert_eq!(app_values(&text, "UBB_NEXT"), Some(vec![("1000".to_string(), "kept".to_string())]), "after {empty:?}");
        let p = pairs(&text);
        let second = p.windows(4).any(|w| w[0] == ("10".into(), "7.0".into()) && w[1] == ("20".into(), "8.0".into()));
        assert!(second, "second line after {empty:?}");
    }
}
