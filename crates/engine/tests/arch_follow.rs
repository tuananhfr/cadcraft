//! AI objects keep their tags when the user moves, rotates, mirrors or copies them whole; a part
//! edited by hand is reported as `ARCH_STALE`.

mod common;

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle};
use common::arch::{apply, tag_of, tagged};
use serde_json::{Value, json};

const TOL: f64 = 1e-6;

fn metric() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s
}

/// Closed wall w1, 4000 × 3000 at the origin, 200 thick, and door o1 at [2000, 0].
fn plan() -> Session {
    let mut s = metric();
    apply(
        &mut s,
        json!([
            {"op": "wall", "path": [[0, 0], [4000, 0], [4000, 3000], [0, 3000]], "closed": true, "thickness": 200},
            {"op": "opening", "type": "door", "at": [2000, 0], "width": 900},
        ]),
    );
    s
}

fn members_of(s: &Session, kind: &str, id: &str) -> Vec<Handle> {
    tagged(s, kind).into_iter().filter(|h| tag_of(s, *h).is_some_and(|t| t["id"] == id)).collect()
}

fn tag_with(s: &Session, kind: &str, id: &str) -> Value {
    members_of(s, kind, id).first().and_then(|h| tag_of(s, *h)).unwrap_or_else(|| panic!("no {kind} {id}"))
}

fn hexes(hs: &[Handle]) -> Vec<String> {
    hs.iter().map(|h| h.hex()).collect()
}

/// Every entity of w1 and o1.
fn w1_and_o1(s: &Session) -> Vec<String> {
    let mut hs = members_of(s, "wall", "w1");
    hs.extend(members_of(s, "opening", "o1"));
    hexes(&hs)
}

fn point(v: &Value) -> [f64; 2] {
    [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()]
}

fn assert_near(got: [f64; 2], want: [f64; 2]) {
    assert!((got[0] - want[0]).abs() <= TOL && (got[1] - want[1]).abs() <= TOL, "{got:?}, want {want:?}");
}

/// The line of w1 along its outer top face, y = 3100.
fn top_face(s: &Session) -> Handle {
    let d = s.doc().unwrap();
    members_of(s, "wall", "w1")
        .into_iter()
        .find(|h| matches!(&d.entity(*h).unwrap().kind, EntityKind::Line(l) if (l.a.y - 3100.0).abs() <= TOL && (l.b.y - 3100.0).abs() <= TOL))
        .expect("w1 has a line at y = 3100")
}

fn stale_findings(s: &mut Session) -> Vec<Value> {
    let r = s.execute("drawing.check", &json!({})).unwrap();
    r["findings"].as_array().unwrap().iter().filter(|f| f["code"] == "ARCH_STALE").cloned().collect()
}

#[test]
fn a_moved_wall_stays_an_ai_wall() {
    let mut s = plan();
    s.execute("move", &json!({"handles": w1_and_o1(&s), "delta": [1000, 500]})).unwrap();
    assert_near(point(&tag_with(&s, "wall", "w1")["path"][0]), [1000.0, 500.0]);
    assert_eq!(tag_with(&s, "opening", "o1")["at"], json!([3000.0, 500.0]));
    apply(&mut s, json!([{"op": "opening", "wall": "w1", "at": [1000, 2000], "width": 800, "type": "window"}]));
}

#[test]
fn a_rotated_wall_stays_an_ai_wall() {
    let mut s = plan();
    s.execute("rotate", &json!({"handles": w1_and_o1(&s), "base": [0, 0], "angle": 90})).unwrap();
    assert_near(point(&tag_with(&s, "wall", "w1")["path"][1]), [0.0, 4000.0]);
}

#[test]
fn a_mirrored_wall_swaps_justify() {
    let mut s = plan();
    apply(&mut s, json!([{"op": "wall", "path": [[6000, 0], [9000, 0]], "thickness": 100, "justify": "left"}]));
    let w2 = hexes(&members_of(&s, "wall", "w2"));
    s.execute("mirror", &json!({"handles": w2, "p1": [0, 0], "p2": [0, 1], "erase": true})).unwrap();
    assert_eq!(tag_with(&s, "wall", "w2")["justify"], "right");
}

#[test]
fn a_copied_wall_gets_a_new_id() {
    let mut s = plan();
    s.execute("copy", &json!({"handles": w1_and_o1(&s), "delta": [10000, 0]})).unwrap();
    let mut walls: Vec<String> = tagged(&s, "wall").into_iter().filter_map(|h| Some(tag_of(&s, h)?["id"].as_str()?.to_string())).collect();
    walls.sort();
    walls.dedup();
    assert_eq!(walls, ["w1", "w2"]);
    let copied: Vec<Value> = tagged(&s, "opening").into_iter().filter_map(|h| tag_of(&s, h)).filter(|t| t["id"] != "o1").collect();
    assert!(!copied.is_empty(), "the copied opening has a new id");
    assert!(copied.iter().all(|t| t["wall"] == "w2"), "{copied:?}");
    assert_eq!(stale_findings(&mut s), Vec::<Value>::new());
}

#[test]
fn a_partial_copy_is_plain_geometry() {
    let mut s = plan();
    let face = top_face(&s);
    let r = s.execute("copy", &json!({"handles": hexes(&[face]), "delta": [0, 5000]})).unwrap();
    let copy = Handle::parse_hex(r["handles"][0].as_str().unwrap()).unwrap();
    let xdata = &s.doc().unwrap().entity(copy).unwrap().common.xdata;
    assert!(!xdata.iter().any(|t| t.code == 1001 && t.value == "PICORE_ARCH"), "{xdata:?}");
}

#[test]
fn a_stretched_wall_is_stale() {
    let mut s = plan();
    let face = top_face(&s);
    s.execute("move", &json!({"handles": hexes(&[face]), "delta": [0, 50]})).unwrap();
    let found = stale_findings(&mut s);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["severity"], "warning");
    let message = found[0]["message"].as_str().unwrap();
    assert!(message.starts_with("wall `w1` no longer lies where arch.apply drew it (edited by hand)"), "{message}");
    let e = s
        .execute("arch.apply", &json!({"ops": [{"op": "opening", "wall": "w1", "at": [0, 1500], "width": 800, "type": "window"}]}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("wall `w1` was edited by hand and no longer lies where arch.apply drew it; add {\"op\": \"adopt\", \"at\": ["), "{e}");
}
