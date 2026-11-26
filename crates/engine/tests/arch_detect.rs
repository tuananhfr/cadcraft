//! `drawing.detect`: the walls and wall outlines of a drawing `arch.apply` did not draw.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::doc::geom::{PolyVertex, Vec2, Vec3};
use cadcraft_engine::doc::{Arc as ArcKind, Attrib, Block, Common, Entity, EntityKind, Handle, Insert, Line, LwPolyline, Space, Text, TextStyle};
use serde_json::{Value, json};

mod common;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

fn put(s: &mut Session, layer: &str, k: EntityKind) -> Handle {
    let common = Common { layer: layer.into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, k).unwrap()
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> EntityKind {
    EntityKind::Line(Line { a: Vec3::new(x0, y0, 0.0), b: Vec3::new(x1, y1, 0.0) })
}

fn outline(pts: &[[f64; 2]]) -> EntityKind {
    let vertices = pts.iter().map(|&[x, y]| PolyVertex::with_bulge(Vec2::new(x, y), 0.0)).collect();
    EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false })
}

fn detect(s: &mut Session, p: Value) -> Value {
    s.execute("drawing.detect", &p).unwrap()
}

fn list<'a>(out: &'a Value, key: &str) -> &'a Vec<Value> {
    out[key].as_array().unwrap_or_else(|| panic!("no `{key}` in {out}"))
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < 1e-6)
}

fn path_is(wall: &Value, want: [[f64; 2]; 2]) {
    let path = wall["path"].as_array().unwrap();
    assert_eq!(path.len(), 2, "{wall}");
    for (p, w) in path.iter().zip(want) {
        assert!(near(&p[0], w[0]) && near(&p[1], w[1]), "path {} is not {want:?}", wall["path"]);
    }
}

#[test]
fn wall_layers_are_found_by_name() {
    let mut s = metric();
    for layer in ["LPC Tuong", "A-WALL", "4-TUONG", "MODEL TƯỜNG GẠCH", "A-WALL-PATT", "A-ANNO"] {
        put(&mut s, layer, line(0.0, 0.0, 100.0, 0.0));
    }
    let out = detect(&mut s, json!({}));
    assert_eq!(out["wallLayers"], json!(["4-TUONG", "A-WALL", "LPC Tuong", "MODEL TƯỜNG GẠCH"]));
}

#[test]
fn a_rectangle_outline_is_a_wall_piece() {
    let mut s = metric();
    let h = put(&mut s, "A-WALL", outline(&[[435882.0, 27375.0], [440742.0, 27375.0], [440742.0, 27485.0], [435882.0, 27485.0]]));
    let out = detect(&mut s, json!({}));
    let walls = list(&out, "walls");
    assert_eq!(walls.len(), 1, "{out}");
    assert_eq!(walls[0]["source"], "rect");
    assert!(near(&walls[0]["thickness"], 110.0), "{}", walls[0]);
    path_is(&walls[0], [[435882.0, 27430.0], [440742.0, 27430.0]]);
    assert_eq!(walls[0]["handles"], json!([h.hex()]));
}

#[test]
fn two_parallel_lines_are_a_wall_piece() {
    let mut s = metric();
    put(&mut s, "LPC Tuong", line(0.0, 0.0, 5000.0, 0.0));
    put(&mut s, "LPC Tuong", line(0.0, 220.0, 5000.0, 220.0));
    let out = detect(&mut s, json!({}));
    let walls = list(&out, "walls");
    assert_eq!(walls.len(), 1, "{out}");
    assert_eq!(walls[0]["source"], "pair");
    assert!(near(&walls[0]["thickness"], 220.0), "{}", walls[0]);
    path_is(&walls[0], [[0.0, 110.0], [5000.0, 110.0]]);
}

#[test]
fn a_door_frame_is_not_a_wall() {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[0.0, 0.0], [60.0, 0.0], [60.0, 100.0], [0.0, 100.0]]));
    let out = detect(&mut s, json!({}));
    assert!(list(&out, "walls").is_empty(), "{out}");
    assert!(list(&out, "masses").is_empty(), "{out}");
}

#[test]
fn an_odd_outline_is_a_mass() {
    let mut s = metric();
    let u = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [700.0, 1000.0], [700.0, 300.0], [300.0, 300.0], [300.0, 1000.0], [0.0, 1000.0]];
    let h = put(&mut s, "A-WALL", outline(&u));
    let out = detect(&mut s, json!({}));
    assert!(list(&out, "walls").is_empty(), "{out}");
    let masses = list(&out, "masses");
    assert_eq!(masses.len(), 1, "{out}");
    assert!(near(&masses[0]["area"], 0.72), "{}", masses[0]);
    assert_eq!(masses[0]["layer"], "A-WALL");
    assert_eq!(masses[0]["handles"], json!([h.hex()]));
}

#[test]
fn three_parallel_lines_pair_neighbours_only() {
    let mut s = metric();
    for y in [0.0, 110.0, 330.0] {
        put(&mut s, "A-WALL", line(0.0, y, 5000.0, y));
    }
    let out = detect(&mut s, json!({}));
    let walls = list(&out, "walls");
    assert_eq!(walls.len(), 2, "{out}");
    assert!(near(&walls[0]["thickness"], 110.0) && near(&walls[1]["thickness"], 220.0), "{out}");
}

#[test]
fn layers_override_the_names() {
    let mut s = metric();
    put(&mut s, "XYZ", line(0.0, 0.0, 5000.0, 0.0));
    put(&mut s, "XYZ", line(0.0, 200.0, 5000.0, 200.0));
    assert!(list(&detect(&mut s, json!({})), "walls").is_empty());
    let out = detect(&mut s, json!({"layers": ["XYZ"]}));
    assert_eq!(list(&out, "walls").len(), 1, "{out}");
    assert_eq!(out["wallLayers"], json!(["XYZ"]));
}

#[test]
fn detect_does_not_change_the_drawing() {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[0.0, 0.0], [5000.0, 0.0], [5000.0, 110.0], [0.0, 110.0]]));
    put(&mut s, "A-WALL", line(0.0, 1000.0, 5000.0, 1000.0));
    put(&mut s, "A-WALL", line(0.0, 1220.0, 5000.0, 1220.0));
    let (doc, undo) = (s.doc().unwrap().clone(), s.state().unwrap().undo.len());
    detect(&mut s, json!({"blocks": true}));
    assert_eq!(s.state().unwrap().undo.len(), undo);
    assert!(*s.doc().unwrap() == doc, "the drawing changed");
}

/// The two MR.TRUNG wall outlines on `A-WALL`, 110 thick, with an 800 doorway between them.
fn doorway(second_from: f64) -> Session {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[435882.0, 27375.0], [440742.0, 27375.0], [440742.0, 27485.0], [435882.0, 27485.0]]));
    let to = second_from + 3200.0;
    put(&mut s, "A-WALL", outline(&[[second_from, 27375.0], [to, 27375.0], [to, 27485.0], [second_from, 27485.0]]));
    s
}

/// A quarter door swing of `radius` hinged at `(x, y)`.
fn swing(x: f64, y: f64, radius: f64) -> EntityKind {
    EntityKind::Arc(ArcKind { center: Vec3::new(x, y, 0.0), radius, start: 0.0, end: FRAC_PI_2 })
}

fn insert_at(block: &str, x: f64, y: f64) -> EntityKind {
    EntityKind::Insert(Insert { clip: None,
        block: block.into(),
        insert: Vec3::new(x, y, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
    })
}

fn block(s: &mut Session, name: &str, layer: &str, kind: EntityKind) {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new(name);
    d.ensure_layer(layer);
    let handle = d.new_handle();
    b.entities.push(Entity { handle, common: Common { layer: layer.into(), ..Common::default() }, kind });
    d.blocks.insert(name.into(), Arc::new(b));
}

fn only_wall(out: &Value) -> &Value {
    let walls = list(out, "walls");
    assert_eq!(walls.len(), 1, "{out}");
    &walls[0]
}

fn hint(out: &Value) -> &Value {
    let gaps = only_wall(out)["gaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{out}");
    &gaps[0]["hint"]
}

#[test]
fn collinear_pieces_merge_across_a_doorway() {
    let mut s = doorway(441542.0);
    let out = detect(&mut s, json!({}));
    let wall = only_wall(&out);
    path_is(wall, [[435882.0, 27430.0], [444742.0, 27430.0]]);
    assert_eq!(wall["gaps"], json!([{"at": [441142.0, 27430.0], "width": 800.0, "hint": "open"}]), "{wall}");
}

#[test]
fn a_door_block_in_the_gap_hints_door() {
    let mut s = doorway(441542.0);
    block(&mut s, "DOOR", "A-DOOR", swing(0.0, 0.0, 800.0));
    put(&mut s, "A-DOOR", insert_at("DOOR", 440742.0, 27485.0));
    assert_eq!(hint(&detect(&mut s, json!({}))), "door");
}

#[test]
fn an_arc_in_the_gap_hints_door() {
    let mut s = doorway(441542.0);
    put(&mut s, "A-DOOR", swing(440742.0, 27485.0, 780.0));
    assert_eq!(hint(&detect(&mut s, json!({}))), "door");
}

#[test]
fn two_lines_in_the_gap_hint_window() {
    let mut s = doorway(441542.0);
    put(&mut s, "A-WIN", line(440742.0, 27420.0, 441542.0, 27420.0));
    put(&mut s, "A-WIN", line(440742.0, 27440.0, 441542.0, 27440.0));
    assert_eq!(hint(&detect(&mut s, json!({}))), "window");
}

#[test]
fn gaps_over_3000_split_walls() {
    let mut s = doorway(443800.0);
    let out = detect(&mut s, json!({}));
    assert_eq!(list(&out, "walls").len(), 2, "{out}");
}

#[test]
fn different_thicknesses_do_not_merge() {
    let mut s = metric();
    put(&mut s, "A-WALL", outline(&[[0.0, -55.0], [3000.0, -55.0], [3000.0, 55.0], [0.0, 55.0]]));
    put(&mut s, "A-WALL", outline(&[[3500.0, -110.0], [6500.0, -110.0], [6500.0, 110.0], [3500.0, 110.0]]));
    let out = detect(&mut s, json!({}));
    assert_eq!(list(&out, "walls").len(), 2, "{out}");
}

#[test]
fn tagged_walls_are_listed_as_arch() {
    let mut s = metric();
    s.execute("arch.apply", &json!({"ops": [{"op": "wall", "path": [[0, 0], [5000, 0]], "thickness": 200}]})).unwrap();
    let out = detect(&mut s, json!({}));
    let wall = only_wall(&out);
    assert_eq!(wall["source"], "arch");
    assert_eq!(wall["id"], "w1");
}

/// A layer drawn in `linetype`.
fn layer_in(s: &mut Session, name: &str, linetype: &str) {
    let d = s.doc_mut().unwrap();
    d.ensure_layer(name);
    d.layer_mut(name).unwrap().linetype = linetype.into();
}

fn text_at(value: &str, x: f64, y: f64) -> Text {
    Text {
        insert: Vec3::new(x, y, 0.0),
        align_pt: None,
        height: 350.0,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: Default::default(),
        valign: Default::default(),
    }
}

fn attrib(tag: &str, text: Text) -> Attrib {
    Attrib {
        tag: tag.into(),
        text,
        invisible: false,
        constant: false,
        prompt: String::new(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
        field: None,
    }
}

/// The MR.TRUNG axis bubble: an anonymous block `*U4` on `A-SYMBOLS` whose attribute `X12` holds
/// the axis label, inserted at `(x, y)`.
fn bubble(s: &mut Session, label: &str, x: f64, y: f64) {
    block(s, "*U4", "0", EntityKind::AttDef(attrib("X12", text_at("?", 0.0, 0.0))));
    let EntityKind::Insert(mut ins) = insert_at("*U4", x, y) else { unreachable!() };
    ins.attribs.push(attrib("X12", text_at(label, x, y)));
    put(s, "A-SYMBOLS", EntityKind::Insert(ins));
}

fn axes(out: &Value) -> &Vec<Value> {
    list(out, "axes")
}

fn point_is(v: &Value, want: [f64; 2]) {
    assert!(near(&v[0], want[0]) && near(&v[1], want[1]), "{v} is not {want:?}");
}

/// The MR.TRUNG axis: a vertical `CENTER` line on `A-GRID`, its bubble `label_gap` beyond its end.
fn grid_axis(label_gap: f64) -> Session {
    let mut s = metric();
    layer_in(&mut s, "A-GRID", "CENTER");
    put(&mut s, "A-GRID", line(0.0, 0.0, 0.0, 20000.0));
    bubble(&mut s, "B", 0.0, 20000.0 + label_gap);
    s
}

#[test]
fn centre_line_axes_are_labelled_by_attributes() {
    let mut s = grid_axis(800.0);
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    let axes = axes(&out);
    assert_eq!(axes.len(), 1, "{out}");
    let axis = &axes[0];
    assert_eq!(axis["id"], Value::Null, "{axis}");
    assert_eq!(axis["label"], "B", "{axis}");
    point_is(&axis["a"], [0.0, 0.0]);
    point_is(&axis["b"], [0.0, 20000.0]);
    assert_eq!(axis["layer"], "A-GRID");
    assert_eq!(axis["nested"], false);
}

#[test]
fn text_labels_count_too() {
    let mut s = metric();
    layer_in(&mut s, "A-GRID", "CENTER");
    put(&mut s, "A-GRID", line(0.0, 0.0, 12000.0, 0.0));
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("3", -900.0, 0.0)));
    let out = detect(&mut s, json!({}));
    let axes = axes(&out);
    assert_eq!(axes.len(), 1, "{out}");
    assert_eq!(axes[0]["label"], "3", "{out}");
}

#[test]
fn hidden_lines_are_not_axes() {
    let mut s = metric();
    layer_in(&mut s, "A-HIDDEN", "HIDDEN");
    put(&mut s, "A-HIDDEN", line(0.0, 0.0, 0.0, 20000.0));
    let out = detect(&mut s, json!({}));
    assert!(axes(&out).is_empty(), "{out}");
}

#[test]
fn a_truc_layer_marks_axes() {
    let mut s = metric();
    layer_in(&mut s, "LPC-KT-Net truc", "Continuous");
    put(&mut s, "LPC-KT-Net truc", line(0.0, 0.0, 12000.0, 0.0));
    let out = detect(&mut s, json!({}));
    let axes = axes(&out);
    assert_eq!(axes.len(), 1, "{out}");
    assert_eq!(axes[0]["layer"], "LPC-KT-Net truc");
}

#[test]
fn short_lines_are_not_axes() {
    let mut s = metric();
    let common = Common { layer: "A-ANNO".into(), linetype: "CENTER".into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, line(0.0, 0.0, 2500.0, 0.0)).unwrap();
    let out = detect(&mut s, json!({}));
    assert!(axes(&out).is_empty(), "{out}");
}

#[test]
fn a_far_label_is_ignored() {
    let mut s = grid_axis(1600.0);
    let out = detect(&mut s, json!({}));
    let axes = axes(&out);
    assert_eq!(axes.len(), 1, "{out}");
    assert_eq!(axes[0]["label"], Value::Null, "{out}");
}

#[test]
fn tagged_axes_are_listed_with_their_id() {
    let mut s = metric();
    s.execute("arch.apply", &json!({"ops": [{"op": "grid", "xs": [0, 6000], "ys": [0]}]})).unwrap();
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    let mut got: Vec<(String, String)> =
        axes(&out).iter().map(|a| (a["id"].as_str().unwrap_or("-").to_string(), a["label"].as_str().unwrap_or("-").to_string())).collect();
    got.sort();
    let want = [("g1:1", "1"), ("g1:2", "2"), ("g1:A", "A")].map(|(i, l)| (i.to_string(), l.to_string()));
    assert_eq!(got, want, "{out}");
}

#[test]
fn a_hand_edited_grid_is_detected_like_the_users() {
    let mut s = metric();
    s.execute("arch.apply", &json!({"ops": [{"op": "grid", "xs": [0, 6000], "ys": [0, 8000]}]})).unwrap();
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    let first = Handle::parse_hex(axes(&out)[0]["handle"].as_str().unwrap()).unwrap();
    // Off its tag, as a user's MOVE of that one line leaves it.
    s.doc_mut()
        .unwrap()
        .modify_entity(first, |e| {
            if let EntityKind::Line(l) = &mut e.kind {
                for p in [&mut l.a, &mut l.b] {
                    p.x += 100.0;
                    p.y += 100.0;
                }
            }
        })
        .unwrap();
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    assert_eq!(axes(&out).len(), 4, "{out}");
    assert!(axes(&out).iter().all(|a| a["id"].is_null()), "{out}");
    let mut labels: Vec<&str> = axes(&out).iter().filter_map(|a| a["label"].as_str()).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["1", "2", "A", "B"], "{out}");
}

/// Four 110 wall outlines on `A-WALL` around a clear 3,000 × 4,000 room from [0, 0] to [3000, 4000].
fn walled_room() -> Session {
    let mut s = metric();
    for [x0, y0, x1, y1] in
        [[-110.0, -110.0, 3110.0, 0.0], [-110.0, 4000.0, 3110.0, 4110.0], [-110.0, 0.0, 0.0, 4000.0], [3000.0, 0.0, 3110.0, 4000.0]]
    {
        put(&mut s, "A-WALL", outline(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]));
    }
    s
}

fn rooms(out: &Value) -> &Vec<Value> {
    list(out, "rooms")
}

#[test]
fn a_room_name_inside_walls_is_a_room() {
    let mut s = walled_room();
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("P. NGỦ 1", 1500.0, 2200.0)));
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("S=12.0m2", 1500.0, 1800.0)));
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    let rooms = rooms(&out);
    assert_eq!(rooms.len(), 1, "{out}");
    let room = &rooms[0];
    assert_eq!(room["id"], Value::Null, "{room}");
    assert_eq!(room["name"], "P. NGỦ 1", "{room}");
    point_is(&room["at"], [1500.0, 2200.0]);
    assert!(near(&room["area"], 12.0), "{room}");
    assert_eq!(room["areaText"], "S=12.0m2", "{room}");
    let boundary = room["boundary"].as_array().unwrap();
    assert_eq!(boundary.len(), 4, "{room}");
    for corner in [[0.0, 0.0], [3000.0, 0.0], [3000.0, 4000.0], [0.0, 4000.0]] {
        assert!(boundary.iter().any(|p| near(&p[0], corner[0]) && near(&p[1], corner[1])), "{corner:?} is not in {room}");
    }
}

#[test]
fn numbers_and_level_marks_are_not_rooms() {
    let mut s = walled_room();
    for (value, y) in [("+3.600", 1000.0), ("12", 2000.0), ("±0.000", 3000.0)] {
        put(&mut s, "A-ANNO", EntityKind::Text(text_at(value, 1500.0, y)));
    }
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    assert!(rooms(&out).is_empty(), "{out}");
}

#[test]
fn tcvn3_room_names_are_decoded() {
    let mut s = walled_room();
    s.doc_mut().unwrap().text_styles.push(TextStyle { name: "VN".into(), font: ".VnTime".into(), ..TextStyle::default() });
    let mut name = text_at("phßng ngñ", 1500.0, 2000.0);
    name.style = "VN".into();
    put(&mut s, "A-ANNO", EntityKind::Text(name));
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    let rooms = rooms(&out);
    assert_eq!(rooms.len(), 1, "{out}");
    assert_eq!(rooms[0]["name"], "phòng ngủ", "{out}");
}

#[test]
fn a_name_outside_any_loop_is_not_a_room() {
    let mut s = walled_room();
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("KHO", 10000.0, 0.0)));
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    assert!(rooms(&out).is_empty(), "{out}");
}

#[test]
fn tagged_rooms_are_listed_with_their_id() {
    let mut s = metric();
    let ops = json!([
        {"op": "wall", "path": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "closed": true, "thickness": 200},
        {"op": "room", "name": "P. KHÁCH", "pick": [2000, 2000]},
    ]);
    s.execute("arch.apply", &json!({"ops": ops})).unwrap();
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    let rooms = rooms(&out);
    assert_eq!(rooms.len(), 1, "{out}");
    assert_eq!(rooms[0]["id"], "r1", "{out}");
    assert_eq!(rooms[0]["name"], "P. KHÁCH", "{out}");
}

/// Block `name`: a circle of `radius` round its base point and the attribute `SO`.
fn bubble_block(s: &mut Session, name: &str, radius: f64) {
    let d = s.doc_mut().unwrap();
    let mut b = Block::new(name);
    let circle = EntityKind::Circle(cadcraft_engine::doc::Circle { center: Vec3::new(0.0, 0.0, 0.0), radius });
    for kind in [circle, EntityKind::AttDef(attrib("SO", text_at("?", 0.0, 0.0)))] {
        let handle = d.new_handle();
        b.entities.push(Entity { handle, common: Common::default(), kind });
    }
    d.blocks.insert(name.into(), Arc::new(b));
}

#[test]
fn a_short_axis_ending_at_a_bubble_block_takes_its_label() {
    let mut s = metric();
    bubble_block(&mut s, "BLOCK TRỤC", 400.0);
    put(&mut s, "KT-AX", line(0.0, 0.0, 0.0, 2500.0));
    let EntityKind::Insert(mut ins) = insert_at("BLOCK TRỤC", 0.0, 2900.0) else { unreachable!() };
    ins.attribs.push(attrib("SO", text_at("C", -100.0, 2750.0)));
    put(&mut s, "KT-AX", EntityKind::Insert(ins));
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    let axes = axes(&out);
    assert_eq!(axes.len(), 1, "{out}");
    assert_eq!(axes[0]["label"], "C", "{out}");
    assert_eq!(axes[0]["layer"], "KT-AX", "{out}");
}

#[test]
fn a_dash_dot_line_ending_at_a_labelled_circle_is_an_axis() {
    let mut s = metric();
    let dash_dot = cadcraft_engine::doc::Linetype::simple("KT_CHAM", "dash dot", &[12.0, -3.0, 0.0, -3.0]);
    s.doc_mut().unwrap().linetypes.push(dash_dot);
    let common = Common { layer: "A-ANNO".into(), linetype: "KT_CHAM".into(), ..Common::default() };
    s.doc_mut().unwrap().add(&Space::Model, common, line(0.0, 0.0, 2000.0, 0.0)).unwrap();
    put(&mut s, "A-ANNO", EntityKind::Circle(cadcraft_engine::doc::Circle { center: Vec3::new(2300.0, 0.0, 0.0), radius: 300.0 }));
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("2", 2220.0, -100.0)));
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    let axes = axes(&out);
    assert_eq!(axes.len(), 1, "{out}");
    assert_eq!(axes[0]["label"], "2", "{out}");
}

#[test]
fn a_bubble_drawn_on_the_axis_layer_is_no_axis() {
    let mut s = metric();
    // A square bubble's strokes on the axis layer, round its label.
    for [x0, y0, x1, y1] in
        [[-300.0, -300.0, 300.0, -300.0], [300.0, -300.0, 300.0, 300.0], [300.0, 300.0, -300.0, 300.0], [-300.0, 300.0, -300.0, -300.0]]
    {
        put(&mut s, "TRUC", line(x0, y0, x1, y1));
    }
    put(&mut s, "TRUC", EntityKind::Circle(cadcraft_engine::doc::Circle { center: Vec3::new(0.0, 0.0, 0.0), radius: 300.0 }));
    put(&mut s, "TRUC", EntityKind::Text(text_at("D", -80.0, -100.0)));
    let out = detect(&mut s, json!({"kinds": ["axes"]}));
    assert!(axes(&out).is_empty(), "{out}");
}

#[test]
fn room_labels_list_the_texts_that_name_rooms() {
    let mut s = metric();
    for (value, x) in [("P.NGỦ 2", 0.0), ("VỆ SINH", 3000.0), ("ban công", 6000.0), ("THANG", 9000.0), ("12", 12000.0), ("PHÒNG ĂN", 15000.0)]
    {
        put(&mut s, "A-ANNO", EntityKind::Text(text_at(value, x, 0.0)));
    }
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    assert!(rooms(&out).is_empty(), "no walls, no rooms: {out}");
    let labels: Vec<(&str, f64)> = list(&out, "labels").iter().map(|l| (l["text"].as_str().unwrap(), l["at"][0].as_f64().unwrap())).collect();
    assert_eq!(labels, [("P.NGỦ 2", 0.0), ("VỆ SINH", 3000.0), ("ban công", 6000.0), ("PHÒNG ĂN", 15000.0)], "{out}");
}

#[test]
fn room_labels_keep_to_the_window_and_leave_tagged_rooms_out() {
    let mut s = metric();
    let ops = json!([
        {"op": "wall", "path": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "closed": true, "thickness": 200},
        {"op": "room", "name": "P. KHÁCH", "pick": [2000, 2000]},
    ]);
    s.execute("arch.apply", &json!({"ops": ops})).unwrap();
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("KHO", 10000.0, 0.0)));
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("WC", 30000.0, 0.0)));
    let out = detect(&mut s, json!({"kinds": ["rooms"], "window": [[-1000, -1000], [20000, 5000]]}));
    let labels: Vec<&str> = list(&out, "labels").iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(labels, ["KHO"], "{out}");
}

#[test]
fn a_layout_of_named_outlines_lists_its_rooms() {
    let mut s = metric();
    common::untagged::layout_plan(&mut s);
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    let mut found: Vec<(&str, f64)> = rooms(&out).iter().map(|r| (r["name"].as_str().unwrap(), r["area"].as_f64().unwrap())).collect();
    found.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(found.len(), common::untagged::LAYOUT_ROOMS.len(), "Thang and Giếng trời name no room: {out}");
    for ((name, area), (want, want_area)) in found.iter().zip(common::untagged::LAYOUT_ROOMS) {
        assert_eq!(*name, want, "{out}");
        assert!((area - want_area).abs() < 1e-3, "{name}: {area}, want {want_area}");
    }
    let kitchen = rooms(&out).iter().find(|r| r["name"] == "Bếp + ăn").unwrap();
    assert_eq!(kitchen["boundary"].as_array().unwrap().len(), 6, "{kitchen}");
    assert!(rooms(&out).iter().all(|r| r["id"].is_null()), "{out}");
}

#[test]
fn an_outline_without_a_room_name_is_no_room() {
    let mut s = metric();
    put(&mut s, "LAYOUT", common::untagged::outline(&[[0.0, 0.0], [3000.0, 0.0], [3000.0, 3000.0], [0.0, 3000.0]]));
    put(&mut s, "LAYOUT", EntityKind::Text(text_at("Thang", 1000.0, 1500.0)));
    put(&mut s, "LAYOUT", common::untagged::outline(&[[5000.0, 0.0], [8000.0, 0.0], [8000.0, 3000.0], [5000.0, 3000.0]]));
    put(&mut s, "A-DIMS", common::untagged::outline(&[[10000.0, 0.0], [13000.0, 0.0], [13000.0, 3000.0], [10000.0, 3000.0]]));
    put(&mut s, "A-ANNO", EntityKind::Text(text_at("KHO", 11000.0, 1500.0)));
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    assert!(rooms(&out).is_empty(), "{out}");
}

#[test]
fn an_outline_inside_a_named_outline_is_its_own_room() {
    let mut s = metric();
    put(&mut s, "LAYOUT", common::untagged::outline(&[[0.0, 0.0], [6000.0, 0.0], [6000.0, 5000.0], [0.0, 5000.0]]));
    put(&mut s, "LAYOUT", EntityKind::Text(text_at("PHÒNG KHÁCH", 1000.0, 1000.0)));
    put(&mut s, "LAYOUT", common::untagged::outline(&[[4000.0, 3000.0], [5000.0, 3000.0], [5000.0, 4000.0], [4000.0, 4000.0]]));
    put(&mut s, "LAYOUT", EntityKind::Text(text_at("KHO", 4200.0, 3500.0)));
    let out = detect(&mut s, json!({"kinds": ["rooms"]}));
    let mut found: Vec<(&str, f64)> = rooms(&out).iter().map(|r| (r["name"].as_str().unwrap(), r["area"].as_f64().unwrap())).collect();
    found.sort_by(|a, b| a.0.cmp(b.0));
    let names: Vec<&str> = found.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["KHO", "PHÒNG KHÁCH"], "{out}");
    assert!((found[0].1 - 1.0).abs() < 1e-6 && (found[1].1 - 30.0).abs() < 1e-6, "{found:?}");
}
