//! `standard.apply`: a drafting standard's layers, linetypes, text and dimension styles and
//! annotation scale added to a drawing, keeping what the drawing already has (contract S-C1).

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, set_io};
use cadcraft_engine::doc::color::Color;
use cadcraft_engine::doc::dynblock::dynamic_block;
use cadcraft_engine::doc::{EntityKind, Lineweight};
use cadcraft_engine::remote::with_remote_input;
use serde_json::{Value, json};

fn metric() -> Session {
    let mut s = Session::new();
    s.execute("new", &json!({})).unwrap();
    s
}

fn install_real_io() {
    set_io(IoHooks {
        read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
    });
}

fn handle(v: &Value) -> String {
    v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap().to_string()
}

/// A library drawing: layer `SYM` (colour 3), block `INNER` (a circle on `SYM`), block `TAG` (a
/// line, an `INSERT` of `INNER` and an ATTDEF `MARK`), block `OTHER`, and one model line.
fn library_session() -> Session {
    install_real_io();
    let mut s = metric();
    s.execute("layer.new", &json!({"name": "SYM", "color": 3, "current": true})).unwrap();
    let circle = handle(&s.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap());
    s.execute("layer.current", &json!({"name": "0"})).unwrap();
    s.execute("block", &json!({"name": "INNER", "base": [0, 0], "handles": [circle], "keep": "delete"})).unwrap();
    let line = handle(&s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap());
    let inner = handle(&s.execute("insert", &json!({"name": "INNER", "at": [20, 0]})).unwrap());
    let mark = handle(&s.execute("attdef", &json!({"tag": "MARK", "at": [0, 5], "height": 2.5})).unwrap());
    s.execute("block", &json!({"name": "TAG", "base": [0, 0], "handles": [line, inner, mark], "keep": "delete"})).unwrap();
    let other = handle(&s.execute("line", &json!({"points": [[0, 0], [0, 10]]})).unwrap());
    s.execute("block", &json!({"name": "OTHER", "base": [0, 0], "handles": [other], "keep": "delete"})).unwrap();
    s.execute("line", &json!({"points": [[100, 100], [200, 100]]})).unwrap();
    s
}

fn dwg_data(s: &mut Session) -> String {
    s.execute("document.bytes", &json!({"format": "dwg"})).unwrap()["data"].as_str().unwrap().to_string()
}

fn library_dwg() -> String {
    dwg_data(&mut library_session())
}

fn apply_library(s: &mut Session, blocks: Value, data: &str) -> Value {
    apply(s, json!({"id": "t", "blocks": blocks, "library": [{"name": "lib.dwg", "data": data}]}))
}

fn added_blocks(out: &Value) -> Vec<String> {
    out["added"]["blocks"].as_array().unwrap().iter().map(|b| b.as_str().unwrap().to_string()).collect()
}

fn apply(s: &mut Session, p: Value) -> Value {
    s.execute("standard.apply", &p).unwrap()
}

fn undo_len(s: &Session) -> usize {
    s.state().unwrap().undo.len()
}

fn getvar(s: &mut Session, name: &str) -> Value {
    s.execute("getvar", &json!({"name": name})).unwrap()["value"].clone()
}

#[test]
fn adds_missing_layers_with_linetype_and_lineweight() {
    let mut s = metric();
    let out = apply(
        &mut s,
        json!({"id": "t", "layers": [{"name": "A-GRID", "color": 8, "linetype": "CENTER", "lineweight": 0.15, "description": "Lưới trục"}]}),
    );
    let d = s.doc().unwrap();
    let layer = d.layer("A-GRID").expect("layer A-GRID");
    assert_eq!(layer.color, Color::Index(8));
    assert_eq!(layer.linetype, "CENTER");
    assert_eq!(layer.lineweight, Lineweight::Mm100(15));
    assert!(layer.plot);
    assert_eq!(layer.description, "Lưới trục");
    assert_eq!(out["added"]["layers"], json!(["A-GRID"]));
    assert_eq!(out["changed"], json!(true));
    assert_eq!(out["standard"], json!("t"));
    assert!(d.linetype("CENTER").is_some());
}

#[test]
fn keeps_an_existing_layer_and_reports_differences() {
    let mut s = metric();
    s.execute("layer.new", &json!({"name": "a-wall", "color": "white"})).unwrap();
    let default = s.doc().unwrap().layer("a-wall").unwrap().lineweight.name();
    let out = apply(&mut s, json!({"id": "t", "layers": [{"name": "A-WALL", "color": 1, "lineweight": 0.35}]}));
    let layer = s.doc().unwrap().layer("A-WALL").unwrap();
    assert_eq!(layer.color, Color::Index(7));
    assert_eq!(layer.name, "a-wall");
    assert_eq!(out["differs"][0], json!({"layer": "a-wall", "color": [7, 1], "lineweight": [default, 0.35]}));
    assert_eq!(out["added"]["layers"], json!([]));
}

#[test]
fn adds_text_and_dim_styles() {
    let mut s = metric();
    let out = apply(
        &mut s,
        json!({
            "id": "t",
            "text_styles": [{"name": "VTK_Arial", "font": "arial.ttf", "width_factor": 0.8}],
            "dim_styles": [{"name": "A-2.5-DIM100", "variables": {"DIMSCALE": 100, "DIMTXT": 2.5, "DIMDEC": 0}}],
        }),
    );
    assert_eq!(out["added"]["text_styles"], json!(["VTK_Arial"]));
    assert_eq!(out["added"]["dim_styles"], json!(["A-2.5-DIM100"]));
    let dims = s.execute("dimstyle.list", &json!({"name": "A-2.5-DIM100"})).unwrap();
    assert_eq!(dims["variables"]["DIMSCALE"].as_f64(), Some(100.0));
    assert_eq!(dims["variables"]["DIMTXT"].as_f64(), Some(2.5));
    let styles = s.execute("style.list", &json!({})).unwrap();
    let style = styles["styles"].as_array().unwrap().iter().find(|t| t["name"] == "VTK_Arial").expect("style VTK_Arial");
    assert_eq!(style["widthFactor"].as_f64(), Some(0.8));
}

#[test]
fn a_second_call_changes_nothing() {
    let mut s = metric();
    let p = json!({
        "id": "t",
        "layers": [{"name": "A-GRID", "color": 8, "linetype": "CENTER", "lineweight": 0.15}],
        "text_styles": [{"name": "VTK_Arial", "font": "arial.ttf"}],
        "dim_styles": [{"name": "A-2.5-DIM100", "variables": {"DIMSCALE": 100}}],
        "scale": "1:100",
    });
    let first = apply(&mut s, p.clone());
    assert_eq!(first["changed"], json!(true));
    let steps = undo_len(&s);
    let second = apply(&mut s, p);
    assert_eq!(second["changed"], json!(false));
    for key in ["layers", "linetypes", "text_styles", "dim_styles", "blocks"] {
        assert_eq!(second["added"][key], json!([]), "{key}");
    }
    assert_eq!(undo_len(&s), steps);
}

#[test]
fn unknown_linetype_is_continuous_with_a_warning() {
    let mut s = metric();
    let out = apply(&mut s, json!({"id": "t", "layers": [{"name": "X", "color": 3, "linetype": "NOPE"}]}));
    assert_eq!(s.doc().unwrap().layer("X").unwrap().linetype, "Continuous");
    assert_eq!(out["warnings"][0]["code"], json!("LINETYPE_UNKNOWN"));
}

#[test]
fn scale_sets_cannoscale_only_from_1_1() {
    let mut s = metric();
    apply(&mut s, json!({"id": "t", "scale": "1:100"}));
    assert_eq!(getvar(&mut s, "CANNOSCALE"), json!("1:100"));
    s.execute("setvar", &json!({"name": "CANNOSCALE", "value": "1:50"})).unwrap();
    let out = apply(&mut s, json!({"id": "t", "scale": "1:100"}));
    assert_eq!(getvar(&mut s, "CANNOSCALE"), json!("1:50"));
    assert_eq!(out["scale"], json!("1:50"));
}

#[test]
fn missing_blocks_are_listed() {
    let mut s = metric();
    let out = apply(&mut s, json!({"id": "t", "blocks": ["NOPE"]}));
    assert_eq!(out["missing_blocks"], json!(["NOPE"]));
}

#[test]
fn standard_apply_is_allowed_from_pi_core() {
    assert_eq!(cadcraft_engine::remote::refusal("standard.apply", &json!({})), None);
}

#[test]
fn bad_scale_is_refused() {
    let mut s = metric();
    let err = s.execute("standard.apply", &json!({"id": "t", "scale": "100"})).unwrap_err().to_string();
    assert!(err.contains("`scale` must be \"1:N\""), "{err}");
}

#[test]
fn copies_a_block_and_what_it_nests() {
    let data = library_dwg();
    let mut s = metric();
    let out = apply_library(&mut s, json!(["TAG"]), &data);
    let d = s.doc().unwrap();
    assert!(d.block("TAG").is_some() && d.block("INNER").is_some());
    assert!(d.layer("SYM").is_some());
    let added = added_blocks(&out);
    assert!(added.contains(&"TAG".to_string()) && added.contains(&"INNER".to_string()), "{out}");
    assert_eq!(out["missing_blocks"], json!([]));
    assert_eq!(out["changed"], json!(true));
    assert!(d.model.is_empty());
}

#[test]
fn never_copies_model_space_or_other_blocks() {
    let data = library_dwg();
    let mut s = metric();
    apply_library(&mut s, json!(["TAG"]), &data);
    assert!(s.doc().unwrap().block("OTHER").is_none());
    assert!(s.doc().unwrap().model.is_empty());
}

#[test]
fn an_existing_block_is_kept() {
    let data = library_dwg();
    let mut s = metric();
    let circle = handle(&s.execute("circle", &json!({"center": [0, 0], "radius": 1})).unwrap());
    s.execute("block", &json!({"name": "TAG", "base": [0, 0], "handles": [circle], "keep": "delete"})).unwrap();
    let out = apply_library(&mut s, json!(["TAG"]), &data);
    let tag = s.doc().unwrap().block("TAG").unwrap().clone();
    let kinds: Vec<_> = tag.entities.iter().map(|e| matches!(e.kind, EntityKind::Circle(_))).collect();
    assert_eq!(kinds, [true]);
    assert!(!added_blocks(&out).contains(&"TAG".to_string()), "{out}");
}

#[test]
fn a_name_in_no_library_stays_missing() {
    let data = library_dwg();
    let mut s = metric();
    let out = apply_library(&mut s, json!(["TAG", "NOPE"]), &data);
    assert_eq!(out["missing_blocks"], json!(["NOPE"]));
}

#[test]
fn attributes_survive() {
    let data = library_dwg();
    let mut s = metric();
    apply_library(&mut s, json!(["TAG"]), &data);
    let r = handle(&s.execute("insert", &json!({"name": "TAG", "at": [0, 0], "attribs": {"MARK": "D1"}})).unwrap());
    let d = s.doc().unwrap();
    let h = cadcraft_engine::doc::Handle::parse_hex(&r).unwrap();
    let Some(EntityKind::Insert(i)) = d.entity(h).map(|e| &e.kind) else { panic!("not a reference") };
    let mark = i.attribs.iter().find(|a| a.tag == "MARK").expect("attribute MARK");
    assert_eq!(mark.text.value, "D1");
}

#[test]
fn library_is_allowed_from_pi_core_and_reads_no_path() {
    let data = library_dwg();
    let mut s = metric();
    let p = json!({"id": "t", "blocks": ["TAG"], "library": [{"name": "lib.dwg", "data": data}]});
    let out = with_remote_input(|| s.execute("standard.apply", &p)).unwrap();
    assert!(added_blocks(&out).contains(&"TAG".to_string()), "{out}");
}

#[test]
fn too_many_library_files_are_refused() {
    let mut s = metric();
    let file = json!({"name": "lib.dwg", "data": ""});
    let p = json!({"id": "t", "blocks": ["TAG"], "library": [file, file, file, file, file]});
    let err = s.execute("standard.apply", &p).unwrap_err().to_string();
    assert!(err.contains("holds more than 4 files"), "{err}");
}

#[test]
fn a_dynamic_block_stays_dynamic() {
    let mut lib = library_session();
    lib.execute("bedit", &json!({"name": "TAG"})).unwrap();
    lib.execute("bparameter", &json!({"type": "point", "at": [0, 0]})).unwrap();
    lib.execute("bclose", &json!({"save": true})).unwrap();
    assert!(dynamic_block(lib.doc().unwrap(), "TAG").is_some());
    let data = dwg_data(&mut lib);
    let mut s = metric();
    apply_library(&mut s, json!(["TAG"]), &data);
    assert!(dynamic_block(s.doc().unwrap(), "TAG").is_some());
}
