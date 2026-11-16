//! Browser uploads: File > Open… on the web, through web-sys only. There is no file system to pick
//! a path from, so the picker is a hidden `<input type="file">`; the chosen file (or one dropped on
//! the page) is read in the background. Workspace files carry their purpose through that read
//! so they cannot be mistaken for drawings.
//!
//! Where the browser has an open picker that links to the file (`showOpenFilePicker`: Chrome,
//! Edge), drawings and LISP files are picked with it instead: a drawing's SAVE then writes back to
//! the file it came from ([`crate::web_files::remember`]) and APPLOAD keeps the LISP file's link
//! ([`crate::lisp_library::record`]). Elsewhere APPLOAD keeps a copy of the LISP source.

use std::cell::Cell;
use std::rc::Rc;

use cadcraft_ui_egui::CadApp;
use wasm_bindgen::JsCast as _;
use web_sys::js_sys;

use crate::upload_route::{self, Purpose};

/// The hidden file input (one at a time; a cancelled pick leaves it until the next one).
const INPUT_ID: &str = "cadcraft_open_input";
/// The purpose must survive asynchronous reads even when another picker opens in the meantime.
type Upload = Result<(Purpose, String, Vec<u8>, Option<wasm_bindgen::JsValue>), String>;

/// The host's answer to a drawing save: the id it was sent under and whether it is stored.
pub type HostSave = (u64, Result<(), String>);

/// Files read in the background, waiting for the app's next frame.
#[derive(Clone)]
pub struct Inbox {
    files: Rc<Cell<Vec<Upload>>>,
    /// Messages for the command line and status bar (not errors).
    notices: Rc<Cell<Vec<String>>>,
    saves: Rc<Cell<Vec<HostSave>>>,
    ctx: egui::Context,
}

impl Inbox {
    pub fn new(ctx: &egui::Context) -> Self {
        Inbox { files: Rc::default(), notices: Rc::default(), saves: Rc::default(), ctx: ctx.clone() }
    }

    /// Show the browser's file picker and return at once. A chosen file arrives through
    /// [`Self::drain`]; cancelling the picker does nothing.
    pub fn pick(&self) {
        self.pick_for(Purpose::Drawing);
    }

    pub fn pick_for(&self, purpose: Purpose) {
        if matches!(purpose, Purpose::Drawing | Purpose::Lisp) && linking_picker() {
            return self.show_linking_picker(purpose);
        }
        if let Err(e) = self.show_picker(purpose) {
            self.push(Err(format!("Open: the browser's file picker is not available ({e})")));
        }
    }

    fn show_picker(&self, purpose: Purpose) -> Result<(), String> {
        let document = web_sys::window().and_then(|w| w.document()).ok_or("no browser document")?;
        let body = document.body().ok_or("the page has no body")?;
        if let Some(old) = document.get_element_by_id(INPUT_ID) {
            old.remove();
        }
        let input = document
            .create_element("input")
            .map_err(js_error)?
            .dyn_into::<web_sys::HtmlInputElement>()
            .map_err(|_| "could not create a file input".to_string())?;
        input.set_type("file");
        input.set_accept(upload_route::accept(&purpose));
        // Plot style tables come several at a time, as from AutoCAD's folder of .ctb files.
        let many = purpose == Purpose::PlotStyle;
        input.set_multiple(many);
        input.set_id(INPUT_ID);
        input.set_attribute("style", "display:none").map_err(js_error)?;
        let (inbox, chosen) = (self.clone(), input.clone());
        // Called once, when a file was chosen (browsers don't fire `change` on cancel).
        let on_change = wasm_bindgen::closure::Closure::once_into_js(move || {
            if let Some(files) = chosen.files() {
                let count = if many { files.length() } else { files.length().min(1) };
                for i in 0..count {
                    if let Some(file) = files.get(i) {
                        inbox.read(purpose.clone(), file);
                    }
                }
            }
            chosen.remove();
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        body.append_child(&input).map_err(js_error)?;
        input.click();
        Ok(())
    }

    /// The browser's open picker that hands over the file's handle with the file. Cancelling it
    /// does nothing; a picker refused (a cross-origin frame) falls back to the file input.
    fn show_linking_picker(&self, purpose: Purpose) {
        let Some(window) = web_sys::window() else { return };
        let lisp = purpose == Purpose::Lisp;
        let accept = js_sys::Object::new();
        let extensions: js_sys::Array = upload_route::accept(&purpose).split(',').map(wasm_bindgen::JsValue::from_str).collect();
        let _ = js_sys::Reflect::set(&accept, &"application/octet-stream".into(), &extensions);
        let kind = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&kind, &"description".into(), &(if lisp { "AutoLISP" } else { "Drawing" }).into());
        let _ = js_sys::Reflect::set(&kind, &"accept".into(), &accept);
        let options = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&options, &"types".into(), &js_sys::Array::of1(&kind));
        let _ = js_sys::Reflect::set(&options, &"id".into(), &(if lisp { "ubotcad-lisp" } else { "ubotcad-drawing" }).into());
        // Opened now, while the click that asked still counts as the user's.
        let picked = js_sys::Reflect::get(&window, &"showOpenFilePicker".into())
            .ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
            .and_then(|f| f.call1(&window, &options).ok())
            .and_then(|p| p.dyn_into::<js_sys::Promise>().ok());
        let Some(picked) = picked else {
            if let Err(e) = self.show_picker(purpose) {
                self.push(Err(format!("Open: the browser's file picker is not available ({e})")));
            }
            return;
        };
        let inbox = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let handle = match wasm_bindgen_futures::JsFuture::from(picked).await {
                Ok(handles) => js_sys::Array::from(&handles).get(0),
                Err(e) if js_sys::Reflect::get(&e, &"name".into()).ok().and_then(|n| n.as_string()).as_deref() == Some("AbortError") => return,
                Err(_) => {
                    // Not allowed here (a cross-origin frame): the plain file input still works.
                    if let Err(e) = inbox.show_picker(purpose) {
                        inbox.push(Err(format!("Open: the browser's file picker is not available ({e})")));
                    }
                    return;
                }
            };
            let getter = js_sys::Reflect::get(&handle, &"getFile".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
            let promise = getter.and_then(|get| get.call0(&handle).ok()).and_then(|p| p.dyn_into::<js_sys::Promise>().ok());
            let file = match promise {
                Some(p) => wasm_bindgen_futures::JsFuture::from(p).await.ok().and_then(|f| f.dyn_into::<web_sys::File>().ok()),
                None => None,
            };
            match file {
                Some(file) => {
                    let name = file.name();
                    inbox.read_linked(purpose, file, name, Some(handle));
                }
                None => inbox.push(Err("Open: could not read the chosen file".to_string())),
            }
        });
    }

    /// Pictures pasted on the page (Ctrl+V of a screenshot or a copied image): read and placed
    /// with IMAGEATTACH. eframe hands only pasted text to the app, so the page listens itself,
    /// before eframe (capture), and takes the first image of the clipboard.
    pub fn listen_paste(&self) {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
        let inbox = self.clone();
        let on_paste = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::ClipboardEvent)>::new(move |e: web_sys::ClipboardEvent| {
            // Cells copied from Excel come with a picture of them too: paste the cells (egui gets
            // their text; their HTML tells merged cells and column widths), not the picture.
            if let Some(data) = e.clipboard_data() {
                let text = data.get_data("text/plain").unwrap_or_default();
                let html = data.get_data("text/html").unwrap_or_default();
                if !text.trim().is_empty()
                    && (cadcraft_ui_egui::clipboard::looks_like_sheet(&text) || html.to_ascii_lowercase().contains("<td"))
                {
                    if !html.is_empty() {
                        cadcraft_ui_egui::clipboard::offer_html(&inbox.ctx, html);
                    }
                    return;
                }
            }
            let Some(files) = e.clipboard_data().and_then(|d| d.files()) else { return };
            for i in 0..files.length() {
                let Some(file) = files.get(i) else { continue };
                let kind = file.type_();
                if !kind.starts_with("image/") {
                    continue;
                }
                e.prevent_default();
                let name = file.name();
                if cadcraft_ui_egui::image_attach::is_image_name(&name) {
                    inbox.read(Purpose::Image, file);
                } else {
                    // A pasted screenshot may come unnamed; anything but PNG/JPEG is refused by
                    // IMAGEATTACH with the reason.
                    let ext = if kind == "image/jpeg" { "jpg" } else { "png" };
                    let file_name = if name.is_empty() { format!("image.{ext}") } else { format!("{name}.{ext}") };
                    inbox.read_as(Purpose::Image, file, file_name);
                }
                return;
            }
        });
        let _ = document.add_event_listener_with_callback_and_bool("paste", on_paste.as_ref().unchecked_ref(), true);
        on_paste.forget();
    }

    /// Read the files dropped on the page this frame (eframe hands them over unread on the web).
    pub fn take_dropped(&self, ctx: &egui::Context) {
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(file) = f.web_file() {
                // A dropped picture is placed with IMAGEATTACH, a drawing opened.
                let purpose = if cadcraft_ui_egui::image_attach::is_image_name(&file.name()) { Purpose::Image } else { Purpose::Drawing };
                self.read(purpose, file.clone());
            }
        }
    }

    /// Read `file` in the background; it arrives through [`Self::drain`]. A file too large to
    /// open is refused before it is read.
    fn read(&self, purpose: Purpose, file: web_sys::File) {
        let name = file.name();
        self.read_as(purpose, file, name);
    }

    /// [`Self::read`] with the file known as `name`.
    fn read_as(&self, purpose: Purpose, file: web_sys::File, name: String) {
        self.read_linked(purpose, file, name, None);
    }

    /// [`Self::read_as`] for a file picked with its `handle` (where the browser gives one).
    fn read_linked(&self, purpose: Purpose, file: web_sys::File, name: String, handle: Option<wasm_bindgen::JsValue>) {
        // `File.size` is a whole number of bytes; anything else counts as too large.
        let size = file.size();
        let len = if size.is_finite() && size >= 0.0 { size as u64 } else { u64::MAX };
        if let Some(e) = upload_route::size_error(&purpose, &name, len) {
            return self.push(Err(e));
        }
        let inbox = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let r = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(buf) => {
                    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
                    let drawing_handle = match (&purpose, handle) {
                        (Purpose::Drawing, handle) => handle,
                        (Purpose::Lisp, handle) if cadcraft_ui_egui::is_lisp_file(&name) => {
                            crate::lisp_library::record(&name, handle, &bytes);
                            None
                        }
                        _ => None,
                    };
                    Ok((purpose, name, bytes, drawing_handle))
                }
                Err(e) => Err(format!("Open: could not read {name}: {}", js_error(e))),
            };
            inbox.push(r);
        });
    }

    /// A file read elsewhere (sent by the page embedding CADCraft): opened on the next frame like
    /// a picked file, or refused when too large to open.
    pub fn receive(&self, name: String, bytes: Vec<u8>) {
        match CadApp::open_size_error(&name, bytes.len() as u64) {
            Some(e) => self.push(Err(e)),
            None => self.push(Ok((Purpose::Drawing, name, bytes, None))),
        }
    }

    /// A LISP file read by APPLOAD's library: loaded on the next frame as a picked one.
    pub fn deliver_lisp(&self, name: String, bytes: Vec<u8>) {
        self.push(Ok((Purpose::Lisp, name, bytes, None)));
    }

    /// A message for the command line and status bar on the next frame.
    pub fn notice(&self, message: String) {
        let mut notices = self.notices.take();
        notices.push(message);
        self.notices.set(notices);
        self.ctx.request_repaint();
    }

    /// A file from elsewhere refused before it was read (`error` says why).
    pub fn refuse(&self, error: String) {
        self.push(Err(error));
    }

    /// The parent page's answer to a drawing save, handed to the app on the next frame.
    pub fn settle_save(&self, id: u64, result: Result<(), String>) {
        let mut saves = self.saves.take();
        saves.push((id, result));
        self.saves.set(saves);
        self.ctx.request_repaint();
    }

    fn push(&self, upload: Upload) {
        let mut files = self.files.take();
        files.push(upload);
        self.files.set(files);
        self.ctx.request_repaint();
    }

    /// Open what arrived since the last frame (or report why it couldn't be read).
    pub fn drain(&self, app: &mut CadApp) {
        for (id, result) in self.saves.take() {
            app.push_host_save(id, result);
        }
        for message in self.notices.take() {
            app.session.echo(message.clone());
            app.set_status(message);
        }
        for upload in self.files.take() {
            match upload {
                Ok((Purpose::Drawing, name, bytes, handle)) => {
                    let name = if app.services.save_pending.is_some() {
                        let mut used = crate::web_files::pending_names();
                        for d in &app.session.docs {
                            if let Some(path) = &d.path {
                                used.push(path.rsplit(['/', '\\']).next().unwrap_or(path).to_string());
                            }
                            for format in cadcraft_ui_egui::SaveFormat::ALL {
                                used.push(format.suggested_name(Some(&d.title)));
                            }
                        }
                        let Some(name) = upload_route::distinct_drawing_name(&name, used.iter().map(String::as_str)) else {
                            app.open_failed("Open: could not read the chosen file");
                            continue;
                        };
                        name
                    } else {
                        name
                    };
                    let before = app.session.state().ok().map(|d| d.uid);
                    app.open_bytes(&name, &bytes);
                    if let Some(handle) = handle
                        && let Ok(d) = app.session.state_mut()
                        && Some(d.uid) != before
                    {
                        // Byte imports normally have no path. A linked file needs its name as
                        // the save path, or QSAVE invokes Save As and discards the open handle.
                        d.path = Some(name.clone());
                        crate::web_files::remember(&name, handle);
                    }
                }
                Ok((Purpose::Lisp, name, bytes, _)) => match upload_route::route(&Purpose::Lisp, &name, &bytes) {
                    Ok(_) => app.open_bytes(&name, &bytes),
                    Err(error) => app.open_failed(error),
                },
                Ok((Purpose::Xref { doc, name: xref }, name, bytes, _)) => app.attach_xref_file(doc, &xref, &name, &bytes),
                Ok((Purpose::Image, name, bytes, _)) => app.attach_image_bytes(&name, bytes),
                Ok((purpose @ (Purpose::Linetype | Purpose::Pattern), name, bytes, _)) => match upload_route::route(&purpose, &name, &bytes) {
                    Ok(_) => cadcraft_ui_egui::linepat::received(app, &name, &bytes),
                    Err(error) => app.open_failed(error),
                },
                Ok((Purpose::LayoutTemplate, name, bytes, _)) => {
                    // `layout.import` says on the command line which layouts it added.
                    if let Err(error) = upload_route::route(&Purpose::LayoutTemplate, &name, &bytes).and_then(|(id, params)| app.run(&id, params)) {
                        app.open_failed(error);
                    }
                }
                Ok((Purpose::PlotStyle, name, bytes, _)) => {
                    // The Plot Style Manager shows the loaded table; a refused file says why.
                    match upload_route::route(&Purpose::PlotStyle, &name, &bytes).and_then(|(id, params)| app.run(&id, params)) {
                        Ok(_) => app.set_status(cadcraft_ui_egui::tf!("Plot style table {name} loaded", name = name)),
                        Err(error) => app.open_failed(error),
                    }
                }
                Ok((Purpose::Workspace, name, bytes, _)) => match upload_route::route(&Purpose::Workspace, &name, &bytes) {
                    Ok((_, params)) => {
                        if let Some(text) = params.get("text").and_then(serde_json::Value::as_str) {
                            app.open_import_preview(text.to_string());
                        }
                    }
                    Err(error) => app.open_failed(error),
                },
                Err(e) => app.open_failed(e),
            }
        }
    }
}

/// Whether the browser has the open picker that links to the picked file (Chrome, Edge).
fn linking_picker() -> bool {
    web_sys::window().is_some_and(|w| js_sys::Reflect::get(&w, &"showOpenFilePicker".into()).is_ok_and(|f| f.is_function()))
}

fn js_error(e: wasm_bindgen::JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}
