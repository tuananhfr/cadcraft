//! A block reference's attributes in AutoLISP: `entnext` walks INSERT, its ATTRIBs, SEQEND,
//! then the next object; `entget` lists each; `entmod` of an ATTRIB changes the attribute.
//! The expected values are what AutoCAD 2025 printed for `docs/master-v2/oracle/cmd/k.scr`.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{EntityCodec, set_entity_codec};
use serde_json::json;

fn value(s: &mut Session, code: &str) -> String {
    let r = s.execute("lisp", &json!({ "code": code })).unwrap();
    r["value"].as_str().unwrap_or_else(|| panic!("{code}: {r}")).to_string()
}

#[test]
fn entnext_walks_attributes_and_entmod_changes_one() {
    set_entity_codec(EntityCodec {
        groups: cadcraft_io::entity_groups,
        entity: cadcraft_io::entity_from_groups,
        records: cadcraft_io::entity_records,
        attrib: cadcraft_io::attrib_from_groups,
    });
    let mut s = Session::new();
    value(
        &mut s,
        r#"(command "_.-block" "bka" "0,0"
             (entmakex '((0 . "ATTDEF") (10 0.0 0.0 0.0) (40 . 1.0) (1 . "d") (3 . "Tag?") (2 . "T1") (70 . 0)))
             (entmakex '((0 . "ATTDEF") (10 0.0 -2.0 0.0) (40 . 1.0) (1 . "d2") (3 . "Tag2?") (2 . "T2") (70 . 0)))
             "")
           (command "_.-insert" "bka" "30,30" 1 1 0 "v1" "")
           (command "_.line" "0,0" "1,1" "")
           (setq b (entnext))
           T"#,
    );
    // AutoCAD: ("INSERT" "ATTRIB" "ATTRIB" "SEQEND" "LINE")
    assert_eq!(
        value(&mut s, "(setq walk nil e b) (while e (setq walk (cons (cdr (assoc 0 (entget e))) walk) e (entnext e))) (reverse walk)"),
        r#"("INSERT" "ATTRIB" "ATTRIB" "SEQEND" "LINE")"#
    );
    value(&mut s, "(setq a1 (entnext b) a2 (entnext a1) se (entnext a2)) T");
    // Each names its block reference: ATTRIB with 330, SEQEND with 330 and -2.
    assert_eq!(value(&mut s, "(equal (cdr (assoc -2 (entget se))) b)"), "T");
    assert_eq!(value(&mut s, "(equal (cdr (assoc 330 (entget se))) b)"), "T");
    assert_eq!(value(&mut s, "(equal (cdr (assoc 330 (entget a1))) b)"), "T");
    assert_eq!(value(&mut s, r#"(cdr (assoc 8 (entget se)))"#), r#""0""#);
    assert_eq!(value(&mut s, r#"(cdr (assoc 410 (entget a1)))"#), r#""Model""#);
    // AutoCAD: a1 (2 . "T1") (1 . "v1") (10 30.0 30.0 0.0); a2 (2 . "T2") (10 30.0 28.0 0.0).
    assert_eq!(value(&mut s, "(cdr (assoc 2 (entget a1)))"), r#""T1""#);
    assert_eq!(value(&mut s, "(cdr (assoc 1 (entget a1)))"), r#""v1""#);
    assert_eq!(value(&mut s, "(cdr (assoc 10 (entget a1)))"), "(30.0 30.0 0.0)");
    assert_eq!(value(&mut s, "(cdr (assoc 2 (entget a2)))"), r#""T2""#);
    assert_eq!(value(&mut s, "(cdr (assoc 10 (entget a2)))"), "(30.0 28.0 0.0)");
    // entmod of an ATTRIB returns the list and changes the attribute.
    assert_eq!(value(&mut s, r#"(cdr (assoc 1 (entmod (subst (cons 1 "NEW") (assoc 1 (entget a2)) (entget a2)))))"#), r#""NEW""#);
    assert_eq!(value(&mut s, "(equal (entupd b) b)"), "T");
    assert_eq!(value(&mut s, "(cdr (assoc 1 (entget a2)))"), r#""NEW""#);
    let values: Vec<String> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadcraft_engine::doc::EntityKind::Insert(i) => Some(i.attribs.iter().map(|a| a.text.value.clone()).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(values, ["v1", "NEW"]);
    // An attribute can't be deleted on its own; the walk goes on after SEQEND.
    assert_eq!(value(&mut s, "(entdel a1)"), "nil");
    assert_eq!(value(&mut s, "(cdr (assoc 2 (entget a1)))"), r#""T1""#);
    assert_eq!(value(&mut s, "(cdr (assoc 0 (entget (entnext se))))"), r#""LINE""#);
    // A reference without attributes goes straight to the next object.
    assert_eq!(value(&mut s, r#"(command "_.-block" "plain" "0,0" (entlast) "") (command "_.-insert" "plain" "5,5" 1 1 0) (entnext (entlast))"#), "nil");
}
