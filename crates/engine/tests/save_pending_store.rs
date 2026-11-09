//! A drawing saved through the host's store counts as saved only once the host confirms
//! (UbotCAD Cloud: the parent page answers after a durable save).

use std::collections::BTreeMap;
use std::sync::Mutex;

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{
    IoHooks, StoreRequest, Stored, WriterLosses, expire_pending_stores, finish_store, pending_store, set_io, set_store_drawing, set_write_reported,
};
use cadcraft_engine::doc::{Drawing, EntityKind};
use serde_json::{Value, json};

/// (name, bytes, report) of every request the hook saw.
static SEEN: Mutex<Vec<(String, Vec<u8>, Value)>> = Mutex::new(Vec::new());

fn seen(name: &str) -> Vec<(Vec<u8>, Value)> {
    let all = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().filter(|(n, ..)| n == name).map(|(_, b, r)| (b.clone(), r.clone())).collect()
}

/// `done.dxf` is stored on the spot; every other drawing file stays pending under id 7.
fn install() {
    set_io(IoHooks { read: |_, _| Err("no reader in this test".into()), write: |_, _| Ok(b"PLAIN".to_vec()), plot: None });
    set_write_reported(|d, name, _| {
        let mut losses = WriterLosses::default();
        if name.ends_with(".dwg") && d.header.get("PROJECTNAME").and_then(cadcraft_engine::doc::HVal::as_str) == Some("ACME") {
            losses.objects = BTreeMap::from([("ACME_WIDGET".to_string(), 2)]);
        }
        Ok((b"NEW".to_vec(), losses))
    });
    set_store_drawing(|req: &StoreRequest<'_>| {
        SEEN.lock().unwrap_or_else(|e| e.into_inner()).push((req.name.to_string(), req.bytes.to_vec(), req.report.clone()));
        if req.name == "done.dxf" { Ok(Stored::Done) } else { Ok(Stored::Pending(7)) }
    });
}

fn session(title: &str, source: Option<String>) -> Session {
    install();
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), title, source);
    s
}

fn uid(s: &Session) -> u64 {
    s.state().unwrap().uid
}

fn dirty(s: &Session) -> bool {
    s.state().unwrap().is_dirty()
}

fn draw_line(s: &mut Session) {
    s.execute("line", &json!({ "points": [[0, 0], [5, 5]] })).unwrap();
}

#[test]
fn a_pending_save_leaves_the_drawing_unsaved_and_sends_the_full_report() {
    let mut s = session("Drawing1", None);
    draw_line(&mut s);
    let r = s.execute("saveas", &json!({ "path": "a.dwg" })).unwrap();
    assert_eq!(r["pending"], json!(true), "{r}");
    assert!(dirty(&s));
    assert_eq!(pending_store(&s, uid(&s)), Some(7));
    assert_eq!(s.state().unwrap().path, None);
    assert_eq!(s.state().unwrap().title, "Drawing1");
    let requests = seen("a.dwg");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, b"NEW");
    let report = requests[0].1.as_object().unwrap();
    for key in ["entities_not_saved", "objects_not_saved", "data_not_saved", "skipped_records"] {
        assert!(report[key].as_object().is_some_and(|m| m.is_empty()), "{key}: {report:?}");
    }
    assert_eq!(report["read_notes"], json!([]));
}

#[test]
fn the_report_lists_what_the_file_leaves_out() {
    let mut d = Drawing::new_metric();
    d.header.set_str("PROJECTNAME", "ACME");
    d.read_notes = vec!["a note".into()];
    install();
    let mut s = Session::empty();
    s.open_drawing(d, "Drawing1", None);
    s.execute("saveas", &json!({ "path": "report.dwg" })).unwrap();
    let report = &seen("report.dwg")[0].1;
    assert_eq!(report["objects_not_saved"], json!({ "ACME_WIDGET": 2 }));
    assert_eq!(report["read_notes"], json!(["a note"]));
}

#[test]
fn confirming_marks_the_drawing_saved_under_its_name() {
    let mut s = session("Drawing1", None);
    draw_line(&mut s);
    s.execute("saveas", &json!({ "path": "b.dwg" })).unwrap();
    assert_eq!(finish_store(&mut s, 7, Ok(())).as_deref(), Some("b.dwg"));
    assert!(!dirty(&s));
    assert_eq!(s.state().unwrap().title, "b.dwg");
    assert_eq!(s.state().unwrap().path.as_deref(), Some("b.dwg"));
    assert_eq!(pending_store(&s, uid(&s)), None);
}

#[test]
fn edits_made_while_waiting_stay_unsaved_after_confirmation() {
    let mut s = session("Drawing1", None);
    s.execute("saveas", &json!({ "path": "c.dwg" })).unwrap();
    draw_line(&mut s);
    finish_store(&mut s, 7, Ok(())).unwrap();
    assert!(dirty(&s));
    assert_eq!(s.state().unwrap().title, "c.dwg");
    let lines = s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).count();
    assert_eq!(lines, 1);
}

#[test]
fn unknown_ids_and_closed_drawings_are_ignored() {
    let mut s = session("Drawing1", None);
    s.execute("saveas", &json!({ "path": "d.dwg" })).unwrap();
    assert_eq!(finish_store(&mut s, 99, Ok(())), None);
    assert_eq!(pending_store(&s, uid(&s)), Some(7));
    assert_eq!(s.state().unwrap().title, "Drawing1");

    s.execute("close", &json!({})).unwrap();
    assert_eq!(finish_store(&mut s, 7, Ok(())), None);
}

#[test]
fn a_failed_save_changes_nothing() {
    let mut s = session("Drawing1", Some("old.dwg".into()));
    draw_line(&mut s);
    s.execute("saveas", &json!({ "path": "e.dwg" })).unwrap();
    assert_eq!(finish_store(&mut s, 7, Err("x".into())).as_deref(), Some("e.dwg"));
    assert!(dirty(&s));
    assert_eq!(s.state().unwrap().path.as_deref(), Some("old.dwg"));
    assert_eq!(s.state().unwrap().title, "Drawing1");
    assert_eq!(pending_store(&s, uid(&s)), None);
}

#[test]
fn a_save_the_host_never_answers_expires_after_three_minutes() {
    let mut s = session("Drawing1", None);
    s.execute("saveas", &json!({ "path": "f.dwg" })).unwrap();
    let started = 1_000_000.0;
    assert!(expire_pending_stores(&mut s, started).is_empty());
    assert!(expire_pending_stores(&mut s, started + 180_000.0).is_empty());
    assert_eq!(pending_store(&s, uid(&s)), Some(7));
    assert_eq!(expire_pending_stores(&mut s, started + 180_001.0), vec![(7, "f.dwg".to_string())]);
    assert_eq!(pending_store(&s, uid(&s)), None);
    assert_eq!(s.state().unwrap().title, "Drawing1");
}

#[test]
fn a_host_that_stored_at_once_saves_like_a_file() {
    let mut s = session("Drawing1", None);
    draw_line(&mut s);
    let r = s.execute("saveas", &json!({ "path": "done.dxf" })).unwrap();
    assert!(r.get("pending").is_none(), "{r}");
    assert!(!dirty(&s));
    assert_eq!(s.state().unwrap().title, "done.dxf");
    assert_eq!(pending_store(&s, uid(&s)), None);
}

#[test]
fn a_lossy_overwrite_is_refused_before_the_host_is_asked() {
    let dir = std::env::temp_dir().join(format!("cadcraft-pending-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("lossy.dwg");
    std::fs::write(&src, b"ORIGINAL").unwrap();
    let mut d = Drawing::new_metric();
    d.header.set_str("PROJECTNAME", "ACME");
    install();
    let mut s = Session::empty();
    s.open_drawing(d, "lossy.dwg", Some(src.to_string_lossy().to_string()));

    let e = s.execute("qsave", &json!({})).unwrap_err().to_string();
    assert!(e.contains("SAVEAS"), "{e}");
    assert!(seen("lossy.dwg").is_empty());
    assert_eq!(pending_store(&s, uid(&s)), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_exports_do_not_go_through_the_store() {
    let dir = std::env::temp_dir().join(format!("cadcraft-pending-img-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = session("Drawing1", None);
    for name in ["shot.png", "sheet.pdf"] {
        let path = dir.join(name).to_string_lossy().to_string();
        let _ = s.execute("saveas", &json!({ "path": path }));
        assert!(seen(name).is_empty(), "{name}");
    }
    assert_eq!(pending_store(&s, uid(&s)), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closing_a_drawing_drops_its_pending_save() {
    let mut s = session("Drawing1", None);
    draw_line(&mut s);
    s.execute("saveas", &json!({ "path": "g.dwg" })).unwrap();
    let id = uid(&s);
    assert_eq!(pending_store(&s, id), Some(7));
    assert!(expire_pending_stores(&mut s, 1.0).is_empty());
    s.execute("close", &json!({ "discard": true })).unwrap();
    assert_eq!(pending_store(&s, id), None);
    assert!(expire_pending_stores(&mut s, 1.0e12).is_empty());
}

#[test]
fn a_second_save_while_one_is_pending_is_refused() {
    let mut s = session("Drawing1", None);
    s.execute("saveas", &json!({ "path": "h.dwg" })).unwrap();
    let e = s.execute("saveas", &json!({ "path": "h2.dwg" })).unwrap_err().to_string();
    assert!(e.contains("still in progress"), "{e}");
    assert_eq!(seen("h.dwg").len(), 1);
    assert!(seen("h2.dwg").is_empty());
    assert_eq!(pending_store(&s, uid(&s)), Some(7));
    assert_eq!(finish_store(&mut s, 7, Ok(())).as_deref(), Some("h.dwg"));
}
