//! Command-line forms that AutoLISP routines drive with `(command …)` — CHANGE, -STYLE,
//! -DIMSTYLE, COLOR and LEADER — give what AutoCAD 2025 gives for the same answers
//! (`docs/master-v2/oracle/cmd`: the scripts and AutoCAD's output). The sequences are the ones
//! the LPC library 0LPC.VLX sends.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{EntityCodec, set_entity_codec};
use serde_json::{Value, json};

fn session() -> Session {
    set_entity_codec(EntityCodec { groups: cadcraft_io::entity_groups, entity: cadcraft_io::entity_from_groups, records: cadcraft_io::entity_records, attrib: cadcraft_io::attrib_from_groups });
    Session::new()
}

fn eval(s: &mut Session, code: &str) -> Value {
    s.execute("lisp", &json!({ "code": code })).unwrap()
}

fn value(s: &mut Session, code: &str) -> String {
    let r = eval(s, code);
    r["value"].as_str().unwrap_or_else(|| panic!("{code}: {r}")).to_string()
}

fn drawing() -> Session {
    let mut s = session();
    eval(
        &mut s,
        r#"(command "_.-layer" "_n" "ketcau-1" "_c" "3" "ketcau-1" "")
           (command "_.line" "0,0" "10,0" "")
           (setq ln (entlast))
           (command "_.circle" "20,0" "5")
           (setq ci (entlast))
           (command "_.text" "30,0" "2.5" "0" "hello")
           (setq tx (entlast))"#,
    );
    s
}

fn group(s: &mut Session, e: &str, code: i32) -> String {
    value(s, &format!("(cdr (assoc {code} (entget {e})))"))
}

#[test]
fn change_properties_sets_each_property_as_autocad_does() {
    let mut s = drawing();
    eval(
        &mut s,
        r#"(command "change" "all" "" "p" "c" "1" "e" "3" "la" "ketcau-1" "lt" "continuous" "s" "2" "lw" "0.35" "t" "1.5" "tr" "40" "")"#,
    );
    // AutoCAD: (8 . "ketcau-1") (62 . 1) (6 . "Continuous") (48 . 2.0) (370 . 35) (39 . 1.5)
    // (10 0.0 0.0 3.0) (11 10.0 0.0 3.0).
    assert_eq!(group(&mut s, "ln", 8), "\"ketcau-1\"");
    assert_eq!(group(&mut s, "ln", 62), "1");
    assert_eq!(group(&mut s, "ln", 6), "\"Continuous\"");
    assert_eq!(group(&mut s, "ln", 48), "2.0");
    assert_eq!(group(&mut s, "ln", 370), "35");
    assert_eq!(group(&mut s, "ln", 39), "1.5");
    assert_eq!(group(&mut s, "ln", 10), "(0.0 0.0 3.0)");
    assert_eq!(group(&mut s, "ln", 11), "(10.0 0.0 3.0)");
    assert_eq!(group(&mut s, "ci", 8), "\"ketcau-1\"");
    assert_eq!(group(&mut s, "tx", 62), "1");
    assert!(s.current_prompt().is_none(), "the command ended: {:?}", s.current_prompt());
}

#[test]
fn change_as_the_lpc_routines_send_it() {
    let mut s = drawing();
    eval(&mut s, r#"(command "change" (ssget "x" '((0 . "LINE"))) "" "P" "LA" "ketcau-1" "")"#);
    assert_eq!(group(&mut s, "ln", 8), "\"ketcau-1\"");
    assert_eq!(group(&mut s, "ci", 8), "\"0\"");
    // `_change ALL _R ss "" _P _LA 0 ""`: everything but the set.
    eval(&mut s, r#"(command "_change" "ALL" "_R" (ssadd ln) "" "_P" "_LA" "0" "")"#);
    eval(&mut s, r#"(command "_change" "ALL" "" "_P" "_LA" "ketcau-1" "")"#);
    eval(&mut s, r#"(command "_change" "ALL" "_R" (ssadd ln) "" "_P" "_LA" "0" "")"#);
    assert_eq!(group(&mut s, "ln", 8), "\"ketcau-1\"");
    assert_eq!(group(&mut s, "ci", 8), "\"0\"");
    assert_eq!(group(&mut s, "tx", 8), "\"0\"");
    // A layer that doesn't exist is refused and asked again; Enter then keeps the layer.
    eval(&mut s, r#"(command "change" ln "" "P" "LA" "nosuch" "" "")"#);
    assert_eq!(group(&mut s, "ln", 8), "\"ketcau-1\"");
    assert!(s.log.iter().any(|l| l.contains("Cannot find layer \"nosuch\"")), "{:?}", &s.log[s.log.len().saturating_sub(8)..]);
    assert!(s.current_prompt().is_none());
}

#[test]
fn change_point_moves_line_ends_and_edits_text_and_circles() {
    let mut s = drawing();
    eval(&mut s, r#"(command "_.line" "0,5" "10,5" "") (setq ln2 (entlast))"#);
    // AutoCAD: each line's nearer end moves to 12,3; the text and the circle ignore the point
    // and ask (all Enter here but the new text), newest first as ALL lists them (`oracle/cmd/c`):
    // the text (point, style, height and rotation: Enter; new text), then the circle (radius).
    eval(&mut s, r#"(command "change" "all" "" "12,3" "" "" "" "" "world" "")"#);
    assert!(s.current_prompt().is_none(), "{:?} {:?}", s.current_prompt().map(|p| p.message), &s.log[s.log.len().saturating_sub(12)..]);
    assert_eq!(group(&mut s, "ln", 10), "(0.0 0.0 0.0)");
    assert_eq!(group(&mut s, "ln", 11), "(12.0 3.0 0.0)");
    assert_eq!(group(&mut s, "ln2", 10), "(0.0 5.0 0.0)");
    assert_eq!(group(&mut s, "ln2", 11), "(12.0 3.0 0.0)");
    assert_eq!(group(&mut s, "ci", 40), "5.0");
    assert_eq!(group(&mut s, "tx", 1), "\"world\"");
    assert!(s.log.iter().any(|l| l == "Change point ignored"));
    // One text, no change point: new insertion point, height, rotation and text.
    eval(&mut s, r#"(command "change" tx "" "" "40,10" "" "3" "45" "hi")"#);
    assert_eq!(group(&mut s, "tx", 10), "(40.0 10.0 0.0)");
    assert_eq!(group(&mut s, "tx", 40), "3.0");
    assert_eq!(value(&mut s, "(rtos (cdr (assoc 50 (entget tx))) 2 6)"), "\"0.785398\"");
    assert_eq!(group(&mut s, "tx", 1), "\"hi\"");
    // One circle and a change point: the circle passes through it (AutoCAD: radius 8).
    eval(&mut s, r#"(command "change" ci "" "20,8")"#);
    assert_eq!(group(&mut s, "ci", 40), "8.0");
    assert!(s.current_prompt().is_none());
}

#[test]
fn dash_style_asks_vertical_only_for_shx_fonts() {
    let mut s = session();
    // 0LPC: (command "-Style" "ketcau-1" "" 500 "" "" "" "" "")
    eval(&mut s, r#"(command "-Style" "ketcau-1" "" 500 "" "" "" "" "")"#);
    assert!(s.current_prompt().is_none(), "{:?}", s.current_prompt().map(|p| p.message));
    // AutoCAD: ((0 . "STYLE") (2 . "abc") (70 . 0) (40 . 500.0) (41 . 1.0) (50 . 0.0) (71 . 0) (3 . "txt.shx") …)
    assert_eq!(value(&mut s, r#"(cdr (assoc 3 (tblsearch "style" "ketcau-1")))"#), "\"txt.shx\"");
    assert_eq!(value(&mut s, r#"(cdr (assoc 40 (tblsearch "style" "ketcau-1")))"#), "500.0");
    assert_eq!(value(&mut s, r#"(getvar "textstyle")"#), "\"ketcau-1\"");
    assert!(s.log.iter().any(|l| l == "New style."));
    assert!(s.log.iter().any(|l| l == "\"ketcau-1\" is now the current text style."));
    // A TrueType font: no Vertical? prompt, so five answers after the height.
    eval(&mut s, r#"(command "-style" "def" "arial.ttf" "0" "" "" "" "")"#);
    assert!(s.current_prompt().is_none());
    assert_eq!(value(&mut s, r#"(cdr (assoc 3 (tblsearch "style" "def")))"#), "\"arial.ttf\"");
    // An existing style keeps what it has for each Enter.
    eval(&mut s, r#"(command "-style" "ketcau-1" "" "" "" "" "" "" "")"#);
    assert!(s.log.iter().any(|l| l == "Existing style."));
    assert_eq!(value(&mut s, r#"(cdr (assoc 40 (tblsearch "style" "ketcau-1")))"#), "500.0");
}

#[test]
fn dash_dimstyle_saves_and_restores() {
    let mut s = session();
    eval(&mut s, r#"(command "-dimstyle" "s" "dimabc")"#);
    assert_eq!(value(&mut s, r#"(getvar "dimstyle")"#), "\"dimabc\"");
    // 0LPC: (command "-dimstyle" "" "ketcau-1"): Restore is the default.
    eval(&mut s, r#"(command "-dimstyle" "" "standard")"#);
    assert_eq!(value(&mut s, r#"(getvar "dimstyle")"#), "\"Standard\"");
    eval(&mut s, r#"(command "-dimstyle" "" "dimabc")"#);
    assert_eq!(value(&mut s, r#"(getvar "dimstyle")"#), "\"dimabc\"");
    assert!(s.log.iter().any(|l| l == "Current dimension style: dimabc   Annotative: No"));
    eval(&mut s, r#"(command "-dimstyle" "" "nosuch")"#);
    assert!(s.log.iter().any(|l| l == "Unknown dimension style."));
    assert_eq!(value(&mut s, r#"(getvar "dimstyle")"#), "\"dimabc\"");
    assert!(s.current_prompt().is_none());
}

#[test]
fn color_at_the_command_line() {
    let mut s = session();
    eval(&mut s, r#"(command "_color" 2)"#);
    assert_eq!(value(&mut s, r#"(getvar "cecolor")"#), "\"2\"");
    eval(&mut s, r#"(command "color" "t" "10,20,30")"#);
    assert_eq!(value(&mut s, r#"(getvar "cecolor")"#), "\"RGB:10,20,30\"");
    eval(&mut s, r#"(command "color" "bylayer")"#);
    assert_eq!(value(&mut s, r#"(getvar "cecolor")"#), "\"BYLAYER\"");
    eval(&mut s, r#"(command "color" "red")"#);
    assert_eq!(value(&mut s, r#"(getvar "cecolor")"#), "\"1\"");
    s.start("color").unwrap();
    assert_eq!(s.current_prompt().map(|p| p.display()).as_deref(), Some("Enter default object color or [Truecolor/COlorbook] <1 (red)>:"));
    s.cancel();
}

#[test]
fn leader_annotations() {
    let mut s = session();
    // None: a leader alone (AutoCAD: LEADER with vertices 0,0 10,10 20,10).
    eval(&mut s, r#"(command "_leader" "0,0" "10,10" "20,10" "" "" "_N" "")"#);
    assert_eq!(value(&mut s, r#"(cdr (assoc 0 (entget (entlast))))"#), "\"LEADER\"");
    assert_eq!(value(&mut s, r#"(length (vl-remove-if-not '(lambda (g) (= (car g) 10)) (entget (entlast))))"#), "3");
    // Lines of text: an MTEXT at the end, DIMGAP to the right, middle-left attached.
    eval(&mut s, r#"(command "leader" "0,0" "10,10" "" "line1" "line2" "")"#);
    assert_eq!(value(&mut s, r#"(cdr (assoc 0 (entget (entlast))))"#), "\"MTEXT\"");
    assert_eq!(value(&mut s, r#"(cdr (assoc 1 (entget (entlast))))"#), r#""\\A1;line1\\Pline2""#);
    assert_eq!(value(&mut s, r#"(cdr (assoc 10 (entget (entlast))))"#), "(10.09 10.0 0.0)");
    assert_eq!(value(&mut s, r#"(cdr (assoc 71 (entget (entlast))))"#), "4");
    // Block: INSERT's prompts, then the attribute values (0LPC: "_B" name pt 1 1 0 value "" …).
    eval(
        &mut s,
        r#"(command "_.-block" "bka" "0,0"
             (entmakex '((0 . "ATTDEF") (10 0.0 0.0 0.0) (40 . 1.0) (1 . "d") (3 . "Tag?") (2 . "T1") (70 . 0)))
             (entmakex '((0 . "ATTDEF") (10 0.0 -2.0 0.0) (40 . 1.0) (1 . "d2") (3 . "Tag2?") (2 . "T2") (70 . 0)))
             "")"#,
    );
    eval(&mut s, r#"(command "_leader" "0,0" "10,10" "20,10" "" "" "_B" "bka" "30,30" 1 1 0 "v1" "")"#);
    assert!(s.current_prompt().is_none(), "{:?} {:?}", s.current_prompt().map(|p| p.message), &s.log[s.log.len().saturating_sub(12)..]);
    assert_eq!(value(&mut s, r#"(cdr (assoc 0 (entget (entlast))))"#), "\"INSERT\"");
    assert_eq!(value(&mut s, r#"(cdr (assoc 10 (entget (entlast))))"#), "(30.0 30.0 0.0)");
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
    assert_eq!(values, ["v1", "d2"]);
    // Copy: the text, as multiline text, at the end of the leader (AutoCAD: MTEXT "note" at
    // 20.09,10, height 2.5, middle-left).
    eval(&mut s, r#"(command "_.text" "50,50" "2.5" "0" "note") (setq nt (entlast))"#);
    eval(&mut s, r#"(command "_leader" "0,0" "10,10" "20,10" "" "" "_C" nt)"#);
    assert_eq!(value(&mut s, r#"(cdr (assoc 1 (entget (entlast))))"#), "\"note\"");
    assert_eq!(value(&mut s, r#"(cdr (assoc 0 (entget (entlast))))"#), "\"MTEXT\"");
    assert_eq!(value(&mut s, r#"(cdr (assoc 10 (entget (entlast))))"#), "(20.09 10.0 0.0)");
    assert_eq!(value(&mut s, r#"(cdr (assoc 40 (entget (entlast))))"#), "2.5");
}
