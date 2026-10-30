use std::cell::Cell;
use std::rc::Rc;

use cadcraft_ui_egui::fullscreen::FullscreenHost;
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};

#[derive(Clone, Default)]
pub struct WebFullscreen {
    events: Rc<Cell<Option<bool>>>,
    installed: bool,
}

impl WebFullscreen {
    pub(crate) fn take_event(&self) -> Option<bool> {
        self.events.take()
    }
}

impl FullscreenHost for WebFullscreen {
    fn request(&self) -> Result<(), String> {
        let document = web_sys::window().and_then(|window| window.document()).ok_or("document unavailable")?;
        if !self.installed || !document.fullscreen_enabled() {
            return Err("fullscreen unavailable".into());
        }
        let element = document.document_element().ok_or("document element unavailable")?;
        self.events.set(None);
        element.request_fullscreen().map_err(|error| format!("{error:?}"))?;
        keyboard("lock", Some(&js_sys::Array::of1(&JsValue::from_str("Escape"))));
        Ok(())
    }

    fn exit(&self) {
        keyboard("unlock", None);
        if let Some(document) = web_sys::window().and_then(|window| window.document())
            && document.fullscreen_element().is_some()
        {
            document.exit_fullscreen();
        }
    }

    fn is_active(&self) -> bool {
        web_sys::window().and_then(|window| window.document()).is_some_and(|document| document.fullscreen_element().is_some())
    }
}

/// `navigator.keyboard.lock(["Escape"])` / `unlock()` where the browser has the Keyboard Lock API
/// (Chromium): in full screen a short Escape then reaches the app, which uses it to cancel commands,
/// and only holding Escape leaves full screen. Elsewhere the browser keeps leaving on Escape.
/// Called through Reflect because web-sys gates `Keyboard` behind `web_sys_unstable_apis`.
fn keyboard(method: &str, codes: Option<&js_sys::Array>) {
    let Some(window) = web_sys::window() else { return };
    let Ok(keyboard) = js_sys::Reflect::get(&window.navigator(), &JsValue::from_str("keyboard")) else { return };
    let Ok(function) = js_sys::Reflect::get(&keyboard, &JsValue::from_str(method)).and_then(|f| f.dyn_into::<js_sys::Function>()) else { return };
    let result = match codes {
        Some(codes) => function.call1(&keyboard, codes),
        None => function.call0(&keyboard),
    };
    // lock() returns a promise that rejects outside full screen; nothing depends on it.
    if let Ok(promise) = result.and_then(|value| value.dyn_into::<js_sys::Promise>()) {
        let ignore = Closure::<dyn FnMut(JsValue)>::new(|_| {});
        let _ = promise.catch(&ignore);
        ignore.forget();
    }
}

pub fn install(shell: &crate::web::Shell) -> Result<WebFullscreen, JsValue> {
    let document = web_sys::window().and_then(|window| window.document()).ok_or_else(|| JsValue::from_str("document unavailable"))?;
    let events = Rc::new(Cell::new(None));
    let on_change = {
        let document = document.clone();
        let events = Rc::clone(&events);
        let ctx = shell.7.clone();
        Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            events.set(Some(document.fullscreen_element().is_some()));
            ctx.request_repaint();
        })
    };
    let on_error = {
        let events = Rc::clone(&events);
        let ctx = shell.7.clone();
        Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            events.set(Some(false));
            ctx.request_repaint();
        })
    };
    document.add_event_listener_with_callback("fullscreenchange", on_change.as_ref().unchecked_ref())?;
    if let Err(error) = document.add_event_listener_with_callback("fullscreenerror", on_error.as_ref().unchecked_ref()) {
        let _ = document.remove_event_listener_with_callback("fullscreenchange", on_change.as_ref().unchecked_ref());
        return Err(error);
    }
    on_change.forget();
    on_error.forget();
    Ok(WebFullscreen { events, installed: true })
}
