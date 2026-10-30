//! Browser uploads: File > Open… on the web, through web-sys only. There is no file system to pick
//! a path from, so the picker is a hidden `<input type="file">`; the chosen file (or one dropped on
//! the page) is read in the background. Workspace files carry their purpose through that read
//! so they cannot be mistaken for drawings.

use std::cell::Cell;
use std::rc::Rc;

use cadcraft_ui_egui::CadApp;
use wasm_bindgen::JsCast as _;
use web_sys::js_sys;

use crate::upload_route::{self, Purpose};

/// The hidden file input (one at a time; a cancelled pick leaves it until the next one).
const INPUT_ID: &str = "cadcraft_open_input";
/// The purpose must survive asynchronous reads even when another picker opens in the meantime.
type Upload = Result<(Purpose, String, Vec<u8>), String>;

/// Files read in the background, waiting for the app's next frame.
#[derive(Clone)]
pub struct Inbox {
    files: Rc<Cell<Vec<Upload>>>,
    ctx: egui::Context,
}

impl Inbox {
    pub fn new(ctx: &egui::Context) -> Self {
        Inbox { files: Rc::default(), ctx: ctx.clone() }
    }

    /// Show the browser's file picker and return at once. A chosen file arrives through
    /// [`Self::drain`]; cancelling the picker does nothing.
    pub fn pick(&self) {
        self.pick_for(Purpose::Drawing);
    }

    pub fn pick_for(&self, purpose: Purpose) {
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
        input.set_id(INPUT_ID);
        input.set_attribute("style", "display:none").map_err(js_error)?;
        let (inbox, chosen) = (self.clone(), input.clone());
        // Called once, when a file was chosen (browsers don't fire `change` on cancel).
        let on_change = wasm_bindgen::closure::Closure::once_into_js(move || {
            if let Some(file) = chosen.files().and_then(|f| f.get(0)) {
                inbox.read(purpose, file);
            }
            chosen.remove();
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        body.append_child(&input).map_err(js_error)?;
        input.click();
        Ok(())
    }

    /// Read the files dropped on the page this frame (eframe hands them over unread on the web).
    pub fn take_dropped(&self, ctx: &egui::Context) {
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(file) = f.web_file() {
                self.read(Purpose::Drawing, file.clone());
            }
        }
    }

    /// Read `file` in the background; it arrives through [`Self::drain`]. A file too large to
    /// open is refused before it is read.
    fn read(&self, purpose: Purpose, file: web_sys::File) {
        let name = file.name();
        // `File.size` is a whole number of bytes; anything else counts as too large.
        let size = file.size();
        let len = if size.is_finite() && size >= 0.0 { size as u64 } else { u64::MAX };
        if let Some(e) = upload_route::size_error(&purpose, &name, len) {
            return self.push(Err(e));
        }
        let inbox = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let r = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(buf) => Ok((purpose, name, js_sys::Uint8Array::new(&buf).to_vec())),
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
            None => self.push(Ok((Purpose::Drawing, name, bytes))),
        }
    }

    /// A file from elsewhere refused before it was read (`error` says why).
    pub fn refuse(&self, error: String) {
        self.push(Err(error));
    }

    fn push(&self, upload: Upload) {
        let mut files = self.files.take();
        files.push(upload);
        self.files.set(files);
        self.ctx.request_repaint();
    }

    /// Open what arrived since the last frame (or report why it couldn't be read).
    pub fn drain(&self, app: &mut CadApp) {
        for upload in self.files.take() {
            match upload {
                Ok((Purpose::Drawing, name, bytes)) => app.open_bytes(&name, &bytes),
                Ok((Purpose::Lisp, name, bytes)) => match upload_route::route(&Purpose::Lisp, &name, &bytes) {
                    Ok(_) => app.open_bytes(&name, &bytes),
                    Err(error) => app.open_failed(error),
                },
                Ok((Purpose::Xref { doc, name: xref }, name, bytes)) => app.attach_xref_file(doc, &xref, &name, &bytes),
                Ok((Purpose::LayoutTemplate, name, bytes)) => {
                    // `layout.import` says on the command line which layouts it added.
                    if let Err(error) = upload_route::route(&Purpose::LayoutTemplate, &name, &bytes).and_then(|(id, params)| app.run(&id, params)) {
                        app.open_failed(error);
                    }
                }
                Ok((Purpose::PlotStyle, name, bytes)) => {
                    // The Plot Style Manager shows the loaded table; a refused file says why.
                    match upload_route::route(&Purpose::PlotStyle, &name, &bytes).and_then(|(id, params)| app.run(&id, params)) {
                        Ok(_) => app.set_status(cadcraft_ui_egui::tf!("Plot style table {name} loaded", name = name)),
                        Err(error) => app.open_failed(error),
                    }
                }
                Ok((Purpose::Workspace, name, bytes)) => match upload_route::route(&Purpose::Workspace, &name, &bytes) {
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

fn js_error(e: wasm_bindgen::JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}
