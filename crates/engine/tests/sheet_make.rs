//! `sheet.make`: a paper layout with its page setup, a title block (the standard's or a built-in
//! border) and one locked viewport per view at its scale, as one undo step (contract S-C5).

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Entity, EntityKind, Viewport};
use cadcraft_engine::remote::{refusal, with_remote_input};
use serde_json::{Value, json};

/// A metric drawing with a 6000 x 4000 rectangle at the origin.
fn drawing() -> Session {
    let mut s = Session::new();
    s.execute("new", &json!({})).unwrap();
    s.execute("rectang", &json!({"p1": [0, 0], "p2": [6000, 4000]})).unwrap();
    s
}

fn view(x1: f64, y1: f64) -> Value {
    json!({"window": [[0, 0], [x1, y1]], "scale": "1:100"})
}

fn layout_entities(s: &Session, name: &str) -> Vec<Entity> {
    s.doc().unwrap().layout(name).unwrap().entities.iter().map(|e| Entity::clone(e)).collect()
}

fn viewports(s: &Session, name: &str) -> Vec<Viewport> {
    layout_entities(s, name)
        .into_iter()
        .filter_map(|e| match e.kind {
            EntityKind::Viewport(v) if v.id != 1 => Some(v),
            _ => None,
        })
        .collect()
}

fn layouts_named(s: &mut Session, name: &str) -> Vec<Value> {
    let list = s.execute("layout.list", &json!({})).unwrap();
    list.as_array().unwrap().iter().filter(|l| l["name"] == name).cloned().collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn sheet_with_one_view_at_1_100() {
    let mut s = drawing();
    let out = s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": [view(6000.0, 4000.0)]})).unwrap();
    let listed = layouts_named(&mut s, "KT-101");
    assert_eq!(listed.len(), 1);
    let page = &listed[0]["page"];
    assert!(page["paper"].as_str().unwrap().contains("A3"), "{page}");
    assert_eq!(page["landscape"], true);
    let vps = viewports(&s, "KT-101");
    assert_eq!(vps.len(), 1);
    let v = &vps[0];
    assert!(close(v.height / v.view_height, 0.01), "scale {}", v.height / v.view_height);
    assert!(close(v.width, 60.0) && close(v.height, 40.0), "{} x {}", v.width, v.height);
    assert!(v.locked);
    assert_eq!(out["title_block"], Value::Null);
    assert_eq!(out["layout"], "KT-101");
    assert_eq!(out["views"][0]["scale"], "1:100");
    // The built-in border: 10 mm left, 5 mm on the other sides of the 420 x 297 sheet.
    let border = layout_entities(&s, "KT-101").into_iter().any(|e| match e.kind {
        EntityKind::LwPolyline(p) => {
            let xs: Vec<f64> = p.vertices.iter().map(|v| v.p.x).collect();
            let ys: Vec<f64> = p.vertices.iter().map(|v| v.p.y).collect();
            let (x0, x1) = (xs.iter().copied().fold(f64::MAX, f64::min), xs.iter().copied().fold(f64::MIN, f64::max));
            let (y0, y1) = (ys.iter().copied().fold(f64::MAX, f64::min), ys.iter().copied().fold(f64::MIN, f64::max));
            p.closed && close(x0, 10.0) && close(x1, 415.0) && close(y0, 5.0) && close(y1, 292.0)
        }
        _ => false,
    });
    assert!(border, "no built-in border in the layout");
}

#[test]
fn sheet_inserts_the_title_block_with_fields() {
    let mut s = drawing();
    let mut parts = Vec::new();
    for (tag, y) in [("TENBANVE1", 0), ("SOHIEUBANVE", 500)] {
        let h = s.execute("attdef", &json!({"tag": tag, "at": [0, y], "height": 250})).unwrap();
        parts.push(h["handle"].as_str().unwrap().to_string());
    }
    let frame = s.execute("line", &json!({"points": [[0, 0], [42000, 0]]})).unwrap();
    parts.push(frame["handle"].as_str().or_else(|| frame["handles"][0].as_str()).unwrap().to_string());
    s.execute("block", &json!({"name": "FRAME", "base": [0, 0], "handles": parts, "keep": "delete"})).unwrap();
    let out = s
        .execute(
            "sheet.make",
            &json!({
                "name": "KT-101",
                "paper": "A3",
                "title_block": {"block": "FRAME", "scale": 0.01, "at": [0, 0], "attributes": {"TENBANVE1": "MẶT BẰNG", "SOHIEUBANVE": "KT-101"}},
                "views": [view(6000.0, 4000.0)],
            }),
        )
        .unwrap();
    let inserts: Vec<_> = layout_entities(&s, "KT-101")
        .into_iter()
        .filter_map(|e| match e.kind {
            EntityKind::Insert(i) if i.block == "FRAME" => Some((e.handle, i)),
            _ => None,
        })
        .collect();
    assert_eq!(inserts.len(), 1);
    let (h, ins) = &inserts[0];
    assert!(close(ins.scale.x, 0.01) && close(ins.scale.y, 0.01), "{:?}", ins.scale);
    let value = |tag: &str| ins.attribs.iter().find(|a| a.tag == tag).map(|a| a.text.value.clone());
    assert_eq!(value("TENBANVE1").as_deref(), Some("MẶT BẰNG"));
    assert_eq!(value("SOHIEUBANVE").as_deref(), Some("KT-101"));
    assert_eq!(out["title_block"], h.hex());
}

#[test]
fn a_title_block_shows_only_the_values_given() {
    let mut s = drawing();
    let mut parts = Vec::new();
    for (tag, default, y) in [("CLIENT", "OLD CLIENT", 0), ("TITLE", "", 500), ("FIRM", "LPC", 1000)] {
        let h = s.execute("attdef", &json!({"tag": tag, "default": default, "at": [0, y], "height": 250})).unwrap();
        parts.push(h["handle"].as_str().unwrap().to_string());
    }
    let firm = cadcraft_engine::doc::Handle::parse_hex(&parts[2]).unwrap();
    s.doc_mut()
        .unwrap()
        .modify_entity(firm, |e| {
            if let EntityKind::AttDef(a) = &mut e.kind {
                a.constant = true;
            }
        })
        .unwrap();
    s.execute("block", &json!({"name": "FRAME", "base": [0, 0], "handles": parts, "keep": "delete"})).unwrap();
    s.execute(
        "sheet.make",
        &json!({
            "name": "KT-101",
            "paper": "A3",
            "title_block": {"block": "FRAME", "scale": 0.01, "at": [0, 0], "attributes": {"title": "MB"}},
            "views": [view(6000.0, 4000.0)],
        }),
    )
    .unwrap();
    let ins = layout_entities(&s, "KT-101")
        .into_iter()
        .find_map(|e| match e.kind {
            EntityKind::Insert(i) if i.block == "FRAME" => Some(i),
            _ => None,
        })
        .unwrap();
    let value = |tag: &str| ins.attribs.iter().find(|a| a.tag == tag && !a.constant).map(|a| a.text.value.clone());
    assert_eq!(value("CLIENT").as_deref(), Some(""));
    assert_eq!(value("TITLE").as_deref(), Some("MB"));
    // A constant attribute shows its definition's value; the reference holds no copy to clear.
    assert_eq!(value("FIRM"), None);
    let d = s.doc().unwrap();
    let constant = d.block("FRAME").unwrap().entities.iter().find_map(|e| match &e.kind {
        EntityKind::AttDef(a) if a.tag == "FIRM" => Some((a.constant, a.text.value.clone())),
        _ => None,
    });
    assert_eq!(constant, Some((true, "LPC".to_string())));
}

#[test]
fn views_pack_left_to_right() {
    let mut s = drawing();
    s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": [view(6000.0, 4000.0), view(6000.0, 4000.0)]})).unwrap();
    let vps = viewports(&s, "KT-101");
    assert_eq!(vps.len(), 2);
    assert!(close(vps[1].center.x - vps[0].center.x, 70.0), "{} {}", vps[0].center.x, vps[1].center.x);
    let top = |v: &Viewport| v.center.y + v.height / 2.0;
    assert!(close(top(&vps[0]), top(&vps[1])));
}

#[test]
fn views_that_overflow_together_warn() {
    let mut s = drawing();
    let views: Vec<Value> = (0..4).map(|_| view(20000.0, 15000.0)).collect();
    let out = s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": views})).unwrap();
    let codes: Vec<&str> = out["warnings"].as_array().unwrap().iter().filter_map(|w| w["code"].as_str()).collect();
    assert!(codes.contains(&"VIEW_OVERFLOW"), "{out}");
}

/// A 7 x 21 m plan region `A-T1` from the origin, its grid of axes 1, 2 and A to D with bubbles
/// at both ends, and a redline cloud on `PICORE-REDLINE` inside it.
fn tall_region() -> Session {
    let mut s = drawing();
    let ops = json!([
        {"op": "plan", "id": "A-T1", "level": {"id": "T1", "name": "Tầng 1", "elevation": 0, "height": 3600}, "origin": [0, 0], "extent": [[0, 0], [7000, 21000]]},
        {"op": "grid", "xs": [0, 7000], "ys": [0, 7000, 14000, 21000]},
    ]);
    s.execute("arch.apply", &json!({"ops": ops, "scale": "1:100"})).unwrap();
    s.execute("layer.new", &json!({"name": "PICORE-REDLINE"})).unwrap();
    s.execute("revcloud", &json!({"p1": [2000, 9000], "p2": [5000, 12000], "arcLength": 500})).unwrap();
    let cloud = s.doc().unwrap().model.iter().last().unwrap().handle;
    s.doc_mut().unwrap().modify_entity(cloud, |e| e.common.layer = "PICORE-REDLINE".into()).unwrap();
    s
}

fn region_view(scale: &str) -> Value {
    json!({"window": [[0, 0], [7000, 21000]], "scale": scale})
}

#[test]
fn a_region_sheet_shows_its_bubbles_and_title_centred() {
    let mut s = tall_region();
    s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": [region_view("1:100")]})).unwrap();
    let vps = viewports(&s, "KT-101");
    assert_eq!(vps.len(), 1);
    let v = &vps[0];
    assert!(close(v.height / v.view_height, 0.01), "scale {}", v.height / v.view_height);
    let shown = |v: &Viewport| {
        let (w, h) = (v.width / (v.height / v.view_height), v.view_height);
        ([v.view_center.x - w / 2.0, v.view_center.y - h / 2.0], [v.view_center.x + w / 2.0, v.view_center.y + h / 2.0])
    };
    let (lo, hi) = shown(v);
    let d = s.doc().unwrap();
    let mut wanted = cadcraft_engine::geom::Bounds2::EMPTY;
    for e in d.model.iter() {
        let tagged = e.common.xdata.iter().any(|t| t.value == "PICORE_ARCH");
        if tagged {
            wanted = wanted.union(&cadcraft_engine::doc::entity_bounds(d, e, 0));
        }
    }
    assert!(wanted.min.y < -1000.0 && wanted.max.y > 22000.0, "the bubbles lie outside the region: {wanted:?}");
    let eps = 1e-6;
    assert!(lo[0] <= wanted.min.x + eps && lo[1] <= wanted.min.y + eps, "{lo:?} does not cover {wanted:?}");
    assert!(hi[0] >= wanted.max.x - eps && hi[1] >= wanted.max.y - eps, "{hi:?} does not cover {wanted:?}");
    // The built-in border spans x 10..415 and y 5..292 with its 180 x 40 title box in the bottom
    // right corner: the free area beside the box is x 10..235, its centre (122.5, 148.5).
    assert!(close(v.center.x, 122.5) && close(v.center.y, 148.5), "centre [{}, {}]", v.center.x, v.center.y);
}

#[test]
fn a_redline_layer_is_frozen_in_the_viewport() {
    let mut s = tall_region();
    s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": [region_view("1:100")]})).unwrap();
    let d = s.doc().unwrap();
    let cloud = d.model.iter().find(|e| e.common.layer == "PICORE-REDLINE").expect("the redline cloud");
    assert!(cadcraft_engine::cmd::markup_of(d, cloud.handle).is_some(), "the cloud reads as a revision cloud");
    let vps = viewports(&s, "KT-101");
    assert!(vps[0].frozen_layers.iter().any(|l| l == "PICORE-REDLINE"), "{:?}", vps[0].frozen_layers);
    assert!(!vps[0].frozen_layers.iter().any(|l| l == "0"), "{:?}", vps[0].frozen_layers);
}

#[test]
fn a_region_too_large_for_the_sheet_is_refused_with_a_scale_that_fits() {
    let mut s = tall_region();
    let layouts = s.doc().unwrap().layouts.len();
    let err = s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": [region_view("1:50")]})).unwrap_err().to_string();
    assert!(err.contains("SHEET_TOO_SMALL"), "{err}");
    assert!(err.contains("1:100 fits"), "{err}");
    assert_eq!(s.doc().unwrap().layouts.len(), layouts, "nothing was made: {err}");
}

#[test]
fn an_existing_layout_is_refused() {
    let mut s = drawing();
    let p = json!({"name": "KT-101", "paper": "A3", "views": [view(6000.0, 4000.0)]});
    s.execute("sheet.make", &p).unwrap();
    let err = s.execute("sheet.make", &p).unwrap_err().to_string();
    assert!(err.contains("pass replace: true"), "{err}");
    let mut again = p.clone();
    again["replace"] = json!(true);
    s.execute("sheet.make", &again).unwrap();
    assert_eq!(layouts_named(&mut s, "KT-101").len(), 1);
    assert_eq!(viewports(&s, "KT-101").len(), 1);
}

#[test]
fn sheet_make_is_one_undo_step() {
    let mut s = drawing();
    s.execute("sheet.make", &json!({"name": "KT-101", "paper": "A3", "views": [view(6000.0, 4000.0)]})).unwrap();
    s.execute("undo", &json!({})).unwrap();
    assert!(s.doc().unwrap().layout("KT-101").is_none());
    // The rectangle drawn before the sheet is still there: the sheet was exactly one step.
    assert!(s.doc().unwrap().model.iter().any(|e| matches!(e.kind, EntityKind::LwPolyline(_))));
}

#[test]
fn sheet_make_is_allowed_from_pi_core() {
    assert_eq!(refusal("sheet.make", &json!({})), None);
}

#[test]
fn a_failed_sheet_leaves_the_drawing_as_it_was() {
    let mut s = drawing();
    let before = s.state().unwrap().undo.len();
    let layouts = s.doc().unwrap().layouts.len();
    let err = s
        .execute(
            "sheet.make",
            &json!({"name": "KT-101", "paper": "A3", "views": [view(6000.0, 4000.0), {"window": [[0, 0], [0, 4000]], "scale": "1:100"}]}),
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains("view 2: `window` is empty"), "{err}");
    assert_eq!(s.doc().unwrap().layouts.len(), layouts);
    assert_eq!(s.state().unwrap().undo.len(), before);
}

#[test]
fn a_missing_title_block_draws_the_built_in_one() {
    let mut s = drawing();
    let out = s
        .execute(
            "sheet.make",
            &json!({
                "name": "KT-101",
                "paper": "A3",
                "title_block": {"block": "NOPE", "scale": 1, "at": [0, 0]},
                "title_texts": {"title": "MẶT BẰNG", "number": "KT-101", "scale": "1:100"},
                "views": [view(6000.0, 4000.0)],
            }),
        )
        .unwrap();
    assert_eq!(out["title_block"], Value::Null);
    assert_eq!(out["warnings"][0]["code"], "SYMBOL_BUILTIN");
    let texts: Vec<String> = layout_entities(&s, "KT-101")
        .into_iter()
        .filter_map(|e| match e.kind {
            EntityKind::Text(t) => Some(t.value),
            _ => None,
        })
        .collect();
    for wanted in ["MẶT BẰNG", "KT-101", "1:100"] {
        assert!(texts.iter().any(|t| t == wanted), "{wanted} not in {texts:?}");
    }
}

#[test]
fn sheet_make_runs_inside_a_pi_core_request() {
    let mut s = drawing();
    let p = json!({"name": "KT-101", "paper": "A3", "plot_style": "monochrome.ctb", "replace": true, "views": [view(6000.0, 4000.0)]});
    with_remote_input(|| s.execute("sheet.make", &p)).unwrap();
    assert_eq!(viewports(&s, "KT-101").len(), 1);
    assert_eq!(layouts_named(&mut s, "KT-101")[0]["page"]["plotStyleTable"], "monochrome.ctb");
}
