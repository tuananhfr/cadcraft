//! Saving over a drawing file (V6.3 CORE-11): QSAVE won't silently replace a file another program
//! or user changed since it was opened or last saved here, a DWG being replaced is kept as `.bak`
//! (ISAVEBAK), and no temporary file is left behind.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, set_io};
use cadcraft_engine::doc::Drawing;
use serde_json::json;

fn hooks() {
    set_io(IoHooks {
        read: |_, _| Ok(Drawing::new_metric()),
        // The drawing's entity count, so each save writes something different.
        write: |d, _| Ok(format!("0\nEOF\n{}\n", d.entity_count()).into_bytes()),
        plot: None,
    });
}

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("cadcraft-save-safety-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn leftovers(d: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(d).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(".cadcraft-tmp")).collect()
}

#[test]
fn qsave_refuses_to_overwrite_a_file_changed_by_someone_else() {
    hooks();
    let d = dir("conflict");
    let path = d.join("plan.dwg");
    let p = path.to_string_lossy().to_string();
    let mut s = Session::new();
    s.execute("saveas", &json!({ "path": p })).unwrap();
    s.execute("line", &json!({ "points": [[0, 0], [1, 1]] })).unwrap();
    // Our own saves never conflict with themselves.
    s.execute("qsave", &json!({})).unwrap();
    s.execute("line", &json!({ "points": [[0, 1], [1, 2]] })).unwrap();

    // Someone else saves the file meanwhile.
    std::fs::write(&path, "their work, longer than ours").unwrap();
    let err = s.execute("qsave", &json!({})).unwrap_err().to_string();
    assert!(err.contains("plan.dwg was changed on disk by another program or user since it was opened here"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "their work, longer than ours", "their file is untouched");
    assert!(s.state().unwrap().saved.as_ref() != s.doc().unwrap(), "the drawing stays unsaved");

    // Replacing their changes has to be asked for; then QSAVE works again.
    s.execute("qsave", &json!({ "overwrite": true })).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "0\nEOF\n2\n");
    s.execute("qsave", &json!({})).unwrap();
    assert!(leftovers(&d).is_empty(), "{:?}", leftovers(&d));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_drawing_opened_from_disk_knows_the_file_it_came_from() {
    hooks();
    let d = dir("open");
    let path = d.join("site.dwg");
    std::fs::write(&path, "original").unwrap();
    let p = path.to_string_lossy().to_string();
    let mut s = Session::new();
    s.execute("open", &json!({ "path": p })).unwrap();
    assert!(s.state().unwrap().disk.is_some());
    std::fs::write(&path, "edited elsewhere after we opened it").unwrap();
    assert!(s.execute("qsave", &json!({})).is_err());
    // SAVEAS to a new name is always possible.
    let other = d.join("site-mine.dwg");
    s.execute("saveas", &json!({ "path": other.to_string_lossy() })).unwrap();
    assert!(other.is_file());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn saving_over_a_dwg_keeps_the_previous_file_as_bak() {
    hooks();
    let d = dir("bak");
    let path = d.join("house.dwg");
    let p = path.to_string_lossy().to_string();
    let mut s = Session::new();
    s.execute("saveas", &json!({ "path": p })).unwrap();
    assert!(!d.join("house.bak").exists(), "nothing replaced yet");
    s.execute("line", &json!({ "points": [[0, 0], [1, 1]] })).unwrap();
    s.execute("qsave", &json!({})).unwrap();
    assert_eq!(std::fs::read_to_string(d.join("house.bak")).unwrap(), "0\nEOF\n0\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "0\nEOF\n1\n");
    assert_eq!(s.execute("getvar", &json!({ "name": "ISAVEBAK" })).unwrap()["value"], 1);

    // ISAVEBAK 0: no backup.
    s.execute("setvar", &json!({ "name": "ISAVEBAK", "value": 0 })).unwrap();
    s.execute("line", &json!({ "points": [[0, 1], [1, 2]] })).unwrap();
    s.execute("qsave", &json!({})).unwrap();
    s.execute("setvar", &json!({ "name": "ISAVEBAK", "value": 1 })).unwrap();
    assert_eq!(std::fs::read_to_string(d.join("house.bak")).unwrap(), "0\nEOF\n0\n", "the old backup is left as it was");
    assert!(leftovers(&d).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}
