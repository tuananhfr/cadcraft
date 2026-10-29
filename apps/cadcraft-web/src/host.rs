//! The `postMessage` bridge to a same-origin parent page (`?host=parent`), for pages that embed
//! CADCraft in an `<iframe>` (such as a Nextcloud app). Messages are plain objects with a `type`:
//!
//! - `cadcraft:ready` (to the parent): `{ version }`, plus `ack: true` in ack mode (`&ack=1`
//!   next to `host=parent`; any other `ack` value is ignored). The app is listening; send a drawing now.
//! - `cadcraft:open` (from the parent): `{ name, bytes }`, bytes an `ArrayBuffer` or
//!   `Uint8Array`. It opens like a file picked with File › Open or dropped on the window.
//! - `cadcraft:save` (to the parent): `{ name, bytes }` (a transferred `ArrayBuffer`) for every
//!   file CADCraft would otherwise download (SAVE, SAVEAS, exports): it replaces the engine's
//!   delivery hook. The parent stores the file and reports failures itself.
//! - Ack mode: a drawing file (SAVE, SAVEAS) goes out as `cadcraft:save` with
//!   `{ id, name, bytes, report }` instead: `id` a number counting up from 1, `bytes` a transferred
//!   `ArrayBuffer`, `report` the Cloud `SaveReport` (snake_case) as an object. The drawing stays
//!   unsaved until the parent answers `cadcraft:saved` (from the parent) with `{ id, ok, error? }`:
//!   `ok` true once the file is durably stored, false (with a short `error`) when it was not.
//!   No answer within three minutes counts as a failure. Exports (SVG, PNG, PDF, plots) are not
//!   posted in this mode: the parent can only store drawings, so they download in the browser.
//!   A confirmed save makes the app send `cadcraft:dirty` again, since the parent clears its flag.
//! - `cadcraft:dirty` (to the parent): `{ dirty }` whenever unsaved changes appear or go away.
//! - `cadcraft:failed` (to the parent): `{ error }` when the app couldn't start.
//!
//! Only the parent window on the page's own origin is heard or answered. In host mode the app
//! starts on the Start tab rather than an empty Drawing1, and the parent guards leaving the page.

use std::cell::{Cell, RefCell};

use cadcraft_engine::cmd::file::{StoreRequest, Stored};
use cadcraft_ui_egui::CadApp;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use web_sys::js_sys;

/// Longest file name taken from the parent page.
const MAX_NAME_CHARS: usize = 255;

/// Longest error text taken from the parent page.
const MAX_ERROR_CHARS: usize = 500;

/// Largest id a JS number holds exactly (2^53).
const MAX_SAVE_ID: f64 = 9_007_199_254_740_992.0;

thread_local! {
    /// The id the next drawing save goes out under; here, not in [`Bridge`], because that is cloned.
    static NEXT_SAVE_ID: Cell<u64> = const { Cell::new(1) };

    /// The bridge [`deliver`] posts through (the engine's hook is a plain `fn`).
    static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };

    /// Set when the parent confirmed a save: it then clears its own dirty flag, so the next report
    /// must go out even if the drawing's state did not change.
    static RESEND_DIRTY: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone)]
pub struct Bridge {
    window: web_sys::Window,
    parent: web_sys::Window,
    origin: String,
    /// Drawing saves wait for the parent's `cadcraft:saved`.
    ack: bool,
}

/// The unsaved-changes state last reported to the parent.
#[derive(Default)]
pub struct DirtyReport(Cell<Option<bool>>);

impl Bridge {
    /// `None` when the page isn't framed (there is no parent to talk to).
    pub fn new(ack: bool) -> Option<Self> {
        let window = web_sys::window()?;
        let parent = window.parent().ok().flatten()?;
        if js_sys::Object::is(&parent, &window) {
            return None;
        }
        let origin = window.location().origin().ok()?;
        Some(Self { window, parent, origin, ack })
    }

    /// Make this the bridge [`deliver`] uses.
    pub fn install(&self) {
        BRIDGE.with(|b| *b.borrow_mut() = Some(self.clone()));
    }

    pub fn ack(&self) -> bool {
        self.ack
    }

    pub fn post_ready(&self) {
        let mut fields = vec![("type", "cadcraft:ready".into()), ("version", env!("CARGO_PKG_VERSION").into())];
        if self.ack {
            fields.push(("ack", true.into()));
        }
        self.send(&fields);
    }

    pub fn post_failed(&self, error: &str) {
        self.send(&[("type", "cadcraft:failed".into()), ("error", error.into())]);
    }

    /// Hear drawings from the parent; they arrive through the upload inbox.
    pub fn listen(&self, inbox: crate::upload::Inbox) {
        let parent = self.parent.clone();
        let origin = self.origin.clone();
        let ack = self.ack;
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            if event.origin() != origin || !event.source().is_some_and(|s| js_sys::Object::is(&s, &parent)) {
                return;
            }
            let data = event.data();
            match string(&data, "type").as_deref() {
                Some("cadcraft:open") => {}
                Some("cadcraft:saved") if ack => {
                    if let Some((id, result)) = saved_answer(&data) {
                        if result.is_ok() {
                            RESEND_DIRTY.with(|r| r.set(true));
                        }
                        inbox.settle_save(id, result);
                    }
                    return;
                }
                _ => return,
            }
            let name = string(&data, "name")
                .filter(|n| !n.trim().is_empty())
                .map(|n| n.chars().take(MAX_NAME_CHARS).collect())
                .unwrap_or_else(|| "Drawing.dxf".to_string());
            // Refuse an oversized drawing before copying it into the app's memory.
            let Some(array) = byte_array(&data) else { return };
            if let Some(e) = CadApp::open_size_error(&name, u64::from(array.length())) {
                inbox.refuse(e);
                return;
            }
            inbox.receive(name, array.to_vec());
        });
        if self.window.add_event_listener_with_callback("message", on_message.as_ref().unchecked_ref()).is_ok() {
            // The listener lives as long as the page.
            on_message.forget();
        }
    }

    /// After each frame: tell the parent when unsaved changes appear or go away.
    pub fn report_dirty(&self, app: &CadApp, reported: &DirtyReport) {
        let dirty = app.session.docs.iter().any(|d| d.is_dirty());
        if RESEND_DIRTY.with(|r| r.replace(false)) {
            reported.0.set(None);
        }
        if reported.0.get() != Some(dirty) && self.send(&[("type", "cadcraft:dirty".into()), ("dirty", dirty.into())]) {
            reported.0.set(Some(dirty));
        }
    }

    fn post_save(&self, id: Option<u64>, name: &str, bytes: &[u8], report: Option<&serde_json::Value>) -> Result<(), String> {
        let buffer = js_sys::Uint8Array::from(bytes).buffer();
        let mut fields = vec![("type", "cadcraft:save".into()), ("name", name.into()), ("bytes", buffer.clone().into())];
        if let Some(id) = id {
            fields.push(("id", (id as f64).into()));
        }
        if let Some(report) = report {
            let parsed = js_sys::JSON::parse(&report.to_string()).map_err(|_| "couldn't build the save report".to_string())?;
            fields.push(("report", parsed));
        }
        let message = message(&fields).ok_or_else(|| "couldn't build the message".to_string())?;
        self.parent
            .post_message_with_transfer(&message, &self.origin, &js_sys::Array::of1(&buffer))
            .map_err(|e| e.as_string().unwrap_or_else(|| format!("{e:?}")))
    }

    /// Post a message to the parent; false if it couldn't be sent.
    fn send(&self, fields: &[(&str, JsValue)]) -> bool {
        message(fields).is_some_and(|m| self.parent.post_message(&m, &self.origin).is_ok())
    }
}

/// The engine's delivery hook in host mode ([`cadcraft_engine::cmd::file::set_deliver`]): hand
/// the file to the parent page. `Ok` once it was posted; the engine then counts a drawing as saved.
pub fn deliver(name: &str, _mime: &str, bytes: &[u8]) -> Result<(), String> {
    let bridge = BRIDGE.with(|b| b.borrow().clone()).ok_or("the page that embeds UbotCAD is gone")?;
    bridge.post_save(None, name, bytes, None)
}

/// The engine's drawing-store hook in ack mode ([`cadcraft_engine::cmd::file::set_store_drawing`]):
/// send the drawing with its save report; the parent answers with `cadcraft:saved` under the id.
pub fn store_drawing(req: &StoreRequest<'_>) -> Result<Stored, String> {
    let bridge = BRIDGE.with(|b| b.borrow().clone()).ok_or("the page that embeds UbotCAD is gone")?;
    let id = NEXT_SAVE_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    bridge.post_save(Some(id), req.name, req.bytes, Some(req.report))?;
    Ok(Stored::Pending(id))
}

/// `{ id, ok, error? }` of a `cadcraft:saved`; `None` when malformed.
fn saved_answer(data: &JsValue) -> Option<(u64, Result<(), String>)> {
    let id = js_sys::Reflect::get(data, &JsValue::from_str("id")).ok()?.as_f64()?;
    if !id.is_finite() || id.fract() != 0.0 || !(1.0..=MAX_SAVE_ID).contains(&id) {
        return None;
    }
    let ok = js_sys::Reflect::get(data, &JsValue::from_str("ok")).ok()?.as_bool()?;
    if ok {
        return Some((id as u64, Ok(())));
    }
    let error = string(data, "error")
        .map(|e| e.chars().take(MAX_ERROR_CHARS).collect::<String>())
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| "the host could not store the drawing".to_string());
    Some((id as u64, Err(error)))
}

fn message(fields: &[(&str, JsValue)]) -> Option<js_sys::Object> {
    let m = js_sys::Object::new();
    for (key, value) in fields {
        js_sys::Reflect::set(&m, &JsValue::from_str(key), value).ok()?;
    }
    Some(m)
}

fn string(data: &JsValue, key: &str) -> Option<String> {
    js_sys::Reflect::get(data, &JsValue::from_str(key)).ok()?.as_string()
}

/// `bytes` (an `ArrayBuffer` or `Uint8Array`) as a view, not yet copied.
fn byte_array(data: &JsValue) -> Option<js_sys::Uint8Array> {
    let bytes = js_sys::Reflect::get(data, &JsValue::from_str("bytes")).ok()?;
    if let Some(array) = bytes.dyn_ref::<js_sys::Uint8Array>() {
        Some(array.clone())
    } else if bytes.is_instance_of::<js_sys::ArrayBuffer>() {
        Some(js_sys::Uint8Array::new(&bytes))
    } else {
        None
    }
}
