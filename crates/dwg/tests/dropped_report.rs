//! A DXF→DWG conversion says what it left out (other programs' custom entities and objects with no
//! DWG data to write), by DXF type, instead of dropping it silently.
#![cfg(not(target_arch = "wasm32"))]

/// A 2018 DXF with one custom entity and two custom objects of a type no DWG writer knows.
fn dxf_with_custom_records() -> String {
    "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
     0\nSECTION\n2\nENTITIES\n\
     0\nLINE\n5\n2A\n330\n1F\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n\
     0\nACME_SHAPE\n5\n2B\n330\n1F\n100\nAcDbEntity\n8\n0\n100\nAcDbAcmeShape\n1\nkept in DXF only\n\
     0\nENDSEC\n\
     0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n5\nC\n330\n0\n100\nAcDbDictionary\n\
     0\nACME_WIDGET\n5\n30\n330\nC\n100\nAcDbAcmeWidget\n1\nfirst\n\
     0\nACME_WIDGET\n5\n31\n330\nC\n100\nAcDbAcmeWidget\n1\nsecond\n\
     0\nENDSEC\n0\nEOF\n"
        .to_string()
}

#[test]
fn conversion_lists_custom_entities_and_objects_it_left_out() {
    let (dwg, dropped) = cadcraft_dwg::dxf_to_dwg_reported(dxf_with_custom_records().as_bytes(), Some("AC1032")).unwrap();
    assert!(cadcraft_dwg::is_dwg(&dwg));
    assert_eq!(dropped.entities.get("ACME_SHAPE"), Some(&1), "{dropped:?}");
    assert_eq!(dropped.objects.get("ACME_WIDGET"), Some(&2), "{dropped:?}");
    assert!(!dropped.is_empty());
}

#[test]
fn conversion_of_a_plain_drawing_leaves_nothing_out() {
    let plain = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n0\nENDSEC\n\
                 0\nSECTION\n2\nENTITIES\n\
                 0\nLINE\n5\n2A\n330\n1F\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n\
                 0\nENDSEC\n0\nEOF\n";
    let (_, dropped) = cadcraft_dwg::dxf_to_dwg_reported(plain.as_bytes(), None).unwrap();
    assert!(dropped.is_empty(), "{dropped:?}");
}

#[test]
fn reported_conversion_writes_the_same_bytes_as_the_plain_one() {
    let text = dxf_with_custom_records();
    let (reported, _) = cadcraft_dwg::dxf_to_dwg_reported(text.as_bytes(), Some("AC1032")).unwrap();
    assert_eq!(reported, cadcraft_dwg::dxf_to_dwg_as(text.as_bytes(), "AC1032").unwrap());
}

const REACTOR: &str = "102\n{ACAD_REACTORS\n330\nC\n102\n}\n";

fn with_sections(tables: &str, blocks: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
         0\nSECTION\n2\nTABLES\n{tables}0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n"
    )
}

fn block(name: &str, extra: &str) -> String {
    format!(
        "0\nBLOCK\n5\n24\n330\n1D\n100\nAcDbEntity\n8\n0\n100\nAcDbBlockBegin\n2\n{name}\n70\n0\n10\n0\n20\n0\n30\n0\n3\n{name}\n1\n\n{extra}\
         0\nENDBLK\n5\n25\n330\n1D\n100\nAcDbEntity\n8\n0\n100\nAcDbBlockEnd\n"
    )
}

#[test]
fn block_entity_xdata_is_reported() {
    let dxf = with_sections("", &block("DOOR", "1001\nACME\n1000\nblock-entity-data\n"));
    let (_, dropped) = cadcraft_dwg::dxf_to_dwg_reported(dxf.as_bytes(), Some("AC1032")).unwrap();
    assert_eq!(dropped.data, std::collections::BTreeMap::from([("xdata on BLOCK".to_string(), 1)]), "{dropped:?}");
}

#[test]
fn table_record_reactors_are_reported() {
    let tables = format!(
        "0\nTABLE\n2\nLAYER\n5\n2\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
         0\nLAYER\n5\n11\n{REACTOR}330\n2\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nWALLS\n70\n0\n62\n1\n6\nContinuous\n0\nENDTAB\n\
         0\nTABLE\n2\nLTYPE\n5\n6\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
         0\nLTYPE\n5\n16\n{REACTOR}330\n6\n100\nAcDbSymbolTableRecord\n100\nAcDbLinetypeTableRecord\n2\nByBlock\n70\n0\n3\n\n72\n65\n73\n0\n40\n0\n0\nENDTAB\n\
         0\nTABLE\n2\nBLOCK_RECORD\n5\n1\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
         0\nBLOCK_RECORD\n5\n1D\n{REACTOR}330\n1\n100\nAcDbSymbolTableRecord\n100\nAcDbBlockTableRecord\n2\nDOOR\n0\nENDTAB\n"
    );
    let (_, dropped) = cadcraft_dwg::dxf_to_dwg_reported(with_sections(&tables, "").as_bytes(), Some("AC1032")).unwrap();
    let want = std::collections::BTreeMap::from([("reactors on LAYER".to_string(), 1), ("reactors on LTYPE".to_string(), 1)]);
    assert_eq!(dropped.data, want, "{dropped:?}");
}

#[test]
fn clean_drawing_reports_nothing() {
    let plain = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n0\nENDSEC\n\
                 0\nSECTION\n2\nENTITIES\n\
                 0\nLINE\n5\n2A\n330\n1F\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n\
                 0\nENDSEC\n0\nEOF\n";
    let (_, dropped) = cadcraft_dwg::dxf_to_dwg_reported(plain.as_bytes(), None).unwrap();
    assert!(dropped.entities.is_empty() && dropped.objects.is_empty() && dropped.data.is_empty(), "{dropped:?}");
}

fn colour_dxf(layer_extra: &str, line_extra: &str, block_line_extra: &str) -> String {
    let tables = format!(
        "0\nTABLE\n2\nLAYER\n5\n2\n330\n0\n100\nAcDbSymbolTable\n70\n1\n\
         0\nLAYER\n5\n11\n330\n2\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nWALLS\n70\n0\n62\n1\n{layer_extra}6\nContinuous\n0\nENDTAB\n"
    );
    let line =
        |extra: &str| format!("0\nLINE\n5\n2A\n330\n1F\n100\nAcDbEntity\n8\n0\n{extra}100\nAcDbLine\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n");
    let blocks = block("PART", &line(block_line_extra));
    let mut dxf = with_sections(&tables, &blocks);
    let at = dxf.find("2\nENTITIES\n").map(|i| i + "2\nENTITIES\n".len()).unwrap_or(0);
    dxf.insert_str(at, &line(line_extra));
    dxf
}

#[test]
fn r2000_save_with_colour_book_succeeds_and_reports() {
    let dxf = colour_dxf("430\nDIC COLOR GUIDE(R)$DIC 1\n", "430\nDIC COLOR GUIDE(R)$DIC 2\n", "430\nDIC COLOR GUIDE(R)$DIC 3\n");
    let (dwg, dropped) = cadcraft_dwg::dxf_to_dwg_reported(dxf.as_bytes(), Some("AC1015")).unwrap();
    let want = std::collections::BTreeMap::from([("colour book on LAYER".to_string(), 1), ("colour book on entity".to_string(), 2)]);
    assert_eq!(dropped.data, want, "{dropped:?}");
    let back = String::from_utf8_lossy(&cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).into_owned();
    assert!(back.contains("WALLS"));
}

#[test]
fn ac1018_save_keeps_colour_book() {
    let dxf = colour_dxf("430\nDIC COLOR GUIDE(R)$DIC 1\n", "430\nDIC COLOR GUIDE(R)$DIC 2\n", "");
    let (dwg, dropped) = cadcraft_dwg::dxf_to_dwg_reported(dxf.as_bytes(), Some("AC1018")).unwrap();
    assert!(dropped.data.keys().all(|k| !k.starts_with("colour book")), "{dropped:?}");
    let back = String::from_utf8_lossy(&cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).into_owned();
    assert!(back.contains("430"), "colour book lost on AC1018");
}

// Measured (acadrust 0.6.4, AC1015): true colour (420) on a layer or entity is not refused and not
// removed; the DWG keeps the nearest ACI index (255 blue -> 5, 65280 green -> 3). Nothing is
// stripped, but the exact colour is lost, so it is reported.
#[test]
fn r2000_true_colour_is_approximated_and_reported() {
    let dxf = colour_dxf("420\n255\n", "420\n65280\n", "");
    let (dwg, dropped) = cadcraft_dwg::dxf_to_dwg_reported(dxf.as_bytes(), Some("AC1015")).unwrap();
    let want = std::collections::BTreeMap::from([("true colour on LAYER".to_string(), 1), ("true colour on entity".to_string(), 1)]);
    assert_eq!(dropped.data, want, "{dropped:?}");
    let back = String::from_utf8_lossy(&cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).into_owned();
    let indices: Vec<&str> = back.lines().collect::<Vec<_>>().windows(2).filter(|w| w[0].trim() == "62").map(|w| w[1].trim()).collect();
    assert!(indices.contains(&"5") && indices.contains(&"3"), "{indices:?}");
}

#[test]
fn ac1018_save_keeps_true_colour_and_reports_nothing() {
    let dxf = colour_dxf("420\n255\n", "420\n65280\n", "");
    let (dwg, dropped) = cadcraft_dwg::dxf_to_dwg_reported(dxf.as_bytes(), Some("AC1018")).unwrap();
    assert!(dropped.data.is_empty(), "{dropped:?}");
    let back = String::from_utf8_lossy(&cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).into_owned();
    assert!(back.lines().any(|l| l.trim() == "420"), "true colour lost at AC1018");
}

// Measured (acadrust 0.6.4): written without our stripping, a layer's colour book is silently gone
// from an AC1015 DWG but kept in an AC1018 one. This is why the layer's 430 is stripped and reported.
#[test]
fn acadrust_drops_a_layer_colour_book_below_2004_on_its_own() {
    let dxf = colour_dxf("430\nDIC COLOR GUIDE(R)$DIC 1\n", "", "");
    let read_back = |version| {
        let mut doc = acadrust::DxfReader::from_reader(std::io::Cursor::new(dxf.clone().into_bytes())).unwrap().read().unwrap();
        doc.version = version;
        let dwg = acadrust::DwgWriter::write_to_vec(&doc).unwrap();
        String::from_utf8_lossy(&cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).into_owned()
    };
    let has_book = |text: &str| text.lines().any(|l| l.trim() == "430");
    assert!(has_book(&read_back(acadrust::DxfVersion::AC1018)), "control: AC1018 keeps the book");
    assert!(!has_book(&read_back(acadrust::DxfVersion::AC1015)), "AC1015 should lose it");
}
