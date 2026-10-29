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

/// What a colour group in `section`/`record` is counted under: a table record by its type, an
/// entity (any space, block definitions included) as "entity". Other sections hold no colours.
fn colour_owner(section: &str, record: &str) -> Option<String> {
    match section {
        "TABLES" if record != "TABLE" => Some(record.to_string()),
        "ENTITIES" | "BLOCKS" => Some("entity".to_string()),
        _ => None,
    }
}

/// Remove every colour-book group (430) from `dxf` and count them by "colour book on <record
/// type>": acadrust refuses a named colour on an entity below AC1018, and drops it from a layer.
pub(crate) fn strip_colour_books(dxf: &str) -> (String, BTreeMap<String, usize>) {
    let mut out = String::with_capacity(dxf.len());
    let mut counts = BTreeMap::new();
    let mut section = String::new();
    let mut record = String::new();
    let mut lines = dxf.split_inclusive('\n');
    while let Some(code_line) = lines.next() {
        let Some(value_line) = lines.next() else {
            out.push_str(code_line);
            break;
        };
        let (code, value) = (code_line.trim(), value_line.trim());
        match code {
            "0" => {
                record = value.to_string();
                if value == "ENDSEC" {
                    section.clear();
                }
            }
            "2" if record == "SECTION" => section = value.to_string(),
            "430" => {
                if let Some(owner) = colour_owner(&section, &record) {
                    *counts.entry(format!("colour book on {owner}")).or_default() += 1;
                    continue;
                }
            }
            _ => {}
        }
        out.push_str(code_line);
        out.push_str(value_line);
    }
    (out, counts)
}

/// Count true colours (420) by "true colour on <record type>". Below AC1018 the writer replaces
/// them with the nearest ACI index, so the exact colour is lost although nothing is removed.
pub(crate) fn true_colour_losses(dxf: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    let mut section = String::new();
    let mut record = String::new();
    let mut lines = dxf.lines();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let (code, value) = (code.trim(), value.trim());
        match code {
            "0" => {
                record = value.to_string();
                if value == "ENDSEC" {
                    section.clear();
                }
            }
            "2" if record == "SECTION" => section = value.to_string(),
            "420" => {
                if let Some(owner) = colour_owner(&section, &record) {
                    *counts.entry(format!("true colour on {owner}")).or_default() += 1;
                }
            }
            _ => {}
        }
    }
    counts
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
    fn colour_books_are_stripped_and_counted_by_record() {
        let dxf = "0\nSECTION\n2\nTABLES\n0\nLAYER\n2\nA\n430\nB$C\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n0\nLINE\n430\nB$D\n8\n0\n0\nENDSEC\n\
                   0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n430\nB$E\n0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n430\nkeep\n0\nENDSEC\n";
        let (out, counts) = strip_colour_books(dxf);
        assert_eq!(counts, BTreeMap::from([("colour book on LAYER".to_string(), 1), ("colour book on entity".to_string(), 2)]));
        assert_eq!(out.matches("430").count(), 1, "{out}");
        assert!(out.contains("430\nkeep\n") && out.contains("8\n0\n"));
    }

    #[test]
    fn stripping_keeps_crlf_line_ends() {
        let (out, counts) = strip_colour_books("  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n430\r\nB$C\r\n  8\r\n0\r\n");
        assert_eq!(counts.len(), 1);
        assert_eq!(out, "  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n  8\r\n0\r\n");
    }

    #[test]
    fn colour_book_in_another_table_record_is_counted_under_its_type() {
        let dxf = "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nSTYLE\n0\nSTYLE\n430\nB$C\n0\nENDTAB\n0\nENDSEC\n";
        let (out, counts) = strip_colour_books(dxf);
        assert_eq!(counts, BTreeMap::from([("colour book on STYLE".to_string(), 1)]));
        assert!(!out.contains("430"));
    }

    #[test]
    fn a_truncated_trailing_code_line_is_kept() {
        let (out, counts) = strip_colour_books("0\nSECTION\n2\nENTITIES\n0\nLINE\n430");
        assert!(counts.is_empty());
        assert_eq!(out, "0\nSECTION\n2\nENTITIES\n0\nLINE\n430");
    }

    #[test]
    fn true_colours_are_counted_by_record_and_nothing_else() {
        let dxf = "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nLAYER\n420\n255\n0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLINE\n420\n1\n0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n0\nXRECORD\n420\n5\n0\nENDSEC\n";
        assert_eq!(true_colour_losses(dxf), BTreeMap::from([("true colour on LAYER".to_string(), 1), ("true colour on entity".to_string(), 1)]));
    }

    #[test]
    fn xref_block_xdata_is_not_counted() {
        let dxf = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n70\n4\n1\na.dwg\n1001\nACME\n0\nENDBLK\n0\nENDSEC\n";
        assert!(record_data_losses(dxf).is_empty());
    }
}
