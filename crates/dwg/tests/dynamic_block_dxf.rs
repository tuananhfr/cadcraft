//! acadrust writes dynamic-block objects and the layer index the way AutoCAD's DXF has them.
//! AutoCAD refused a whole DXF, and the DWG saved from it, over any one of these written the old way
//! (a subclass marker after a proxy node's expression, "Lookup" markers, 94 before 303/304, a 90
//! before the first layer index entry). The reader takes both forms.
#![cfg(not(target_arch = "wasm32"))]

use std::io::Cursor;

use acadrust::objects::{DataObjectData, DynamicBlockData, ObjectType};

const HEADER: &str = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$HANDSEED\n5\n100\n0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n";

/// A lookup parameter, its grip, a proxy node and a layer index with two entries, in AutoCAD's
/// form (`autocad`) or in the form older acadrust wrote.
fn dxf(autocad: bool) -> String {
    let (lookup, lookup_values, grip, layer_index) = if autocad {
        ("AcDbBlockLookUpParameter", "303\nSize\n304\nPick a size\n94\n7\n", "AcDbBlockLookUpGrip", "")
    } else {
        ("AcDbBlockLookupParameter", "94\n7\n303\nSize\n304\nPick a size\n", "AcDbBlockLookupGrip", "90\n0\n")
    };
    let proxy_marker = if autocad { "" } else { "100\nAcDbDynamicBlockProxyNode\n" };
    format!(
        "{HEADER}\
         0\nBLOCKLOOKUPPARAMETER\n5\n40\n330\n3F\n100\nAcDbEvalExpr\n90\n11\n98\n33\n99\n327\n\
         100\nAcDbBlockElement\n300\nLookup\n98\n33\n99\n327\n1071\n0\n100\nAcDbBlockParameter\n280\n1\n281\n0\n\
         100\nAcDbBlock1PtParameter\n1010\n2.5\n1020\n1.5\n1030\n0\n93\n12\n170\n0\n171\n0\n100\n{lookup}\n{lookup_values}\
         0\nBLOCKLOOKUPGRIP\n5\n41\n330\n3F\n100\nAcDbEvalExpr\n90\n12\n98\n33\n99\n327\n\
         100\nAcDbBlockElement\n300\nGrip\n98\n33\n99\n327\n1071\n0\n100\nAcDbBlockGrip\n91\n13\n92\n14\n\
         1010\n2.5\n1020\n1.5\n1030\n0\n280\n0\n93\n-1\n100\n{grip}\n\
         0\nACDB_DYNAMICBLOCKPROXYNODE\n5\n42\n330\n3F\n100\nAcDbEvalExpr\n90\n15\n98\n33\n99\n327\n{proxy_marker}\
         0\nLAYER_INDEX\n5\n43\n330\n3E\n100\nAcDbIndex\n40\n2460000.5\n100\nAcDbLayerIndex\n{layer_index}\
         8\n0\n360\n44\n90\n3\n8\nWALLS\n360\n45\n90\n5\n\
         0\nENDSEC\n0\nEOF\n"
    )
}

fn read(text: &str) -> acadrust::CadDocument {
    acadrust::DxfReader::from_reader(Cursor::new(text.as_bytes().to_vec())).and_then(|r| r.read()).unwrap()
}

fn write(doc: &acadrust::CadDocument) -> String {
    String::from_utf8(acadrust::DxfWriter::new(doc).write_to_vec().unwrap()).unwrap()
}

/// The (code, value) pairs of the first object named `name` in DXF text, up to the next object.
fn object(text: &str, name: &str) -> Vec<(i32, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let pairs: Vec<(i32, String)> = lines.chunks(2).filter_map(|p| Some((p.first()?.parse().ok()?, p.get(1)?.to_string()))).collect();
    let Some(start) = pairs.iter().position(|p| *p == (0, name.to_string())) else { return Vec::new() };
    pairs.iter().skip(start + 1).take_while(|p| p.0 != 0).cloned().collect()
}

/// What the document holds: lookup (name, description, index), the grip's and proxy node's
/// presence, and the layer index entries (name, count).
fn model(doc: &acadrust::CadDocument) -> (Option<(String, String, i32)>, bool, bool, Vec<(String, i32)>) {
    let (mut lookup, mut grip, mut proxy, mut layers) = (None, false, false, Vec::new());
    for object in doc.objects.values() {
        match object {
            ObjectType::DynamicBlock(o) => match &o.data {
                DynamicBlockData::LookupParameter(p) => {
                    lookup = Some((p.lookup_name.clone(), p.lookup_description.clone(), p.index));
                }
                DynamicBlockData::LookupGrip(_) => grip = true,
                DynamicBlockData::ProxyNode(e) => proxy = e.node_id == 15,
                _ => {}
            },
            ObjectType::DataObject(o) => {
                if let DataObjectData::LayerIndex(index) = &o.data {
                    layers = index.entries.iter().map(|e| (e.name.clone(), e.layer_count)).collect();
                }
            }
            _ => {}
        }
    }
    (lookup, grip, proxy, layers)
}

fn expected() -> (Option<(String, String, i32)>, bool, bool, Vec<(String, i32)>) {
    (Some(("Size".into(), "Pick a size".into(), 7)), true, true, vec![("0".into(), 3), ("WALLS".into(), 5)])
}

fn assert_autocad_form(text: &str) {
    let lookup = object(text, "BLOCKLOOKUPPARAMETER");
    let at = lookup.iter().position(|p| p.0 == 100 && p.1 == "AcDbBlockLookUpParameter").expect("LookUp marker");
    let tail: Vec<i32> = lookup.iter().skip(at + 1).map(|p| p.0).take(3).collect();
    assert_eq!(tail, [303, 304, 94], "lookup parameter: {lookup:?}");

    let grip = object(text, "BLOCKLOOKUPGRIP");
    assert!(grip.contains(&(100, "AcDbBlockLookUpGrip".into())), "lookup grip: {grip:?}");
    assert!(!grip.contains(&(100, "AcDbBlockLookupGrip".into())), "lookup grip: {grip:?}");

    let proxy = object(text, "ACDB_DYNAMICBLOCKPROXYNODE");
    let markers: Vec<&str> = proxy.iter().filter(|p| p.0 == 100).map(|p| p.1.as_str()).collect();
    assert_eq!(markers, ["AcDbEvalExpr"], "proxy node: {proxy:?}");

    let index = object(text, "LAYER_INDEX");
    let at = index.iter().position(|p| *p == (100, "AcDbLayerIndex".into())).expect("layer index marker");
    let codes: Vec<i32> = index.iter().skip(at + 1).map(|p| p.0).collect();
    assert_eq!(codes, [8, 360, 90, 8, 360, 90], "layer index: {index:?}");
}

#[test]
fn reads_autocad_and_old_acadrust_forms() {
    assert_eq!(model(&read(&dxf(true))), expected());
    assert_eq!(model(&read(&dxf(false))), expected());
}

#[test]
fn writes_what_autocad_reads() {
    for autocad in [true, false] {
        let text = write(&read(&dxf(autocad)));
        assert_autocad_form(&text);
        assert_eq!(model(&read(&text)), expected(), "rewritten from autocad={autocad}");
    }
}

/// The bridge's own path: DXF → DWG → DXF.
#[test]
fn survives_the_dwg_bridge() {
    let dwg = cadcraft_dwg::dxf_to_dwg(dxf(true).as_bytes()).unwrap();
    let text = String::from_utf8(cadcraft_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
    assert_autocad_form(&text);
    assert_eq!(model(&read(&text)), expected());
}
