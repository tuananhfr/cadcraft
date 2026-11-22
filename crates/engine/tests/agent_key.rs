//! Every open drawing has a drawing key (`Drawing::agent.key`): new drawings get one without
//! becoming dirty, opened files keep theirs, and saves keep it and mark it saved.
#![cfg(not(target_arch = "wasm32"))]

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, WriterLosses, set_io, set_write_as, set_write_reported};
use cadcraft_engine::doc::{Drawing, valid_agent_key};
use serde_json::json;

const KEY: &str = "fedcba9876543210fedcba9876543210";

fn install_real_io() {
    set_io(IoHooks {
        read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
    });
    set_write_as(|d, name, o| {
        cadcraft_io::write_with(d, name, &cadcraft_io::SaveOptions { version: o.version, binary: o.binary }).map_err(|e| e.to_string())
    });
    set_write_reported(|d, name, o| {
        cadcraft_io::write_reported(d, name, &cadcraft_io::SaveOptions { version: o.version, binary: o.binary })
            .map(|(bytes, dropped)| (bytes, WriterLosses { entities: dropped.entities, objects: dropped.objects, data: dropped.data }))
            .map_err(|e| e.to_string())
    });
}

fn key(s: &Session) -> String {
    s.doc().unwrap().agent.key.clone().unwrap()
}

fn new_metric() -> Session {
    let mut s = Session::empty();
    s.new_drawing(true);
    s
}

#[test]
fn a_new_drawing_gets_a_key_and_is_not_dirty() {
    let s = new_metric();
    assert!(valid_agent_key(&key(&s)), "{}", key(&s));
    let st = s.state().unwrap();
    assert!(!st.agent_key_saved);
    assert!(!st.is_dirty());
}

#[test]
fn two_new_drawings_get_different_keys() {
    let mut s = new_metric();
    let first = key(&s);
    s.new_drawing(true);
    assert_ne!(key(&s), first);
}

#[test]
fn an_opened_file_keeps_its_key() {
    let mut d = Drawing::new_metric();
    d.agent.key = Some(KEY.into());
    let mut s = Session::empty();
    s.open_drawing(d, "a.dxf", None);
    assert_eq!(key(&s), KEY);
    assert!(s.state().unwrap().agent_key_saved);
    assert!(!s.state().unwrap().is_dirty());
}

#[test]
fn the_key_survives_undo() {
    let mut s = new_metric();
    let k = key(&s);
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    s.undo().unwrap();
    assert_eq!(key(&s), k);
}

#[test]
fn saving_marks_the_key_saved_and_saveas_keeps_it() {
    install_real_io();
    let dir = std::env::temp_dir().join(format!("cadcraft-agent-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.dxf").to_string_lossy().to_string();
    let b = dir.join("b.dxf").to_string_lossy().to_string();

    let mut s = new_metric();
    let k = key(&s);
    s.execute("qsave", &json!({ "path": a })).unwrap();
    assert!(s.state().unwrap().agent_key_saved);
    assert_eq!(key(&s), k);

    s.execute("saveas", &json!({ "path": b })).unwrap();
    assert_eq!(key(&s), k);

    // A fresh session, so OPEN reads the file instead of switching to the tab already showing it.
    let mut reopened = Session::empty();
    reopened.execute("open", &json!({ "path": b })).unwrap();
    assert_eq!(reopened.state().unwrap().path.as_deref(), Some(b.as_str()));
    assert_eq!(key(&reopened), k);
    assert!(reopened.state().unwrap().agent_key_saved);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn adopting_a_key_needs_an_untouched_tab() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "a.dxf", None);
    let uid = s.state().unwrap().uid;
    assert!(!s.state().unwrap().agent_key_saved, "a file without a key gets a new one");
    assert!(s.adopt_agent_key(uid, KEY));
    assert_eq!(key(&s), KEY);
    assert!(!s.state().unwrap().is_dirty());

    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "b.dxf", None);
    let uid = s.state().unwrap().uid;
    let before = key(&s);
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    assert!(!s.adopt_agent_key(uid, KEY));
    assert_eq!(key(&s), before);
}
