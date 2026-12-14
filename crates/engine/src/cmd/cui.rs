//! CUILOAD, CUIUNLOAD, MENULOAD and MENUUNLOAD: a customization file (.cuix, the ZIP package
//! AutoCAD writes since 2010, or the older single-XML .cui) loaded as a partial menu group, as an
//! engineer loads the company's StructuralApps.cuix (UbotCAD Master V3, WP1 CUILOAD).
//!
//! What is read, and what is not (published in the load report, never silently dropped):
//! - menus (the menu bar's pull-down menus, `POP1`…, with their submenus) and tool bars, each item
//!   running its macro;
//! - keyboard shortcuts, listed for the user to assign (UbotCAD's own shortcuts are never
//!   overwritten by a loaded file);
//! - a macro runs when it is a command (`^C^CTKT`) or a line typed at the command line
//!   (`^C^C_LINE;0,0;10,0;;`). A macro holding AutoLISP (`^P(defun …)`, `(load …)`), DIESEL
//!   (`$M=`), a pause for input (`\`) or other control codes is listed as not supported and never
//!   runs: a loaded file executes nothing by itself, and its LISP is loaded with APPLOAD, where
//!   it is reviewed.
//!
//! Safety: the package is read in memory (no file is extracted, so a part name cannot climb out
//! of a folder), each part is capped before and while it is inflated (a ZIP bomb stops at the
//! cap), XML with a document type declaration (where external entities live) is refused, and the
//! element count and menu depth are bounded.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::{Value, json};

use super::clipboard::xlsx::{Node, Zip, parse_xml};
use super::{bad, str_param};
use crate::{Accept, CommandSpec, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// Largest customization file read.
pub const MAX_FILE: usize = 32 << 20;
/// Largest part of a .cuix read, uncompressed.
pub const MAX_PART: usize = 8 << 20;
/// Most parts a .cuix may hold.
pub const MAX_PARTS: usize = 2_000;
/// Most menu groups loaded at once.
pub const MAX_GROUPS: usize = 32;
/// Deepest submenu nesting followed.
const MAX_DEPTH: usize = 8;
/// Most items kept in one menu or tool bar.
const MAX_ITEMS: usize = 500;
/// Most menu items read from one file in all (a submenu opened from many places is copied each
/// time, so a hostile file could otherwise multiply them).
const MAX_TOTAL_ITEMS: usize = 20_000;
/// Deepest XML element nesting read.
const MAX_XML_DEPTH: usize = 128;
/// Largest button image read (a 32×32 bitmap is 4 kB).
pub const MAX_IMAGE: usize = 256 << 10;
/// Most button images read from one file.
const MAX_IMAGES: usize = 1_000;

/// What a menu item or tool bar button does.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "text", rename_all = "camelCase")]
pub enum Action {
    /// Starts the command (or LISP command, or alias) of this name, after Esc.
    Command(String),
    /// Literal (command "name") only. Never evaluate LISP or fall back to an alias.
    NamedCall(String),
    /// Types this line at the command line, after Esc (spaces end the inputs; two in a row are
    /// Enter, as `;;` is in the macro).
    Typed(String),
    /// Not run; why.
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Item {
    Action {
        label: String,
        action: Action,
        #[serde(skip_serializing_if = "String::is_empty")]
        help: String,
        /// The button image: a key of [`Group::images`] (empty when the file has none for it;
        /// AutoCAD's own `RCDATA_…` images are not in the file).
        #[serde(skip_serializing_if = "String::is_empty")]
        icon: String,
    },
    /// A submenu; on a tool bar, a flyout (the buttons of the tool bar it names).
    Sub {
        label: String,
        items: Vec<Item>,
    },
    Separator,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Menu {
    pub label: String,
    pub items: Vec<Item>,
    /// Where the file puts a tool bar (`None` for a menu).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<BarPlace>,
}

/// A ribbon tab of a customization file.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RibbonTab {
    pub label: String,
    pub panels: Vec<RibbonPanel>,
}

/// A ribbon panel: its buttons in order (rows read left to right, top to bottom; a split button
/// is a [`Item::Sub`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RibbonPanel {
    pub label: String,
    pub items: Vec<Item>,
    /// How many leading buttons are large (icon over label).
    pub large: usize,
}

/// Where a customization file shows one of its tool bars when it is first loaded.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BarPlace {
    /// `floating`, `top`, `bottom`, `left` or `right`.
    pub dock: String,
    pub shown: bool,
    /// The floating position in pixels from the top left, as the file gives it.
    pub x: i32,
    pub y: i32,
}

impl BarPlace {
    fn of(tb: &Node) -> Self {
        let dock = match tb.attr("ToolbarOrient").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "top" => "top",
            "bottom" => "bottom",
            "left" => "left",
            "right" => "right",
            _ => "floating",
        };
        let pixel = |key: &str| tb.attr(key).and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(0).clamp(0, 10_000);
        let shown = !tb.attr("ToolbarVisible").is_some_and(|v| v.trim().eq_ignore_ascii_case("hide"));
        Self { dock: dock.to_string(), shown, x: pixel("xval"), y: pixel("yval") }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shortcut {
    pub keys: String,
    pub label: String,
    pub action: Action,
}

/// One loaded customization file.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Group {
    /// The menu group name (`STRUCTURALAPPS`): CUIUNLOAD and MENUUNLOAD take it.
    pub name: String,
    pub display: String,
    /// Where it was loaded from (the file name when it has no path).
    pub path: String,
    pub sha256: String,
    pub menus: Vec<Menu>,
    pub toolbars: Vec<Menu>,
    /// The ribbon tabs, with their panels.
    pub ribbon: Vec<RibbonTab>,
    pub shortcuts: Vec<Shortcut>,
    /// Macros counted, and those that do not run with why ("label: reason").
    pub macros: usize,
    pub unsupported: Vec<String>,
    /// The button images the file holds, by [`image_key`] (BMP or PNG bytes as stored, each at
    /// most [`MAX_IMAGE`]; the UI decodes them).
    #[serde(skip)]
    pub images: BTreeMap<String, Vec<u8>>,
}

/// The loaded customization files, in load order.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub groups: Vec<Group>,
}

pub fn specs() -> Vec<CommandSpec> {
    let load = "{path: .cuix/.cui file} | {name, data: base64} → {group, menus, toolbars, shortcuts, macros, unsupported}";
    let unload = "{group: menu group name} → {unloaded}";
    vec![
        CommandSpec::new("cuiload", "Load Customization...", run_cuiload)
            .menu(&["Tools", "Customize", "Load Customization..."])
            .params(load)
            .noundo()
            .interactive(|_| Ok(Box::new(LoadM))),
        CommandSpec::new("menuload", "Load Menu...", run_cuiload).params(load).noundo().interactive(|_| Ok(Box::new(LoadM))),
        CommandSpec::new("cuiunload", "Unload Customization...", run_cuiunload)
            .menu(&["Tools", "Customize", "Unload Customization..."])
            .params(unload)
            .noundo()
            .interactive(|_| Ok(Box::new(UnloadM))),
        CommandSpec::new("menuunload", "Unload Menu...", run_cuiunload).params(unload).noundo().interactive(|_| Ok(Box::new(UnloadM))),
    ]
}

/// The file's bytes and name from `{path}` or `{name, data}`.
fn source(cmd: &str, p: &Value) -> Result<(String, Vec<u8>)> {
    if let Some(data) = str_param(p, "data") {
        let bytes = super::file::base64_decode(data).ok_or_else(|| bad(cmd, "invalid base64"))?;
        return Ok((str_param(p, "name").unwrap_or("menu.cuix").to_string(), bytes));
    }
    let path = str_param(p, "path").ok_or_else(|| bad(cmd, "`path`, or `name` with `data` (base64), is required"))?;
    read_file(cmd, path).map(|b| (path.to_string(), b))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_file(cmd: &str, path: &str) -> Result<Vec<u8>> {
    let len = std::fs::metadata(path).map_err(|e| bad(cmd, format!("{path}: {e}")))?.len();
    if len > MAX_FILE as u64 {
        return Err(bad(cmd, format!("{path}: larger than {} MB", MAX_FILE >> 20)));
    }
    std::fs::read(path).map_err(|e| bad(cmd, format!("{path}: {e}")))
}

#[cfg(target_arch = "wasm32")]
fn read_file(cmd: &str, path: &str) -> Result<Vec<u8>> {
    Err(bad(cmd, format!("{path}: the browser reads files it is given, not paths")))
}

fn run_cuiload(s: &mut Session, p: &Value) -> Result<Value> {
    let (path, bytes) = source("cuiload", p)?;
    let group = load(s, &path, &bytes).map_err(|e| bad("cuiload", e))?;
    Ok(report_json(&group))
}

fn run_cuiunload(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "group").ok_or_else(|| bad("cuiunload", "`group` is required"))?;
    let gone = unload(s, name).map_err(|e| bad("cuiunload", e))?;
    Ok(json!({ "unloaded": gone }))
}

fn report_json(g: &Group) -> Value {
    json!({
        "group": g.name,
        "path": g.path,
        "sha256": g.sha256,
        "menus": g.menus.iter().map(|m| m.label.clone()).collect::<Vec<_>>(),
        "toolbars": g.toolbars.iter().map(|m| m.label.clone()).collect::<Vec<_>>(),
        "ribbon": g.ribbon.iter().map(|t| t.label.clone()).collect::<Vec<_>>(),
        "shortcuts": g.shortcuts,
        "macros": g.macros,
        "unsupported": g.unsupported,
    })
}

/// Read `bytes` (a .cuix or .cui called `path`) and add it as a menu group, replacing a group of
/// the same name (loading a file again takes its changes). Echoes what was loaded and what was not.
pub fn load(s: &mut Session, path: &str, bytes: &[u8]) -> std::result::Result<Group, String> {
    let mut group = parse(bytes)?;
    group.path = path.to_string();
    group.sha256 = crate::hash::sha256_hex(bytes);
    let again = s.cui.groups.iter().position(|g| g.name.eq_ignore_ascii_case(&group.name));
    if again.is_none() && s.cui.groups.len() >= MAX_GROUPS {
        return Err(format!("more than {MAX_GROUPS} customization files are loaded: unload one first"));
    }
    match again {
        Some(i) => {
            if let Some(slot) = s.cui.groups.get_mut(i) {
                *slot = group.clone();
            }
        }
        None => s.cui.groups.push(group.clone()),
    }
    let (name, menus, toolbars, tabs) = (group.name.clone(), group.menus.len(), group.toolbars.len(), group.ribbon.len());
    s.echo(format!("Customization group {name} loaded: {menus} menus, {toolbars} toolbars, {tabs} ribbon tabs."));
    if name.eq_ignore_ascii_case("STRUCTURALAPPS") {
        s.echo("StructuralApps: UbotCAD uses built-in LPC tools for supported menu commands. No external DLL was run.");
    }
    if !group.shortcuts.is_empty() {
        let n = group.shortcuts.len();
        s.echo(format!("{n} keyboard shortcuts in the file are listed, not assigned: UbotCAD's own shortcuts stay."));
    }
    if !group.unsupported.is_empty() {
        let n = group.unsupported.len();
        s.echo(format!("{n} macros do not run in UbotCAD (they are shown greyed): {}", group.unsupported.join("; ")));
    }
    Ok(group)
}

/// Remove the menu group `name`; returns its name as loaded.
pub fn unload(s: &mut Session, name: &str) -> std::result::Result<String, String> {
    let i = s
        .cui
        .groups
        .iter()
        .position(|g| g.name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| format!("{name}: no customization group of this name is loaded"))?;
    let g = s.cui.groups.remove(i);
    s.echo(format!("Customization group {} unloaded.", g.name));
    Ok(g.name)
}

// ---------------------------------------------------------------------------------------------
// Reading

/// The parts a .cuix holds that UbotCAD reads.
const PARTS: [&str; 5] = ["MenuGroup.cui", "PopMenuRoot.cui", "ToolbarRoot.cui", "AcceleratorRoot.cui", "RibbonRoot.cui"];

/// Read a .cuix (ZIP) or a .cui (one XML document) into a group (without path and hash).
pub fn parse(bytes: &[u8]) -> std::result::Result<Group, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("the customization file is larger than {} MB", MAX_FILE >> 20));
    }
    if !bytes.starts_with(b"PK") {
        // A .cui names images kept beside it; only a .cuix carries them.
        return Ok(read_group(&[xml(bytes, "the .cui file")?], &|_| false));
    }
    let zip = Zip::open(bytes).map_err(|_| "not a customization file (.cuix): its ZIP directory can't be read".to_string())?;
    if zip.names().count() > MAX_PARTS {
        return Err(format!("the customization file has more than {MAX_PARTS} parts"));
    }
    let mut roots = Vec::new();
    for part in PARTS {
        if let Some(b) = zip.read_at_most(part, MAX_PART)? {
            roots.push(xml(&b, part)?);
        }
    }
    if roots.is_empty() {
        return Err("not a customization file (.cuix): it has no MenuGroup.cui".into());
    }
    let stored: HashMap<String, String> = zip
        .names()
        .filter(|n| {
            let n = n.to_ascii_lowercase();
            n.ends_with(".bmp") || n.ends_with(".png")
        })
        .map(|n| (image_key(n), n.to_string()))
        .collect();
    let mut g = read_group(&roots, &|name| stored.contains_key(&image_key(name)));
    let mut wanted = Vec::new();
    for m in g.menus.iter().chain(&g.toolbars) {
        icon_keys(&m.items, &mut wanted);
    }
    for panel in g.ribbon.iter().flat_map(|tab| &tab.panels) {
        icon_keys(&panel.items, &mut wanted);
    }
    for key in wanted {
        if g.images.len() >= MAX_IMAGES {
            break;
        }
        if g.images.contains_key(&key) {
            continue;
        }
        // An image too large or damaged leaves its button with its initials.
        if let Some(entry) = stored.get(&key)
            && let Ok(Some(b)) = zip.read_at_most(entry, MAX_IMAGE)
        {
            g.images.insert(key, b);
        }
    }
    Ok(g)
}

/// How an image is looked up: its file name (no folder), lower case. A macro names
/// `TKT.png`; the file may hold `Images/tkt.PNG`.
pub fn image_key(name: &str) -> String {
    name.trim().rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase()
}

fn icon_keys(items: &[Item], out: &mut Vec<String>) {
    for i in items {
        match i {
            Item::Action { icon, .. } if !icon.is_empty() => out.push(icon.clone()),
            Item::Sub { items, .. } => icon_keys(items, out),
            _ => {}
        }
    }
}

fn xml(bytes: &[u8], part: &str) -> std::result::Result<Node, String> {
    let raw = String::from_utf8_lossy(bytes);
    let text: &str = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    // A document type declaration is where external entities (XXE) and entity expansion (the
    // "billion laughs") live; customization files have none.
    if text.contains("<!DOCTYPE") || text.contains("<!ENTITY") {
        return Err(format!("{part}: refused: it declares a document type (DOCTYPE/ENTITY)"));
    }
    // Nesting is bounded before the tree is built (its reading and dropping recurse).
    let mut reader = quick_xml::Reader::from_str(text);
    let mut depth = 0usize;
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(_)) => {
                depth += 1;
                if depth > MAX_XML_DEPTH {
                    return Err(format!("{part}: nested deeper than {MAX_XML_DEPTH} elements"));
                }
            }
            Ok(quick_xml::events::Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("{part}: damaged XML ({e})")),
        }
    }
    let root = parse_xml(text, part)?;
    if !root.kids.iter().any(|k| !k.name.is_empty()) {
        return Err(format!("{part}: not a customization file"));
    }
    Ok(root)
}

/// Every descendant of `n` named `name`, depth first.
fn all<'a>(n: &'a Node, name: &str, out: &mut Vec<&'a Node>) {
    for k in &n.kids {
        if k.name == name {
            out.push(k);
        } else {
            all(k, name, out);
        }
    }
}

fn find_all<'a>(roots: &'a [Node], name: &str) -> Vec<&'a Node> {
    let mut out = Vec::new();
    for r in roots {
        all(r, name, &mut out);
    }
    out
}

fn text_of(n: &Node, child: &str) -> String {
    n.child(child).map(|c| c.text.trim().to_string()).unwrap_or_default()
}

/// A menu label as shown: `&File` → `File` (the `&` marks the access key), `&&` → `&`.
pub fn label(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.trim().chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                chars.next();
                out.push('&');
            }
        } else {
            out.push(c);
        }
    }
    out
}

struct Macro {
    name: String,
    help: String,
    action: Action,
    icon: String,
}

/// Attributes of a flyout that say how it looks, not which tool bar it opens.
const FLYOUT_LOOKS: [&str; 9] = ["UID", "IsSeparator", "ToolbarOrient", "ToolbarVisible", "xval", "yval", "rows", "ShowOwnIcon", "xlate"];

/// The names a tool bar answers to: its id, aliases and name (lower case).
fn bar_keys(tb: &Node) -> Vec<String> {
    let mut keys: Vec<String> = tb.attr("UID").into_iter().map(str::to_string).collect();
    keys.extend(tb.children("Alias").map(|a| a.text.clone()));
    keys.push(text_of(tb, "Name"));
    keys.into_iter().map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect()
}

/// What a flyout may name its tool bar by: the values of its attributes and of its child
/// elements other than its name and macro (lower case).
fn flyout_refs(k: &Node) -> Vec<String> {
    let mut refs: Vec<String> = k.attrs.iter().filter(|(a, _)| !FLYOUT_LOOKS.contains(&a.as_str())).map(|(_, v)| v.clone()).collect();
    for c in k.kids.iter().filter(|c| !matches!(c.name.as_str(), "Name" | "ModifiedRev" | "Revision" | "MenuItem")) {
        refs.extend(c.attrs.iter().filter(|(a, _)| !FLYOUT_LOOKS.contains(&a.as_str())).map(|(_, v)| v.clone()));
        refs.push(c.text.clone());
    }
    refs.into_iter().map(|r| r.trim().to_lowercase()).filter(|r| !r.is_empty()).collect()
}

/// The buttons of tool bar `tb`. A flyout becomes a [`Item::Sub`] of the buttons of the tool bar
/// it names (one level: a flyout inside a flyout does not run).
fn bar_items(tb: &Node, bars: &[&Node], item_of: &dyn Fn(&Node, String) -> Item, nested: bool, budget: &mut usize) -> Vec<Item> {
    let mut items = Vec::new();
    for k in &tb.kids {
        if items.len() >= MAX_ITEMS || *budget == 0 {
            break;
        }
        let item = match k.name.as_str() {
            "ToolbarButton" if k.on("IsSeparator") => Item::Separator,
            "ToolbarButton" => item_of(k, text_of(k, "Name")),
            "ToolbarFlyout" => {
                let own = label(&text_of(k, "Name"));
                let refs = flyout_refs(k);
                let target = bars.iter().copied().find(|tb| bar_keys(tb).iter().any(|key| refs.contains(key)));
                let shown = match target {
                    _ if nested => Err("a flyout inside a flyout is not shown".to_string()),
                    None => Err(format!("its tool bar {} is not in this file", refs.first().map(String::as_str).unwrap_or("(unnamed)"))),
                    Some(target) => {
                        let items: Vec<Item> =
                            bar_items(target, bars, item_of, true, budget).into_iter().filter(|i| !matches!(i, Item::Separator)).collect();
                        let name = if own.is_empty() { label(&text_of(target, "Name")) } else { own.clone() };
                        if items.is_empty() { Err("its tool bar has no buttons".to_string()) } else { Ok(Item::Sub { label: name, items }) }
                    }
                };
                shown.unwrap_or_else(|why| Item::Action { label: own, action: Action::Unsupported(why), help: String::new(), icon: String::new() })
            }
            _ => continue,
        };
        *budget = budget.saturating_sub(1);
        items.push(item);
    }
    items
}

fn read_group(roots: &[Node], has_image: &dyn Fn(&str) -> bool) -> Group {
    let mut g = Group::default();
    if let Some(mg) = find_all(roots, "MenuGroup").first() {
        g.name = mg.attr("Name").unwrap_or_default().trim().to_string();
        g.display = mg.attr("DisplayName").unwrap_or_default().trim().to_string();
    }
    if g.name.is_empty() {
        g.name = "CUSTOM".into();
    }
    if g.display.is_empty() {
        g.display = g.name.clone();
    }
    // Macros by id.
    let mut macros: HashMap<String, Macro> = HashMap::new();
    for mm in find_all(roots, "MenuMacro") {
        let Some(m) = mm.child("Macro") else { continue };
        let id = mm.attr("UID").unwrap_or_default().to_string();
        let name = text_of(m, "Name");
        let action = action_of(&text_of(m, "Command"));
        if let Action::Unsupported(why) = &action {
            g.unsupported.push(format!("{}: {why}", if name.is_empty() { &id } else { &name }));
        }
        g.macros += 1;
        // The small image first (tool bars draw 16 px); the large one when only it is in the file.
        let icon = ["SmallImage", "LargeImage"]
            .iter()
            .filter_map(|k| m.child(k).and_then(|i| i.attr("Name")))
            .find(|n| has_image(n))
            .map(image_key)
            .unwrap_or_default();
        macros.insert(id, Macro { name, help: text_of(m, "HelpString"), action, icon });
    }
    let macro_item = |id: &str, own_label: String| -> Item {
        match macros.get(id) {
            Some(m) => Item::Action {
                label: label(if own_label.is_empty() { &m.name } else { &own_label }),
                action: m.action.clone(),
                help: m.help.clone(),
                icon: m.icon.clone(),
            },
            None => Item::Action {
                label: label(&own_label),
                action: Action::Unsupported(format!("its macro {id} is not in the file")),
                help: String::new(),
                icon: String::new(),
            },
        }
    };
    let item_of = |n: &Node, own_label: String| -> Item {
        let id = n.child("MenuItem").and_then(|mi| mi.child("MacroRef")).and_then(|r| r.attr("MenuMacroID")).unwrap_or_default();
        macro_item(id, own_label)
    };
    // Menus.
    let pops = find_all(roots, "PopMenu");
    let by_uid: HashMap<&str, &Node> = pops.iter().copied().filter_map(|p| p.attr("UID").map(|u| (u, p))).collect();
    fn menu_items(
        p: &Node,
        by_uid: &HashMap<&str, &Node>,
        item_of: &dyn Fn(&Node, String) -> Item,
        seen: &mut HashSet<String>,
        depth: usize,
        budget: &mut usize,
    ) -> Vec<Item> {
        let mut items = Vec::new();
        for k in &p.kids {
            if items.len() >= MAX_ITEMS || *budget == 0 {
                break;
            }
            *budget -= 1;
            match k.name.as_str() {
                "PopMenuItem" if k.on("IsSeparator") => items.push(Item::Separator),
                "PopMenuItem" => {
                    let own = if k.child("Name").is_some() { text_of(k, "Name") } else { text_of(k, "NameRef") };
                    items.push(item_of(k, own));
                }
                "PopMenuRef" => {
                    let Some(sub) = k.attr("pUID").and_then(|u| by_uid.get(u)) else { continue };
                    let uid = sub.attr("UID").unwrap_or_default().to_string();
                    if depth >= MAX_DEPTH || !seen.insert(uid.clone()) {
                        continue;
                    }
                    let children = menu_items(sub, by_uid, item_of, seen, depth + 1, budget);
                    seen.remove(&uid);
                    items.push(Item::Sub { label: label(&text_of(sub, "Name")), items: children });
                }
                _ => {}
            }
        }
        items
    }
    // The menu bar's menus are POP1…POP499 (POP0 is the cursor menu, POP500 and up are shortcut
    // menus); a file without those aliases shows the menus no other menu opens.
    let alias_of = |p: &Node| p.children("Alias").map(|a| a.text.trim().to_ascii_uppercase()).collect::<Vec<_>>();
    let is_bar =
        |p: &Node| alias_of(p).iter().any(|a| a.strip_prefix("POP").and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (1..500).contains(&n)));
    let referenced: HashSet<&str> = pops.iter().copied().flat_map(|p| p.children("PopMenuRef")).filter_map(|r| r.attr("pUID")).collect();
    let any_bar = pops.iter().copied().any(&is_bar);
    let mut budget = MAX_TOTAL_ITEMS;
    for &p in &pops {
        let top = if any_bar { is_bar(p) } else { !referenced.contains(p.attr("UID").unwrap_or_default()) && alias_of(p).is_empty() };
        if !top {
            continue;
        }
        let mut seen = HashSet::from([p.attr("UID").unwrap_or_default().to_string()]);
        g.menus.push(Menu { label: label(&text_of(p, "Name")), items: menu_items(p, &by_uid, &item_of, &mut seen, 1, &mut budget), place: None });
    }
    // Tool bars.
    let bars = find_all(roots, "Toolbar");
    let mut budget = MAX_TOTAL_ITEMS;
    for &tb in &bars {
        let items = bar_items(tb, &bars, &item_of, false, &mut budget);
        g.toolbars.push(Menu { label: label(&text_of(tb, "Name")), items, place: Some(BarPlace::of(tb)) });
    }
    // Keyboard shortcuts: listed, not assigned.
    let mut stack: Vec<&Node> = roots.iter().collect();
    while let Some(n) = stack.pop() {
        if let Some(keys) = n.child("AcceleratorShortcutKey") {
            if let Item::Action { label, action, .. } = item_of(n, text_of(n, "Name")) {
                g.shortcuts.push(Shortcut { keys: keys.text.trim().to_string(), label, action });
            }
            continue;
        }
        stack.extend(n.kids.iter());
    }
    g.shortcuts.sort_by(|a, b| a.keys.cmp(&b.keys));
    g.ribbon = read_ribbon(roots, &macro_item);
    g
}

/// Most ribbon tabs and panels read from one file.
const MAX_RIBBON: usize = 100;

/// The ribbon tabs of a file: each tab's panels, found by the ids its references name; a panel
/// no tab names is not shown (as in AutoCAD).
fn read_ribbon(roots: &[Node], macro_item: &dyn Fn(&str, String) -> Item) -> Vec<RibbonTab> {
    let panels = find_all(roots, "RibbonPanelSource");
    let by_uid: HashMap<&str, &Node> = panels.iter().copied().filter_map(|p| p.attr("UID").map(|u| (u, p))).collect();
    let name_of = |n: &Node| {
        let name = text_of(n, "Name");
        label(if name.is_empty() { n.attr("Text").unwrap_or_default() } else { &name })
    };
    let mut budget = MAX_TOTAL_ITEMS;
    let mut tabs = Vec::new();
    for tab in find_all(roots, "RibbonTabSource").into_iter().take(MAX_RIBBON) {
        let mut out = RibbonTab { label: name_of(tab), panels: Vec::new() };
        for reference in tab.children("RibbonPanelSourceReference").take(MAX_RIBBON) {
            let Some(panel) = reference.attr("PanelId").and_then(|id| by_uid.get(id)) else { continue };
            let mut items = Vec::new();
            ribbon_items(panel, macro_item, &mut items, &mut budget);
            let large = items.iter().take_while(|i| matches!(i, (_, true))).count();
            let items: Vec<Item> = items.into_iter().map(|(item, _)| item).collect();
            if !items.is_empty() {
                out.panels.push(RibbonPanel { label: name_of(panel), items, large });
            }
        }
        if !out.panels.is_empty() {
            tabs.push(out);
        }
    }
    tabs
}

/// The buttons under `n` in document order, each with whether it is large. A split button is a
/// [`Item::Sub`] of the buttons it holds; labels, combo boxes and galleries are left out.
fn ribbon_items(n: &Node, macro_item: &dyn Fn(&str, String) -> Item, out: &mut Vec<(Item, bool)>, budget: &mut usize) {
    for k in &n.kids {
        if out.len() >= MAX_ITEMS || *budget == 0 {
            return;
        }
        let large = k.attr("ButtonStyle").is_some_and(|s| s.trim().to_ascii_lowercase().starts_with("large"));
        match k.name.as_str() {
            "RibbonCommandButton" => {
                *budget -= 1;
                out.push((macro_item(k.attr("MenuMacroID").unwrap_or_default(), k.attr("Text").unwrap_or_default().to_string()), large));
            }
            "RibbonSplitButton" => {
                let mut held = Vec::new();
                ribbon_items(k, macro_item, &mut held, budget);
                let items: Vec<Item> = held.into_iter().map(|(item, _)| item).filter(|i| !matches!(i, Item::Sub { .. })).collect();
                if !items.is_empty() {
                    *budget = budget.saturating_sub(1);
                    out.push((Item::Sub { label: label(k.attr("Text").unwrap_or_default()), items }, large));
                }
            }
            "RibbonSeparator" => out.push((Item::Separator, false)),
            _ => ribbon_items(k, macro_item, out, budget),
        }
    }
}

/// What a macro does in UbotCAD. `^C^C` (cancel) and a leading `*` (repeat) are dropped; `;` is
/// Enter. Returns [`Action::Unsupported`] for AutoLISP, DIESEL, pauses and other control codes.
pub fn action_of(macro_text: &str) -> Action {
    let mut m = macro_text.trim();
    m = m.strip_prefix('*').unwrap_or(m);
    loop {
        let t = m.trim_start();
        match t.get(..2) {
            Some(cc) if cc.eq_ignore_ascii_case("^c") => m = t.get(2..).unwrap_or_default(),
            _ => {
                m = t;
                break;
            }
        }
    }
    if let Some(inner) = m.strip_prefix('(').and_then(|v| v.strip_suffix(')'))
        && let Some((op, arg)) = inner.trim().split_once(char::is_whitespace)
        && op.eq_ignore_ascii_case("command")
        && let Some(name) = arg.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"'))
        && (1..=128).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && name.bytes().any(|b| b.is_ascii_alphabetic())
    {
        return Action::NamedCall(name.to_string());
    }
    if m.contains('(') || m.to_ascii_uppercase().contains("^P") {
        return Action::Unsupported("runs AutoLISP: load the routine with APPLOAD instead".into());
    }
    if m.contains("$M=") || m.contains("$(") {
        return Action::Unsupported("uses DIESEL expressions".into());
    }
    if m.contains('\\') {
        return Action::Unsupported("pauses for input (\\) inside the macro".into());
    }
    if m.contains('^') {
        return Action::Unsupported("uses control codes other than ^C".into());
    }
    let typed = m.replace(';', " ");
    let words: Vec<&str> = typed.split(' ').collect();
    match words.as_slice() {
        [] => Action::Unsupported("only cancels (^C^C)".into()),
        [one] if one.trim().is_empty() => Action::Unsupported("only cancels (^C^C)".into()),
        [one] => Action::Command(one.trim().trim_start_matches(['_', '.', '\'']).to_string()),
        _ => Action::Typed(typed),
    }
}

// ---------------------------------------------------------------------------------------------
// Typed forms

struct LoadM;

impl Interactive for LoadM {
    fn name(&self) -> &'static str {
        "CUILOAD"
    }
    fn prompt(&self, _: &Session) -> Prompt {
        Prompt::new("Enter name of customization file to load", Accept::TEXT)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Input::Text(t) = i else { return Ok(Step::Cancel) };
        let path = t.trim().trim_matches('"').to_string();
        if path.is_empty() {
            return Ok(Step::Cancel);
        }
        let loaded = read_file("cuiload", &path).and_then(|b| load(s, &path, &b).map_err(|e| bad("cuiload", e)));
        if let Err(e) = loaded {
            s.echo(match e {
                EngineError::BadParams { msg, .. } => msg,
                e => e.to_string(),
            });
        }
        Ok(Step::Done)
    }
}

struct UnloadM;

impl Interactive for UnloadM {
    fn name(&self) -> &'static str {
        "CUIUNLOAD"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        let names: Vec<&str> = s.cui.groups.iter().map(|g| g.name.as_str()).collect();
        let p = Prompt::new("Enter name of customization group to unload", Accept::TEXT);
        match names.last() {
            Some(last) => p.default(*last),
            None => p,
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let name = match i {
            Input::Text(t) => t.trim().to_string(),
            Input::Enter => s.cui.groups.last().map(|g| g.name.clone()).unwrap_or_default(),
            _ => return Ok(Step::Cancel),
        };
        if name.is_empty() {
            s.echo("No customization group is loaded.");
            return Ok(Step::Done);
        }
        if let Err(e) = unload(s, &name) {
            s.echo(e);
        }
        Ok(Step::Done)
    }
}

#[cfg(test)]
#[path = "cui_tests.rs"]
mod tests;
