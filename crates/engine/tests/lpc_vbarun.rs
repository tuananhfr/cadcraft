//! VBARUN: the LPC VBA macros rewritten as commands (TUB.dvb, TKTHEP.dvb).

use cadcraft_engine::doc::{EntityKind, Handle, Insert};
use cadcraft_engine::{Input, Session};
use serde_json::{Value, json};

fn handle(v: &Value) -> Handle {
    Handle::parse_hex(v.as_str().unwrap()).unwrap()
}

/// A block of one line plus attribute definitions (tag, default).
fn define(s: &mut Session, name: &str, tags: &[(&str, &str)]) {
    let mut hs = vec![s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap()["handles"][0].clone()];
    for (i, (tag, default)) in tags.iter().enumerate() {
        hs.push(s.execute("attdef", &json!({"tag": tag, "default": default, "at": [0, i], "height": 1})).unwrap()["handle"].clone());
    }
    s.execute("block", &json!({"name": name, "base": [0, 0], "handles": hs, "keep": "delete"})).unwrap();
}

fn insert(s: &mut Session, name: &str, at: [f64; 2], attribs: Value) -> Handle {
    handle(&s.execute("insert", &json!({"name": name, "at": at, "scale": 2, "rotation": 30, "attribs": attribs})).unwrap()["handle"])
}

fn reference(s: &Session, h: Handle) -> Insert {
    match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::Insert(i) => i.clone(),
        _ => panic!("not a block reference"),
    }
}

fn references(s: &Session, name: &str) -> Vec<Insert> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.eq_ignore_ascii_case(name) => Some(i.clone()),
            _ => None,
        })
        .collect()
}

fn value(i: &Insert, tag: &str) -> String {
    i.attribs.iter().find(|a| a.tag == tag).map(|a| a.text.value.clone()).unwrap_or_else(|| panic!("no {tag}"))
}

fn ubot_boxes(s: &mut Session) {
    for n in 1..=4 {
        define(s, &format!("UB-{n}"), &[]);
    }
}

#[test]
fn tub12_from_the_lisp_wrapper_swaps_boxes_in_one_undo_step() {
    let mut s = Session::new();
    ubot_boxes(&mut s);
    let a = insert(&mut s, "UB-1", [100.0, 50.0], json!({}));
    let b = insert(&mut s, "UB-1", [300.0, 50.0], json!({}));
    let other = insert(&mut s, "UB-3", [500.0, 50.0], json!({}));
    let before = s.doc().unwrap().clone();
    let undo = s.state().unwrap().undo.len();
    // TUB.lsp, as LPC ships it.
    s.cmdline("(defun c:tub12 () (command \"_-vbarun\" \"tub12\"))").unwrap();
    s.start("tub12").unwrap();
    s.input(Input::Pick(vec![a, b, other])).unwrap();
    s.input(Input::Enter).unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    for (h, x) in [(a, 100.0), (b, 300.0)] {
        let i = reference(&s, h);
        assert_eq!(i.block, "UB-2");
        assert_eq!((i.insert.x, i.insert.y), (x, 50.0));
        assert_eq!((i.scale.x, i.scale.y, i.rotation), (1.0, 1.0, 0.0));
    }
    assert_eq!(reference(&s, other).block, "UB-3");
    assert_eq!(s.state().unwrap().undo.len(), undo + 1);
    s.execute("u", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap(), &before);
}

#[test]
fn tub34_and_json_form_and_missing_target() {
    let mut s = Session::new();
    ubot_boxes(&mut s);
    let a = insert(&mut s, "UB-3", [0.0, 0.0], json!({}));
    let r = s.execute("vbarun", &json!({"macro": "TUB.dvb!ThisDrawing.TUB34", "handles": [a.hex()]})).unwrap();
    assert_eq!(r["replaced"], 1);
    assert_eq!(reference(&s, a).block, "UB-4");

    // No UB-2 in the drawing: nothing is deleted (the VBA deleted the box first).
    let mut s = Session::new();
    define(&mut s, "UB-1", &[]);
    let a = insert(&mut s, "UB-1", [0.0, 0.0], json!({}));
    let before = s.doc().unwrap().clone();
    let err = s.execute("vbarun", &json!({"macro": "tub12", "handles": [a.hex()]})).unwrap_err().to_string();
    assert!(err.contains("UB-2"), "{err}");
    assert_eq!(s.doc().unwrap(), &before);
}

#[test]
fn unknown_macro_is_refused_clearly() {
    let mut s = Session::new();
    let err = s.execute("vbarun", &json!({"macro": "VeDam"})).unwrap_err().to_string();
    assert!(err.contains("UbotCAD does not run VBA; macro VeDam is not supported"), "{err}");
    s.start("-vbarun").unwrap();
    s.input(Input::Text("Module1.VeDam".into())).unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert!(s.log.iter().any(|l| l.contains("macro Module1.VeDam is not supported")));
}

fn steel_blocks(s: &mut Session) {
    for n in ["tkt1", "tkt2"] {
        define(s, n, &[("SH", ""), ("DK", ""), ("TONGCD", ""), ("KL", "")]);
    }
    for n in ["tron-ntluyen", "thang-ntluyen", "dai-ntluyen"] {
        define(s, n, &[("SH", "1"), ("DK", "6"), ("TCD", "0"), ("TKL", "0")]);
    }
    define(s, "tkt0", &[("DK", ""), ("TONGCD", ""), ("KL", "")]);
    define(s, "tkkhoiluong", &[("TENBANG", "BANG THONG KE KHOI LUONG")]);
    define(s, "tkkhoiluong1", &[("DK", "/g10"), ("KL", ""), ("TONGCD", "1"), ("STT", "1")]);
    define(s, "txh_bangtonghopkl", &[("KL", "")]);
}

#[test]
fn tkthep_sums_by_diameter_and_inserts_the_schedule() {
    let mut s = Session::new();
    steel_blocks(&mut s);
    let picks = vec![
        insert(&mut s, "tkt1", [0.0, 0.0], json!({"DK": "16", "TONGCD": "2.00", "KL": "3.16"})),
        insert(&mut s, "tron-ntluyen", [0.0, -100.0], json!({"DK": "6", "TCD": "0.92", "TKL": "0.20"})),
        insert(&mut s, "tkt2", [0.0, -200.0], json!({"DK": "16", "TONGCD": "6.00", "KL": "9.47"})),
        insert(&mut s, "thang-ntluyen", [0.0, -300.0], json!({"DK": "18", "TCD": "2.00", "TKL": "3.99"})),
        insert(&mut s, "dai-ntluyen", [0.0, -400.0], json!({"DK": "6.004", "TCD": "1.12", "TKL": "0.25"})),
        // Not in TKTHEP's filter: left out.
        insert(&mut s, "tkt0", [0.0, -500.0], json!({"DK": "16", "TONGCD": "100", "KL": "100"})),
    ];
    let undo = s.state().unwrap().undo.len();
    s.cmdline("(defun c:TKTHEP () (command \"_-vbarun\" \"tKTHEP\"))").unwrap();
    s.start("TKTHEP").unwrap();
    s.input(Input::Pick(picks)).unwrap();
    s.input(Input::Enter).unwrap();
    s.input(Input::Point(cadcraft_engine::geom::Vec2::new(5000.0, 0.0))).unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(s.state().unwrap().undo.len(), undo + 1);

    assert_eq!(references(&s, "tkkhoiluong").len(), 1);
    let mut rows = references(&s, "tkkhoiluong1");
    rows.sort_by(|a, b| b.insert.y.total_cmp(&a.insert.y));
    let got: Vec<_> = rows.iter().map(|r| (value(r, "STT"), value(r, "DK"), value(r, "TONGCD"), value(r, "KL"), r.insert.y)).collect();
    assert_eq!(
        got,
        vec![
            ("1".into(), "6".into(), "2.04".into(), "0.45".into(), 0.0),
            ("2".into(), "16".into(), "8".into(), "12.63".into(), -1000.0),
            ("3".into(), "18".into(), "2".into(), "3.99".into(), -2000.0),
        ]
    );
    let total = references(&s, "txh_bangtonghopkl");
    assert_eq!(total.len(), 1);
    // (0.45 + 12.63 + 3.99) / 1000 = 0.01707 → Round(…, 2) = 0.02, at the row after the last.
    assert_eq!(value(&total[0], "KL"), "0.02");
    assert_eq!((total[0].insert.x, total[0].insert.y), (5000.0, -3000.0));
}

#[test]
fn tkthep_needs_the_schedule_blocks() {
    let mut s = Session::new();
    define(&mut s, "tkt1", &[("DK", ""), ("TONGCD", ""), ("KL", "")]);
    let h = insert(&mut s, "tkt1", [0.0, 0.0], json!({"DK": "16", "TONGCD": "2", "KL": "3"}));
    let err = s.execute("vbarun", &json!({"macro": "tkthep", "handles": [h.hex()], "at": [0, 0]})).unwrap_err().to_string();
    assert!(err.contains("tkkhoiluong"), "{err}");
    assert!(references(&s, "tkt1").len() == 1);
}

#[test]
fn sld_groups_beams_by_name_and_section() {
    let mut s = Session::new();
    define(&mut s, "11B", &[("TENDAM", ""), ("TIETDIENDAM", ""), ("CHIEUDAIDOAN", "")]);
    define(&mut s, "tkt_title_dam", &[]);
    define(&mut s, "tkdam", &[("TEN", ""), ("CHIEUDAI", ""), ("SOLUONG", ""), ("KIEU", "")]);
    let hs: Vec<String> = [("D1", "220x500", "6000"), ("D1", "220x500", "6000"), ("D2", "220x400", "4500"), ("D1", "220x600", "7200")]
        .iter()
        .enumerate()
        .map(|(i, (n, t, l))| insert(&mut s, "11B", [0.0, i as f64 * 100.0], json!({"TENDAM": n, "TIETDIENDAM": t, "CHIEUDAIDOAN": l})).hex())
        .collect();
    let r = s.execute("vbarun", &json!({"macro": "SLD", "handles": hs, "at": [0, -1000]})).unwrap();
    assert_eq!(r["rows"].as_array().unwrap().len(), 3);
    let mut rows = references(&s, "tkdam");
    rows.sort_by(|a, b| b.insert.y.total_cmp(&a.insert.y));
    let got: Vec<_> = rows.iter().map(|r| (value(r, "TEN"), value(r, "KIEU"), value(r, "CHIEUDAI"), value(r, "SOLUONG"))).collect();
    assert_eq!(
        got,
        vec![
            ("D1".into(), "220x500".into(), "6000".into(), "2".into()),
            ("D2".into(), "220x400".into(), "4500".into(), "1".into()),
            ("D1".into(), "220x600".into(), "7200".into(), "1".into()),
        ]
    );
    assert_eq!(references(&s, "tkt_title_dam").len(), 1);
}
