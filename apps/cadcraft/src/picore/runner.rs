//! Runs one pi-core request on the app: the chat's tab binding, the busy rule, the tool mapping
//! shared with the headless MCP server, `open`/`save` by content, and local paths hidden from replies.

use std::collections::HashMap;

use cadcraft_mcp::{Backend, call_tool};
use cadcraft_ui_egui::CadApp;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::backend::AppBackend;
use super::protocol::{BUSY_MESSAGE, ErrorCode, NO_DRAWING_MESSAGE, Reply, SavedFile};

/// Largest drawing file, decoded, in either direction.
pub const MAX_FILE_BYTES: usize = 50 * 1024 * 1024;
const SAVE_FORMATS: &[&str] = &["dwg", "dxf", "pdf", "png", "svg"];
const DEFAULT_STEM: &str = "Bản vẽ";
const STEM_MAX_CHARS: usize = 100;
const OPEN_NAME_MAX_CHARS: usize = 255;

/// The headless service's tools, run through the same mapping as `cadcraft-cli mcp`.
const MCP_TOOLS: &[&str] =
    &["new_drawing", "command_line", "script", "execute", "list_commands", "inspect_drawing", "query_entities", "find_text", "render", "cancel"];

fn other_tab_message(title: &str) -> String {
    format!("The user is on another drawing in UbotCAD; ask them to switch back to the tab \"{title}\".")
}

#[derive(Default)]
pub struct Runner {
    /// pi-core chat session -> `DocState::uid` of its tab. Kept by uid, so the user renaming,
    /// saving or reordering tabs does not lose it.
    bindings: HashMap<String, u64>,
    /// The tab and command a pi-core call left waiting for input: answering its own prompt is not
    /// interrupting the user.
    own_prompt: Option<(u64, Option<String>)>,
    /// The tab where a pi-core call left a LISP routine running on later frames.
    own_lisp: Option<u64>,
}

/// The active tab and the command waiting in it, if any.
fn active_prompt(app: &CadApp) -> Option<(u64, Option<String>)> {
    let uid = app.session.state().ok()?.uid;
    Some((uid, app.session.running.as_ref().map(|running| running.id.clone())))
}

fn active_uid(app: &CadApp) -> Option<u64> {
    app.session.state().ok().map(|doc| doc.uid)
}

fn tab_revision(app: &CadApp) -> Option<(u64, u64)> {
    app.session.state().ok().map(|doc| (doc.uid, doc.revision))
}

/// An MCP text result, as `call_tool` builds it.
fn text_result(value: &Value) -> Value {
    json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(value).unwrap_or_default()}]})
}

fn error_result(message: &str) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": true})
}

fn is_error(result: &Value) -> bool {
    result.get("isError").and_then(Value::as_bool) == Some(true)
}

fn bad_request(message: impl Into<String>) -> Reply {
    Reply::refused(ErrorCode::BadRequest, message)
}

/// A save name as the headless service accepts it: 1–100 letters, digits, spaces and `-_.()`, no
/// leading dot.
pub fn valid_stem(stem: &str) -> bool {
    let count = stem.chars().count();
    (1..=STEM_MAX_CHARS).contains(&count) && !stem.starts_with('.') && stem.chars().all(|c| c.is_alphanumeric() || " -_.()".contains(c))
}

/// `name` in NFC when that is a valid stem. NFC first, as the headless service does, so
/// decomposed Vietnamese marks count as part of their letters.
fn nfc_stem(name: &str) -> Option<String> {
    let stem: String = name.nfc().collect();
    valid_stem(&stem).then_some(stem)
}

/// The stem of a save without `name`: the tab title without its extension, when that is a usable name.
fn title_stem(title: &str) -> String {
    let stem = match title.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() && !extension.contains(' ') => stem,
        _ => title,
    };
    nfc_stem(stem.trim()).unwrap_or_else(|| DEFAULT_STEM.to_owned())
}

/// The size of base64 `data` once decoded, without decoding it (at most two bytes over).
fn decoded_len(data: &str) -> usize {
    data.bytes().filter(|b| !b.is_ascii_whitespace()).count().saturating_mul(3) / 4
}

impl Runner {
    pub fn run(&mut self, app: &mut CadApp, ctx: &egui::Context, session: &str, tool: &str, args: &Value) -> Reply {
        if tool == "release" {
            self.bindings.remove(session);
            return Reply::Done { result: json!({"content": []}), file: None };
        }
        if !MCP_TOOLS.contains(&tool) && !matches!(tool, "open" | "save") {
            return bad_request(format!("Unknown tool `{tool}`."));
        }
        // A running routine shows no prompt, but it is still the user's work in progress.
        let user_prompt = app.session.prompting() && active_prompt(app) != self.own_prompt;
        let user_lisp = app.session.lisp_busy() && active_uid(app) != self.own_lisp;
        if user_prompt || user_lisp {
            return Reply::refused(ErrorCode::Busy, BUSY_MESSAGE);
        }
        if !matches!(tool, "new_drawing" | "open" | "list_commands")
            && let Err(refused) = self.check_binding(app, session)
        {
            return refused;
        }
        let before = if matches!(tool, "command_line" | "script" | "execute") { tab_revision(app) } else { None };
        let reply = match tool {
            "open" => self.open(app, ctx, session, args),
            "save" => save(app, ctx, args),
            "new_drawing" => match call_tool(&mut AppBackend { app, ctx }, tool, args) {
                Ok(result) => {
                    if !is_error(&result)
                        && let Some(uid) = active_uid(app)
                    {
                        self.bind(app, session, uid);
                    }
                    Reply::Done { result, file: None }
                }
                Err(message) => bad_request(message),
            },
            _ => match call_tool(&mut AppBackend { app, ctx }, tool, args) {
                Ok(result) => Reply::Done { result, file: None },
                Err(message) => bad_request(message),
            },
        };
        // Also after an error reply: a refused line may still have drawn something.
        if let (Some((uid, revision)), Some((uid_after, revision_after))) = (before, tab_revision(app))
            && uid_after == uid
            && revision_after > revision
        {
            let _ = app.session.zoom_extents();
        }
        self.own_prompt = if app.session.prompting() { active_prompt(app) } else { None };
        self.own_lisp = if app.session.lisp_busy() { active_uid(app) } else { None };
        hide_reply_paths(app, reply)
    }

    fn check_binding(&mut self, app: &CadApp, session: &str) -> Result<(), Reply> {
        let no_drawing = || Reply::refused(ErrorCode::NoDrawing, NO_DRAWING_MESSAGE);
        let uid = *self.bindings.get(session).ok_or_else(no_drawing)?;
        let Some(bound) = app.session.docs.iter().find(|doc| doc.uid == uid) else {
            self.bindings.remove(session);
            return Err(no_drawing());
        };
        if active_uid(app) != Some(uid) {
            return Err(Reply::refused(ErrorCode::OtherTab, other_tab_message(&bound.title)));
        }
        Ok(())
    }

    fn bind(&mut self, app: &CadApp, session: &str, uid: u64) {
        // Bindings of closed tabs go, so the map stays as small as the open tabs.
        self.bindings.retain(|_, bound| app.session.docs.iter().any(|doc| doc.uid == *bound));
        self.bindings.insert(session.to_owned(), uid);
    }

    fn open(&mut self, app: &mut CadApp, ctx: &egui::Context, session: &str, args: &Value) -> Reply {
        let text = |key: &str| args.get(key).and_then(Value::as_str);
        let (Some(name), Some(data)) = (text("name"), text("data")) else { return bad_request("`open` needs `name` and `data`.") };
        if name.trim().is_empty() || name.chars().count() > OPEN_NAME_MAX_CHARS {
            return bad_request("The file name must have 1 to 255 characters.");
        }
        if decoded_len(data) > MAX_FILE_BYTES {
            return bad_request("The file is larger than 50 MiB.");
        }
        let opened = cadcraft_engine::lisp::trust::with_mcp_input(|| {
            AppBackend { app, ctx }.call("engine.execute", json!({"command": "open", "params": {"data": data, "name": name}}))
        });
        match opened {
            Ok(value) => {
                let index = value.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
                if let Some(uid) = index.and_then(|index| app.session.docs.get(index)).map(|doc| doc.uid) {
                    self.bind(app, session, uid);
                }
                Reply::Done { result: text_result(&value), file: None }
            }
            Err(message) => Reply::Done { result: error_result(&message), file: None },
        }
    }
}

/// `save`: the bound tab's bytes in `format`. The tab keeps its own path and title, so the
/// user's Ctrl+S still saves where it did.
fn save(app: &mut CadApp, ctx: &egui::Context, args: &Value) -> Reply {
    let Some(format) = args.get("format").and_then(Value::as_str).filter(|format| SAVE_FORMATS.contains(format)) else {
        return bad_request("`format` must be one of dwg, dxf, pdf, png, svg.");
    };
    let stem = match args.get("name") {
        None | Some(Value::Null) => Some(title_stem(app.session.state().map(|doc| doc.title.as_str()).unwrap_or(""))),
        Some(Value::String(name)) => nfc_stem(name),
        Some(_) => None,
    };
    let stem = match stem {
        Some(stem) => stem,
        None => {
            return bad_request("The name may contain only letters, digits, spaces and - _ . ( ), 1 to 100 characters, not starting with a dot.");
        }
    };
    let saved = cadcraft_engine::lisp::trust::with_mcp_input(|| {
        AppBackend { app, ctx }.call("engine.execute", json!({"command": "document.bytes", "params": {"format": format}}))
    });
    let mut value = match saved {
        Ok(value) => value,
        Err(message) => return Reply::Done { result: error_result(&message), file: None },
    };
    let Some(data) = value.as_object_mut().and_then(|object| object.remove("data")).and_then(|data| data.as_str().map(str::to_owned)) else {
        return Reply::refused(ErrorCode::Internal, "The drawing could not be written.");
    };
    if value.get("bytes").and_then(Value::as_u64).is_some_and(|bytes| bytes > MAX_FILE_BYTES as u64) {
        return bad_request("The drawing is larger than 50 MiB in this format.");
    }
    let name = format!("{stem}.{format}");
    if let Some(object) = value.as_object_mut() {
        object.insert("name".into(), json!(name));
    }
    Reply::Done { result: text_result(&value), file: Some(SavedFile { name, data }) }
}

/// Every text part of `reply` with local paths cut to their file names: the tabs' own paths
/// exactly, and any other Windows drive or UNC path.
fn hide_reply_paths(app: &CadApp, reply: Reply) -> Reply {
    let Reply::Done { mut result, file } = reply else { return reply };
    let known: Vec<&str> = app.session.docs.iter().filter_map(|doc| doc.path.as_deref()).collect();
    if let Some(parts) = result.get_mut("content").and_then(Value::as_array_mut) {
        for part in parts {
            if part.get("type").and_then(Value::as_str) != Some("text") {
                continue;
            }
            if let Some(text) = part.get_mut("text")
                && let Some(original) = text.as_str()
            {
                *text = json!(hide_paths(original, &known));
            }
        }
    }
    Reply::Done { result, file }
}

/// The last component of a Windows or Unix path.
fn file_name(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path)
}

pub fn hide_paths(text: &str, known: &[&str]) -> String {
    let mut text = text.to_owned();
    let mut known: Vec<&str> = known.iter().copied().filter(|path| !path.is_empty()).collect();
    // Longest first, so a path is not cut short by another that is its prefix.
    known.sort_by_key(|path| std::cmp::Reverse(path.len()));
    for path in known {
        let name = file_name(path);
        // Replies are JSON text, where every backslash is doubled.
        let escaped = serde_json::to_string(path).unwrap_or_default();
        let escaped = escaped.trim_start_matches('"').trim_end_matches('"');
        text = text.replace(escaped, name).replace(path, name);
    }
    strip_directories(&text)
}

fn is_segment_char(c: char) -> bool {
    !c.is_control() && !"\\/\"'<>|*?:".contains(c)
}

/// The length of the run of `sep` at `at`.
fn run_len(chars: &[char], at: usize, sep: char) -> usize {
    chars.get(at..).map_or(0, |rest| rest.iter().take_while(|&&c| c == sep).count())
}

/// Where the file name of a path starting at `at` begins, when one starts there: after
/// `X:` + separator and every directory, or after `\\server\` and every directory.
fn directories_end(chars: &[char], at: usize) -> Option<usize> {
    let before = at.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let first = *chars.get(at)?;
    let (sep, width, mut pos, needs_directory) = if first.is_ascii_alphabetic() && chars.get(at + 1) == Some(&':') {
        if before.is_some_and(char::is_alphanumeric) {
            return None;
        }
        let sep = *chars.get(at + 2).filter(|&&c| c == '\\' || c == '/')?;
        let width = run_len(chars, at + 2, sep);
        (sep, width, at + 2 + width, false)
    } else if first == '\\' {
        if before.is_some_and(|c| is_segment_char(c) || c == '\\') {
            return None;
        }
        // `\\server` in plain text, `\\\\server` in JSON text.
        let run = run_len(chars, at, '\\');
        if run < 2 || !run.is_multiple_of(2) {
            return None;
        }
        ('\\', run / 2, at + run, true)
    } else {
        return None;
    };
    let mut last = pos;
    let mut directories = 0;
    loop {
        let segment_end = pos + chars.get(pos..).map_or(0, |rest| rest.iter().take_while(|&&c| is_segment_char(c)).count());
        if segment_end == pos {
            break;
        }
        // A different run of backslashes is a JSON escape (`\n`, `\"`), not a separator.
        let next = segment_end + width;
        if run_len(chars, segment_end, sep) != width || !chars.get(next).copied().is_some_and(is_segment_char) {
            break;
        }
        directories += 1;
        pos = next;
        last = pos;
    }
    (!needs_directory || directories > 0).then_some(last)
}

fn strip_directories(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        if let Some(end) = directories_end(&chars, at) {
            at = end;
            continue;
        }
        out.push(c);
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests;
