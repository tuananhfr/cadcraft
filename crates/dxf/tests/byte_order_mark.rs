//! A DXF saved by a text editor as "UTF-8 with BOM" starts with EF BB BF: it reads as the same
//! file without the mark (PIH V06: such files were refused with "bad group code").

use cadcraft_dxf::{Value, parse};

const DXF: &str = "0\nSECTION\n2\nENTITIES\n0\nTEXT\n1\nPhòng ngủ\n0\nENDSEC\n0\nEOF\n";

#[test]
fn a_utf8_byte_order_mark_is_skipped() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(DXF.as_bytes());
    let with_mark = parse(&bytes).unwrap();
    let without = parse(DXF.as_bytes()).unwrap();
    assert_eq!(with_mark, without);
    assert_eq!(with_mark.first().map(|t| t.code), Some(0));
    assert!(with_mark.iter().any(|t| t.value == Value::Str("Phòng ngủ".into())), "{with_mark:?}");
}

#[test]
fn a_mark_alone_is_not_a_drawing() {
    assert!(parse(&[0xEF, 0xBB, 0xBF]).is_err());
}
