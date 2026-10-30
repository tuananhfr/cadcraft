//! The DXF the bridge is given (our R2000 DXF) is ASCII: every other character is a `\U+XXXX`
//! escape. acadrust 0.6.8 kept an escape as text when the declared code page holds the character,
//! so a DWG saved from a drawing with the layer "hoàn12" (ANSI_1252 holds `à`) had a layer named
//! `ho\U+00E0n12` in AutoCAD. AutoCAD 2025 decodes those escapes in any DXF (R2000 and R2018 alike).
#![cfg(not(target_arch = "wasm32"))]

/// An R2000 DXF declaring `code_page` with one layer named `layer` and a TEXT reading `text`.
fn dxf(code_page: &str, layer: &str, text: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$DWGCODEPAGE\n3\n{code_page}\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
         0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n5\n2\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
         0\nLAYER\n5\n10\n330\n2\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\n{layer}\n70\n0\n62\n7\n6\nContinuous\n\
         0\nENDTAB\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n0\nTEXT\n5\n2A\n100\nAcDbEntity\n8\n{layer}\n100\nAcDbText\n10\n0\n20\n0\n30\n0\n40\n1\n1\n{text}\n\
         100\nAcDbText\n0\nENDSEC\n0\nEOF\n"
    )
}

fn read_dxf(text: &str) -> acadrust::CadDocument {
    acadrust::DxfReader::from_reader(std::io::Cursor::new(text.as_bytes().to_vec())).and_then(|r| r.read()).unwrap()
}

fn layer_names(doc: &acadrust::CadDocument) -> Vec<String> {
    doc.layers.iter().map(|l| l.name.clone()).collect()
}

#[test]
fn escapes_decode_when_the_code_page_holds_the_character() {
    for code_page in ["ANSI_1252", "ANSI_1258"] {
        let doc = read_dxf(&dxf(code_page, r"ho\U+00E0n12", r"T\U+1EA7ng 2"));
        assert!(layer_names(&doc).iter().any(|n| n == "hoàn12"), "{code_page}: {:?}", layer_names(&doc));
    }
}

#[test]
fn dwg_saved_from_escaped_dxf_has_the_characters() {
    for version in ["AC1018", "AC1021", "AC1032"] {
        let dwg = cadcraft_dwg::dxf_to_dwg_as(dxf("ANSI_1252", r"ho\U+00E0n12", r"T\U+1EA7ng 2").as_bytes(), version).unwrap();
        let doc = acadrust::DwgReader::from_stream(std::io::Cursor::new(dwg)).read().unwrap();
        assert!(layer_names(&doc).iter().any(|n| n == "hoàn12"), "{version}: {:?}", layer_names(&doc));
    }
}
