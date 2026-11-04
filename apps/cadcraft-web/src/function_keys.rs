//! The function keys belong to the drawing, as in AutoCAD: F7 turns the grid on and off, F3 object
//! snap, F8 ortho… Browsers act on several of them before the page does (F7 asks to turn on caret
//! browsing, F1 opens help, F3 find, F6 the address bar, F10 the menu bar, F12 the developer
//! tools), so the grid never went off with F7. The page keeps them: their default action is
//! prevented while CADCraft still receives the key. F5 (reload) and F11 (full screen) stay the
//! browser's.

/// Whether the browser's own action for `key` (a `KeyboardEvent.key`) is kept from it.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn kept(key: &str, ctrl_or_meta: bool) -> bool {
    !ctrl_or_meta && matches!(key, "F1" | "F2" | "F3" | "F4" | "F6" | "F7" | "F8" | "F9" | "F10" | "F12")
}

/// Keep the function keys for the page.
#[cfg(target_arch = "wasm32")]
pub(crate) fn install() {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;

    let Some(window) = web_sys::window() else { return };
    let on_key = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|event: web_sys::KeyboardEvent| {
        if kept(&event.key(), event.ctrl_key() || event.meta_key()) {
            event.prevent_default();
        }
    });
    // Capture phase: eframe stops the key's propagation on the canvas, so a listener waiting for
    // it to bubble up to the window never runs.
    if window.add_event_listener_with_callback_and_bool("keydown", on_key.as_ref().unchecked_ref(), true).is_ok() {
        // Listening for the lifetime of the page.
        on_key.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::kept;

    #[test]
    fn drawing_keys_are_kept_and_reload_and_full_screen_are_not() {
        for key in ["F1", "F3", "F7", "F8", "F10", "F12"] {
            assert!(kept(key, false), "{key}");
        }
        assert!(!kept("F5", false));
        assert!(!kept("F11", false));
        assert!(!kept("F7", true), "Ctrl/Cmd chords stay the browser's");
        assert!(!kept("a", false));
    }
}
