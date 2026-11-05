//! APPLOAD's library in the browser ([`cadcraft_ui_egui::appload::LispLibrary`]): the LISP files
//! loaded before, a LISP folder chosen once, and the Startup Suite, kept in IndexedDB
//! (`ubotcad-lisp`) across visits.
//!
//! Where the browser can link to files (the File System Access API: Chrome, Edge) the library
//! keeps the file's handle and reads the file afresh each time; elsewhere (Firefox, Safari) it
//! keeps a copy of the source as it was when loaded, and the dialog says when that copy was saved.
//! A linked file may need the user's permission again in a new visit: the Startup Suite then waits
//! until the user clicks "Allow and load" in APPLOAD (the browser only asks after a click), and a
//! refusal is reported, never retried behind the user's back.

use std::cell::RefCell;
use std::rc::Rc;

use cadcraft_ui_egui::appload::{LibraryFile, LispLibrary};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{IdbDatabase, IdbTransactionMode, js_sys};

use crate::lisp_list::{self, Meta};
use crate::upload::Inbox;

const DB_NAME: &str = "ubotcad-lisp";
const FILES: &str = "files";
const META: &str = "meta";
const FOLDER_KEY: &str = "folder";
/// Most entries one folder listing reads.
const MAX_FOLDER_ENTRIES: usize = 2000;

/// One kept file: what the dialog shows, and its link or copy.
#[derive(Clone)]
struct Kept {
    meta: Meta,
    handle: Option<JsValue>,
    text: Option<String>,
}

#[derive(Default)]
struct State {
    db: Option<IdbDatabase>,
    files: Vec<Kept>,
    /// The LISP folder: its handle, name and listed files (`None` until listed).
    folder: Option<(JsValue, String, Option<Vec<String>>)>,
    /// Startup Suite files waiting for permission this visit.
    waiting: Vec<String>,
    /// The folder waits for permission too (it is listed once allowed).
    folder_waiting: bool,
}

thread_local! {
    static LIBRARY: RefCell<Option<Library>> = const { RefCell::new(None) };
}

#[derive(Clone)]
pub struct Library {
    state: Rc<RefCell<State>>,
    inbox: Inbox,
    ctx: egui::Context,
}

/// Whether this browser can link to files and folders.
fn linking_supported() -> bool {
    web_sys::window().is_some_and(|w| js_sys::Reflect::get(&w, &"showDirectoryPicker".into()).is_ok_and(|f| f.is_function()))
}

impl Library {
    /// Open the library and load the Startup Suite in the background.
    pub fn open(inbox: Inbox, ctx: &egui::Context) -> Library {
        let lib = Library { state: Rc::default(), inbox, ctx: ctx.clone() };
        LIBRARY.with(|l| *l.borrow_mut() = Some(lib.clone()));
        let this = lib.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match open_db().await {
                Ok(db) => {
                    this.state.borrow_mut().db = Some(db);
                    this.restore().await;
                }
                Err(e) => log::warn!("APPLOAD library: IndexedDB unavailable: {e}"),
            }
        });
        lib
    }

    async fn restore(&self) {
        let Some(db) = self.state.borrow().db.clone() else { return };
        let mut files = match read_files(&db).await {
            Ok(files) => files,
            Err(e) => return log::warn!("APPLOAD library: {e}"),
        };
        // Newest first; storage order is by key.
        files.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.state.borrow_mut().files = files.into_iter().map(|(k, _)| k).collect();
        if let Ok(folder) = read_value(&db, META, FOLDER_KEY).await
            && !folder.is_undefined()
            && !folder.is_null()
        {
            let name = js_sys::Reflect::get(&folder, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default();
            self.state.borrow_mut().folder = Some((folder.clone(), name, None));
            if permission(&folder, false).await.as_deref() == Some("granted") {
                self.list_folder().await;
            } else {
                self.state.borrow_mut().folder_waiting = true;
            }
        }
        let startup: Vec<Kept> = self.state.borrow().files.iter().filter(|k| k.meta.startup).cloned().collect();
        for kept in startup {
            match &kept.handle {
                Some(handle) if permission(handle, false).await.as_deref() != Some("granted") => {
                    self.state.borrow_mut().waiting.push(kept.meta.name.clone());
                }
                _ => self.read(&kept, false).await,
            }
        }
        let waiting = self.state.borrow().waiting.len();
        if waiting > 0 {
            self.inbox.notice(cadcraft_ui_egui::tf!("Startup Suite: {n} file(s) wait for your permission (APPLOAD ▸ Allow and load)", n = waiting));
        }
        self.ctx.request_repaint();
    }

    /// Read `kept` (its file, or its copy) and hand it to the app as an opened LISP file.
    /// `ask`: the user clicked, so the browser may ask for permission now.
    async fn read(&self, kept: &Kept, ask: bool) {
        let name = kept.meta.name.clone();
        match (&kept.handle, &kept.text) {
            (Some(handle), _) => match read_handle(handle, ask).await {
                Ok(bytes) => self.inbox.deliver_lisp(name, bytes),
                Err(e) => self.inbox.refuse(e),
            },
            (None, Some(text)) => self.inbox.deliver_lisp(name, text.clone().into_bytes()),
            (None, None) => self.inbox.refuse(cadcraft_ui_egui::tf!("APPLOAD: {name} is no longer kept; choose it with Browse...", name = name)),
        }
    }

    /// List the LISP folder's .lsp and .dcl files.
    async fn list_folder(&self) {
        let Some(handle) = self.state.borrow().folder.as_ref().map(|f| f.0.clone()) else { return };
        let names = match folder_names(&handle).await {
            Ok(names) => lisp_list::folder_files(names),
            Err(e) => {
                self.inbox.refuse(cadcraft_ui_egui::tf!("APPLOAD: can't list the LISP folder ({e})", e = e));
                return;
            }
        };
        if let Some(f) = self.state.borrow_mut().folder.as_mut() {
            f.2 = Some(names);
        }
        self.state.borrow_mut().folder_waiting = false;
        self.ctx.request_repaint();
    }

    fn persist(&self, kept: &Kept) {
        let Some(db) = self.state.borrow().db.clone() else { return };
        let value = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&value, &"name".into(), &kept.meta.name.as_str().into());
        let _ = js_sys::Reflect::set(&value, &"startup".into(), &kept.meta.startup.into());
        let _ = js_sys::Reflect::set(&value, &"usedAt".into(), &js_sys::Date::now().into());
        if let Some(h) = &kept.handle {
            let _ = js_sys::Reflect::set(&value, &"handle".into(), h);
        }
        if let (Some(text), Some(at)) = (&kept.text, kept.meta.copy_saved_at) {
            let _ = js_sys::Reflect::set(&value, &"text".into(), &text.as_str().into());
            let _ = js_sys::Reflect::set(&value, &"savedAt".into(), &at.into());
        }
        if let Err(e) = put(&db, FILES, &lisp_list::key(&kept.meta.name), &value) {
            log::warn!("APPLOAD library: {e}");
        }
    }

    fn remove(&self, name: &str) {
        let Some(db) = self.state.borrow().db.clone() else { return };
        if let Err(e) = delete(&db, FILES, &lisp_list::key(name)) {
            log::warn!("APPLOAD library: {e}");
        }
    }

    fn find(&self, name: &str) -> Option<Kept> {
        self.state.borrow().files.iter().find(|k| lisp_list::key(&k.meta.name) == lisp_list::key(name)).cloned()
    }
}

/// A LISP file was loaded through Browse (with its handle where the browser gives one): keep it.
pub fn record(name: &str, handle: Option<JsValue>, bytes: &[u8]) {
    let Some(lib) = LIBRARY.with(|l| l.borrow().clone()) else { return };
    // Without a link, keep a copy (if it is not too large).
    let text = if handle.is_none() && bytes.len() <= lisp_list::MAX_COPY_BYTES { Some(String::from_utf8_lossy(bytes).into_owned()) } else { None };
    let copy_saved_at = text.as_ref().map(|_| js_sys::Date::now());
    let kept = {
        let mut state = lib.state.borrow_mut();
        let mut metas: Vec<Meta> = state.files.iter().map(|k| k.meta.clone()).collect();
        let dropped = lisp_list::loaded(&mut metas, name, copy_saved_at);
        let kept = Kept { meta: metas[0].clone(), handle, text };
        state.files.retain(|k| lisp_list::key(&k.meta.name) != lisp_list::key(name));
        state.files.insert(0, kept.clone());
        state.files.truncate(lisp_list::MAX_FILES);
        state.waiting.retain(|w| lisp_list::key(w) != lisp_list::key(name));
        drop(state);
        for m in dropped {
            lib.remove(&m.name);
        }
        kept
    };
    lib.persist(&kept);
    lib.ctx.request_repaint();
}

impl LispLibrary for Library {
    fn files(&self) -> Vec<LibraryFile> {
        self.state
            .borrow()
            .files
            .iter()
            .map(|k| LibraryFile {
                name: k.meta.name.clone(),
                startup: k.meta.startup,
                copy_saved_at: k.meta.copy_saved_at.filter(|_| k.handle.is_none()),
            })
            .collect()
    }

    fn load(&self, name: &str) {
        let Some(kept) = self.find(name) else { return };
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move { this.read(&kept, true).await });
    }

    fn forget(&self, name: &str) {
        let mut state = self.state.borrow_mut();
        state.files.retain(|k| lisp_list::key(&k.meta.name) != lisp_list::key(name));
        state.waiting.retain(|w| lisp_list::key(w) != lisp_list::key(name));
        drop(state);
        self.remove(name);
    }

    fn set_startup(&self, name: &str, on: bool) {
        let kept = {
            let mut state = self.state.borrow_mut();
            let Some(k) = state.files.iter_mut().find(|k| lisp_list::key(&k.meta.name) == lisp_list::key(name)) else { return };
            k.meta.startup = on;
            k.clone()
        };
        self.persist(&kept);
    }

    fn folders_supported(&self) -> bool {
        linking_supported()
    }

    fn folder(&self) -> Option<(String, Vec<String>)> {
        self.state.borrow().folder.as_ref().map(|(_, name, files)| (name.clone(), files.clone().unwrap_or_default()))
    }

    fn choose_folder(&self) {
        let Some(window) = web_sys::window() else { return };
        let options = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&options, &"id".into(), &"ubotcad-lisp".into());
        let _ = js_sys::Reflect::set(&options, &"mode".into(), &"read".into());
        // The picker must open now, while the click still counts as the user's.
        let promise = call(&window, "showDirectoryPicker", &[options.into()]);
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let handle = match promise {
                Ok(p) => JsFuture::from(p).await,
                Err(e) => Err(e),
            };
            match handle {
                Ok(handle) => {
                    let name = js_sys::Reflect::get(&handle, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default();
                    this.state.borrow_mut().folder = Some((handle.clone(), name, None));
                    if let Some(db) = this.state.borrow().db.clone()
                        && let Err(e) = put(&db, META, FOLDER_KEY, &handle)
                    {
                        log::warn!("APPLOAD library: {e}");
                    }
                    this.list_folder().await;
                }
                Err(e) if error_name(&e).as_deref() == Some("AbortError") => {}
                Err(e) => this.inbox.refuse(cadcraft_ui_egui::tf!("APPLOAD: can't open the folder ({e})", e = js_error(&e))),
            }
        });
    }

    fn load_from_folder(&self, name: &str) {
        let Some(folder) = self.state.borrow().folder.as_ref().map(|f| f.0.clone()) else { return };
        let (this, name) = (self.clone(), name.to_string());
        wasm_bindgen_futures::spawn_local(async move {
            let file = async {
                let p = call(&folder, "getFileHandle", &[name.as_str().into()])?;
                JsFuture::from(p).await
            };
            match file.await {
                Ok(handle) => match read_handle(&handle, true).await {
                    Ok(bytes) => {
                        record(&name, Some(handle), &bytes);
                        this.inbox.deliver_lisp(name, bytes);
                    }
                    Err(e) => this.inbox.refuse(e),
                },
                Err(e) => this.inbox.refuse(cadcraft_ui_egui::tf!("APPLOAD: can't read {name} ({e})", name = name, e = js_error(&e))),
            }
        });
    }

    fn waiting(&self) -> Vec<String> {
        let state = self.state.borrow();
        let mut waiting = state.waiting.clone();
        if state.folder_waiting
            && let Some((_, name, _)) = &state.folder
        {
            waiting.push(name.clone());
        }
        waiting
    }

    fn allow_waiting(&self) {
        let names = std::mem::take(&mut self.state.borrow_mut().waiting);
        let folder = self.state.borrow().folder.as_ref().filter(|_| self.state.borrow().folder_waiting).map(|f| f.0.clone());
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Some(folder) = folder {
                if permission(&folder, true).await.as_deref() == Some("granted") {
                    this.list_folder().await;
                } else {
                    this.state.borrow_mut().folder_waiting = false;
                }
            }
            for name in names {
                if let Some(kept) = this.find(&name) {
                    this.read(&kept, true).await;
                }
            }
            this.ctx.request_repaint();
        });
    }
}

/// The browser's read permission for `handle` ("granted", "prompt", "denied"); `ask`: request it.
async fn permission(handle: &JsValue, ask: bool) -> Option<String> {
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&options, &"mode".into(), &"read".into());
    let method = if ask { "requestPermission" } else { "queryPermission" };
    let p = call(handle, method, &[options.into()]).ok()?;
    JsFuture::from(p).await.ok()?.as_string()
}

/// Read the file `handle` links to, asking for permission when `ask` (after a click).
async fn read_handle(handle: &JsValue, ask: bool) -> Result<Vec<u8>, String> {
    let name = js_sys::Reflect::get(handle, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default();
    match permission(handle, ask).await.as_deref() {
        Some("granted") => {}
        // queryPermission is missing in some browsers: try reading anyway.
        None => {}
        Some(_) => {
            return Err(cadcraft_ui_egui::tf!("APPLOAD: the browser was not allowed to read {name}; choose it again with Browse...", name = name));
        }
    }
    let read = async {
        let file = JsFuture::from(call(handle, "getFile", &[])?).await?;
        let file: web_sys::File = file.dyn_into().map_err(|_| JsValue::from_str("not a file"))?;
        let size = file.size();
        if !size.is_finite() || size > 64.0 * 1024.0 * 1024.0 {
            return Err(JsValue::from_str("the file is too large"));
        }
        let buf = JsFuture::from(file.array_buffer()).await?;
        Ok(js_sys::Uint8Array::new(&buf).to_vec())
    };
    read.await.map_err(|e| cadcraft_ui_egui::tf!("APPLOAD: can't read {name} ({e}); it may have been moved", name = name, e = js_error(&e)))
}

/// The names of the files directly in folder `handle`.
async fn folder_names(handle: &JsValue) -> Result<Vec<String>, String> {
    let iter = js_sys::Reflect::get(handle, &"values".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .ok_or("this browser cannot list folders")?
        .call0(handle)
        .map_err(|e| js_error(&e))?;
    let mut names = Vec::new();
    for _ in 0..MAX_FOLDER_ENTRIES {
        let next = JsFuture::from(call(&iter, "next", &[]).map_err(|e| js_error(&e))?).await.map_err(|e| js_error(&e))?;
        if js_sys::Reflect::get(&next, &"done".into()).is_ok_and(|d| d.is_truthy()) {
            break;
        }
        let entry = js_sys::Reflect::get(&next, &"value".into()).map_err(|e| js_error(&e))?;
        let kind = js_sys::Reflect::get(&entry, &"kind".into()).ok().and_then(|k| k.as_string());
        if kind.as_deref() == Some("file")
            && let Some(name) = js_sys::Reflect::get(&entry, &"name".into()).ok().and_then(|n| n.as_string())
        {
            names.push(name);
        }
    }
    Ok(names)
}

async fn open_db() -> Result<IdbDatabase, String> {
    let factory = web_sys::window().and_then(|w| w.indexed_db().ok().flatten()).ok_or("no IndexedDB")?;
    let request = factory.open_with_u32(DB_NAME, 1).map_err(|e| js_error(&e))?;
    let upgrade = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
        let Some(db) = e.target().and_then(|t| t.dyn_into::<web_sys::IdbOpenDbRequest>().ok()).and_then(|r| r.result().ok()) else { return };
        let db: IdbDatabase = db.unchecked_into();
        for store in [FILES, META] {
            if !db.object_store_names().contains(store) {
                let _ = db.create_object_store(store);
            }
        }
    });
    request.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
    let result = crate::idb::with_timeout(crate::idb::request_future(&request)).await;
    request.set_onupgradeneeded(None);
    drop(upgrade);
    result.map(|db| db.unchecked_into()).map_err(|e| e.message())
}

/// Every kept file and when it was last used.
async fn read_files(db: &IdbDatabase) -> Result<Vec<(Kept, f64)>, String> {
    let store = db.transaction_with_str(FILES).and_then(|t| t.object_store(FILES)).map_err(|e| js_error(&e))?;
    let all = crate::idb::request_future(&store.get_all().map_err(|e| js_error(&e))?).await.map_err(|e| e.message())?;
    let get = |v: &JsValue, k: &str| js_sys::Reflect::get(v, &k.into()).ok().filter(|x| !x.is_undefined() && !x.is_null());
    let mut out = Vec::new();
    for v in js_sys::Array::from(&all).iter().take(lisp_list::MAX_FILES) {
        let Some(name) = get(&v, "name").and_then(|n| n.as_string()) else { continue };
        let handle = get(&v, "handle");
        let text = get(&v, "text").and_then(|t| t.as_string());
        let copy_saved_at = get(&v, "savedAt").and_then(|t| t.as_f64()).filter(|_| text.is_some());
        let startup = get(&v, "startup").is_some_and(|s| s.is_truthy());
        let used = get(&v, "usedAt").and_then(|t| t.as_f64()).unwrap_or(0.0);
        out.push((Kept { meta: Meta { name, startup, copy_saved_at }, handle, text }, used));
    }
    Ok(out)
}

async fn read_value(db: &IdbDatabase, store: &str, key: &str) -> Result<JsValue, String> {
    let s = db.transaction_with_str(store).and_then(|t| t.object_store(store)).map_err(|e| js_error(&e))?;
    crate::idb::request_future(&s.get(&key.into()).map_err(|e| js_error(&e))?).await.map_err(|e| e.message())
}

fn put(db: &IdbDatabase, store: &str, key: &str, value: &JsValue) -> Result<(), String> {
    let s = db.transaction_with_str_and_mode(store, IdbTransactionMode::Readwrite).and_then(|t| t.object_store(store)).map_err(|e| js_error(&e))?;
    s.put_with_key(value, &key.into()).map(|_| ()).map_err(|e| js_error(&e))
}

fn delete(db: &IdbDatabase, store: &str, key: &str) -> Result<(), String> {
    let s = db.transaction_with_str_and_mode(store, IdbTransactionMode::Readwrite).and_then(|t| t.object_store(store)).map_err(|e| js_error(&e))?;
    s.delete(&key.into()).map(|_| ()).map_err(|e| js_error(&e))
}

fn call(target: &JsValue, method: &str, args: &[JsValue]) -> Result<js_sys::Promise, JsValue> {
    let f: js_sys::Function =
        js_sys::Reflect::get(target, &method.into())?.dyn_into().map_err(|_| JsValue::from_str(&format!("{method} is not available")))?;
    let r = f.apply(target, &args.iter().collect::<js_sys::Array>())?;
    r.dyn_into().map_err(|_| JsValue::from_str(&format!("{method} did not return a promise")))
}

fn error_name(e: &JsValue) -> Option<String> {
    js_sys::Reflect::get(e, &"name".into()).ok().and_then(|n| n.as_string())
}

fn js_error(e: &JsValue) -> String {
    js_sys::Reflect::get(e, &"message".into()).ok().and_then(|m| m.as_string()).or_else(|| e.as_string()).unwrap_or_else(|| format!("{e:?}"))
}
