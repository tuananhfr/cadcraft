//! Properties (góp ý 16/11): a TEXT's Justify, and a polyline's Current Vertex with its position
//! and segment widths.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Drawing, EntityKind, HAlign, VAlign};
use serde_json::json;

fn session() -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    s
}

fn first(s: &Session) -> EntityKind {
    s.doc().unwrap().model.iter().next().unwrap().kind.clone()
}

#[test]
fn justify_changes_the_alignment_not_the_place() {
    let mut s = session();
    let h = s.execute("text", &json!({"at": [10, 20], "text": "lâm phạm", "height": 5})).unwrap()["handle"].as_str().unwrap().to_string();
    s.execute("properties.set", &json!({"handles": [h], "justify": "MC"})).unwrap();
    let EntityKind::Text(t) = first(&s) else { panic!("text") };
    assert_eq!((t.halign, t.valign), (HAlign::Center, VAlign::Middle));
    let p = t.align_pt.unwrap();
    assert!(p.x > 10.0 && p.y > 20.0, "the middle of the text is right of and above its old start: {p:?}");
    s.execute("properties.set", &json!({"handles": [h], "justify": "L"})).unwrap();
    let EntityKind::Text(t) = first(&s) else { panic!("text") };
    assert!((t.insert.x - 10.0).abs() < 1e-6 && (t.insert.y - 20.0).abs() < 1e-6, "back at {:?}", t.insert);
    assert!(s.execute("properties.set", &json!({"handles": [h], "justify": "XX"})).is_err());
}

#[test]
fn polyline_vertex_position_and_segment_widths() {
    let mut s = session();
    let h = s.execute("pline", &json!({"vertices": [[0, 0], [100, 0], [200, 0]]})).unwrap()["handle"].as_str().unwrap().to_string();
    s.execute("properties.set", &json!({"handles": [h], "width": 10})).unwrap();
    // A tapered first segment (as AutoCAD's Start/End segment width): 0 to 40.
    s.execute("properties.set", &json!({"handles": [h], "vertex": 0, "startWidth": 0, "endWidth": 40})).unwrap();
    let EntityKind::LwPolyline(pl) = first(&s) else { panic!("polyline") };
    assert_eq!(pl.const_width, 0.0);
    assert_eq!((pl.vertices[0].start_width, pl.vertices[0].end_width), (0.0, 40.0));
    // The other segments keep the global width they had.
    assert_eq!((pl.vertices[1].start_width, pl.vertices[1].end_width), (10.0, 10.0));
    s.execute("properties.set", &json!({"handles": [h], "vertex": 2, "vertexX": 250, "vertexY": 30})).unwrap();
    let EntityKind::LwPolyline(pl) = first(&s) else { panic!("polyline") };
    assert_eq!((pl.vertices[2].p.x, pl.vertices[2].p.y), (250.0, 30.0));
    // A vertex past the end changes nothing.
    s.execute("properties.set", &json!({"handles": [h], "vertex": 9, "vertexX": 1})).unwrap();
    // Global width again: one width everywhere.
    s.execute("properties.set", &json!({"handles": [h], "width": 5})).unwrap();
    let EntityKind::LwPolyline(pl) = first(&s) else { panic!("polyline") };
    assert_eq!(pl.const_width, 5.0);
    assert!(pl.vertices.iter().all(|v| v.start_width == 0.0 && v.end_width == 0.0));
}
