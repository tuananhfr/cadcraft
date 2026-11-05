//! Saving a drawing to a file on the user's computer where the browser allows it (the File System
//! Access API: Chrome, Edge, the installed app): the first SAVE asks where to save, every later
//! SAVE writes over that same file instead of downloading another copy; SAVE AS asks again. Other
//! browsers, exports and plots keep the download route ([`crate::download::download`]).
//!
//! The engine's delivery hook is synchronous; the picker and the write are not. A save counts as
//! done when it starts, as a download does. When the user cancels the picker, the drawing gets
//! its unsaved changes back on the next frame ([`after_frame`]), so closing still asks.
//!
//! A drawing opened through the browser's open picker ([`crate::upload`]) comes with its file's
//! handle ([`remember`]): its first SAVE writes straight to that file too (the browser asks once
//! whether the page may save changes to it). [`writes_silently`] tells the timed "save to the
//! drawing's own file" ([`cadcraft_ui_egui::save_to_file`]) which files it may write without a
//! click: those the browser already lets the page write.

use std::cell::RefCell;
use std::collections::HashMap;

use cadcraft_ui_egui::CadApp;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::js_sys;

/// What a save that ran in the background came to.
enum Outcome {
    /// The drawing named so was written to the file the user picked (its name there).
    Saved(String, String),
    /// The user cancelled the picker: the drawing named so is not saved.
    Cancelled(String),
    /// The file could not be written; it was downloaded instead.
    Downloaded(String, String),
    /// Neither worked: the drawing named so is not saved.
    Failed(String, String),
}

thread_local! {
    /// The file each drawing saves to, by the name the engine saves it under (lower case).
    static HANDLES: RefCell<HashMap<String, JsValue>> = RefCell::new(HashMap::new());
    static OUTCOMES: RefCell<Vec<Outcome>> = const { RefCell::new(Vec::new()) };
    static PENDING: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
    static REPAINT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
    /// The files (by [`key`]) the browser lets the page write without asking.
    static WRITABLE: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

/// Wake the app when an asynchronous save finishes, including when the UI is otherwise idle.
pub fn install(ctx: &egui::Context) {
    REPAINT.with(|repaint| *repaint.borrow_mut() = Some(ctx.clone()));
}

fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn extension(name: &str) -> Option<String> {
    let (_, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    ["dwg", "dxf", "dwt"].contains(&ext.as_str()).then_some(ext)
}

/// Whether this browser can write to a file the user picks (not in a cross-origin frame).
fn supported() -> bool {
    web_sys::window().is_some_and(|w| js_sys::Reflect::get(&w, &"showSaveFilePicker".into()).is_ok_and(|f| f.is_function()))
}

/// Forget an unusable file link so the next save asks where to save again.
pub fn forget(name: &str) {
    HANDLES.with(|h| h.borrow_mut().remove(&key(name)));
    WRITABLE.with(|w| w.borrow_mut().remove(&key(name)));
}

/// The drawing `name` was opened from the file `handle` links to: SAVE writes back to it.
pub fn remember(name: &str, handle: JsValue) {
    if extension(name).is_none() {
        return;
    }
    let k = key(name);
    WRITABLE.with(|w| w.borrow_mut().remove(&k));
    HANDLES.with(|h| h.borrow_mut().insert(k.clone(), handle.clone()));
    // Writable already (allowed on an earlier visit)? Then timed saves need no click either.
    wasm_bindgen_futures::spawn_local(async move {
        let options = js_sys::Object::new();
        let _ = set(&options, "mode", &"readwrite".into());
        let Ok(p) = call(&handle, "queryPermission", &[options.into()]) else { return };
        if JsFuture::from(p).await.ok().and_then(|s| s.as_string()).as_deref() == Some("granted") {
            WRITABLE.with(|w| w.borrow_mut().insert(k));
        }
    });
}

/// Whether a save of `name` would write its file without the browser asking anything.
pub fn writes_silently(name: &str) -> bool {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    supported() && WRITABLE.with(|w| w.borrow().contains(&key(name)))
}

/// Whether the drawing is waiting for the browser's picker or file write.
pub fn pending(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    PENDING.with(|p| p.borrow().contains_key(&key(name)))
}

/// Names whose asynchronous writes still have to be reported, even if a drawing was closed.
pub fn pending_names() -> Vec<String> {
    PENDING.with(|p| p.borrow().keys().cloned().collect())
}

/// Save As always uses a fresh logical key. It must not forget a different drawing's handle
/// merely because the suggested filename happens to match that drawing.
pub fn save_as_name(name: &str) -> Option<String> {
    let mut used = HANDLES.with(|h| h.borrow().keys().cloned().collect::<Vec<_>>());
    used.extend(pending_names());
    crate::upload_route::distinct_drawing_name(name, used.iter().map(String::as_str))
}

/// The engine's delivery hook ([`cadcraft_engine::cmd::file::set_deliver`]).
pub fn deliver(name: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    let Some(ext) = extension(name) else { return crate::download::download(name, mime, bytes) };
    if !supported() {
        return crate::download::download(name, mime, bytes);
    }
    let handle = HANDLES.with(|h| h.borrow().get(&key(name)).cloned());
    let (name, mime, bytes) = (name.to_string(), mime.to_string(), bytes.to_vec());
    // The picker must open now, while the click or key press that saved still counts as the user's.
    let target = match handle {
        Some(h) => Ok(Target::File(h)),
        None => pick(&name, &ext).map(Target::Picker),
    };
    PENDING.with(|p| *p.borrow_mut().entry(key(&name)).or_default() += 1);
    wasm_bindgen_futures::spawn_local(async move {
        let outcome = save(&name, &mime, &bytes, target).await;
        OUTCOMES.with(|o| o.borrow_mut().push(outcome));
        REPAINT.with(|repaint| {
            if let Some(ctx) = repaint.borrow().as_ref() {
                ctx.request_repaint();
            }
        });
    });
    Ok(())
}

/// Where a save goes: the file of an earlier save, or the one the open picker resolves to.
enum Target {
    File(JsValue),
    Picker(js_sys::Promise),
}

async fn save(name: &str, mime: &str, bytes: &[u8], target: Result<Target, String>) -> Outcome {
    let handle = match target {
        Ok(Target::File(h)) => h,
        Ok(Target::Picker(promise)) => match JsFuture::from(promise).await {
            Ok(h) => h,
            Err(e) if error_name(&e).as_deref() == Some("AbortError") => return Outcome::Cancelled(name.to_string()),
            Err(e) => return fallback(name, mime, bytes, js_error(&e)),
        },
        Err(e) => return fallback(name, mime, bytes, e),
    };
    match write(&handle, bytes).await {
        Ok(()) => {
            let shown = js_sys::Reflect::get(&handle, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_else(|| name.to_string());
            HANDLES.with(|h| h.borrow_mut().insert(key(name), handle));
            WRITABLE.with(|w| w.borrow_mut().insert(key(name)));
            Outcome::Saved(name.to_string(), shown)
        }
        Err(e) => {
            forget(name);
            fallback(name, mime, bytes, e)
        }
    }
}

fn fallback(name: &str, mime: &str, bytes: &[u8], error: String) -> Outcome {
    match crate::download::download(name, mime, bytes) {
        Ok(()) => Outcome::Downloaded(name.to_string(), error),
        Err(e) => Outcome::Failed(name.to_string(), format!("{error}; {e}")),
    }
}

/// Open the browser's save picker for a drawing called `name` (`.ext`).
fn pick(name: &str, ext: &str) -> Result<js_sys::Promise, String> {
    let window = web_sys::window().ok_or("no browser window")?;
    let open = js_sys::Reflect::get(&window, &"showSaveFilePicker".into()).map_err(|e| js_error(&e))?;
    let open: js_sys::Function = open.dyn_into().map_err(|_| "saving to a file is not available".to_string())?;
    let accept = js_sys::Object::new();
    set(&accept, "application/octet-stream", &js_sys::Array::of1(&format!(".{ext}").into()))?;
    let kind = js_sys::Object::new();
    set(&kind, "description", &format!("{} drawing", ext.to_ascii_uppercase()).into())?;
    set(&kind, "accept", &accept)?;
    let options = js_sys::Object::new();
    set(&options, "suggestedName", &name.into())?;
    set(&options, "types", &js_sys::Array::of1(&kind))?;
    set(&options, "excludeAcceptAllOption", &true.into())?;
    let promise = open.call1(&window, &options).map_err(|e| js_error(&e))?;
    promise.dyn_into().map_err(|_| "the save picker did not start".to_string())
}

/// Write `bytes` over the file `handle` points to.
async fn write(handle: &JsValue, bytes: &[u8]) -> Result<(), String> {
    let writable = JsFuture::from(call(handle, "createWritable", &[])?).await.map_err(|e| js_error(&e))?;
    let data: JsValue = js_sys::Uint8Array::from(bytes).into();
    if let Err(e) = JsFuture::from(call(&writable, "write", &[data])?).await {
        // Leave the file as it was.
        if let Ok(abort) = call(&writable, "abort", &[]) {
            let _ = JsFuture::from(abort).await;
        }
        return Err(js_error(&e));
    }
    JsFuture::from(call(&writable, "close", &[])?).await.map_err(|e| js_error(&e))?;
    Ok(())
}

fn call(target: &JsValue, method: &str, args: &[JsValue]) -> Result<js_sys::Promise, String> {
    let f: js_sys::Function =
        js_sys::Reflect::get(target, &method.into()).map_err(|e| js_error(&e))?.dyn_into().map_err(|_| format!("{method} is not available"))?;
    let r = match args {
        [] => f.call0(target),
        [a] => f.call1(target, a),
        _ => Err(JsValue::from_str("too many arguments")),
    };
    r.map_err(|e| js_error(&e))?.dyn_into().map_err(|_| format!("{method} did not return a promise"))
}

fn set(o: &js_sys::Object, k: &str, v: &JsValue) -> Result<(), String> {
    js_sys::Reflect::set(o, &k.into(), v).map(|_| ()).map_err(|e| js_error(&e))
}

fn error_name(e: &JsValue) -> Option<String> {
    js_sys::Reflect::get(e, &"name".into()).ok()?.as_string()
}

fn js_error(e: &JsValue) -> String {
    js_sys::Reflect::get(e, &"message".into()).ok().and_then(|m| m.as_string()).or_else(|| e.as_string()).unwrap_or_else(|| format!("{e:?}"))
}

/// Each frame: report the saves that finished, and give a drawing whose save was cancelled or
/// failed its unsaved changes back.
pub fn after_frame(app: &mut CadApp) {
    let outcomes = OUTCOMES.with(|o| std::mem::take(&mut *o.borrow_mut()));
    for outcome in outcomes {
        let name = match &outcome {
            Outcome::Saved(name, _) | Outcome::Downloaded(name, _) | Outcome::Cancelled(name) | Outcome::Failed(name, _) => name,
        };
        PENDING.with(|p| {
            let mut pending = p.borrow_mut();
            let k = key(name);
            if let Some(count) = pending.get_mut(&k) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    pending.remove(&k);
                }
            }
        });
        match outcome {
            Outcome::Saved(name, file) => {
                // Saved to a file, not downloaded: the status bar says so.
                for uid in uids(app, &name) {
                    app.ui.downloaded.remove(&uid);
                }
                app.set_status(cadcraft_ui_egui::tf!("Saved to {file}", file = file));
            }
            Outcome::Downloaded(name, error) => {
                app.set_status(cadcraft_ui_egui::tf!("Could not write the file ({error}); {name} was downloaded instead", error = error, name = name))
            }
            Outcome::Cancelled(name) => {
                unsaved(app, &name);
                app.set_status(cadcraft_ui_egui::tf!("Save cancelled: {name} still has unsaved changes", name = name));
            }
            Outcome::Failed(name, error) => {
                unsaved(app, &name);
                app.set_status(cadcraft_ui_egui::tf!("{name} was not saved: {error}", name = name, error = error));
            }
        }
    }
}

fn saved_as(d: &cadcraft_engine::DocState, name: &str) -> bool {
    d.path.as_deref().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p)).is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// The drawings saved as `name`.
fn uids(app: &CadApp, name: &str) -> Vec<u64> {
    app.session.docs.iter().filter(|d| saved_as(d, name)).map(|d| d.uid).collect()
}

/// Mark the drawings saved as `name` as changed since their last save.
fn unsaved(app: &mut CadApp, name: &str) {
    for d in app.session.docs.iter_mut().filter(|d| saved_as(d, name)) {
        d.saved = std::sync::Arc::new((*d.saved).clone());
    }
}
