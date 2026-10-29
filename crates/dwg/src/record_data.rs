//! Record-attached data the DWG writer drops without an error (acadrust 0.6.4, measured by
//! `dwg_preserves_or_reports_record_data`): extended data on a block's `BLOCK` entity and the
//! reactor lists of table records. The bridge DXF is scanned instead of the document so the
//! count is of what the DWG writer was actually given.
use std::collections::BTreeMap;

/// Table record types whose `{ACAD_REACTORS` group the DWG writer drops. `BLOCK_RECORD` is
/// absent on purpose: its reactors survive.
const REACTOR_TABLES: &[&str] = &["LAYER", "LTYPE", "STYLE", "DIMSTYLE", "APPID", "VIEW", "VPORT", "UCS"];

/// Count, by "<kind of data> on <record type>", the data in `dxf` that a DWG would not keep.
pub(crate) fn record_data_losses(dxf: &str) -> BTreeMap<String, usize> {
    let mut lost = BTreeMap::new();
    let mut section = String::new();
    let mut record = String::new();
    let mut reactors = false;
    let mut xdata = false;
    let mut xref = false;
    let mut lines = dxf.lines();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let (code, value) = (code.trim(), value.trim());
        match code {
            "0" => {
                settle(&mut lost, &section, &record, reactors, xdata && !xref);
                (reactors, xdata, xref) = (false, false, false);
                record = value.to_string();
                if value == "ENDSEC" {
                    section.clear();
                }
            }
            "2" if record == "SECTION" => section = value.to_string(),
            "102" => reactors |= value.starts_with("{ACAD_REACTORS"),
            "1001" => xdata = true,
            // An xref block's contents live in its own file; the host's DWG never carries them.
            "1" if record == "BLOCK" => xref |= !value.is_empty(),
            "70" if record == "BLOCK" => xref |= value.parse::<i32>().is_ok_and(|f| f & 4 != 0),
            _ => {}
        }
    }
    settle(&mut lost, &section, &record, reactors, xdata && !xref);
    lost
}

fn settle(lost: &mut BTreeMap<String, usize>, section: &str, record: &str, reactors: bool, xdata: bool) {
    let key = match section {
        "TABLES" if reactors && REACTOR_TABLES.contains(&record) => format!("reactors on {record}"),
        "BLOCKS" if xdata && record == "BLOCK" => "xdata on BLOCK".to_string(),
        _ => return,
    };
    *lost.entry(key).or_default() += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_record_once() {
        let dxf = "0\nSECTION\n2\nTABLES\n0\nLAYER\n102\n{ACAD_REACTORS\n330\n1\n102\n}\n102\n{ACAD_XDICTIONARY\n0\nENDSEC\n";
        assert_eq!(record_data_losses(dxf), BTreeMap::from([("reactors on LAYER".to_string(), 1)]));
    }

    #[test]
    fn crlf_and_padded_codes_are_read() {
        let dxf = "  0\r\nSECTION\r\n  2\r\nTABLES\r\n  0\r\nLTYPE\r\n102\r\n{ACAD_REACTORS\r\n330\r\n1\r\n  0\r\nENDSEC\r\n";
        assert_eq!(record_data_losses(dxf), BTreeMap::from([("reactors on LTYPE".to_string(), 1)]));
    }

    #[test]
    fn a_record_outside_tables_is_not_counted() {
        let dxf = "0\nSECTION\n2\nOBJECTS\n0\nLAYER\n102\n{ACAD_REACTORS\n330\n1\n102\n}\n0\nENDSEC\n";
        assert!(record_data_losses(dxf).is_empty());
    }

    #[test]
    fn reactors_beside_an_extension_dictionary_count_once() {
        let dxf = "0\nSECTION\n2\nTABLES\n0\nLAYER\n102\n{ACAD_XDICTIONARY\n360\n5\n102\n}\n102\n{ACAD_REACTORS\n330\n1\n102\n}\n0\nENDSEC\n";
        assert_eq!(record_data_losses(dxf), BTreeMap::from([("reactors on LAYER".to_string(), 1)]));
    }

    #[test]
    fn xref_block_xdata_is_not_counted() {
        let dxf = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n70\n4\n1\na.dwg\n1001\nACME\n0\nENDBLK\n0\nENDSEC\n";
        assert!(record_data_losses(dxf).is_empty());
    }
}
