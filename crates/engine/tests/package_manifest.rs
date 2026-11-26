//! PACKAGE.MANIFEST (UbotCAD Cloud spec 03, QA UB003/UB004/UB011): a drawing package on real DXF
//! files in a temporary folder — nested xrefs with package paths and hashes, a missing xref, a
//! circular reference, a path that leaves the package, a file name in another case, units and a
//! plot style table the drawing doesn't carry.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, set_io};
use cadcraft_engine::doc::geom::Vec3;
use cadcraft_engine::doc::{Block, Drawing, Entity, EntityKind, Insert, Line};
use serde_json::{Value, json};

fn hooks() {
    set_io(IoHooks {
        read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
    });
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadcraft-package-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn save(d: &Drawing, path: &Path) -> Vec<u8> {
    let bytes = cadcraft_io::write(d, &path.to_string_lossy()).unwrap();
    std::fs::write(path, &bytes).unwrap();
    bytes
}

/// A drawing with one line and the xrefs `(name, stored path)`.
fn drawing(xrefs: &[(&str, &str)]) -> Drawing {
    let mut d = Drawing::new_metric();
    let h = d.new_handle();
    d.model.push(Entity::new(h, EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(10.0, 0.0, 0.0) })));
    for (name, path) in xrefs {
        let mut b = Block::new(name);
        b.xref_path = Some(path.to_string());
        d.blocks.insert(name.to_string(), Arc::new(b));
        let h = d.new_handle();
        d.model.push(Entity::new(
            h,
            EntityKind::Insert(Insert { clip: None,
                block: name.to_string(),
                insert: Vec3::ZERO,
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs: Vec::new(),
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
            }),
        ));
    }
    d
}

fn sha256(bytes: &[u8]) -> String {
    cadcraft_engine::hash::sha256_hex(bytes)
}

fn xref<'a>(m: &'a Value, name: &str) -> &'a Value {
    m["xrefs"].as_array().unwrap().iter().find(|x| x["name"] == name).unwrap_or_else(|| panic!("no xref {name}: {m}"))
}

fn issue<'a>(m: &'a Value, code: &str, subject: &str) -> Option<&'a Value> {
    m["issues"].as_array().unwrap().iter().find(|i| i["code"] == code && i["subject"].as_str().is_some_and(|s| s.ends_with(subject)))
}

#[test]
fn manifest_lists_the_package_and_what_keeps_it_from_publishing() {
    hooks();
    let base = folder("graph");
    let pkg = base.join("pkg");
    std::fs::create_dir_all(pkg.join("xref")).unwrap();
    // Outside the package: never read.
    save(&drawing(&[]), &base.join("outside.dxf"));
    let grid = save(&drawing(&[]), &pkg.join("grid.dxf"));
    let site = save(&drawing(&[("grid", "..\\grid.dxf"), ("loop", "../root.dxf")]), &pkg.join("xref").join("site.dxf"));
    let mut imperial = drawing(&[]);
    imperial.header.set_i64("INSUNITS", 1);
    save(&imperial, &pkg.join("case.dxf"));
    let mut root = drawing(&[("site", "xref\\site.dxf"), ("gone", "missing.dxf"), ("far", "..\\outside.dxf"), ("Case", "CASE.DXF")]);
    if let Some(l) = root.layouts.first_mut() {
        l.page.plot_style_table = "lpc.ctb".into();
    }
    let root_bytes = save(&root, &pkg.join("root.dxf"));

    let mut s = Session::new();
    s.execute("open", &json!({ "path": pkg.join("root.dxf").to_string_lossy() })).unwrap();
    let m = s.execute("package.manifest", &json!({})).unwrap();
    assert_eq!(m["schema"], "ubotcad.drawing-package/0.1");
    assert_eq!(m["root"]["packagePath"], "root.dxf");
    assert_eq!(m["root"]["sha256"], sha256(&root_bytes));
    assert_eq!(m["root"]["dirty"], false);
    assert_eq!(m["root"]["units"]["insunits"], 4);

    let site_x = xref(&m, "site");
    assert_eq!(
        (site_x["status"].as_str(), site_x["packagePath"].as_str(), site_x["depth"].as_u64()),
        (Some("found"), Some("xref/site.dxf"), Some(0))
    );
    assert_eq!(site_x["sha256"], sha256(&site));
    let grid_x = xref(&m, "grid");
    assert_eq!(grid_x["parent"], site_x["id"], "nested under site");
    assert_eq!((grid_x["packagePath"].as_str(), grid_x["depth"].as_u64()), (Some("grid.dxf"), Some(1)), "back in the root folder");
    assert_eq!(grid_x["sha256"], sha256(&grid));

    // UB004: the nested reference back to the root is refused, not followed.
    assert_eq!(xref(&m, "loop")["status"], "circular");
    assert_eq!(issue(&m, "XREF_CIRCULAR", "loop").unwrap()["qa"], "UB004");
    assert_eq!(issue(&m, "XREF_CIRCULAR", "loop").unwrap()["severity"], "block");
    // UB003: a missing xref is a warning; the drawing still opens.
    assert_eq!(xref(&m, "gone")["status"], "missing");
    assert_eq!(issue(&m, "XREF_MISSING", "gone").unwrap()["qa"], "UB003");
    // UB011: a path out of the package folder is refused without reading the file.
    let far = xref(&m, "far");
    assert_eq!((far["status"].as_str(), far["foundAt"].as_str()), (Some("refused"), None));
    assert_eq!(issue(&m, "PATH_TRAVERSAL", "far").unwrap()["qa"], "UB011");

    // A name in another case: found on Windows, which a case-sensitive server would not do.
    if cfg!(windows) {
        assert_eq!(xref(&m, "Case")["status"], "found");
        assert!(issue(&m, "PATH_CASE_MISMATCH", "Case").is_some(), "{m}");
        assert!(issue(&m, "UNITS_MISMATCH", "Case").is_some(), "inches under a millimetre drawing: {m}");
    }
    assert!(issue(&m, "PLOT_STYLE_MISSING", "").is_some_and(|i| i["message"].as_str().unwrap().starts_with("lpc.ctb")), "{m}");
    assert_eq!(m["valid"], false, "circular and traversal block publishing");

    // Listing changes nothing.
    assert!(!s.state().unwrap().is_dirty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_clean_package_is_valid_and_an_unsaved_drawing_says_so() {
    hooks();
    let base = folder("clean");
    std::fs::create_dir_all(base.join("refs")).unwrap();
    save(&drawing(&[]), &base.join("refs").join("a.dxf"));
    save(&drawing(&[("a", ".\\refs\\a.dxf")]), &base.join("host.dxf"));
    let mut s = Session::new();
    s.execute("open", &json!({ "path": base.join("host.dxf").to_string_lossy() })).unwrap();
    let m = s.execute("package.manifest", &json!({})).unwrap();
    assert_eq!(m["valid"], true, "{m}");
    assert!(m["issues"].as_array().unwrap().iter().all(|i| i["severity"] != "block" && i["code"] != "ROOT_UNSAVED"), "{m}");
    assert_eq!(xref(&m, "a")["packagePath"], "refs/a.dxf");

    s.execute("line", &json!({ "points": [[0, 0], [5, 5]] })).unwrap();
    let m = s.execute("package.manifest", &json!({})).unwrap();
    assert_eq!((m["root"]["dirty"].as_bool(), m["root"]["sha256"].as_str()), (Some(true), None));
    assert!(issue(&m, "ROOT_UNSAVED", "host.dxf").is_some(), "{m}");
    let _ = std::fs::remove_dir_all(&base);
}
