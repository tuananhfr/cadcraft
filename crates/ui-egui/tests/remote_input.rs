//! `remoteInput: true` on a control request: the request runs as pi-core's, so it reaches no file
//! and no part of the interface (pickers, dialogs, menus, the window), while drawing still works.
#![cfg(not(target_arch = "wasm32"))]

use std::cell::Cell;
use std::rc::Rc;

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, set_io};
use cadcraft_ui_egui::control::{ControlRequest, Outcome, handle, render_response};
use cadcraft_ui_egui::{CadApp, Services};
use serde_json::{Value, json};

const REFUSED: &str = "Files are not available from pi-core";

fn call(app: &mut CadApp, method: &str, params: Value) -> Value {
    let (req, _reply) = ControlRequest::new(method, params);
    match handle(app, &egui::Context::default(), &req) {
        Outcome::Done(v) => v,
        Outcome::Screenshot { .. } => json!({"screenshot": true}),
        Outcome::Render(job) => render_response(job.run()),
    }
}

/// An app with a drawing whose file pickers record that they were asked.
fn app() -> (CadApp, Rc<Cell<u32>>) {
    set_io(IoHooks {
        read: |bytes, name| cadcraft_io::read(bytes, name).map_err(|e| e.to_string()),
        write: |drawing, name| cadcraft_io::write(drawing, name).map_err(|e| e.to_string()),
        plot: None,
    });
    let asked = Rc::new(Cell::new(0));
    let (open, save) = (asked.clone(), asked.clone());
    let services = Services {
        pick_open: Some(Box::new(move || {
            open.set(open.get() + 1);
            None
        })),
        pick_save: Some(Box::new(move |_| {
            save.set(save.get() + 1);
            None
        })),
        ..Services::default()
    };
    let mut app = CadApp::new(Session::new(), services);
    app.session.new_drawing(true);
    (app, asked)
}

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadcraft-ui-remote-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn remote_input_param_sets_flag() {
    let (mut app, _) = app();
    let dir = folder("flag");
    let path = dir.join("saved.dxf");
    let params = json!({"command": "saveas", "params": {"path": path.to_string_lossy()}, "remoteInput": true});
    let r = call(&mut app, "engine.execute", params);
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().is_some_and(|e| e.contains(REFUSED)), "{r}");
    assert!(!path.exists());
    assert!(!cadcraft_engine::remote::remote_input(), "the flag is scoped to the request");
    // The same request from a local client saves.
    let r = call(&mut app, "engine.execute", json!({"command": "saveas", "params": {"path": path.to_string_lossy()}}));
    assert_eq!(r["ok"], true, "{r}");
    assert!(path.is_file());
    // The flag never reaches a command's parameters.
    let other = dir.join("other.dxf");
    let r = call(&mut app, "app.save", json!({"path": other.to_string_lossy(), "remoteInput": true}));
    assert_eq!(r["ok"], false, "{r}");
    assert!(!other.exists());
}

#[test]
fn remote_input_refuses_ui_commands() {
    let (mut app, asked) = app();
    let ui = serde_json::to_value(&app.ui).unwrap();
    let r = call(&mut app, "cmdline.input", json!({"text": "open", "remoteInput": true}));
    assert!(r.to_string().contains(REFUSED), "{r}");
    for (method, params) in [
        ("engine.execute", json!({"command": "ui.open", "remoteInput": true})),
        ("engine.execute", json!({"command": "ui.saveas", "remoteInput": true})),
        ("engine.execute", json!({"command": "ui.fullscreen", "remoteInput": true})),
        ("cmdline.input", json!({"text": "saveas", "remoteInput": true})),
        ("cmdline.input", json!({"text": "ui.newtemplate", "remoteInput": true})),
        ("cmdline.input", json!({"text": "ui.fullscreen", "remoteInput": true})),
        ("cmdline.input", json!({"text": "exportpdf", "remoteInput": true})),
        ("ui.menu.invoke", json!({"command": "open", "remoteInput": true})),
        ("ui.key", json!({"key": "O", "cmd": true, "remoteInput": true})),
        ("ui.pointer", json!({"x": 1, "y": 1, "remoteInput": true})),
        ("ui.screenshot", json!({"path": "x.png", "remoteInput": true})),
        ("app.open", json!({"path": "x.dxf", "remoteInput": true})),
        ("app.quit", json!({"remoteInput": true})),
    ] {
        let r = call(&mut app, method, params.clone());
        assert!(r.to_string().contains(REFUSED), "{method} {params}: {r}");
    }
    assert_eq!(asked.get(), 0, "a file picker was asked");
    assert_eq!(serde_json::to_value(&app.ui).unwrap(), ui, "the interface changed");
    assert!(!app.quit_requested);
}

#[test]
fn remote_render_returns_png_but_writes_no_file() {
    let (mut app, _) = app();
    call(&mut app, "cmdline.input", json!({"text": "circle 0,0 5", "remoteInput": true}));
    let dir = folder("render");
    let path = dir.join("render.png");
    let r = call(&mut app, "ui.render", json!({"path": path.to_string_lossy(), "remoteInput": true}));
    assert!(r.to_string().contains(REFUSED), "{r}");
    assert!(!path.exists());
    let r = call(&mut app, "ui.render", json!({"width": 64, "height": 64, "remoteInput": true}));
    assert!(r["result"]["pngBase64"].as_str().is_some_and(|png| !png.is_empty()), "{r}");
}

#[test]
fn remote_drawing_work_still_runs() {
    let (mut app, _) = app();
    let r = call(&mut app, "cmdline.input", json!({"text": "circle 0,0 5", "remoteInput": true, "mcpInput": true}));
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["result"].get("error").is_none(), "{r}");
    let r = call(&mut app, "engine.execute", json!({"command": "line", "params": {"points": [[0, 0], [10, 0]]}, "remoteInput": true}));
    assert_eq!(r["ok"], true, "{r}");
    let r = call(&mut app, "cmdline.input", json!({"text": "layer", "remoteInput": true}));
    assert!(!r.to_string().contains(REFUSED), "{r}");
    call(&mut app, "cmdline.key", json!({"key": "escape", "remoteInput": true}));
    let r = call(&mut app, "drawing.inspect", json!({"remoteInput": true}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(app.session.doc().unwrap().model.len(), 2);
}
