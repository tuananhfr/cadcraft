//! `session.events`: each save is logged with the file it went to and the file before, so a program driving UbotCAD
//! over the control port learns of a Save As to another file.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, set_io};
use serde_json::{Value, json};

#[test]
fn a_save_as_is_logged_with_its_path_and_the_file_before() {
    set_io(IoHooks {
        read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
    });
    let dir = std::env::temp_dir().join(format!("cadcraft-events-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("ban goc.dxf").to_string_lossy().into_owned();
    let second = dir.join("ban sua.dxf").to_string_lossy().into_owned();
    let mut s = Session::new();
    s.execute("line", &json!({ "points": [[0, 0], [1, 1]] })).unwrap();
    assert_eq!(s.execute("session.events", &json!({})).unwrap()["last"], 0);
    s.execute("saveas", &json!({ "path": first })).unwrap();
    s.execute("qsave", &json!({})).unwrap();
    s.execute("saveas", &json!({ "path": second })).unwrap();
    let r = s.execute("session.events", &json!({})).unwrap();
    assert_eq!(r["last"], 3, "{r}");
    let e = &r["events"];
    assert_eq!((e[0]["kind"].as_str(), e[0]["path"].as_str(), e[0]["command"].as_str()), (Some("saved"), Some(first.as_str()), Some("saveas")));
    assert_eq!(e[0]["from"], Value::Null, "a new drawing came from no file");
    assert_eq!((e[1]["from"].as_str(), e[1]["path"].as_str()), (Some(first.as_str()), Some(first.as_str())));
    assert_eq!((e[2]["from"].as_str(), e[2]["path"].as_str()), (Some(first.as_str()), Some(second.as_str())));
    let after = s.execute("session.events", &json!({ "after": 2 })).unwrap();
    assert_eq!(after["events"].as_array().map(Vec::len), Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}
