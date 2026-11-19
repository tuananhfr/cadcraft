//! Góp ý 16/11 mục 3: plot style tables installed once (the Plot Styles folder) are usable by every
//! drawing, not only the one they were imported into. One test: the library is process-wide.

use cadcraft_engine::Session;
use cadcraft_engine::doc::Drawing;
use cadcraft_engine::plot_style_library;
use serde_json::{Value, json};

fn names(s: &mut Session) -> Vec<(String, bool)> {
    let v = s.execute("stylesmanager", &json!({})).unwrap();
    v["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap_or_default().to_string(), t["installed"].as_bool().unwrap_or(false)))
        .collect()
}

#[test]
fn installed_tables_reach_every_drawing() {
    let dir = std::env::temp_dir().join(format!("cadcraft-plot-styles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(plot_style_library::set_dir(Some(dir.clone())), 0);

    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "A", None);
    s.execute("stylesmanager", &json!({"action": "new", "name": "draft.ctb"})).unwrap();
    let text = s.execute("stylesmanager", &json!({"action": "save", "name": "draft.ctb"})).unwrap()["text"].as_str().unwrap().to_string();
    // Import with install: into the folder, not into drawing A.
    let out = s.execute("stylesmanager", &json!({"action": "load", "text": text, "name": "LPC-A3.ctb", "install": true})).unwrap();
    assert_eq!(out["installed"], Value::Bool(true));
    assert!(dir.join("LPC-A3.ctb").is_file());

    // A drawing opened afterwards sees it, and a layout can use it.
    s.open_drawing(Drawing::new_metric(), "B", None);
    assert!(names(&mut s).contains(&("LPC-A3.ctb".to_string(), true)));
    assert!(s.doc().unwrap().plot_style_tables.is_empty(), "the drawing only names the table");

    // Files copied into the folder by hand: Reload.
    std::fs::write(dir.join("KC-A1.ctb"), &text).unwrap();
    std::fs::write(dir.join("readme.txt"), "x").unwrap();
    std::fs::write(dir.join("broken.ctb"), "not a table").unwrap();
    let lib = s.execute("stylesmanager", &json!({"action": "library", "reload": true})).unwrap();
    let tables: Vec<&str> = lib["tables"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(tables, ["KC-A1.ctb", "LPC-A3.ctb"], "a broken file and other files are left out");

    // Not a table file: refused.
    assert!(s.execute("stylesmanager", &json!({"action": "load", "text": text, "name": "x.txt", "install": true})).is_err());

    // Delete removes the installed file.
    s.execute("stylesmanager", &json!({"action": "delete", "name": "KC-A1.ctb"})).unwrap();
    assert!(!dir.join("KC-A1.ctb").exists());
    assert!(!names(&mut s).iter().any(|(n, _)| n == "KC-A1.ctb"));
    assert!(s.execute("stylesmanager", &json!({"action": "delete", "name": "monochrome.ctb"})).is_err(), "built-in");

    // Several folders: the program's (not writable here, so not the install folder), the settings
    // one, and the user's AutoCAD Plot Styles folder found under %APPDATA%.
    let root = std::env::temp_dir().join(format!("cadcraft-plot-styles-many-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let appdata = root.join("AppData");
    let acad = appdata.join("Autodesk").join("AutoCAD 2025").join("R25.0").join("enu").join("Plotters").join("Plot Styles");
    std::fs::create_dir_all(&acad).unwrap();
    std::fs::create_dir_all(appdata.join("Autodesk").join("Revit 2025").join("R1").join("enu").join("Plotters").join("Plot Styles")).unwrap();
    std::fs::write(acad.join("iso IN A3.ctb"), &text).unwrap();
    std::fs::write(acad.join("LPC-A3.ctb"), &text).unwrap();
    let found = plot_style_library::autocad_folders(&appdata);
    assert_eq!(found, std::slice::from_ref(&acad), "AutoCAD's folder only, not Revit's");
    let settings = root.join("settings").join("Plot Styles");
    let n = plot_style_library::set_dirs(vec![settings.clone()], found);
    assert_eq!(n, 2);
    assert_eq!(plot_style_library::dir(), Some(settings.clone()));
    assert_eq!(plot_style_library::dirs(), [settings.clone(), acad.clone()]);
    // AutoCAD's tables reach a drawing with no step at all.
    assert!(names(&mut s).contains(&("iso IN A3.ctb".to_string(), true)));
    // Nothing changed: not read again. A file copied in: read again.
    assert_eq!(plot_style_library::reload_if_changed(), None);
    std::fs::write(acad.join("KC-A1.ctb"), &text).unwrap();
    assert_eq!(plot_style_library::reload_if_changed(), Some(3));
    assert!(names(&mut s).contains(&("KC-A1.ctb".to_string(), true)));
    // A table of AutoCAD's folder is the user's to delete there.
    assert!(s.execute("stylesmanager", &json!({"action": "delete", "name": "KC-A1.ctb"})).is_err());
    assert!(acad.join("KC-A1.ctb").is_file());
    // Import installs into the settings folder; its table wins the name over AutoCAD's.
    s.execute("stylesmanager", &json!({"action": "load", "text": text, "name": "LPC-A3.ctb", "install": true})).unwrap();
    assert!(settings.join("LPC-A3.ctb").is_file());
    assert_eq!(plot_style_library::file_of("lpc-a3.ctb"), Some(settings.join("LPC-A3.ctb")));
    let lib = s.execute("stylesmanager", &json!({"action": "library"})).unwrap();
    assert_eq!(lib["folders"].as_array().unwrap().len(), 2);

    plot_style_library::set_dir(None);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&root);
}
