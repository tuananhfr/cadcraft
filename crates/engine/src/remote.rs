//! The pi-core origin: while a request from the user's pi-core assistant runs, no file on disk is
//! read or written because of a path in that request (parameters, typed input, LISP, xref paths in
//! a drawing it sent). Files reach pi-core only as `open {data}`, `document.bytes` and `plot`
//! without a path. Nor does it undo, or take away what the drawing held before the AI turn
//! without the user's approval.

mod guard;

use std::cell::{Cell, RefCell};

use serde_json::Value;

pub use guard::ERASE;
pub(crate) use guard::{guard_objects, is_guard, turn_base};

use crate::cmd::registry::{EXECUTE_IDS, FILE_IDS};

pub const REFUSAL: &str = "Files are not available from pi-core; attach them in the chat.";

/// Undo and redo from pi-core would take back the user's steps as well as the turn's.
pub const UNDO_REFUSAL: &str = "Undo is the user's: ask them to press Ctrl+Z or Discard in the panel.";

/// System variables whose value is a file or folder the app later reads or writes.
pub const PATH_SYSVARS: &[&str] = &["SAVEFILEPATH", "QNEWTEMPLATE"];

/// Commands outside the registry's file and execute classes that read or write files by path:
/// support files (hatch patterns, aliases, plot styles), images, data files. HATCH and LINETYPE
/// stay allowed: their file reads go through `read_support_file`, which refuses.
pub const REMOTE_FILE_IDS: &[&str] = &[
    "imageattach",
    // A picture placed by the user from the panel; the AI never places one.
    "underlay",
    // Imports a PDF the user picked; the AI reads PDFs from the chat instead.
    "pdfimport",
    "hatch.patterns",
    "aliasedit",
    "reinit",
    "stylesmanager",
    "plottermanager",
    "layout.import",
    "ubplot.templates",
    "tableexport",
    "pdfbook",
    "datalink",
    "datalinkupdate",
    "compare",
    "drawingrecovery",
    // Reads and hashes the xref, font and plot style files the drawing names.
    "package.manifest",
    // A remote request works on the tab it is bound to; switching would act on another drawing.
    "document.switch",
    // Discarding a turn is the user's decision, taken in the panel.
    "ai.discard",
    // Pointing the AI at a place is the user's own gesture, taken in the panel.
    "aipick",
    // Loads an LPC .NET app (a DLL) the user picks.
    "netload",
];

/// UBPLOT commands that only work on the drawing and plans in memory (no path in or out).
/// `ubplot.approve` is not one: approving warnings is the user's decision, and `by` is self-declared.
pub const REMOTE_UBPLOT_IDS: &[&str] = &["ubplot.scan", "ubplot.compare", "ubplot.report"];

thread_local! {
    static REMOTE_INPUT: Cell<bool> = const { Cell::new(false) };
    static CONFIRMED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn remote_input() -> bool {
    REMOTE_INPUT.get()
}

/// Scope the origin through nested commands, script tokens and LISP; restore it even after unwinding.
pub fn with_remote_input<T>(run: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            REMOTE_INPUT.set(self.0);
        }
    }
    let _restore = Restore(REMOTE_INPUT.replace(true));
    run()
}

/// Scope what the user approved for one pi-core request (e.g. [`ERASE`]). It comes from the
/// request's frame, never from command parameters, so LISP or a script cannot grant it.
pub fn with_confirmed<R>(what: &[&str], f: impl FnOnce() -> R) -> R {
    struct Restore(Vec<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = std::mem::take(&mut self.0);
            CONFIRMED.with_borrow_mut(|given| *given = previous);
        }
    }
    let approved = what.iter().map(|w| w.to_string()).collect();
    let _restore = Restore(CONFIRMED.with_borrow_mut(|given| std::mem::replace(given, approved)));
    f()
}

/// Whether the request running now carries the user's approval `what`.
pub fn confirmed(what: &str) -> bool {
    CONFIRMED.with_borrow(|given| given.iter().any(|w| w == what))
}

/// The command id `command` names: its id, a namespaced id or an alias.
fn command_id(command: &str) -> String {
    let lower = command.trim().trim_start_matches(['_', '.', '\'']).to_ascii_lowercase();
    crate::find_command(&lower).or_else(|| crate::find_command(&crate::cmd::resolve_alias(&lower))).map_or(lower, |spec| spec.id.to_string())
}

fn given(params: &Value, key: &str) -> bool {
    params.get(key).is_some_and(|v| !v.is_null())
}

/// `Some(REFUSAL)` when a request from pi-core may not run `command_id` with `params`; it does not
/// look at the origin flag, so hosts can also use it to list what pi-core may call.
pub fn refusal(command_id: &str, params: &Value) -> Option<String> {
    let id = self::command_id(command_id);
    let denied = match id.as_str() {
        "open" => !(given(params, "data") && !given(params, "path")),
        "new" => given(params, "template"),
        "document.bytes" => false,
        // Without a path the PDF comes back as `data`, like `document.bytes`.
        "plot" => given(params, "path"),
        // A block already in the drawing; a file is refused here and when typed at the prompt.
        "insert" => given(params, "file"),
        // The rows come back in the reply (the agent saves them as xlsx/docx); a file is refused.
        "dataextraction" | "eattext" => given(params, "file"),
        id if REMOTE_UBPLOT_IDS.contains(&id) => false,
        // Its file access is refused inside LISP itself, so drawing routines still run.
        "lisp" => false,
        id => {
            id.starts_with("ui.") || id.starts_with("ubplot.") || FILE_IDS.contains(&id) || EXECUTE_IDS.contains(&id) || REMOTE_FILE_IDS.contains(&id)
        }
    };
    denied.then(|| REFUSAL.to_string())
}

pub(crate) fn check_command(command_id: &str, params: &Value) -> crate::Result<()> {
    if remote_input() && crate::UNDO_HISTORY_IDS.contains(&self::command_id(command_id).as_str()) {
        return Err(crate::EngineError::Other(UNDO_REFUSAL.into()));
    }
    match remote_input().then(|| refusal(command_id, params)).flatten() {
        Some(message) => Err(crate::EngineError::Other(message)),
        None => Ok(()),
    }
}

/// Refuse reading another drawing (or script) by path, whatever command or prompt named it.
pub(crate) fn check_path_read(command_id: &str) -> crate::Result<()> {
    if remote_input() {
        return Err(crate::cmd::bad(command_id, REFUSAL));
    }
    Ok(())
}

/// Refuse setting a path-valued system variable from pi-core.
pub(crate) fn check_sysvar(name: &str) -> crate::Result<()> {
    if remote_input() && PATH_SYSVARS.iter().any(|v| v.eq_ignore_ascii_case(name.trim())) {
        return Err(crate::EngineError::Other(REFUSAL.into()));
    }
    Ok(())
}
