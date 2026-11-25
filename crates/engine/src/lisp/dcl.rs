//! DCL dialog boxes for AutoLISP (UbotCAD Master V2 WP3): `load_dialog` reads a `.dcl` file,
//! `new_dialog` makes one of its dialogs current, `action_tile` / `set_tile` / `start_list`…
//! prepare it, and `start_dialog` shows it and waits; the interface draws the dialog from
//! [`Session::lisp_dialog`] and reports what the user does through [`Session::lisp_dialog_event`],
//! which runs the tile's action (with `$key`, `$value`, `$reason`, `$data`, `$x`, `$y` set) until
//! an action calls `done_dialog`; `start_dialog` then returns its status.
//!
//! Why this exists: routines of the LPC library (17 of the 28 parts of 0LPC.VLX) and most
//! company tools ask for their inputs in DCL dialogs, and none of the DCL functions existed, so
//! those routines stopped at `load_dialog` with "no function definition".
//!
//! The DCL language: definitions `name : prototype { attribute = value; : tile { … } tile; }`,
//! the standard prototypes of AutoCAD's `base.dcl` (`ok_cancel`, `errtile`, `spacer_1`…), comments
//! and `@include` (ignored: `base.dcl` is built in). Not drawn yet: slides in images
//! (`slide_image` keeps the call), nested dialogs started inside an action.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::eval::{Ctx, Flow, Machine, Need, Outcome};
use super::value::{Sym, Value};
use super::{LispError, read};
use crate::Session;

/// A DCL dialog file by name: APPLOAD keeps it for `load_dialog` instead of running it.
pub fn is_dcl_name(name: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("dcl"))
}

/// Largest `.dcl` file read.
pub const MAX_DCL: usize = 4 << 20;
const MAX_TILES: usize = 50_000;
const MAX_DEPTH: usize = 48;
/// Dialogs open at once (nested `new_dialog`s).
const MAX_OPEN: usize = 8;

/// A tile with its prototypes resolved: a built-in kind, its attributes, its children.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    /// `dialog`, `row`, `column`, `boxed_row`, `boxed_column`, `radio_row`, `radio_column`,
    /// `boxed_radio_row`, `boxed_radio_column`, `concatenation`, `paragraph`, `text_part`,
    /// `text`, `button`, `edit_box`, `list_box`, `popup_list`, `radio_button`, `toggle`, `image`,
    /// `image_button`, `slider` or `spacer`.
    pub kind: String,
    /// Attribute names lower-cased, values unquoted.
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Tile>,
}

impl Tile {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn key(&self) -> Option<&str> {
        self.attr("key").filter(|k| !k.is_empty())
    }
    pub fn label(&self) -> &str {
        self.attr("label").unwrap_or("")
    }
    /// A `true`/`false` attribute.
    pub fn flag(&self, name: &str) -> bool {
        self.attr(name).is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }
    pub fn num(&self, name: &str) -> Option<f64> {
        self.attr(name).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
    }
    /// A cluster whose children are radio buttons.
    pub fn is_radio_cluster(&self) -> bool {
        self.kind.contains("radio_row") || self.kind.contains("radio_column")
    }
    /// Every tile below this one, depth first, with this one first.
    pub fn walk(&self) -> Vec<&Tile> {
        let mut out = vec![self];
        let mut i = 0;
        while i < out.len() {
            let t = out[i];
            out.extend(t.children.iter());
            i += 1;
        }
        out
    }
    /// The tile with key `key`.
    pub fn find(&self, key: &str) -> Option<&Tile> {
        self.walk().into_iter().find(|t| t.key() == Some(key))
    }
}

const KINDS: &[&str] = &[
    "dialog",
    "row",
    "column",
    "boxed_row",
    "boxed_column",
    "radio_row",
    "radio_column",
    "boxed_radio_row",
    "boxed_radio_column",
    "concatenation",
    "paragraph",
    "text_part",
    "text",
    "button",
    "edit_box",
    "list_box",
    "popup_list",
    "radio_button",
    "toggle",
    "image",
    "image_button",
    "slider",
    "spacer",
];

/// AutoCAD's `base.dcl` prototypes that dialogs use by name.
const BASE: &str = r#"
retirement_button : button { fixed_width = true; width = 8; alignment = centered; }
default_button : button { is_default = true; }
ok_button : retirement_button { label = "OK"; key = "accept"; is_default = true; }
cancel_button : retirement_button { label = "Cancel"; key = "cancel"; is_cancel = true; }
help_button : retirement_button { label = "Help..."; key = "help"; }
info_button : retirement_button { label = "Info..."; key = "info"; }
errtile : text { label = ""; key = "error"; is_error_tile = true; }
spacer_0 : spacer { height = 0; width = 0; }
spacer_1 : spacer { height = 1; width = 1; }
image_block : image { is_tab_stop = false; }
edit12_box : edit_box { edit_width = 12; }
ok_only : column { fixed_width = true; alignment = centered; : ok_button { is_cancel = true; } }
ok_cancel : column { : row { fixed_width = true; alignment = centered; ok_button; : spacer { width = 2; } cancel_button; } }
ok_cancel_help : column { : row { fixed_width = true; alignment = centered; ok_button; : spacer { width = 2; } cancel_button; : spacer { width = 2; } help_button; } }
ok_cancel_help_info : column { : row { fixed_width = true; alignment = centered; ok_button; : spacer { width = 2; } cancel_button; : spacer { width = 2; } help_button; : spacer { width = 2; } info_button; } }
ok_cancel_help_errtile : column { ok_cancel_help; errtile; }
"#;

// ---------------------------------------------------------------------------------------------
// Parsing

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Str(String),
    Num(String),
    P(char),
}

fn tokens(text: &str) -> Result<Vec<(Tok, usize)>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\n' => {
                line += 1;
                i += 1;
            }
            c if c.is_whitespace() => i += 1,
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i += 2;
            }
            '"' => {
                let mut s = String::new();
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return Err(format!("line {line}: a string is not closed")),
                        Some('"') => break,
                        Some('\\') => {
                            match chars.get(i + 1) {
                                Some('n') => s.push('\n'),
                                Some('t') => s.push('\t'),
                                Some(&e) => s.push(e),
                                None => {}
                            }
                            i += 2;
                            continue;
                        }
                        Some('\n') => {
                            line += 1;
                            s.push('\n');
                        }
                        Some(&ch) => s.push(ch),
                    }
                    i += 1;
                }
                i += 1;
                out.push((Tok::Str(s), line));
            }
            ':' | '{' | '}' | ';' | '=' | '@' => {
                out.push((Tok::P(c), line));
                i += 1;
            }
            c if c.is_ascii_digit() || c == '-' || c == '.' || c == '+' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '.' | '-' | '+')) {
                    i += 1;
                }
                out.push((Tok::Num(chars[start..i].iter().collect()), line));
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '$' | '.' | '-')) {
                    i += 1;
                }
                out.push((Tok::Name(chars[start..i].iter().collect()), line));
            }
            _ => return Err(format!("line {line}: unexpected \"{c}\"")),
        }
    }
    Ok(out)
}

/// A definition as written: `name : base { attributes; children }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Def {
    base: String,
    attrs: Vec<(String, String)>,
    children: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
enum Item {
    /// `: base { … }`
    Inline(Def),
    /// `name;`
    Ref(String),
}

/// A parsed `.dcl` file: its definitions by name.
#[derive(Clone, Debug, Default)]
pub struct DclFile {
    defs: HashMap<String, Def>,
    /// Dialog names in file order.
    pub dialogs: Vec<String>,
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    at: usize,
    count: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at).map(|t| &t.0)
    }
    fn line(&self) -> usize {
        self.toks.get(self.at).or(self.toks.last()).map_or(0, |t| t.1)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.at).map(|t| t.0.clone());
        self.at += 1;
        t
    }
    fn expect(&mut self, c: char) -> Result<(), String> {
        let line = self.line();
        match self.next() {
            Some(Tok::P(p)) if p == c => Ok(()),
            other => Err(format!("line {line}: \"{c}\" expected, found {}", describe(other.as_ref()))),
        }
    }
    fn name(&mut self) -> Result<String, String> {
        let line = self.line();
        match self.next() {
            Some(Tok::Name(n)) => Ok(n),
            other => Err(format!("line {line}: a name expected, found {}", describe(other.as_ref()))),
        }
    }

    /// `{ body }` after the opening brace was read.
    fn body(&mut self, depth: usize) -> Result<Def, String> {
        if depth > MAX_DEPTH {
            return Err(format!("line {}: tiles nested more than {MAX_DEPTH} deep", self.line()));
        }
        let mut def = Def::default();
        loop {
            self.count += 1;
            if self.count > MAX_TILES {
                return Err(format!("more than {MAX_TILES} tiles and attributes"));
            }
            match self.peek() {
                None => return Err(format!("line {}: the closing brace is missing", self.line())),
                Some(Tok::P('}')) => {
                    self.at += 1;
                    return Ok(def);
                }
                Some(Tok::P(';')) => self.at += 1,
                Some(Tok::P(':')) => {
                    self.at += 1;
                    let base = self.name()?;
                    self.expect('{')?;
                    let mut d = self.body(depth + 1)?;
                    d.base = base;
                    def.children.push(Item::Inline(d));
                }
                Some(Tok::Name(_)) => {
                    let name = self.name()?;
                    match self.peek() {
                        Some(Tok::P('=')) => {
                            self.at += 1;
                            let line = self.line();
                            let v = match self.next() {
                                Some(Tok::Str(s)) | Some(Tok::Num(s)) | Some(Tok::Name(s)) => s,
                                other => return Err(format!("line {line}: a value expected, found {}", describe(other.as_ref()))),
                            };
                            def.attrs.push((name.to_ascii_lowercase(), v));
                        }
                        Some(Tok::P(';')) => {
                            self.at += 1;
                            def.children.push(Item::Ref(name));
                        }
                        // `name { … }`: a tile written without its colon.
                        Some(Tok::P('{')) => {
                            self.at += 1;
                            let mut d = self.body(depth + 1)?;
                            d.base = name;
                            def.children.push(Item::Inline(d));
                        }
                        // A reference whose `;` is left out before the closing brace.
                        Some(Tok::P('}')) => def.children.push(Item::Ref(name)),
                        other => return Err(format!("line {}: \"=\" or \";\" expected after {name}, found {}", self.line(), describe(other))),
                    }
                }
                other => return Err(format!("line {}: unexpected {}", self.line(), describe(other))),
            }
        }
    }
}

fn describe(t: Option<&Tok>) -> String {
    match t {
        None => "the end of the file".into(),
        Some(Tok::Name(n)) => n.clone(),
        Some(Tok::Str(s)) => format!("\"{s}\""),
        Some(Tok::Num(n)) => n.clone(),
        Some(Tok::P(c)) => format!("\"{c}\""),
    }
}

/// Parse DCL text.
pub fn parse(text: &str) -> Result<DclFile, String> {
    if text.len() > MAX_DCL {
        return Err(format!("larger than {} MB", MAX_DCL >> 20));
    }
    let mut p = Parser { toks: tokens(text)?, at: 0, count: 0 };
    let mut file = DclFile::default();
    while let Some(t) = p.peek().cloned() {
        match t {
            Tok::P(';') => p.at += 1,
            Tok::P('@') => {
                // `@include "file.dcl"`: base.dcl is built in; other includes are not read.
                p.at += 1;
                let _ = p.name()?;
                if matches!(p.peek(), Some(Tok::Str(_))) {
                    p.at += 1;
                }
            }
            Tok::Name(_) => {
                let name = p.name()?;
                p.expect(':')?;
                let base = p.name()?;
                p.expect('{')?;
                let mut d = p.body(0)?;
                d.base = base;
                if d.base == "dialog" {
                    file.dialogs.push(name.clone());
                }
                if d.base != "default_dcl_settings" {
                    file.defs.insert(name, d);
                }
            }
            other => return Err(format!("line {}: a definition expected, found {}", p.line(), describe(Some(&other)))),
        }
    }
    Ok(file)
}

fn base_file() -> &'static DclFile {
    static BASE_FILE: std::sync::OnceLock<DclFile> = std::sync::OnceLock::new();
    BASE_FILE.get_or_init(|| parse(BASE).unwrap_or_default())
}

impl DclFile {
    fn def(&self, name: &str) -> Option<&Def> {
        self.defs
            .get(name)
            .or_else(|| self.defs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, d)| d))
            .or_else(|| base_file().defs.get(name))
    }

    /// Dialog `name` with every prototype resolved.
    pub fn dialog(&self, name: &str) -> Result<Tile, String> {
        let def = self.def(name).ok_or_else(|| format!("no dialog \"{name}\" in the DCL file"))?;
        let mut count = 0;
        let t = self.expand(def, 0, &mut count)?;
        if t.kind != "dialog" {
            return Err(format!("\"{name}\" is a {} tile, not a dialog", t.kind));
        }
        Ok(t)
    }

    fn expand(&self, def: &Def, depth: usize, count: &mut usize) -> Result<Tile, String> {
        *count += 1;
        if depth > MAX_DEPTH || *count > MAX_TILES {
            return Err("the dialog's tiles nest too deep (a prototype may use itself)".into());
        }
        let mut tile = if KINDS.contains(&def.base.as_str()) {
            Tile { kind: def.base.clone(), ..Tile::default() }
        } else {
            let proto = self.def(&def.base).ok_or_else(|| format!("unknown tile \"{}\"", def.base))?;
            self.expand(proto, depth + 1, count)?
        };
        tile.attrs.extend(def.attrs.iter().cloned());
        for item in &def.children {
            let child = match item {
                Item::Inline(d) => self.expand(d, depth + 1, count)?,
                Item::Ref(name) => {
                    let d = self.def(name).ok_or_else(|| format!("unknown tile \"{name}\""))?;
                    self.expand(d, depth + 1, count)?
                }
            };
            tile.children.push(child);
        }
        Ok(tile)
    }
}

// ---------------------------------------------------------------------------------------------
// Runtime

/// A drawing instruction of an image tile, in its pixels (`fill_image`, `vector_image`).
#[derive(Clone, Debug, PartialEq)]
pub enum ImageOp {
    Fill { x: i32, y: i32, w: i32, h: i32, color: i32 },
    Vector { x1: i32, y1: i32, x2: i32, y2: i32, color: i32 },
    Slide { x: i32, y: i32, w: i32, h: i32, name: String },
}

/// The dialog being prepared or shown.
#[derive(Clone, Debug, Default)]
pub struct Active {
    /// Different for every `new_dialog` of the session (the interface resets its state on a new one).
    pub id: u64,
    pub name: String,
    pub root: Tile,
    /// Tile values (`get_tile`), lists (`start_list`), what's off (`mode_tile 1`), the focus.
    pub values: HashMap<String, String>,
    pub lists: HashMap<String, Vec<String>>,
    pub disabled: HashSet<String>,
    pub focus: Option<String>,
    pub images: HashMap<String, Vec<ImageOp>>,
    actions: HashMap<String, String>,
    default_action: Option<String>,
    client: HashMap<String, String>,
    /// `done_dialog` was called with this status.
    done: Option<i32>,
    pub shown: bool,
}

impl Active {
    fn new(name: &str, root: Tile, default_action: Option<String>) -> Active {
        let mut a = Active { name: name.to_string(), default_action, ..Active::default() };
        for t in root.walk() {
            let Some(key) = t.key() else { continue };
            if let Some(list) = t.attr("list") {
                a.lists.insert(key.to_string(), list.split('\n').map(str::to_owned).collect());
            }
            let v = match t.kind.as_str() {
                "toggle" | "radio_button" => t.attr("value").filter(|v| v.trim() == "1").map_or("0", |_| "1").to_string(),
                "popup_list" => t.attr("value").unwrap_or("0").to_string(),
                _ => t.attr("value").unwrap_or("").to_string(),
            };
            a.values.insert(key.to_string(), v);
            if t.attr("is_enabled").is_some_and(|v| v.eq_ignore_ascii_case("false")) {
                a.disabled.insert(key.to_string());
            }
        }
        // A radio cluster's value is the key of its button that is on.
        for t in root.walk().into_iter().filter(|t| t.is_radio_cluster()) {
            let Some(key) = t.key() else { continue };
            if let Some(on) = t.children.iter().filter(|c| c.kind == "radio_button").find(|c| c.attr("value").is_some_and(|v| v.trim() == "1"))
                && let Some(k) = on.key()
            {
                a.values.insert(key.to_string(), k.to_string());
            }
        }
        if root.attr("initial_focus").is_some() {
            a.focus = root.attr("initial_focus").map(str::to_owned);
        }
        a.root = root;
        a
    }

    /// The radio cluster a radio button `key` belongs to.
    fn cluster_of(&self, key: &str) -> Option<&Tile> {
        self.root.walk().into_iter().find(|t| t.is_radio_cluster() && t.children.iter().any(|c| c.key() == Some(key)))
    }

    /// Set tile `key` to `value` as `set_tile` does (radio buttons switch their cluster).
    fn set(&mut self, key: &str, value: &str) {
        let tile = self.root.find(key).cloned();
        match tile.as_ref().map(|t| t.kind.as_str()) {
            Some("radio_button") => {
                let cluster = self
                    .cluster_of(key)
                    .map(|c| (c.key().map(str::to_owned), c.children.iter().filter_map(|b| b.key().map(str::to_owned)).collect::<Vec<_>>()));
                if let Some((ckey, buttons)) = cluster {
                    if value.trim() == "1" {
                        for b in &buttons {
                            self.values.insert(b.clone(), if b == key { "1" } else { "0" }.into());
                        }
                        if let Some(c) = ckey {
                            self.values.insert(c, key.to_string());
                        }
                    } else {
                        self.values.insert(key.to_string(), "0".into());
                    }
                    return;
                }
                self.values.insert(key.to_string(), value.to_string());
            }
            Some(k) if k.contains("radio_row") || k.contains("radio_column") => {
                self.set(value, "1");
                self.values.insert(key.to_string(), value.to_string());
            }
            _ => {
                self.values.insert(key.to_string(), value.to_string());
            }
        }
    }
}

/// Each drawing's DCL state: the files loaded and the dialogs open.
#[derive(Clone, Debug, Default)]
pub struct DclState {
    files: HashMap<i32, Arc<DclFile>>,
    next: i32,
    serial: u64,
    pub open: Vec<Active>,
    /// `start_list` → `add_list` → `end_list`: the list, how (1 change, 2 append, 3 new) and where.
    list: Option<(String, i32, usize)>,
    /// `start_image` → `end_image`.
    image: Option<String>,
}

fn arity(a: &[Value], min: usize, max: usize) -> Result<(), LispError> {
    if a.len() < min {
        Err(LispError::new("too few arguments"))
    } else if a.len() > max {
        Err(LispError::new("too many arguments"))
    } else {
        Ok(())
    }
}

fn text(v: &Value) -> Result<String, LispError> {
    match v {
        Value::Str(s) => Ok(s.to_string()),
        _ => Err(LispError::bad_arg("stringp", v)),
    }
}

fn int(v: &Value) -> Result<i32, LispError> {
    match v {
        Value::Int(i) => Ok(*i),
        Value::Real(r) if r.is_finite() => Ok(*r as i32),
        _ => Err(LispError::bad_arg("fixnump", v)),
    }
}

fn val(v: Value) -> Result<Flow, LispError> {
    Ok(Flow::Value(v))
}

fn top<'a>(ctx: &'a mut Ctx<'_>) -> Result<&'a mut Active, LispError> {
    ctx.env.dcl.open.last_mut().ok_or_else(|| LispError::new("no dialog is open (new_dialog first)"))
}

/// The text of DCL file `name` from the routine's files, the folders of the files loaded, or
/// the support folder.
fn dcl_source(s: &Session, name: &str) -> Option<String> {
    let has_ext = std::path::Path::new(name).extension().is_some();
    let names: Vec<String> = if has_ext { vec![name.to_string()] } else { vec![format!("{name}.dcl"), name.to_string()] };
    for n in &names {
        if let Some(t) = s.lisp_file(n) {
            return Some(t);
        }
    }
    let mut dirs: Vec<std::path::PathBuf> = vec![std::path::PathBuf::new()];
    dirs.extend(s.lisp_support_dir().map(std::path::Path::to_path_buf));
    for f in super::loaded_files(s) {
        if let Some(d) = std::path::Path::new(&f).parent().filter(|d| d.is_absolute()) {
            dirs.push(d.to_path_buf());
        }
    }
    for d in &dirs {
        for n in &names {
            let p = if d.as_os_str().is_empty() { std::path::PathBuf::from(n) } else { d.join(n) };
            if let Some(t) = super::builtins::read_text_file(&p.to_string_lossy()) {
                return Some(t);
            }
        }
    }
    None
}

/// `(load_dialog file)`: a positive id, or a negative number when the file can't be read.
pub fn load_dialog(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let name = text(&a[0])?;
    let Some(src) = dcl_source(ctx.s, &name) else { return val(Value::Int(-1)) };
    match parse(&src) {
        Ok(file) => {
            let st = &mut ctx.env.dcl;
            st.next += 1;
            let id = st.next;
            st.files.insert(id, Arc::new(file));
            val(Value::Int(id))
        }
        Err(e) => {
            ctx.env.print(&format!("\n; error: {name}: {e}\n"));
            val(Value::Int(-1))
        }
    }
}

/// `(unload_dialog id)`.
pub fn unload_dialog(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    ctx.env.dcl.files.remove(&int(&a[0])?);
    val(Value::Nil)
}

/// `(new_dialog name id [default-action [screen-point]])`: T when the dialog exists.
pub fn new_dialog(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 4)?;
    let name = text(&a[0])?;
    let id = int(&a[1])?;
    let default_action = match a.get(2) {
        Some(Value::Str(s)) if !s.is_empty() => Some(s.to_string()),
        _ => None,
    };
    let Some(file) = ctx.env.dcl.files.get(&id).cloned() else { return val(Value::Nil) };
    if ctx.env.dcl.open.len() >= MAX_OPEN {
        return Err(LispError::new(format!("more than {MAX_OPEN} dialogs open")));
    }
    match file.dialog(&name) {
        Ok(root) => {
            let mut d = Active::new(&name, root, default_action);
            ctx.env.dcl.serial += 1;
            d.id = ctx.env.dcl.serial;
            ctx.env.dcl.open.push(d);
            val(Value::t())
        }
        Err(e) => {
            ctx.env.print(&format!("\n; error: {e}\n"));
            val(Value::Nil)
        }
    }
}

/// `(start_dialog)`: show the dialog and wait; the status `done_dialog` gave.
pub fn start_dialog(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 0)?;
    if ctx.depth > 0 {
        return Err(LispError::new("a dialog can't be started inside another dialog's action"));
    }
    let d = top(ctx)?;
    if let Some(status) = d.done {
        ctx.env.dcl.open.pop();
        return val(Value::Int(status));
    }
    d.shown = true;
    Ok(Flow::Wait(Need::Dialog))
}

/// `(done_dialog [status])`: close the dialog when its action ends; `(x y)` of its corner.
pub fn done_dialog(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 1)?;
    let status = match a.first() {
        Some(v) if !v.is_nil() => int(v)?,
        _ => 0,
    };
    top(ctx)?.done = Some(status);
    val(Value::list(vec![Value::Int(0), Value::Int(0)]))
}

/// `(term_dialog)`: close every dialog as cancelled.
pub fn term_dialog(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 0)?;
    for d in &mut ctx.env.dcl.open {
        d.done = Some(-1);
    }
    val(Value::Nil)
}

pub fn action_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let (key, expr) = (text(&a[0])?, text(&a[1])?);
    top(ctx)?.actions.insert(key, expr);
    val(Value::t())
}

pub fn set_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let (key, value) = (text(&a[0])?, text(&a[1])?);
    top(ctx)?.set(&key, &value);
    val(Value::str(&value))
}

pub fn get_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let key = text(&a[0])?;
    let d = top(ctx)?;
    val(d.values.get(&key).map_or(Value::Nil, |v| Value::str(v)))
}

pub fn get_attr(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let (key, attr) = (text(&a[0])?, text(&a[1])?.to_ascii_lowercase());
    let d = top(ctx)?;
    val(d.root.find(&key).and_then(|t| t.attr(&attr)).map_or(Value::Nil, Value::str))
}

/// `(mode_tile key mode)`: 0 on, 1 off, 2 focus, 3 select the text, 4 flip an image's highlight.
pub fn mode_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let (key, mode) = (text(&a[0])?, int(&a[1])?);
    let d = top(ctx)?;
    match mode {
        0 => {
            d.disabled.remove(&key);
        }
        1 => {
            d.disabled.insert(key);
        }
        2 | 3 => d.focus = Some(key),
        _ => {}
    }
    val(Value::Nil)
}

pub fn client_data_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let (key, data) = (text(&a[0])?, text(&a[1])?);
    top(ctx)?.client.insert(key, data);
    val(Value::Nil)
}

/// `(start_list key [operation [index]])`: 1 change the item at `index`, 2 append, 3 (default)
/// new list.
pub fn start_list(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 3)?;
    let key = text(&a[0])?;
    let op = match a.get(1) {
        Some(v) if !v.is_nil() => int(v)?,
        _ => 3,
    };
    let index = match a.get(2) {
        Some(v) if !v.is_nil() => int(v)?.max(0) as usize,
        _ => 0,
    };
    let d = top(ctx)?;
    if op == 3 {
        d.lists.insert(key.clone(), Vec::new());
    }
    ctx.env.dcl.list = Some((key.clone(), op, index));
    val(Value::str(&key))
}

pub fn add_list(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let item = text(&a[0])?;
    let Some((key, op, index)) = ctx.env.dcl.list.clone() else { return val(Value::Nil) };
    let d = top(ctx)?;
    let list = d.lists.entry(key.clone()).or_default();
    if list.len() >= 100_000 {
        return Err(LispError::new("a dialog list holds at most 100000 items"));
    }
    if op == 1 {
        if let Some(slot) = list.get_mut(index) {
            *slot = item.clone();
        }
        ctx.env.dcl.list = Some((key, op, index + 1));
    } else {
        list.push(item.clone());
    }
    val(Value::str(&item))
}

pub fn end_list(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 0)?;
    ctx.env.dcl.list = None;
    val(Value::Nil)
}

pub fn start_image(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let key = text(&a[0])?;
    top(ctx)?.images.entry(key.clone()).or_default();
    ctx.env.dcl.image = Some(key.clone());
    val(Value::str(&key))
}

fn push_image(ctx: &mut Ctx<'_>, op: ImageOp) -> Result<(), LispError> {
    let Some(key) = ctx.env.dcl.image.clone() else { return Err(LispError::new("start_image first")) };
    let ops = top(ctx)?.images.entry(key).or_default();
    if ops.len() < 100_000 {
        ops.push(op);
    }
    Ok(())
}

pub fn fill_image(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 5, 5)?;
    let n: Vec<i32> = a.iter().map(int).collect::<Result<_, _>>()?;
    push_image(ctx, ImageOp::Fill { x: n[0], y: n[1], w: n[2], h: n[3], color: n[4] })?;
    val(Value::Int(n[4]))
}

pub fn vector_image(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 5, 5)?;
    let n: Vec<i32> = a.iter().map(int).collect::<Result<_, _>>()?;
    push_image(ctx, ImageOp::Vector { x1: n[0], y1: n[1], x2: n[2], y2: n[3], color: n[4] })?;
    val(Value::Int(n[4]))
}

pub fn slide_image(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 5, 5)?;
    let n: Vec<i32> = a.iter().take(4).map(int).collect::<Result<_, _>>()?;
    let name = text(&a[4])?;
    push_image(ctx, ImageOp::Slide { x: n[0], y: n[1], w: n[2], h: n[3], name: name.clone() })?;
    val(Value::str(&name))
}

pub fn end_image(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 0)?;
    ctx.env.dcl.image = None;
    val(Value::Nil)
}

/// Pixels per DCL character width and height, as `dimx_tile` / `dimy_tile` report them.
pub const PX_PER_CHAR_X: f64 = 7.0;
pub const PX_PER_CHAR_Y: f64 = 15.0;

fn dim(ctx: &mut Ctx<'_>, a: &[Value], attr: &str, per: f64, default: f64) -> Result<Flow, LispError> {
    arity(a, 1, 1)?;
    let key = text(&a[0])?;
    let d = top(ctx)?;
    let chars = d.root.find(&key).and_then(|t| t.num(attr)).unwrap_or(default);
    val(Value::Int((chars * per).round().max(1.0) as i32))
}

pub fn dimx_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    dim(ctx, &a, "width", PX_PER_CHAR_X, 10.0)
}

pub fn dimy_tile(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    dim(ctx, &a, "height", PX_PER_CHAR_Y, 1.0)
}

impl DclState {
    /// Close every dialog (the routine ended or failed).
    pub fn close_all(&mut self) {
        self.open.clear();
        self.list = None;
        self.image = None;
    }
}

// ---------------------------------------------------------------------------------------------
// The interface's side

/// What happened to a tile, as `$reason` tells the action.
pub const REASON_SELECTED: i32 = 1;
pub const REASON_EDIT_LOST_FOCUS: i32 = 2;
pub const REASON_SLIDER_DRAGGING: i32 = 3;
pub const REASON_DOUBLE_CLICK: i32 = 4;

impl Session {
    /// The dialog a routine waits on (`start_dialog`), for the interface to draw.
    pub fn lisp_dialog(&self) -> Option<&Active> {
        let uid = self.lisp_dialog_uid()?;
        self.lisp.envs.get(&uid)?.dcl.open.last()
    }

    fn lisp_dialog_uid(&self) -> Option<u64> {
        self.lisp.run.as_ref().filter(|r| matches!(r.waiting, Some(Need::Dialog))).map(|r| r.uid)
    }

    /// Keep a `.dcl` file APPLOAD was given (or that was dropped) for `load_dialog`: DCL is data,
    /// not code, so it needs no approval. The message to show.
    pub fn lisp_keep_dcl_file(&mut self, name: &str, text: &str) -> crate::Result<String> {
        let file = parse(text).map_err(|e| crate::EngineError::Other(format!("{name}: {e}")))?;
        let key = super::file_key(name);
        self.lisp.files.insert(key, text.to_string());
        Ok(format!("{name}: {} dialogs kept for load_dialog.", file.dialogs.len()))
    }

    /// The user changed tile `key` to `value` (`None`: a button) for `reason` ([`REASON_SELECTED`]…):
    /// the tile's action runs; when it (or the tile's built-in role: OK, Cancel) closes the dialog,
    /// the routine carries on with `start_dialog`'s status. An error in an action ends the routine.
    pub fn lisp_dialog_event(&mut self, key: &str, value: Option<&str>, reason: i32) {
        let Some(uid) = self.lisp_dialog_uid() else { return };
        let Some(mut env) = self.lisp.envs.remove(&uid) else { return };
        // What the event does, worked out before the action borrows the environment.
        let plan = env.dcl.open.last_mut().map(|d| {
            if let Some(v) = value {
                d.set(key, v);
            }
            let tile = d.root.find(key);
            let is_button = tile.is_some_and(|t| t.kind == "button");
            let cancels = key == "cancel" || (is_button && key != "accept" && tile.is_some_and(|t| t.flag("is_cancel")));
            let accepts = key == "accept" || (is_button && tile.is_some_and(|t| t.flag("is_default")));
            // The dialog's default action covers tiles without their own (not OK or Cancel).
            let fallback = d.default_action.clone().filter(|_| !cancels && !accepts);
            // A radio button without its own action runs its cluster's, with the button as `$value`.
            let cluster = tile.filter(|t| t.kind == "radio_button").and_then(|_| d.cluster_of(key)).and_then(|c| c.key()).map(str::to_owned);
            let by_cluster =
                cluster.as_ref().filter(|_| !d.actions.contains_key(key)).and_then(|c| d.actions.get(c).cloned().map(|a| (a, c.clone())));
            let action = if d.disabled.contains(key) {
                None
            } else if let Some((code, ckey)) = by_cluster {
                Some((code, ckey, key.to_string()))
            } else {
                d.actions.get(key).cloned().or(fallback).map(|code| (code, key.to_string(), d.values.get(key).cloned().unwrap_or_default()))
            };
            let role = if d.disabled.contains(key) || action.is_some() {
                None
            } else if cancels {
                Some(0)
            } else if accepts {
                Some(1)
            } else {
                None
            };
            if role.is_some() {
                d.done = role;
            }
            (action, d.client.get(key).cloned().unwrap_or_default())
        });
        let mut failed: Option<LispError> = None;
        if let Some((Some((code, akey, current)), data)) = plan {
            for (name, v) in [
                ("$KEY", Value::str(&akey)),
                ("$VALUE", Value::str(&current)),
                ("$REASON", Value::Int(reason)),
                ("$DATA", Value::str(&data)),
                ("$X", Value::Int(0)),
                ("$Y", Value::Int(0)),
            ] {
                env.set(&Sym::new(name), v);
            }
            let s: &mut Session = self;
            let env_ref = &mut env;
            failed = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_action(s, env_ref, &code))) {
                Ok(Ok(_)) => None,
                Ok(Err(e)) => Some(e),
                Err(p) => Some(LispError::quit(format!("internal error: {}", crate::guard::message(&*p)))),
            };
        }
        self.lisp_flush(&mut env, false);
        let status = if failed.is_some() { None } else { env.dcl.open.last().and_then(|d| d.done) };
        if status.is_some() {
            env.dcl.open.pop();
        }
        self.lisp.envs.insert(uid, env);
        if let Some(e) = failed {
            self.lisp_error(e);
            return;
        }
        if let Some(status) = status {
            self.lisp_dialog_resume(status);
        }
    }

    /// The user closed the dialog (Esc, the window's ×): its Cancel button when it has one, else
    /// it closes with status 0.
    pub fn lisp_dialog_cancel(&mut self) {
        let Some(d) = self.lisp_dialog() else { return };
        let cancel =
            d.root.walk().into_iter().filter(|t| t.kind == "button").find(|t| t.key() == Some("cancel") || t.flag("is_cancel")).and_then(|t| t.key());
        match cancel.map(str::to_owned) {
            Some(key) => self.lisp_dialog_event(&key, None, REASON_SELECTED),
            None => {
                if let Some(uid) = self.lisp_dialog_uid()
                    && let Some(env) = self.lisp.envs.get_mut(&uid)
                {
                    env.dcl.open.pop();
                }
                self.lisp_dialog_resume(0);
            }
        }
    }

    fn lisp_dialog_resume(&mut self, status: i32) {
        if let Some(run) = self.lisp.run.as_mut() {
            run.waiting = None;
            run.machine.resume(Value::Int(status));
        }
        self.lisp_drive();
    }
}

/// Run an action's code to its end (it may not ask for input).
fn run_action(s: &mut Session, env: &mut super::Env, code: &str) -> Result<Value, LispError> {
    let forms = read::read_all(code)?;
    let mut m = Machine::forms(forms);
    let mut ctx = Ctx { s, env, depth: 1 };
    match m.run(&mut ctx, 50_000_000) {
        Outcome::Done(v) => Ok(v),
        Outcome::Error(e) => Err(e),
        Outcome::Wait(Need::Yield) => Err(LispError::new("a dialog action ran too long")),
        Outcome::Wait(_) => Err(LispError::new("a dialog action can't ask for input; close the dialog first (done_dialog)")),
    }
}

#[cfg(test)]
mod tests;
