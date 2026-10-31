//! A render preset's class version (the first 90 of AcDbRenderSettings) is written as it was read,
//! whatever the version. AutoCAD 2025 stores 2 for its mental ray and RapidRT presets in DXF 2000
//! to 2018 and in DWG 2007 to 2018 alike. acadrust shifted it by version: from the R2000 DXF of
//! the DWG bridge it wrote 3 into R2013+ DWG, and AutoCAD rejected the drawing (ErrorStatus 53).
#![cfg(not(target_arch = "wasm32"))]

/// AutoCAD's "Medium" presets, as (code, value) pairs after the object's owner.
#[rustfmt::skip]
const MENTAL_RAY: &[(i32, &str)] = &[
    (100, "AcDbRenderSettings"), (90, "2"), (1, "Medium"), (290, "1"), (290, "1"), (290, "1"), (290, "1"), (1, ""), (1, ""), (90, "0"),
    (100, "AcDbMentalRayRenderSettings"), (90, "2"), (90, "0"), (90, "1"), (70, "2"), (40, "3.0"), (40, "3.0"),
    (40, "0.05"), (40, "0.05"), (40, "0.05"), (40, "0.05"), (70, "0"), (290, "0"), (290, "1"), (90, "5"), (90, "5"), (90, "5"),
    (290, "0"), (90, "500"), (290, "0"), (40, "1.0"), (90, "10000"), (90, "5"), (90, "5"), (90, "5"), (290, "0"), (90, "200"),
    (290, "0"), (290, "0"), (290, "0"), (40, "1.0"), (40, "1.0"), (40, "1500.0"), (70, "0"), (70, "0"), (40, "10.0"), (70, "0"),
    (70, "0"), (290, "0"), (1, ""), (90, "32"), (70, "0"), (90, "1048"), (290, "0"), (40, "1.0"),
];
#[rustfmt::skip]
const RAPID_RT: &[(i32, &str)] = &[
    (100, "AcDbRenderSettings"), (90, "2"), (1, "Medium"), (290, "1"), (290, "0"), (290, "1"), (290, "1"), (1, ""),
    (1, "Applies 5 rendering levels"), (90, "0"), (100, "AcDbRapidRTRenderSettings"), (90, "3"), (70, "0"), (90, "5"), (90, "1"),
    (70, "1"), (70, "2"), (40, "3.0"), (40, "3.0"), (290, "1"),
];

/// A DXF declaring `version` whose named object dictionary holds both presets.
fn dxf(version: &str) -> String {
    let groups = |pairs: &[(i32, &str)]| pairs.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect::<String>();
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\n{version}\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n\
         0\nSECTION\n2\nOBJECTS\n\
         0\nDICTIONARY\n5\nC\n330\n0\n100\nAcDbDictionary\n281\n1\n3\nMR\n350\n40\n3\nRT\n350\n41\n\
         0\nMENTALRAYRENDERSETTINGS\n5\n40\n330\nC\n{}\
         0\nRAPIDRTRENDERSETTINGS\n5\n41\n330\nC\n{}\
         0\nENDSEC\n0\nEOF\n",
        groups(MENTAL_RAY),
        groups(RAPID_RT)
    )
}

/// The value of the first `code` after AcDbRenderSettings in the object of type `name`.
fn class_version(text: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let pairs: Vec<(&str, &str)> = lines.chunks(2).filter_map(|p| Some((*p.first()?, *p.get(1)?))).collect();
    let start = pairs.iter().position(|p| *p == ("0", name))?;
    let rest = &pairs[start + 1..];
    let base = rest.iter().position(|p| *p == ("100", "AcDbRenderSettings"))?;
    rest[base + 1..].iter().find(|p| p.0 == "90").map(|p| p.1.to_string())
}

#[test]
fn dxf_keeps_the_class_version() {
    for version in ["AC1015", "AC1021", "AC1027", "AC1032"] {
        let doc = acadrust::DxfReader::from_reader(std::io::Cursor::new(dxf(version).into_bytes())).and_then(|r| r.read()).unwrap();
        let text = String::from_utf8(acadrust::DxfWriter::new(&doc).write_to_vec().unwrap()).unwrap();
        assert_eq!(class_version(&text, "MENTALRAYRENDERSETTINGS").as_deref(), Some("2"), "{version}");
        assert_eq!(class_version(&text, "RAPIDRTRENDERSETTINGS").as_deref(), Some("2"), "{version}");
    }
}

/// The bridge's case: DXF of one version, DWG of another, read back as DXF of the DWG's version.
#[test]
fn dwg_keeps_the_class_version() {
    for dxf_version in ["AC1015", "AC1032"] {
        for dwg_version in ["AC1018", "AC1021", "AC1024", "AC1027", "AC1032"] {
            let dwg = cadcraft_dwg::dxf_to_dwg_as(dxf(dxf_version).as_bytes(), dwg_version).unwrap();
            let text = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
            for name in ["MENTALRAYRENDERSETTINGS", "RAPIDRTRENDERSETTINGS"] {
                assert_eq!(class_version(&text, name).as_deref(), Some("2"), "{name}: DXF {dxf_version} → DWG {dwg_version}");
            }
        }
    }
}
