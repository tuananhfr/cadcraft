//! Making a dynamic block in the Block Editor (UbotCAD V5.8.1 #21): BPARAMETER, BACTION, BVSTATE,
//! BVHIDE and BVSHOW write the block's parameters, actions and visibility states; after BSAVE a
//! reference to the block has its custom properties and grips, and changing them stretches,
//! moves and shows its objects. The block survives DXF and DWG.

use cadcraft_engine::doc::dynblock::{ActionKind, ParameterKind, dynamic_block};
use cadcraft_engine::doc::{EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::{Input, Session};
use serde_json::{Value, json};

fn h(v: &Value) -> Handle {
    Handle::parse_hex(v.as_str().unwrap()).unwrap()
}

/// Block "Door" (base point (100, 100)) open in the Block Editor: a leaf line (0,0)–(30,0), a
/// side line (30,0)–(30,5) and a swing arc line (0,0)–(0,30), in the editor.
fn door(s: &mut Session) -> (Handle, Handle, Handle) {
    s.execute("bedit", &json!({ "name": "Door", "create": true })).unwrap();
    let mut line = |a: [f64; 2], b: [f64; 2]| h(&s.execute("line", &json!({ "points": [a, b] })).unwrap()["handles"][0]);
    let (leaf, side, swing) = (line([0.0, 0.0], [30.0, 0.0]), line([30.0, 0.0], [30.0, 5.0]), line([0.0, 0.0], [0.0, 30.0]));
    s.execute("bsave", &json!({})).unwrap();
    s.execute("bclose", &json!({})).unwrap();
    s.execute("bedit", &json!({ "name": "Door" })).unwrap();
    (leaf, side, swing)
}

/// The lines of the block reference `r` shows: [ax, ay, bx, by] in the block, visible ones only.
fn shown(s: &Session, r: Handle) -> Vec<[f64; 4]> {
    let d = s.doc().unwrap();
    let Some(EntityKind::Insert(i)) = d.entity(r).map(|e| &e.kind) else { panic!("not a reference") };
    let b = d.block(&i.block).unwrap();
    let mut out: Vec<[f64; 4]> = b
        .entities
        .iter()
        .filter(|e| e.common.visible)
        .filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some([l.a.x, l.a.y, l.b.x, l.b.y].map(|v| (v * 1e6).round() / 1e6)) } else { None })
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

fn property(s: &mut Session, r: Handle, name: &str) -> Value {
    let p = s.execute("blocks.reference", &json!({ "handle": r.hex() })).unwrap();
    p["properties"].as_array().unwrap().iter().find(|p| p["name"] == name).cloned().unwrap_or(Value::Null)
}

#[test]
fn a_linear_parameter_and_stretch_action_make_a_door_width_references_change() {
    let mut s = Session::new();
    let (leaf, side, swing) = door(&mut s);
    // Not outside the Block Editor, and only parameters actions can follow.
    let p = s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width", "list": [24, 30, 36] })).unwrap();
    assert_eq!(p["label"], "Width");
    let r = s
        .execute(
            "baction",
            &json!({ "type": "stretch", "parameter": "width", "frame": [[28, -10], [40, 10]], "handles": [leaf.hex(), side.hex(), swing.hex()] }),
        )
        .unwrap();
    // The leaf is stretched (its end in the frame), the side moves whole, the swing stays out.
    assert_eq!((r["name"].as_str(), r["objects"].as_u64()), (Some("Stretch"), Some(2)));

    let m = dynamic_block(s.doc().unwrap(), "Door").unwrap();
    let ParameterKind::Linear { base, end, values, label, .. } = &m.parameters[0].kind else { panic!("{:?}", m.parameters) };
    // Block coordinates: the editor's origin is the base point (0, 0) here.
    assert_eq!((base.x, base.y, end.x, end.y, label.as_str()), (0.0, -4.0, 30.0, -4.0, "Width"));
    assert_eq!(values.list, [24.0, 30.0, 36.0]);
    assert_eq!(m.parameters[0].grips.len(), 2);
    let ActionKind::Stretch { vertices, frame, .. } = &m.actions[0].kind else { panic!("{:?}", m.actions) };
    assert_eq!(vertices, &[(leaf, vec![1])]);
    assert_eq!(frame.len(), 2);
    assert_eq!(m.actions[0].connections, [(1, "EndXDelta".to_string()), (1, "EndYDelta".to_string())]);

    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [100, 0] })).unwrap()["handle"]);
    let w = property(&mut s, r, "Width");
    assert_eq!(w["value"], "30.0000");
    assert_eq!(w["choices"], json!(["24.0000", "30.0000", "36.0000"]));
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "36" })).unwrap();
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 36.0, 0.0], [36.0, 0.0, 36.0, 5.0]]);
    // The end grip drags it, snapped to the list.
    let g = s.execute("blocks.reference.grips", &json!({ "handle": r.hex() })).unwrap();
    let parts: Vec<&str> = g.as_array().unwrap().iter().map(|g| g["part"].as_str().unwrap()).collect();
    assert_eq!(parts, ["end"], "only the end drives the stretch action");
    s.execute("blocks.reference.grip", &json!({ "handle": r.hex(), "node": 1, "part": "end", "to": [125, 3] })).unwrap();
    assert_eq!(property(&mut s, r, "Width")["value"], "24.0000");

    // Kept through DXF and DWG: the parameter, its values and the action.
    for name in ["x.dxf", "x.dwg"] {
        let bytes = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
        let back = cadcraft_io::read(&bytes, name).unwrap();
        let m2 = dynamic_block(&back, "Door").unwrap_or_else(|| panic!("{name}: no dynamic block"));
        assert_eq!(m2.parameters.len(), 1, "{name}");
        assert_eq!(m2.actions.len(), 1, "{name}");
        let ParameterKind::Linear { values, .. } = &m2.parameters[0].kind else { panic!("{name}") };
        assert_eq!(values.list, [24.0, 30.0, 36.0], "{name}");
        let mut s2 = Session::empty();
        s2.open_drawing(back, "x", None);
        let r2 = h(&s2.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
        s2.execute("blocks.reference.set", &json!({ "handle": r2.hex(), "name": "Width", "value": "36" })).unwrap();
        assert!(shown(&s2, r2).contains(&[36.0, 0.0, 36.0, 5.0]), "{name}: {:?}", shown(&s2, r2));
    }
}

#[test]
fn visibility_states_show_their_objects_on_references() {
    let mut s = Session::new();
    let (leaf, _side, swing) = door(&mut s);
    s.execute("bparameter", &json!({ "type": "visibility", "at": [-5, 35] })).unwrap();
    assert_eq!(s.execute("bvstate", &json!({})).unwrap(), json!({ "states": ["VisibilityState0"], "current": "VisibilityState0" }));
    s.execute("bvstate", &json!({ "op": "rename", "newName": "Open" })).unwrap();
    s.execute("bvstate", &json!({ "op": "new", "name": "Closed" })).unwrap();
    // The new state is current: hide the swing in it.
    s.execute("bvhide", &json!({ "handles": [swing.hex()] })).unwrap();
    assert!(!s.doc().unwrap().model.get(swing).unwrap().common.visible);
    s.execute("bvstate", &json!({ "op": "set", "name": "Open" })).unwrap();
    assert!(s.doc().unwrap().model.get(swing).unwrap().common.visible);
    assert!(s.execute("bvstate", &json!({ "op": "new", "name": "open" })).is_err());
    // Point parameter and move action are active in every state.
    s.execute("bparameter", &json!({ "type": "point", "at": [30, 0] })).unwrap();
    s.execute("baction", &json!({ "type": "move", "parameter": "Position1", "handles": [leaf.hex()] })).unwrap();
    s.execute("bclose", &json!({ "save": true })).unwrap();

    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    let v = property(&mut s, r, "Visibility1");
    assert_eq!((v["value"].as_str(), v["choices"].clone()), (Some("Open"), json!(["Open", "Closed"])));
    assert_eq!(shown(&s, r).len(), 3);
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Visibility1", "value": "Closed" })).unwrap();
    assert_eq!(shown(&s, r), [[0.0, 0.0, 30.0, 0.0], [30.0, 0.0, 30.0, 5.0]]);
    let g = s.execute("blocks.reference.grips", &json!({ "handle": r.hex() })).unwrap();
    assert_eq!(g.as_array().unwrap().len(), 2, "{g}");
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Position1 X", "value": "35" })).unwrap();
    assert!(shown(&s, r).contains(&[5.0, 0.0, 35.0, 0.0]), "{:?}", shown(&s, r));

    // Deleting the visibility parameter's last state is refused; deleting a parameter takes its
    // actions with it, and the last one makes the block plain again.
    s.execute("bedit", &json!({ "name": "Door" })).unwrap();
    s.execute("bvstate", &json!({ "op": "delete", "name": "Closed" })).unwrap();
    assert!(s.execute("bvstate", &json!({ "op": "delete" })).is_err());
    let gone = s.execute("bparameter", &json!({ "type": "delete", "name": "Position1" })).unwrap();
    assert_eq!(gone["removed"].as_array().unwrap().len(), 3, "{gone}");
    assert!(dynamic_block(s.doc().unwrap(), "Door").unwrap().actions.is_empty());
    s.execute("bparameter", &json!({ "type": "delete", "name": "Visibility1" })).unwrap();
    assert!(dynamic_block(s.doc().unwrap(), "Door").is_none());
    assert!(s.doc().unwrap().model.iter().all(|e| e.common.visible));
}

#[test]
fn an_aligned_label_keeps_its_position_when_a_dynamic_block_stretches_and_reopens() {
    let mut s = Session::new();
    let (leaf, side, _) = door(&mut s);
    s.execute("text", &json!({"at":[10,10],"text":"NX-06","height":2,"justify":"MC","rotation":15})).unwrap();
    s.execute("bparameter", &json!({"type":"linear","base":[0,-4],"end":[30,-4],"label":"Width"})).unwrap();
    s.execute("baction", &json!({"type":"stretch","parameter":"Width","frame":[[28,-10],[40,10]],"handles":[leaf.hex(),side.hex()]})).unwrap();
    s.execute("bclose", &json!({"save":true})).unwrap();
    let reference = h(&s.execute("insert", &json!({"name":"Door","at":[200,300],"scale":[-1.5,2],"rotation":45})).unwrap()["handle"]);
    let label = |s: &mut Session| s.execute("drawing.query", &json!({"text":"NX-06","blocks":true,"mode":"list"})).unwrap()["items"].clone();
    let original = label(&mut s);
    assert_eq!(original.as_array().unwrap().len(), 1);
    for width in [36, 24, 30, 36] {
        s.execute("blocks.reference.set", &json!({"handle":reference.hex(),"name":"Width","value":width.to_string()})).unwrap();
        let current = label(&mut s);
        assert_eq!(current[0]["bbox"], original[0]["bbox"], "width {width}: the unselected centred label must stay put");
    }
    for name in ["label.dxf", "label.dwg"] {
        let bytes = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
        let back = cadcraft_io::read(&bytes, name).unwrap();
        let mut reopened = Session::empty();
        reopened.open_drawing(back, name, None);
        let current = label(&mut reopened);
        assert_eq!(current.as_array().unwrap().len(), 1, "{name}");
        assert_eq!(current[0]["bbox"], original[0]["bbox"], "{name}: preserve the label's alignment and placement");
    }
}

#[test]
fn the_commands_prompt_in_the_block_editor_only() {
    let mut s = Session::new();
    assert!(s.execute("bparameter", &json!({ "type": "point", "at": [0, 0] })).is_err());
    // Base point (10, 10): points typed in the editor (the base point at its origin) are moved
    // onto the block.
    let side = h(&s.execute("line", &json!({ "points": [[40, 10], [40, 15]] })).unwrap()["handles"][0]);
    let leaf = h(&s.execute("line", &json!({ "points": [[10, 10], [40, 10]] })).unwrap()["handles"][0]);
    s.execute("block", &json!({ "name": "Door", "base": [10, 10], "handles": [side.hex(), leaf.hex()] })).unwrap();
    s.execute("bedit", &json!({ "name": "Door" })).unwrap();
    s.script("BPARAMETER\nL\n0,-4\n30,-4\nWidth\nL\n20,30,40\n").unwrap();
    s.script("BACTION\nS\nWidth\nE\n28,-10\n40,10\n").unwrap();
    // The block's own copy of the side line, in the editor.
    let side = s.doc().unwrap().model.iter().find(|e| matches!(&e.kind, EntityKind::Line(l) if l.a.x == 30.0 && l.b.x == 30.0)).unwrap().handle;
    s.input(Input::Pick(vec![side])).unwrap();
    s.input(Input::Enter).unwrap();
    let m = dynamic_block(s.doc().unwrap(), "Door").unwrap();
    let ParameterKind::Linear { values, base, .. } = &m.parameters[0].kind else { panic!() };
    assert_eq!(values.list, [20.0, 30.0, 40.0]);
    assert_eq!((base.x, base.y), (10.0, 6.0));
    let ActionKind::Stretch { frame, .. } = &m.actions[0].kind else { panic!("{:?}", m.actions) };
    assert_eq!(frame, &[Vec2::new(38.0, 0.0), Vec2::new(50.0, 20.0)]);
    s.script("BPARAMETER\nV\n-5,35\n\n").unwrap();
    s.script("BVSTATE\nN\nClosed\nH\n").unwrap();
    assert!(s.doc().unwrap().model.iter().all(|e| !e.common.visible));
    s.script("BVSHOW\n").unwrap();
    assert!(s.doc().unwrap().model.iter().all(|e| e.common.visible));
    s.script("BVSTATE\nS\nVisibilityState0\n").unwrap();
    assert_eq!(s.execute("bvstate", &json!({})).unwrap()["current"], "VisibilityState0");
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "40" })).unwrap();
    // Only the side line was selected: it moves, the leaf stays.
    assert_eq!(shown(&s, r), [[10.0, 10.0, 40.0, 10.0], [50.0, 10.0, 50.0, 15.0]]);
}

#[test]
fn a_dynamic_block_stays_dynamic_when_copied_to_another_drawing() {
    cadcraft_engine::cmd::file::set_io(cadcraft_engine::cmd::file::IoHooks {
        read: |b, n| cadcraft_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadcraft_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
    });
    let mut s = Session::new();
    let (leaf, side, _) = door(&mut s);
    s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width" })).unwrap();
    s.execute("baction", &json!({ "type": "stretch", "parameter": "Width", "frame": [[28, -10], [40, 10]], "handles": [leaf.hex(), side.hex()] }))
        .unwrap();
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    s.execute("copyclip", &json!({ "handles": [r.hex()] })).unwrap();
    // As UbotCAD writes it to the system clipboard (DXF), and pasted in a new drawing.
    let text = cadcraft_engine::cmd::clipboard::system_text(&s).expect("clipboard text");
    assert!(text.contains("BLOCKLINEARPARAMETER") && text.contains("BLOCKSTRETCHACTION"));
    for system in [false, true] {
        s.new_drawing(true);
        if system {
            assert!(cadcraft_engine::cmd::clipboard::load_system_text(&mut s, &text));
        }
        // This contract tests block authoring in source units; unit conversion is separate.
        let pasted = s.execute("pasteclip", &json!({ "at": [50, 50], "unitScale": 1 })).unwrap();
        let p = s.selection()[0];
        let m = dynamic_block(s.doc().unwrap(), "Door").unwrap_or_else(|| panic!("system {system}: {pasted}"));
        let ActionKind::Stretch { vertices, .. } = &m.actions[0].kind else { panic!() };
        // The action names the pasted block's own objects.
        let b = s.doc().unwrap().block("Door").unwrap().clone();
        assert!(vertices.iter().all(|(v, _)| b.entities.get(*v).is_some()), "system {system}");
        s.execute("blocks.reference.set", &json!({ "handle": p.hex(), "name": "Width", "value": "40" })).unwrap();
        assert!(shown(&s, p).contains(&[40.0, 0.0, 40.0, 5.0]), "system {system}: {:?}", shown(&s, p));
    }
}

/// INSERT of a drawing file brings its blocks in as AutoCAD does: a dynamic block nested in the
/// file (LPC's Column template.dwg holds Tang, ThepDoc, DaiVong) stays dynamic and its actions
/// name its own objects.
#[test]
fn a_dynamic_block_inside_an_inserted_file_stays_dynamic() {
    cadcraft_engine::cmd::file::set_io(cadcraft_engine::cmd::file::IoHooks {
        read: |b, n| cadcraft_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadcraft_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
    });
    let mut s = Session::new();
    let (leaf, side, _) = door(&mut s);
    s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width" })).unwrap();
    s.execute("baction", &json!({ "type": "stretch", "parameter": "Width", "frame": [[28, -10], [40, 10]], "handles": [leaf.hex(), side.hex()] }))
        .unwrap();
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "40" })).unwrap();
    let dir = std::env::temp_dir().join(format!("cadcraft-dyn-insert-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for ext in ["dxf", "dwg"] {
        let path = dir.join(format!("Kit.{ext}"));
        std::fs::write(&path, cadcraft_io::write(s.doc().unwrap(), &format!("Kit.{ext}")).unwrap()).unwrap();
        let mut t = Session::new();
        t.execute("insert", &json!({ "name": "Kit", "file": path.to_string_lossy(), "at": [0, 0] })).unwrap();
        let m = dynamic_block(t.doc().unwrap(), "Door").unwrap_or_else(|| panic!("{ext}: Door is not dynamic"));
        let ActionKind::Stretch { vertices, .. } = &m.actions[0].kind else { panic!() };
        let b = t.doc().unwrap().block("Door").unwrap().clone();
        assert!(vertices.iter().all(|(v, _)| b.entities.get(*v).is_some()), "{ext}: the action names objects of another block");
        // A new reference to the block brought in stretches like the original.
        let p = h(&t.execute("insert", &json!({ "name": "Door", "at": [100, 0] })).unwrap()["handle"]);
        t.execute("blocks.reference.set", &json!({ "handle": p.hex(), "name": "Width", "value": "40" })).unwrap();
        assert!(shown(&t, p).contains(&[40.0, 0.0, 40.0, 5.0]), "{ext}: {:?}", shown(&t, p));
    }
}

#[test]
fn changed_dynamic_references_keep_values_and_grips_when_pasted() {
    cadcraft_engine::cmd::file::set_io(cadcraft_engine::cmd::file::IoHooks {
        read: |b, n| cadcraft_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadcraft_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
    });
    for (system, convert) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut s = Session::new();
        let (leaf, side, _) = door(&mut s);
        s.execute("bparameter", &json!({"type":"linear","base":[0,-4],"end":[30,-4],"label":"Width"})).unwrap();
        s.execute("baction", &json!({"type":"stretch","parameter":"Width","frame":[[28,-10],[40,10]],"handles":[leaf.hex(),side.hex()]})).unwrap();
        s.execute("bclose", &json!({"save":true})).unwrap();
        let r = h(&s.execute("insert", &json!({"name":"Door","at":[0,0]})).unwrap()["handle"]);
        s.execute("blocks.reference.set", &json!({"handle":r.hex(),"name":"Width","value":"40"})).unwrap();
        s.execute("copyclip", &json!({"handles":[r.hex()]})).unwrap();
        let text = cadcraft_engine::cmd::clipboard::system_text(&s).unwrap();
        s.new_drawing(true);
        if system {
            assert!(cadcraft_engine::cmd::clipboard::load_system_text(&mut s, &text));
        }
        let params = if convert { json!({"at":[50,50]}) } else { json!({"at":[50,50],"unitScale":1}) };
        s.execute("pasteclip", &params).unwrap();
        let units = if convert { 25.4 } else { 1.0 }; // source inches, destination millimetres
        let p = s.selection()[0];
        assert_eq!(property(&mut s, p, "Width")["value"], format!("{:.4}", 40.0 * units), "system={system}, convert={convert}");
        assert!(shown(&s, p).contains(&[40.0, 0.0, 40.0, 5.0]));
        s.execute("blocks.reference.set", &json!({"handle":p.hex(),"name":"Width","value":(45.0 * units).to_string()})).unwrap();
        assert!(shown(&s, p).contains(&[45.0, 0.0, 45.0, 5.0]));
        assert_eq!(s.execute("blocks.reference.grips", &json!({"handle":p.hex()})).unwrap().as_array().unwrap().len(), 1);
        for name in ["copy.dxf", "copy.dwg"] {
            let bytes = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
            let back = cadcraft_io::read(&bytes, name).unwrap();
            let mut reopened = Session::empty();
            reopened.open_drawing(back, "copy", None);
            let p = reopened.doc().unwrap().model.iter().find(|e| matches!(e.kind, EntityKind::Insert(_))).unwrap().handle;
            assert_eq!(property(&mut reopened, p, "Width")["value"], format!("{:.4}", 45.0 * units), "{name}, system={system}, convert={convert}");
        }
    }
}

#[test]
fn save_block_as_keeps_dynamic_actions_and_can_continue_editing() {
    let mut s = Session::new();
    let (leaf, side, _) = door(&mut s);
    s.execute("bparameter", &json!({"type":"linear","base":[0,-4],"end":[30,-4],"label":"Width"})).unwrap();
    s.execute("baction", &json!({"type":"stretch","parameter":"Width","frame":[[28,-10],[40,10]],"handles":[leaf.hex(),side.hex()]})).unwrap();
    s.execute("bsaveas", &json!({"name":"Door2"})).unwrap();
    assert!(dynamic_block(s.doc().unwrap(), "Door2").is_some());
    // Subsequent commands must author Door2, not the old block.
    s.execute("bparameter", &json!({"type":"point","at":[0,0],"label":"Position"})).unwrap();
    s.execute("bclose", &json!({"save":true})).unwrap();
    let d = s.doc().unwrap();
    let old: std::collections::HashSet<_> = d.block("Door").unwrap().entities.handles().into_iter().collect();
    assert!(d.block("Door2").unwrap().entities.iter().all(|e| !old.contains(&e.handle)));
    assert_eq!(dynamic_block(d, "Door2").unwrap().parameters.len(), 2);
    let r = h(&s.execute("insert", &json!({"name":"Door2","at":[0,0]})).unwrap()["handle"]);
    s.execute("blocks.reference.set", &json!({"handle":r.hex(),"name":"Width","value":"40"})).unwrap();
    assert!(shown(&s, r).contains(&[40.0, 0.0, 40.0, 5.0]));
}

#[test]
fn deleting_another_visibility_state_keeps_the_current_state() {
    let mut s = Session::new();
    let (_, _, swing) = door(&mut s);
    s.execute("bparameter", &json!({"type":"visibility","at":[0,0]})).unwrap();
    s.execute("bvstate", &json!({"op":"rename","newName":"A"})).unwrap();
    s.execute("bvstate", &json!({"op":"new","name":"B"})).unwrap();
    s.execute("bvhide", &json!({"handles":[swing.hex()]})).unwrap();
    s.execute("bvstate", &json!({"op":"new","name":"C","visibility":"show"})).unwrap();
    s.execute("bvstate", &json!({"op":"set","name":"B"})).unwrap();
    let result = s.execute("bvstate", &json!({"op":"delete","name":"A"})).unwrap();
    assert_eq!(result["current"], "B");
    assert!(!s.doc().unwrap().model.get(swing).unwrap().common.visible);
    assert_eq!(s.execute("bvstate", &json!({"op":"delete","name":"C"})).unwrap()["current"], "B");
}

/// A flip parameter and action: references turn the objects over about the line and back, a
/// stretch after the flip goes the mirrored way, and the state is kept through DWG.
#[test]
fn a_flip_parameter_turns_references_over_and_back() {
    let mut s = Session::new();
    let (leaf, side, swing) = door(&mut s);
    s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width" })).unwrap();
    s.execute(
        "baction",
        &json!({ "type": "stretch", "parameter": "Width", "frame": [[28, -10], [40, 10]], "handles": [leaf.hex(), side.hex(), swing.hex()] }),
    )
    .unwrap();
    // Reflection line: the y axis, so a flip turns the door to the left.
    let p = s.execute("bparameter", &json!({ "type": "flip", "base": [0, -10], "end": [0, 40], "label": "F" })).unwrap();
    assert_eq!(p["label"], "F");
    let a = s.execute("baction", &json!({ "type": "flip", "parameter": "F", "handles": [leaf.hex(), side.hex(), swing.hex()] })).unwrap();
    assert_eq!(a["objects"], 3);
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [100, 0] })).unwrap()["handle"]);
    let f = property(&mut s, r, "F");
    assert_eq!((f["value"].as_str(), f["choices"].clone()), (Some("Not flipped"), json!(["Not flipped", "Flipped"])));
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "F", "value": "Flipped" })).unwrap();
    assert_eq!(shown(&s, r), [[-30.0, 0.0, -30.0, 5.0], [0.0, 0.0, -30.0, 0.0], [0.0, 0.0, 0.0, 30.0]]);
    assert_eq!(property(&mut s, r, "F")["value"], "Flipped");
    // Wider after the flip: the leaf grows to the left.
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "36" })).unwrap();
    assert_eq!(shown(&s, r), [[-36.0, 0.0, -36.0, 5.0], [0.0, 0.0, -36.0, 0.0], [0.0, 0.0, 0.0, 30.0]]);
    let bytes = cadcraft_io::write(s.doc().unwrap(), "f.dwg").unwrap();
    let back = cadcraft_io::read(&bytes, "f.dwg").unwrap();
    let mut s2 = Session::empty();
    s2.open_drawing(back, "f", None);
    let r2 = s2.doc().unwrap().model.iter().find(|e| matches!(e.kind, EntityKind::Insert(_))).unwrap().handle;
    assert_eq!(property(&mut s2, r2, "F")["value"], "Flipped");
    // And back.
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "F", "value": "0" })).unwrap();
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 36.0, 0.0], [36.0, 0.0, 36.0, 5.0]]);
}

/// A distance of 0 is taken, as AutoCAD takes it, and the parameter grows back the way the
/// block has it; less than 0 is refused.
#[test]
fn a_distance_of_zero_is_taken_and_grows_back() {
    let mut s = Session::new();
    let (leaf, side, swing) = door(&mut s);
    s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width" })).unwrap();
    s.execute(
        "baction",
        &json!({ "type": "stretch", "parameter": "Width", "frame": [[28, -10], [40, 10]], "handles": [leaf.hex(), side.hex(), swing.hex()] }),
    )
    .unwrap();
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "0" })).unwrap();
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 5.0], [0.0, 0.0, 0.0, 30.0]]);
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "24" })).unwrap();
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 24.0, 0.0], [24.0, 0.0, 24.0, 5.0]]);
    assert!(s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "-1" })).is_err());
}

/// A flip line in a stretch's selection goes along (a label's flip follows the label), and an
/// object turned over by it is mirrored about the line where it goes, as AutoCAD stretches first
/// and flips after.
#[test]
fn a_flip_line_goes_along_with_a_stretch() {
    let mut s = Session::new();
    let (leaf, side, swing) = door(&mut s);
    s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width" })).unwrap();
    let g = s.execute("bparameter", &json!({ "type": "flip", "base": [32, -10], "end": [32, 10], "label": "G" })).unwrap()["node"].as_i64().unwrap();
    let d = s.doc().unwrap();
    let gh = cadcraft_doc::dynblock::dynamic_block(d, "Door").unwrap().parameters.iter().find(|p| i64::from(p.node) == g).unwrap().handle;
    s.execute("baction", &json!({ "type": "stretch", "parameter": "Width", "frame": [[28, -12], [40, 12]], "handles": [leaf.hex(), side.hex(), swing.hex(), gh.hex()] }))
        .unwrap();
    s.execute("baction", &json!({ "type": "flip", "parameter": "G", "handles": [side.hex()] })).unwrap();
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    let set = |s: &mut Session, name: &str, value: &str| {
        s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": name, "value": value })).unwrap();
    };
    // Wider first, then flipped: about the line where it went (x = 38).
    set(&mut s, "Width", "36");
    set(&mut s, "G", "Flipped");
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 36.0, 0.0], [40.0, 0.0, 40.0, 5.0]]);
    // Flipped first, then wider: the same.
    set(&mut s, "Width", "30");
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 30.0, 0.0], [34.0, 0.0, 34.0, 5.0]]);
    set(&mut s, "Width", "36");
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 36.0, 0.0], [40.0, 0.0, 40.0, 5.0]]);
    set(&mut s, "G", "Not flipped");
    assert_eq!(shown(&s, r), [[0.0, 0.0, 0.0, 30.0], [0.0, 0.0, 36.0, 0.0], [36.0, 0.0, 36.0, 5.0]]);
}

/// A dimension partly in a stretch frame: its points there move and it measures again (LPC's
/// beam spans show their stirrup zones this way).
#[test]
fn a_dimension_partly_in_the_frame_stretches_and_measures_again() {
    let mut s = Session::new();
    door(&mut s);
    let dim = h(&s.execute("dimlinear", &json!({ "p1": [0, 0], "p2": [30, 0], "at": [15, 10] })).unwrap()["handle"]);
    s.execute("bparameter", &json!({ "type": "linear", "base": [0, -4], "end": [30, -4], "label": "Width" })).unwrap();
    let a =
        s.execute("baction", &json!({ "type": "stretch", "parameter": "Width", "frame": [[28, -10], [40, 20]], "handles": [dim.hex()] })).unwrap();
    assert_eq!(a["objects"], 1);
    s.execute("bclose", &json!({ "save": true })).unwrap();
    let r = h(&s.execute("insert", &json!({ "name": "Door", "at": [0, 0] })).unwrap()["handle"]);
    s.execute("blocks.reference.set", &json!({ "handle": r.hex(), "name": "Width", "value": "36" })).unwrap();
    let d = s.doc().unwrap();
    let Some(EntityKind::Insert(i)) = d.entity(r).map(|e| &e.kind) else { panic!() };
    let dm = d
        .block(&i.block)
        .unwrap()
        .entities
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Dimension(dm) => Some(dm.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!((dm.p13.x, dm.p14.x, dm.defpt.x, dm.defpt.y, dm.measurement), (0.0, 36.0, 36.0, 10.0, 36.0));
    assert_eq!((dm.text_mid.x, dm.block.clone()), (18.0, None));
}
