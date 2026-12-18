//! Structural quick tools on synthetic drawings.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cadcraft_doc::EntityKind;
use serde_json::{Value, json};

use super::*;

fn handle(v: &Value) -> String {
    v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap().to_string()
}

fn text(s: &mut Session, at: [f64; 2], value: &str) -> String {
    handle(&s.execute("text", &json!({"at": at, "text": value, "height": 2.5})).unwrap())
}

fn kind(s: &Session, h: &str) -> EntityKind {
    let d = s.doc().unwrap();
    d.entity(Handle::parse_hex(h).unwrap()).unwrap().kind.clone()
}

fn value(s: &Session, h: &str) -> String {
    match kind(s, h) {
        EntityKind::Text(t) => t.value,
        EntityKind::MText(m) => m.contents,
        k => panic!("not a text: {k:?}"),
    }
}

fn texts(s: &Session) -> Vec<(f64, f64, String)> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.justify_point().x, t.justify_point().y, t.value.clone())),
            _ => None,
        })
        .collect()
}

fn lines(s: &Session) -> Vec<((f64, f64), (f64, f64))> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some(((l.a.x, l.a.y), (l.b.x, l.b.y))),
            _ => None,
        })
        .collect()
}

#[test]
fn offset2_draws_both_sides_of_lines_circles_and_polylines() {
    let mut s = Session::new();
    let l = handle(&s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap());
    let c = handle(&s.execute("circle", &json!({"center": [50, 0], "radius": 5})).unwrap());
    let p = handle(&s.execute("pline", &json!({"vertices": [[0, 20], [10, 20], [10, 30]]})).unwrap());
    let t = text(&mut s, [0.0, 50.0], "not offset");
    let r = s.execute("offset2", &json!({"handles": [l, c, p, t], "distance": 1})).unwrap();
    assert_eq!(r["handles"].as_array().unwrap().len(), 6);
    assert_eq!(r["skipped"], 1);
    let mut ys: Vec<f64> = lines(&s).iter().filter(|(a, b)| a.1 == b.1 && a.0 == 0.0).map(|(a, _)| a.1).collect();
    ys.sort_by(f64::total_cmp);
    assert_eq!(ys, [-1.0, 0.0, 1.0]);
    let mut radii: Vec<f64> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.radius),
            _ => None,
        })
        .collect();
    radii.sort_by(f64::total_cmp);
    assert_eq!(radii, [4.0, 5.0, 6.0]);
    let polylines = s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::LwPolyline(_))).count();
    assert_eq!(polylines, 3);
}

#[test]
fn offset2_by_total_width_can_erase_the_centre_line() {
    let mut s = Session::new();
    let l = handle(&s.execute("line", &json!({"points": [[0, 0], [0, 10]]})).unwrap());
    s.execute("offset2", &json!({"handles": [l], "width": 4, "erase": true})).unwrap();
    let mut xs: Vec<f64> = lines(&s).iter().map(|(a, _)| a.0).collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!(xs, [-2.0, 2.0]);
    assert!(s.execute("offset2", &json!({"handles": [], "distance": -1})).is_err());
    assert!(s.execute("offset2", &json!({"handles": []})).is_err());
}

#[test]
fn offset2_at_the_command_line() {
    let mut s = Session::new();
    s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap();
    for input in ["OFFSET2", "W", "6", "ALL", ""] {
        s.cmdline(input).unwrap();
    }
    let mut ys: Vec<f64> = lines(&s).iter().map(|(a, _)| a.1).collect();
    ys.sort_by(f64::total_cmp);
    assert_eq!(ys, [-3.0, 0.0, 3.0]);
    s.cmdline("U").unwrap();
    assert_eq!(lines(&s).len(), 1);
}

#[test]
fn textalign_lines_texts_up_on_the_first_or_a_picked_point() {
    let mut s = Session::new();
    let a = text(&mut s, [0.0, 0.0], "A");
    let b = text(&mut s, [5.0, 10.0], "B");
    let c = text(&mut s, [3.0, 20.0], "C");
    let r = s.execute("textalign", &json!({"handles": [a, b, c]})).unwrap();
    assert_eq!(r["moved"], 2);
    assert!(texts(&s).iter().all(|t| t.0 == 0.0));
    s.execute("textalign", &json!({"handles": [a, b, c], "axis": "row", "at": [0, 7]})).unwrap();
    assert!(texts(&s).iter().all(|t| t.1 == 7.0), "{:?}", texts(&s));
    assert!(s.execute("textalign", &json!({"handles": [a], "axis": "diagonal"})).is_err());
}

#[test]
fn textalign_at_the_command_line() {
    let mut s = Session::new();
    text(&mut s, [1.0, 0.0], "A");
    text(&mut s, [5.0, 10.0], "B");
    for input in ["TEXTALIGN", "ALL", "", "R", "0,3"] {
        s.cmdline(input).unwrap();
    }
    assert!(texts(&s).iter().all(|t| t.1 == 3.0), "{:?}", texts(&s));
}

#[test]
fn textcopy_writes_the_source_words_into_texts_and_mtexts() {
    let mut s = Session::new();
    let src = text(&mut s, [0.0, 0.0], "2D16 a200");
    let t = text(&mut s, [0.0, 10.0], "old");
    let m = handle(&s.execute("mtext", &json!({"at": [0, 20], "text": "old"})).unwrap());
    let line = handle(&s.execute("line", &json!({"points": [[0, 0], [1, 0]]})).unwrap());
    let r = s.execute("textcopy", &json!({"from": src, "handles": [t, m, line]})).unwrap();
    assert_eq!(r["changed"], 2);
    assert_eq!(value(&s, &t), "2D16 a200");
    assert_eq!(value(&s, &m), "2D16 a200");
    assert!(s.execute("textcopy", &json!({"from": line, "handles": [t]})).is_err());
    assert_eq!(mtext_escaped("a{b}\\c\nd"), "a\\{b\\}\\\\c\\Pd");
}

#[test]
fn textcount_counts_each_text_in_natural_order_and_can_make_a_table() {
    let mut s = Session::new();
    let hs: Vec<String> = ["D10", "D8", "D10", " ", "C2"].iter().enumerate().map(|(i, v)| text(&mut s, [0.0, i as f64 * 5.0], v)).collect();
    let r = s.execute("textcount", &json!({"handles": hs})).unwrap();
    assert_eq!(r["total"], 4);
    assert_eq!(r["rows"], json!([{"text": "C2", "count": 1}, {"text": "D8", "count": 1}, {"text": "D10", "count": 2}]));
    s.execute("textcount", &json!({"handles": hs, "at": [100, 0]})).unwrap();
    assert!(s.doc().unwrap().model.iter().any(|e| matches!(e.kind, EntityKind::Table(_))));
    assert_eq!(natural("a2", "a10"), Ordering::Less);
    assert_eq!(natural("a010", "a9"), Ordering::Greater);
    assert_eq!(natural("b", "a99"), Ordering::Greater);
}

#[test]
fn textcount_at_the_command_line_lists_the_counts() {
    let mut s = Session::new();
    text(&mut s, [0.0, 0.0], "P1");
    text(&mut s, [0.0, 5.0], "P1");
    for input in ["TEXTCOUNT", "ALL", "", ""] {
        s.cmdline(input).unwrap();
    }
    assert!(s.log.iter().any(|l| l.contains("P1: 2")), "{:?}", s.log);
}

#[test]
fn increased_keeps_padding_and_refuses_what_it_cannot_number() {
    assert_eq!(increased("C09", 1).as_deref(), Some("C10"));
    assert_eq!(increased("12", 1).as_deref(), Some("13"));
    assert_eq!(increased("D1-2a", 5).as_deref(), Some("D1-7a"));
    assert_eq!(increased("Cọc 9", 1).as_deref(), Some("Cọc 10"));
    assert_eq!(increased("C0", -1), None);
    assert_eq!(increased("AB", 1), None);
    assert_eq!(increased("18446744073709551615", 1), None);
}

#[test]
fn textinc_raises_the_last_number_of_each_text() {
    let mut s = Session::new();
    let a = text(&mut s, [0.0, 0.0], "C09");
    let b = text(&mut s, [0.0, 5.0], "AB");
    let m = handle(&s.execute("mtext", &json!({"at": [0, 20], "text": "P7"})).unwrap());
    let r = s.execute("textinc", &json!({"handles": [a, b, m], "step": 2})).unwrap();
    assert_eq!((r["changed"].as_u64(), r["skipped"].as_u64()), (Some(2), Some(1)));
    assert_eq!(value(&s, &a), "C11");
    assert_eq!(value(&s, &m), "P9");
    assert!(s.execute("textinc", &json!({"handles": [a], "step": 1.5})).is_err());
    for input in ["TEXTINC", "ALL", "", ""] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(value(&s, &a), "C12");
}

#[test]
fn dimreset_removes_typed_dimension_text() {
    let mut s = Session::new();
    let d = handle(&s.execute("dimlinear", &json!({"p1": [0, 0], "p2": [100, 0], "at": [50, 10], "text": "999"})).unwrap());
    let plain = handle(&s.execute("dimlinear", &json!({"p1": [0, 0], "p2": [0, 50], "at": [10, 25]})).unwrap());
    let r = s.execute("dimreset", &json!({"handles": [d, plain]})).unwrap();
    assert_eq!(r["restored"], 1);
    let EntityKind::Dimension(dm) = kind(&s, &d) else { panic!() };
    assert!(dm.text.is_empty());
}

#[test]
fn axisgrid_draws_numbered_and_lettered_axes() {
    let mut s = Session::new();
    let r = s.execute("axisgrid", &json!({"at": [0, 0], "x": "2*6000", "y": [5000]})).unwrap();
    assert_eq!((r["xAxes"].as_u64(), r["yAxes"].as_u64()), (Some(3), Some(2)));
    let d = s.doc().unwrap();
    assert!(d.layer("AXIS").is_some());
    assert!(d.model.iter().all(|e| e.common.layer == "AXIS"));
    // Axis lines dash-dot, one repeat 3 bubbles long (CENTER's pattern is 2 units).
    assert!(
        d.model
            .iter()
            .filter(|e| matches!(e.kind, EntityKind::Line(_)))
            .all(|e| e.common.linetype == "CENTER" && (e.common.ltscale - 937.5).abs() < 1e-6)
    );
    let mut labels: Vec<String> = texts(&s).into_iter().map(|t| t.2).collect();
    labels.sort();
    assert_eq!(labels, ["1", "2", "3", "A", "B"]);
    // Bubbles 1/8 of the smallest spacing (5000): 625 across; axes run on 625 past the grid.
    let verticals: Vec<_> = lines(&s).into_iter().filter(|(a, b)| a.0 == b.0).collect();
    assert_eq!(verticals.len(), 3);
    assert!(verticals.iter().all(|(a, b)| a.1 == -625.0 && b.1 == 5625.0), "{verticals:?}");
    assert!(texts(&s).iter().any(|t| t.2 == "3" && t.0 == 12000.0 && t.1 == -937.5));
}

#[test]
fn axisgrid_refuses_bad_spacings_and_counts_labels_on() {
    let mut s = Session::new();
    for bad in [json!({"at": [0, 0]}), json!({"at": [0, 0], "x": "abc"}), json!({"at": [0, 0], "x": "0"}), json!({"at": [0, 0], "x": "1000*5"})] {
        assert!(s.execute("axisgrid", &bad).is_err(), "{bad}");
    }
    assert_eq!(spacings("axisgrid", "6000, 2*4500;3000").unwrap(), [6000.0, 4500.0, 4500.0, 3000.0]);
    assert_eq!(axis_label("1", 2), "3");
    assert_eq!(axis_label("A", 25), "Z");
    assert_eq!(axis_label("A", 26), "AA");
    assert_eq!(axis_label("z", 1), "AA");
    assert_eq!(axis_label("K1", 1), "K2");
    assert_eq!(axis_label("Trục", 0), "Trục1");
}

#[test]
fn axisgrid_at_the_command_line() {
    let mut s = Session::new();
    for input in ["AXISGRID", "0,0", "3*4000", ""] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(lines(&s).len(), 4);
    assert!(s.doc().unwrap().model.iter().all(|e| e.common.layer == "AXIS"));
}

#[test]
fn pilenum_numbers_rows_from_the_top_left_to_right() {
    let mut s = Session::new();
    let mut hs = Vec::new();
    for c in [[10.0, 10.0], [5.0, 0.0], [0.0, 10.0], [-5.0, 0.3]] {
        hs.push(handle(&s.execute("circle", &json!({"center": c, "radius": 1})).unwrap()));
    }
    let r = s.execute("pilenum", &json!({"handles": hs, "prefix": "C", "start": 1})).unwrap();
    assert_eq!(r["numbered"], 4);
    let mut got = texts(&s);
    got.sort_by(|a, b| a.2.cmp(&b.2));
    assert_eq!(got, [(0.0, 10.0, "C1".into()), (10.0, 10.0, "C2".into()), (-5.0, 0.3, "C3".into()), (5.0, 0.0, "C4".into())]);
}

#[test]
fn pilenum_leaves_axis_bubbles_alone() {
    let mut s = Session::new();
    s.execute("axisgrid", &json!({"at": [0, 0], "x": "6000", "y": "6000"})).unwrap();
    s.execute("circle", &json!({"center": [3000, 3000], "radius": 300})).unwrap();
    s.cmdline("(setvar \"CLAYER\" \"0\")").unwrap();
    let all: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    let r = s.execute("pilenum", &json!({"handles": all})).unwrap();
    assert_eq!(r["numbered"], 1);
}

#[test]
fn textcount_table_is_written_as_tall_as_the_texts() {
    let mut s = Session::new();
    let hs: Vec<String> = ["A", "B"].iter().map(|v| handle(&s.execute("text", &json!({"at": [0, 0], "text": v, "height": 250})).unwrap())).collect();
    s.execute("textcount", &json!({"handles": hs, "at": [1000, 0]})).unwrap();
    let d = s.doc().unwrap();
    let Some(EntityKind::Table(t)) = d.model.iter().map(|e| &e.kind).find(|k| matches!(k, EntityKind::Table(_))) else { panic!() };
    assert!((t.text_height - 250.0).abs() < 1e-6, "{}", t.text_height);
}

#[test]
fn pilenum_at_the_command_line_with_a_prefix() {
    let mut s = Session::new();
    s.execute("circle", &json!({"center": [0, 0], "radius": 1})).unwrap();
    s.execute("circle", &json!({"center": [10, 0], "radius": 1})).unwrap();
    for input in ["PILENUM", "ALL", "", "P", "P", "5"] {
        s.cmdline(input).unwrap();
    }
    let mut got: Vec<String> = texts(&s).into_iter().map(|t| t.2).collect();
    got.sort();
    assert_eq!(got, ["P5", "P6"]);
}

#[test]
fn hostile_params_never_panic() {
    let mut s = Session::new();
    let junk = [
        json!(null),
        json!({"handles": "x"}),
        json!({"handles": [1e300]}),
        json!({"at": [f64::MAX, 0], "x": [1e308, 1e308], "y": "2*1e308"}),
        json!({"step": 1e300}),
        json!({"from": 5}),
    ];
    for id in ["offset2", "textalign", "textcopy", "textcount", "textinc", "dimreset", "axisgrid", "pilenum"] {
        for p in &junk {
            let _ = s.execute(id, p);
        }
    }
}

#[test]
fn quickalign_lines_objects_up_by_their_centres() {
    let mut s = Session::new();
    let a = s.execute("circle", &json!({"center": [0, 0], "radius": 100})).unwrap()["handle"].as_str().unwrap().to_string();
    let b = s.execute("circle", &json!({"center": [350, 900], "radius": 50})).unwrap()["handle"].as_str().unwrap().to_string();
    let r = s.execute("quickalign", &json!({"handles": [a, b]})).unwrap();
    assert_eq!(r["moved"], 1);
    let xs: Vec<f64> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.center.x),
            _ => None,
        })
        .collect();
    assert_eq!(xs, [0.0, 0.0]);
    let r = s.execute("quickalign", &json!({"handles": [b], "axis": "row", "at": [0, 5]})).unwrap();
    assert_eq!(r["moved"], 1);
    assert!(s.execute("quickalign", &json!({"handles": [b], "axis": "z"})).is_err());
}

#[test]
fn ketcausoft_names_reach_the_same_tools() {
    // Shortcuts, and the names a KetcauSoft menu's (command "…") macros call.
    for (name, id) in [
        ("vtd", "coverslab"),
        ("tamdan", "coverslab"),
        ("vch", "boxculvert"),
        ("conghop", "boxculvert"),
        ("vb", "tankwall"),
        ("lkt", "opening"),
        ("ccd", "elevcopy"),
        ("ctb", "circle2block"),
        ("dvp", "locate"),
        ("at", "lintel"),
        ("pfd", "pilecap"),
        ("sfd", "stripfooting"),
        ("vct", "stairflight"),
        ("ifd", "padfooting"),
        ("dg", "axisgrid"),
        ("tt", "textinc"),
        ("mmt", "textcopy"),
        ("sd", "dimreset"),
        ("ctx", "textalign.column"),
        ("cty", "textalign.row"),
        ("qa", "quickalign"),
        ("tkbl", "count"),
        ("ltp", "join"),
        ("md", "qdim"),
        ("bx", "breakline"),
        ("vd2", "offset2"),
        ("vcc", "plancolumn"),
    ] {
        assert_eq!(crate::cmd::resolve_alias(name), id, "{name}");
    }
    // The LPC apps keep their own names.
    for id in ["vd", "vc", "tkt", "tkd"] {
        assert_eq!(crate::cmd::resolve_alias(id), id);
    }
    let mut s = Session::new();
    for input in ["VTD", "C", "2", "0,0"] {
        s.cmdline(input).unwrap();
    }
    assert!(s.log.iter().any(|l| l.contains("Drew 2 cover slabs")), "{:?}", s.log);
}

#[test]
fn cty_lines_texts_up_in_a_row() {
    let mut s = Session::new();
    let a = s.execute("text", &json!({"at": [0, 0], "text": "A", "height": 100})).unwrap()["handle"].as_str().unwrap().to_string();
    let b = s.execute("text", &json!({"at": [500, 300], "text": "B", "height": 100})).unwrap()["handle"].as_str().unwrap().to_string();
    let r = s.execute("textalign.row", &json!({"handles": [a, b]})).unwrap();
    assert_eq!(r["moved"], 1);
    let ys: Vec<f64> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.insert.y),
            _ => None,
        })
        .collect();
    assert_eq!(ys, [0.0, 0.0]);
    let r = s.execute("textalign.row", &json!(null));
    assert!(r.is_ok() || r.is_err());
}
