//! The menus and tool bars of customization files loaded with CUILOAD or MENULOAD (UbotCAD
//! Master V3, WP1): each loaded menu goes on the menu bar after the built-in ones, the file's tool
//! bars under its menu (Toolbars ▸ name), and an item runs its macro as AutoCAD does: Esc, then
//! the command or the typed line. A macro UbotCAD does not run (AutoLISP, DIESEL, pauses) shows
//! greyed, and the load report at the command line says why.
//!
//! CUILOAD typed alone or chosen from Tools ▸ Customize opens the host's file picker; with a path,
//! in a script or as a JSON call it keeps the command-line and JSON forms.

use cadcraft_engine::cmd::cui::{Action, Item, Menu, RibbonPanel};
use serde_json::Value;

use crate::menus::Entry;
use crate::popup::Centered as _;
use crate::wsprofile::schema::{RibbonGroup, RibbonTab};
use crate::{CadApp, FileKind};

/// A menu item that types `name` at `Command:` after Esc.
pub const RUN_COMMAND: &str = "cui.cmd:";
const NAMED_CALL: &str = "cui.cmd:call:";
/// A menu item that types a line after Esc.
pub const RUN_TYPED: &str = "cui.typed:";
/// A greyed item: its macro does not run in UbotCAD.
pub const UNSUPPORTED: &str = "cui.unsupported";
/// A tool bar flyout, `cui.flyout:<n>` (the n-th item of its tool bar): it opens the buttons of
/// the tool bar it names.
pub const FLYOUT: &str = "cui.flyout:";

/// CUILOAD's picker.
pub const CUI_FILE: FileKind = FileKind { label: "Customization Files (CUIX, CUI)", extensions: &["cuix", "cui"] };

/// The menu bar menus of every loaded customization file, in load order.
pub fn menus(app: &CadApp) -> Vec<(String, Vec<Entry>)> {
    let mut out: Vec<(String, Vec<Entry>)> = Vec::new();
    for g in &app.session.cui.groups {
        let toolbars: Vec<Entry> = g
            .toolbars
            .iter()
            .filter(|t| !t.items.is_empty())
            .map(|t| Entry::Sub { label: label_or(&t.label, &g.display), children: entries(&t.items) })
            .collect();
        let mut menus: Vec<(String, Vec<Entry>)> = g.menus.iter().map(|m: &Menu| (label_or(&m.label, &g.display), entries(&m.items))).collect();
        if !toolbars.is_empty() {
            let sub = Entry::Sub { label: crate::tl!("Toolbars").into(), children: toolbars };
            match menus.first_mut() {
                Some((_, first)) => first.push(sub),
                None => menus.push((g.display.clone(), vec![sub])),
            }
        }
        out.extend(menus);
    }
    out
}

fn label_or(label: &str, fallback: &str) -> String {
    if label.trim().is_empty() { fallback.to_string() } else { label.to_string() }
}

/// A loaded file's tool bar in the workspace profile is `cui.bar.<GROUP>.<n>`: the window's other
/// tool bars' commands (Window ▸ Toolbars, dock, float, lock) reach it by that id.
pub const BAR_PREFIX: &str = "cui.bar.";
/// Longest macro kept as a tool bar button (the profile's string limit is 1024).
const MAX_BUTTON_ID: usize = 1000;

/// The menu group name as it goes in a tool bar id.
fn group_key(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-')).take(64).flat_map(char::to_uppercase).collect()
}

fn bar_id(group: &str, index: usize) -> String {
    format!("{BAR_PREFIX}{}.{index}", group_key(group))
}

/// The loaded tool bar a profile id names, with the file that holds it.
fn bar_of<'a>(app: &'a CadApp, id: &str) -> Option<(&'a cadcraft_engine::cmd::cui::Group, &'a Menu)> {
    let (group, index) = id.strip_prefix(BAR_PREFIX)?.rsplit_once('.')?;
    let index: usize = index.parse().ok()?;
    let g = app.session.cui.groups.iter().find(|g| group_key(&g.name) == group)?;
    Some((g, g.toolbars.get(index)?))
}

/// False for a customization file's tool bar while the file is not loaded (after CUIUNLOAD, or a
/// start without it): the profile keeps where it was, nothing draws it. True for every other bar.
pub fn bar_loaded(app: &CadApp, id: &str) -> bool {
    !id.starts_with(BAR_PREFIX) || bar_of(app, id).is_some()
}

/// One button of a loaded tool bar or flyout.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    /// What it runs (as a menu item runs it), [`UNSUPPORTED`], or a [`FLYOUT`].
    pub id: String,
    pub label: String,
    /// Its image in the file's [`Group::images`](cadcraft_engine::cmd::cui::Group), or empty.
    pub icon: String,
    pub help: String,
}

fn button_of(item: &Item, index: usize) -> Option<Button> {
    match item {
        Item::Action { label, action, icon, help } => {
            let id = match action {
                Action::Command(name) => format!("{RUN_COMMAND}{name}"),
                Action::NamedCall(name) => format!("{NAMED_CALL}{name}"),
                Action::Typed(line) => format!("{RUN_TYPED}{line}"),
                Action::Unsupported(_) => UNSUPPORTED.to_string(),
            };
            let id = if id.chars().count() > MAX_BUTTON_ID { UNSUPPORTED.to_string() } else { id };
            Some(Button { id, label: label.clone(), icon: icon.clone(), help: help.clone() })
        }
        // A flyout looks like its first button until one is chosen.
        Item::Sub { label, items } => Some(Button {
            id: format!("{FLYOUT}{index}"),
            label: label.clone(),
            icon: items.iter().find_map(|i| if let Item::Action { icon, .. } = i { Some(icon.clone()) } else { None }).unwrap_or_default(),
            help: String::new(),
        }),
        Item::Separator => None,
    }
}

/// The buttons of a loaded tool bar, separators left out.
fn bar_buttons(bar: &Menu) -> Vec<Button> {
    bar.items.iter().enumerate().filter_map(|(index, item)| button_of(item, index)).collect()
}

/// The buttons of a loaded tool bar, in the order of its profile commands (`None` for any other bar).
pub fn bar_button_list(app: &CadApp, id: &str) -> Option<Vec<Button>> {
    bar_of(app, id).map(|(_, bar)| bar_buttons(bar))
}

/// The labels of a loaded tool bar's buttons, in the order of its profile commands.
pub fn bar_labels(app: &CadApp, id: &str) -> Option<Vec<String>> {
    bar_button_list(app, id).map(|buttons| buttons.into_iter().map(|b| b.label).collect())
}

/// The buttons the flyout `flyout` (`cui.flyout:<n>`) of tool bar `bar_id` opens.
pub fn flyout_buttons(app: &CadApp, bar_id: &str, flyout: &str) -> Vec<Button> {
    let index = flyout.strip_prefix(FLYOUT).and_then(|n| n.parse::<usize>().ok());
    let Some((_, bar)) = bar_of(app, bar_id) else { return Vec::new() };
    match index.and_then(|n| bar.items.get(n)) {
        Some(Item::Sub { items, .. }) => items.iter().filter_map(|item| button_of(item, usize::MAX)).filter(|b| !b.id.starts_with(FLYOUT)).collect(),
        _ => Vec::new(),
    }
}

/// Most decoded button images kept.
const MAX_ICONS: usize = 2_000;

/// The texture of image `icon` of the file that holds tool bar `bar_id`, decoded once per file
/// version; `None` when it has none or it does not decode.
pub fn icon_texture(app: &mut CadApp, ctx: &egui::Context, bar_id: &str, icon: &str) -> Option<egui::TextureHandle> {
    let sha = bar_of(app, bar_id)?.0.sha256.clone();
    file_icon(app, ctx, &sha, icon)
}

/// The texture of image `icon` of the loaded file whose hash is `sha`.
pub fn file_icon(app: &mut CadApp, ctx: &egui::Context, sha: &str, icon: &str) -> Option<egui::TextureHandle> {
    if icon.is_empty() {
        return None;
    }
    let g = app.session.cui.groups.iter().find(|g| g.sha256 == sha)?;
    let key = format!("{sha}:{icon}");
    if let Some(held) = app.cui_icons.get(&key) {
        return held.clone();
    }
    let decoded = g.images.get(icon).and_then(|bytes| crate::cui_icon::decode(bytes));
    let texture = decoded.map(|image| ctx.load_texture(format!("cui-icon-{key}"), image, egui::TextureOptions::LINEAR));
    if app.cui_icons.len() >= MAX_ICONS {
        app.cui_icons.clear();
    }
    app.cui_icons.insert(key, texture.clone());
    texture
}

/// A loaded file's ribbon tab in the workspace profile is `cui.tab.<GROUP>.<n>`.
pub const TAB_PREFIX: &str = "cui.tab.";

fn tab_id(group: &str, index: usize) -> String {
    format!("{TAB_PREFIX}{}.{index}", group_key(group))
}

/// False for a customization file's ribbon tab while the file is not loaded; true for every
/// other tab.
pub fn tab_loaded(app: &CadApp, id: &str) -> bool {
    let Some((group, index)) = id.strip_prefix(TAB_PREFIX).and_then(|rest| rest.rsplit_once('.')) else { return true };
    let Ok(index) = index.parse::<usize>() else { return false };
    app.session.cui.groups.iter().any(|g| group_key(&g.name) == group && index < g.ribbon.len())
}

/// The buttons of a ribbon panel, a split button's buttons in its place. A macro that does not
/// run gets an id of its own (`cui.unsupported:…`), so two greyed buttons stay two buttons.
fn panel_buttons(group: &str, tab: usize, index: usize, panel: &RibbonPanel) -> (Vec<Button>, usize) {
    let mut out = Vec::new();
    let mut large = 0;
    for (position, item) in panel.items.iter().enumerate() {
        let items: Vec<&Item> = match item {
            Item::Sub { items, .. } => items.iter().collect(),
            other => vec![other],
        };
        for item in items {
            let Some(mut button) = button_of(item, 0) else { continue };
            if button.id == UNSUPPORTED {
                button.id = format!("{UNSUPPORTED}:{}.{tab}.{index}.{}", group_key(group), out.len());
            }
            if out.len() >= MAX_PANEL_BUTTONS {
                return (out, large);
            }
            if position < panel.large {
                large += 1;
            }
            out.push(button);
        }
    }
    (out, large)
}

/// Most buttons kept in one ribbon panel (the profile's array limit is 500).
const MAX_PANEL_BUTTONS: usize = 500;

/// What a loaded file's button is called and drawn with, for the ribbon (its buttons are
/// command ids like UbotCAD's own).
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub label: String,
    pub icon: String,
    /// The hash of the file that holds the image.
    pub sha: String,
}

const NAMES: &str = "cui.names";

fn names_of(app: &CadApp) -> std::collections::HashMap<String, Named> {
    let mut names = std::collections::HashMap::new();
    for g in &app.session.cui.groups {
        let mut add = |button: Button| {
            if !button.id.starts_with(FLYOUT) && button.id != UNSUPPORTED {
                names.entry(button.id).or_insert(Named { label: button.label, icon: button.icon, sha: g.sha256.clone() });
            }
        };
        for (t, tab) in g.ribbon.iter().enumerate() {
            for (p, panel) in tab.panels.iter().enumerate() {
                panel_buttons(&g.name, t, p, panel).0.into_iter().for_each(&mut add);
            }
        }
        for bar in &g.toolbars {
            bar_buttons(bar).into_iter().for_each(&mut add);
        }
    }
    names
}

/// The name and image a loaded file gives the ribbon button `id`.
pub fn loaded_name(ctx: &egui::Context, id: &str) -> Option<Named> {
    if !id.starts_with("cui.") {
        return None;
    }
    let names: Option<std::sync::Arc<std::collections::HashMap<String, Named>>> = ctx.data(|data| data.get_temp(egui::Id::new(NAMES)));
    names?.get(id).cloned()
}

/// Puts each ribbon tab of a loaded file in the workspace profile after the others, its panels
/// as groups; a tab the profile already holds keeps its place and gets the file's panels.
fn sync_ribbon(app: &mut CadApp) {
    let wanted: Vec<(String, String, Vec<RibbonGroup>)> = app
        .session
        .cui
        .groups
        .iter()
        .flat_map(|g| {
            g.ribbon.iter().enumerate().map(|(t, tab)| {
                let groups = tab
                    .panels
                    .iter()
                    .enumerate()
                    .map(|(p, panel)| {
                        let (buttons, large) = panel_buttons(&g.name, t, p, panel);
                        RibbonGroup {
                            id: format!("p{p}"),
                            label: panel.label.clone(),
                            commands: buttons.into_iter().map(|b| b.id).collect(),
                            large: Some(u32::try_from(large).unwrap_or(0)),
                            ..RibbonGroup::default()
                        }
                    })
                    .collect();
                (tab_id(&g.name, t), label_or(&tab.label, &g.display), groups)
            })
        })
        .collect();
    if wanted.is_empty() {
        return;
    }
    // After every tab shown now (the shipped ones are not in the user's own layer).
    let shown = app.ws.effective.layout.ribbon.tabs.iter().map(|tab| tab.order).max();
    let result = crate::wsprofile::edit_layout(app, |layout| {
        for (id, label, groups) in wanted {
            if let Some(held) = layout.ribbon.tabs.iter_mut().find(|tab| tab.id == id) {
                held.groups = groups;
                continue;
            }
            let last = layout.ribbon.tabs.iter().map(|tab| tab.order).chain(shown).max();
            let order = last.map_or(0, |order| order.saturating_add(1));
            layout.ribbon.tabs.push(RibbonTab { id, label, order, groups, ..RibbonTab::default() });
        }
        Ok(())
    });
    if let Err(error) = result {
        app.session.echo(error);
    }
}

/// Puts each tool bar of a newly loaded customization file in the workspace profile, where the
/// file says (floating at its position, or on an edge), shown or hidden as the file says. A bar
/// the profile already holds keeps where the user put it; only its buttons follow the file. Runs
/// once per change of the loaded files.
pub fn sync_toolbars(app: &mut CadApp, ctx: &egui::Context) {
    let loaded: Vec<String> = app.session.cui.groups.iter().map(|g| format!("{}:{}", g.name, g.sha256)).collect();
    if loaded == app.cui_bars_synced {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(NAMES), app.cui_names.clone()));
        return;
    }
    app.cui_bars_synced = loaded;
    app.cui_names = std::sync::Arc::new(names_of(app));
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(NAMES), app.cui_names.clone()));
    sync_ribbon(app);
    let content = ctx.content_rect();
    let drawing = app.canvas.rect;
    let wanted: Vec<(String, String, Vec<String>, Option<cadcraft_engine::cmd::cui::BarPlace>)> = app
        .session
        .cui
        .groups
        .iter()
        .flat_map(|g| {
            g.toolbars.iter().enumerate().filter(|(_, bar)| !bar.items.is_empty()).map(|(index, bar)| {
                let commands = bar_buttons(bar).into_iter().map(|b| b.id).collect();
                (bar_id(&g.name, index), label_or(&bar.label, &g.display), commands, bar.place.clone())
            })
        })
        .collect();
    if wanted.is_empty() {
        return;
    }
    let result = crate::wsprofile::edit_toolbars(app, |bars| {
        for (cascade, (id, label, commands, place)) in wanted.into_iter().enumerate() {
            if let Some(held) = bars.iter_mut().find(|bar| bar.id == id) {
                held.commands = commands;
                continue;
            }
            bars.push(new_bar(bars, id, label, commands, place, content, drawing, cascade));
        }
        Ok(())
    });
    if let Err(error) = result {
        app.session.echo(error);
    }
}

#[allow(clippy::too_many_arguments)]
fn new_bar(
    bars: &[crate::wsprofile::schema::ToolbarState],
    id: String,
    label: String,
    commands: Vec<String>,
    place: Option<cadcraft_engine::cmd::cui::BarPlace>,
    content: egui::Rect,
    drawing: Option<egui::Rect>,
    cascade: usize,
) -> crate::wsprofile::schema::ToolbarState {
    use crate::wsprofile::schema::{Dock, ToolbarState};
    let place = place.unwrap_or(cadcraft_engine::cmd::cui::BarPlace { dock: "floating".into(), shown: true, x: 0, y: 0 });
    let dock = match place.dock.as_str() {
        "top" => Dock::Top,
        "bottom" => Dock::Bottom,
        "left" => Dock::Left,
        "right" => Dock::Right,
        _ => Dock::Floating,
    };
    let row = if dock == Dock::Floating { 0 } else { crate::toolbars::docked(bars, dock).last().map_or(0, |bar| bar.row.saturating_add(1)) };
    // The file's position is on AutoCAD's screen, whose ribbon is not UbotCAD's: the bar goes
    // there but inside the drawing area, never over the ribbon or the panels (a file without a
    // position gets a cascade from the area's upper left). Stored as a share of the window.
    let area = drawing.filter(|area| area.is_positive()).map_or(content, |area| area.intersect(content));
    let step = cascade.min(8) as f32 * 24.0;
    let along = |pixels: i32, low: f32, high: f32, origin: f32, across: f32| {
        let wanted = if pixels > 0 { pixels as f32 } else { low + 16.0 + step };
        if across > 1.0 { ((wanted.clamp(low + 8.0, (high - 120.0).max(low + 8.0)) - origin) / across).clamp(0.0, 0.9) } else { 0.15 }
    };
    ToolbarState {
        id,
        label,
        dock,
        row,
        visible: place.shown,
        x_ratio: along(place.x, area.left(), area.right(), content.left(), content.width()),
        y_ratio: along(place.y, area.top(), area.bottom(), content.top(), content.height()),
        commands,
        ..ToolbarState::default()
    }
}

/// Menu entries for loaded items. Separators are left out (the menu bar draws none).
pub fn entries(items: &[Item]) -> Vec<Entry> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Separator => None,
            Item::Sub { label, items } => Some(Entry::Sub { label: label.clone(), children: entries(items) }),
            Item::Action { label, action, .. } => {
                let (id, enabled) = match action {
                    Action::Command(name) => (format!("{RUN_COMMAND}{name}"), true),
                    Action::NamedCall(name) => (format!("{NAMED_CALL}{name}"), true),
                    Action::Typed(line) => (format!("{RUN_TYPED}{line}"), true),
                    Action::Unsupported(_) => (UNSUPPORTED.to_string(), false),
                };
                Some(Entry::Item { label: label.clone(), id, shortcut: None, enabled })
            }
        })
        .collect()
}

/// Run a loaded menu item (`cui.cmd:…`, `cui.typed:…`); `None` for any other id.
pub fn route(app: &mut CadApp, id: &str) -> Option<Result<Value, String>> {
    let line = id.strip_prefix(RUN_COMMAND).or_else(|| id.strip_prefix(RUN_TYPED));
    if id.starts_with(FLYOUT) {
        return Some(Err(crate::tl!("Choose one of this flyout's buttons on its tool bar.").to_string()));
    }
    if id.starts_with(UNSUPPORTED) {
        return Some(Err(crate::tl!("This menu item's macro does not run in UbotCAD.").to_string()));
    }
    let line = if let Some(name) = id.strip_prefix(NAMED_CALL) {
        let key = name.to_ascii_lowercase();
        if cadcraft_engine::find_command(&key).is_none()
            && cadcraft_engine::cmd::netlpc::find(&app.session, &key).is_none()
            && !app.session.lisp_defines_command(&key)
        {
            return Some(Err(crate::tf!(
                "EXT_COMMAND_MISSING: {name} is not registered. Load the matching extension before using this button.",
                name = name
            )));
        }
        name.to_string()
    } else {
        line?.to_string()
    };
    // ^C^C: whatever runs is cancelled first, as the macro's own Esc does.
    app.session.cancel();
    app.cmd.buffer.clear();
    Some(match app.cmdline(&line) {
        Some(error) => Err(error),
        None => Ok(Value::Null),
    })
}

/// CUILOAD/MENULOAD typed alone or from the menu: the host's picker, then the file loads. `false`
/// when the host has no picker (the command line asks for the file name then).
pub fn browse(app: &mut CadApp) -> bool {
    if app.services.pick_open_kind.is_none() && app.services.pick_open.is_none() {
        return false;
    }
    if let Some(path) = app.services.open_file(&CUI_FILE) {
        load_path(app, &path);
    }
    true
}

/// Load the customization file at `path`, reporting a refusal where the user sees it. A file with
/// keyboard shortcuts then shows them with what each would replace (V3-CU-02), and assigns none
/// until the user chooses.
pub fn load_path(app: &mut CadApp, path: &str) {
    match app.session.execute("cuiload", &serde_json::json!({ "path": path })) {
        Err(e) => app.open_failed(e.to_string()),
        Ok(_) => {
            let loaded = app.session.cui.groups.iter().find(|g| g.path == path).filter(|g| !g.shortcuts.is_empty()).map(|g| g.name.clone());
            if let Some(name) = loaded {
                open_shortcuts(app, Some(&name));
            }
        }
    }
}

/// What assigning one of a file's shortcuts would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyStatus {
    /// The key is free.
    Free,
    /// The key already runs this command; assigning moves it.
    Replaces(String),
    /// Already assigned to this macro.
    Assigned,
    /// UbotCAD keeps this key (or the browser does), or it is not a key combination it accepts.
    Refused(String),
    /// The macro does not run in UbotCAD.
    Unsupported(String),
}

/// One shortcut of a loaded file in the preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub keys: String,
    pub label: String,
    /// What the key would run (`cui.cmd:…`, `cui.typed:…`); `None` for a macro that does not run.
    pub target: Option<String>,
    pub status: KeyStatus,
    pub chosen: bool,
}

/// The preview of `group`'s shortcuts against the shortcuts in use (`active`). Only free keys
/// start chosen: a key that would replace a command's is assigned only when the user ticks it.
pub fn key_rows(active: &std::collections::BTreeMap<String, String>, group: &cadcraft_engine::cmd::cui::Group) -> Vec<KeyRow> {
    group
        .shortcuts
        .iter()
        .map(|sc| {
            let target = match &sc.action {
                Action::Command(name) => Some(format!("{RUN_COMMAND}{name}")),
                Action::NamedCall(name) => Some(format!("{NAMED_CALL}{name}")),
                Action::Typed(line) => Some(format!("{RUN_TYPED}{line}")),
                Action::Unsupported(_) => None,
            };
            let keys = crate::shortcuts::parse(&sc.keys).map_or_else(|| sc.keys.clone(), |k| crate::shortcuts::format(&k));
            let status = match (&sc.action, &target) {
                (Action::Unsupported(why), _) => KeyStatus::Unsupported(why.clone()),
                (_, Some(target)) => {
                    let mut map = active.clone();
                    match crate::shortcuts::bind(&mut map, target, &sc.keys, false) {
                        Ok(()) if active.get(target).is_some_and(|k| k.split(',').any(|k| k.trim() == keys)) => KeyStatus::Assigned,
                        Ok(()) => KeyStatus::Free,
                        Err(crate::shortcuts::BindError::Conflict { other }) => KeyStatus::Replaces(other),
                        Err(e) => KeyStatus::Refused(e.to_string()),
                    }
                }
                (_, None) => KeyStatus::Unsupported(String::new()),
            };
            let chosen = status == KeyStatus::Free;
            KeyRow { keys, label: sc.label.clone(), target, status, chosen }
        })
        .collect()
}

/// The shortcut preview being shown: the file's group name and its rows.
#[derive(Clone, Debug, Default)]
pub struct KeysDialog {
    pub group: String,
    pub rows: Vec<KeyRow>,
}

/// Opens the shortcut preview of the loaded file `group` (the last loaded file with shortcuts
/// when `None`). Echoes why when no loaded file has shortcuts.
pub fn open_shortcuts(app: &mut CadApp, group: Option<&str>) {
    let active = crate::shortcuts::active(app);
    let found =
        app.session.cui.groups.iter().rev().filter(|g| !g.shortcuts.is_empty()).find(|g| group.is_none_or(|n| g.name.eq_ignore_ascii_case(n)));
    match found {
        Some(g) => app.cui_keys = Some(KeysDialog { group: g.name.clone(), rows: key_rows(&active, g) }),
        None => app.session.echo(crate::tl!("No loaded customization file has keyboard shortcuts.")),
    }
}

/// Assigns the chosen rows: each key runs its macro from now on (kept in the user's workspace
/// profile, so it survives updates); a key a command had moves to the macro. Returns how many
/// were assigned.
pub fn apply_shortcuts(app: &mut CadApp, rows: &[KeyRow]) -> Result<usize, String> {
    let before = crate::shortcuts::active(app);
    let mut map = before.clone();
    let mut count = 0;
    for row in rows.iter().filter(|r| r.chosen) {
        let Some(target) = &row.target else { continue };
        if matches!(row.status, KeyStatus::Refused(_) | KeyStatus::Unsupported(_) | KeyStatus::Assigned) {
            continue;
        }
        if crate::shortcuts::bind(&mut map, target, &row.keys, true).is_ok() {
            count += 1;
        }
    }
    crate::wsprofile::edit_layout(app, |layout| {
        for command in before.keys().chain(map.keys()) {
            if before.get(command) != map.get(command) {
                layout.shortcuts.insert(command.clone(), map.get(command).cloned().unwrap_or_default());
            }
        }
        Ok(())
    })?;
    Ok(count)
}

/// Whether a shortcut's macro (`cui.cmd:…`, `cui.typed:…`) comes from a file still loaded: after
/// CUIUNLOAD (or a start without the file) its keys do nothing but say so.
pub fn shortcut_loaded(app: &CadApp, id: &str) -> bool {
    app.session.cui.groups.iter().flat_map(|g| g.shortcuts.iter()).any(|sc| match &sc.action {
        Action::Command(name) => id.strip_prefix(RUN_COMMAND) == Some(name.as_str()),
        Action::NamedCall(name) => id.strip_prefix(NAMED_CALL) == Some(name.as_str()),
        Action::Typed(line) => id.strip_prefix(RUN_TYPED) == Some(line.as_str()),
        Action::Unsupported(_) => false,
    })
}

/// The shortcut preview window.
pub fn keys_dialog(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.cui_keys.take() else { return };
    let t = crate::theme::Tokens::get();
    let mut open = true;
    let mut apply = false;
    let mut close = false;
    let title = crate::tl!("Customization Shortcuts");
    egui::Window::new(title).id(egui::Id::new("cc_cui_keys")).open(&mut open).collapsible(false).default_width(560.0).centered(ctx).show(ctx, |ui| {
        ui.label(crate::tf!(
            "Keyboard shortcuts in {file}. None is assigned until you choose: a ticked key that a UbotCAD command uses moves to the file's macro.",
            file = dialog.group
        ));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            egui::Grid::new("cc_cui_keys_grid").striped(true).num_columns(4).show(ui, |ui| {
                ui.label(egui::RichText::new("").strong());
                ui.label(egui::RichText::new(crate::tl!("Key")).strong());
                ui.label(egui::RichText::new(crate::tl!("Runs")).strong());
                ui.label(egui::RichText::new(crate::tl!("Status")).strong());
                ui.end_row();
                for row in &mut dialog.rows {
                    let can = matches!(row.status, KeyStatus::Free | KeyStatus::Replaces(_));
                    ui.add_enabled(can, egui::Checkbox::without_text(&mut row.chosen));
                    ui.label(&row.keys);
                    ui.label(&row.label);
                    let (text, color) = match &row.status {
                        KeyStatus::Free => (crate::tl!("Free").to_string(), t.text_dim),
                        KeyStatus::Assigned => (crate::tl!("Already assigned").to_string(), t.text_dim),
                        KeyStatus::Replaces(other) => (crate::tf!("Used by {command}", command = other.to_ascii_uppercase()), t.warn),
                        KeyStatus::Refused(why) => (why.clone(), t.text_faint),
                        KeyStatus::Unsupported(_) => (crate::tl!("Macro does not run in UbotCAD").to_string(), t.text_faint),
                    };
                    ui.label(egui::RichText::new(text).color(color));
                    ui.end_row();
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Assign Ticked Keys")).clicked() {
                apply = true;
            }
            if ui.button(crate::tl!("Close")).clicked() {
                close = true;
            }
        });
    });
    if apply {
        match apply_shortcuts(app, &dialog.rows) {
            Ok(n) => app.session.echo(crate::tf!("{count} keyboard shortcuts of {file} assigned.", count = n, file = dialog.group)),
            Err(e) => app.session.echo(e),
        }
        return;
    }
    if open && !close {
        app.cui_keys = Some(dialog);
    }
}

/// A file name that CUILOAD reads.
pub fn is_cui_file(path: &str) -> bool {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cuix") || e.eq_ignore_ascii_case("cui"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use cadcraft_engine::Session;
    use cadcraft_engine::cmd::cui::Group;

    #[test]
    fn structuralapps_vc_opens_the_column_form_without_netload() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let mut menu = Menu::default();
        menu.items.push(Item::Action {
            label: "Column".into(),
            action: cadcraft_engine::cmd::cui::action_of("^C^CVC"),
            help: String::new(),
            icon: String::new(),
        });
        app.session.cui.groups.push(Group { name: "STRUCTURALAPPS".into(), menus: vec![menu], ..Group::default() });
        route(&mut app, "cui.cmd:VC").unwrap().unwrap();
        assert_eq!(app.ui.dialog.as_deref(), Some(crate::vcdlg::DIALOG));
        assert!(app.session.netlpc.loaded.is_empty());
    }

    /// Run separately with an authorized local LPC fixture. Never write to the original DWG.
    #[test]
    #[ignore = "requires NETLPC_CUIX and NETLPC_TEMPLATE"]
    fn structuralapps_local_column_workflow() {
        use cadcraft_engine::cmd::{file, netlpc::vc};
        use serde_json::json;
        fn column_id(items: &[Entry]) -> Option<String> {
            items.iter().find_map(|item| match item {
                Entry::Sub { children, .. } => column_id(children),
                Entry::Item { label, id, enabled: true, .. } if label.contains("VC") && id.eq_ignore_ascii_case("cui.cmd:VC") => Some(id.clone()),
                _ => None,
            })
        }
        file::set_io(file::IoHooks {
            read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
            write: |_, _| Err("read only".into()),
            plot: None,
        });
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let dwg = std::env::var("NETLPC_TEMPLATE").unwrap();
        let path = std::env::var("NETLPC_CUIX").unwrap();
        app.session.execute("open", &json!({"path":dwg})).unwrap();
        let report = app.session.execute("cuiload", &json!({"path":path})).unwrap();
        let id = menus(&app).iter().find_map(|(_, items)| column_id(items)).unwrap();
        route(&mut app, &id).unwrap().unwrap();
        assert_eq!(app.ui.dialog.as_deref(), Some(crate::vcdlg::DIALOG));
        assert!(app.session.netlpc.loaded.is_empty());
        let n = app.session.doc().unwrap().model.len();
        app.ui.dialog = None;
        app.session.netlpc.vc = vc::Form {
            name: "C1".into(),
            qty: "4".into(),
            base: "-1.5".into(),
            stories: ["3600", "3300", "3300", "3300", "3300"]
                .into_iter()
                .enumerate()
                .map(|(i, h)| vc::Story { name: (i + 1).to_string(), height: h.into(), change: false })
                .collect(),
            ..Default::default()
        };
        app.start("vc");
        assert_eq!(app.cmdline("200000,0"), None);
        let count = app.session.doc().unwrap().model.len() - n;
        println!("CUIX {} -> {id} -> VC form -> {count} new entities", report["sha256"]);
        assert_eq!(count, 10, "{:?}", app.session.log);
        let doc = app.session.doc().unwrap();
        let (bytes, dropped) = cadcraft_io::write_reported(doc, "column.dwg", &Default::default()).unwrap();
        let reopened = cadcraft_io::read(&bytes, "column.dwg").unwrap();
        println!("DWG model entities {} -> {}, conversion report {dropped:?}", doc.model.len(), reopened.model.len());
        assert_eq!(reopened.model.len(), doc.model.len());
        app.session.cmdline("U").unwrap();
        assert_eq!(app.session.doc().unwrap().model.len(), n);
    }

    #[test]
    fn named_calls_require_a_registered_command() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let id = "cui.cmd:call:rccdraw";
        assert!(route(&mut app, id).unwrap().unwrap_err().contains("EXT_COMMAND_MISSING"));
        app.session.cmdline(r#"(defun c:rccdraw () (princ "loaded-tool") (princ))"#).unwrap();
        route(&mut app, id).unwrap().unwrap();
        assert!(app.session.log.iter().any(|s| s.contains("loaded-tool")));
    }

    #[test]
    #[ignore = "requires the local KETCAUSOFT_CUIX fixture"]
    fn ketcausoft_local_menu() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let path = std::env::var("KETCAUSOFT_CUIX").unwrap();
        let report = app.session.execute("cuiload", &serde_json::json!({"path":path})).unwrap();
        let tree = menus(&app);
        fn rcc(items: &[Entry]) -> Option<String> {
            items.iter().find_map(|e| match e {
                Entry::Sub { children, .. } => rcc(children),
                Entry::Item { label, id, enabled: true, .. } if label.starts_with("RCC -") => Some(id.clone()),
                _ => None,
            })
        }
        let id = tree.iter().find_map(|(_, items)| rcc(items)).unwrap();
        println!("{} macros {}, unsupported {:?}, RCC id {}", report["sha256"], report["macros"], report["unsupported"], id);
        assert_eq!(id, "cui.cmd:call:rccdraw");
        assert_eq!(report["unsupported"].as_array().unwrap().len(), 2);
        crate::menus::activate(&mut app, &id);
        assert!(app.session.log.iter().any(|s| s.contains("EXT_COMMAND_MISSING") && s.contains("rccdraw")));
        assert!(app.session.doc().unwrap().model.is_empty());
    }

    fn app_with_menu() -> CadApp {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        app.session.cui.groups.push(Group {
            name: "LPCTOOLS".into(),
            display: "LPC Tools".into(),
            menus: vec![Menu {
                place: None,
                label: "LPC".into(),
                items: vec![
                    Item::Action { label: "Circle".into(), action: Action::Typed("_circle 0,0 5".into()), help: String::new(), icon: String::new() },
                    Item::Separator,
                    Item::Action {
                        label: "LISP".into(),
                        action: Action::Unsupported("runs AutoLISP".into()),
                        help: String::new(),
                        icon: String::new(),
                    },
                ],
            }],
            toolbars: vec![Menu {
                place: None,
                label: "Bar".into(),
                items: vec![Item::Action { label: "Line".into(), action: Action::Command("line".into()), help: String::new(), icon: String::new() }],
            }],
            ..Group::default()
        });
        app
    }

    /// AutoCAD's screen position of a floating bar lands inside UbotCAD's drawing area: never on
    /// the ribbon above it nor past its right or bottom edge.
    #[test]
    fn a_file_tool_bar_floats_inside_the_drawing_area() {
        use cadcraft_engine::cmd::cui::BarPlace;
        let content = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1000.0, 800.0));
        let drawing = egui::Rect::from_min_max(egui::pos2(40.0, 230.0), egui::pos2(800.0, 700.0));
        let place = |x, y| Some(BarPlace { dock: "floating".into(), shown: true, x, y });
        let bar = new_bar(&[], "b".into(), "B".into(), Vec::new(), place(200, 200), content, Some(drawing), 0);
        assert!((bar.x_ratio - 0.2).abs() < 1e-6, "{}", bar.x_ratio);
        assert!(bar.y_ratio * 800.0 >= 238.0 - 1e-3, "below the ribbon: {}", bar.y_ratio);
        let far = new_bar(&[], "b".into(), "B".into(), Vec::new(), place(5000, 5000), content, Some(drawing), 0);
        assert!(far.x_ratio * 1000.0 <= 680.0 + 1e-3 && far.y_ratio * 800.0 <= 580.0 + 1e-3, "{far:?}");
        let unplaced = new_bar(&[], "b".into(), "B".into(), Vec::new(), place(0, 0), content, Some(drawing), 1);
        assert!(unplaced.y_ratio * 800.0 > 230.0, "a cascade from the area's corner");
        let before_layout = new_bar(&[], "b".into(), "B".into(), Vec::new(), place(200, 200), content, None, 0);
        assert!((before_layout.y_ratio - 0.25).abs() < 1e-6);
    }

    /// V3-CU-01: a loaded file's ribbon tab joins the ribbon after the others, its panels as
    /// groups of the file's buttons (a split button's in its place, a macro that does not run
    /// with an id of its own), named as the file names them; unloaded, the tab is hidden and
    /// kept; loaded again, it keeps its place.
    #[test]
    fn a_loaded_ribbon_tab_joins_the_ribbon() {
        use cadcraft_engine::cmd::cui::{RibbonPanel, RibbonTab as FileTab};
        let mut app = app_with_menu();
        let ctx = egui::Context::default();
        let lisp =
            || Item::Action { label: "LISP".into(), action: Action::Unsupported("runs AutoLISP".into()), help: String::new(), icon: String::new() };
        app.session.cui.groups[0].ribbon = vec![FileTab {
            label: "LPC".into(),
            panels: vec![RibbonPanel {
                label: "Thép".into(),
                large: 1,
                items: vec![
                    Item::Action { label: "Thống kê TKT".into(), action: Action::Command("TKT".into()), help: String::new(), icon: String::new() },
                    Item::Separator,
                    Item::Sub {
                        label: "Vẽ".into(),
                        items: vec![
                            Item::Action {
                                label: "Vòng".into(), action: Action::Command("circle".into()), help: String::new(), icon: String::new()
                            },
                            lisp(),
                        ],
                    },
                    lisp(),
                ],
            }],
        }];
        sync_toolbars(&mut app, &ctx);
        let id = "cui.tab.LPCTOOLS.0";
        let tab = app.ws.applied.ribbon.tabs.iter().find(|tab| tab.id == id).unwrap().clone();
        assert_eq!(tab.label, "LPC");
        assert!(app.ws.applied.ribbon.tabs.iter().all(|other| other.id == id || other.order < tab.order), "after the other tabs");
        let group = &tab.groups[0];
        assert_eq!(group.label, "Thép");
        assert_eq!(group.large, Some(1));
        assert_eq!(
            group.commands,
            ["cui.cmd:TKT", "cui.cmd:circle", "cui.unsupported:LPCTOOLS.0.0.2", "cui.unsupported:LPCTOOLS.0.0.3"].map(String::from).to_vec()
        );
        assert!(crate::ribbon::visible_tabs(&app).iter().any(|tab| tab.id == id));
        assert_eq!(loaded_name(&ctx, "cui.cmd:circle").map(|n| n.label), Some("Vòng".to_string()));
        assert_eq!(loaded_name(&ctx, "cui.unsupported:LPCTOOLS.0.0.3").map(|n| n.label), Some("LISP".to_string()));
        assert!(loaded_name(&ctx, "line").is_none());
        assert!(route(&mut app, "cui.unsupported:LPCTOOLS.0.0.3").unwrap().is_err());

        let group = app.session.cui.groups.remove(0);
        sync_toolbars(&mut app, &ctx);
        assert!(!tab_loaded(&app, id));
        assert!(!crate::ribbon::visible_tabs(&app).iter().any(|tab| tab.id == id), "hidden while unloaded");
        assert!(app.ws.applied.ribbon.tabs.iter().any(|tab| tab.id == id), "kept in the profile");
        assert!(loaded_name(&ctx, "cui.cmd:circle").is_none());

        let mut group = group;
        group.sha256 = "changed".into();
        group.ribbon[0].panels[0].items.truncate(1);
        app.session.cui.groups.push(group);
        sync_toolbars(&mut app, &ctx);
        let again = app.ws.applied.ribbon.tabs.iter().find(|tab| tab.id == id).unwrap();
        assert_eq!(again.order, tab.order);
        assert_eq!(again.groups[0].commands, vec!["cui.cmd:TKT".to_string()]);
        assert!(tab_loaded(&app, id) && tab_loaded(&app, "home") && !tab_loaded(&app, "cui.tab.LPCTOOLS.x"));
    }

    /// V3-CU-01: a flyout is one button whose list holds the buttons of the tool bar it names;
    /// a button image the file holds is decoded once into a texture, a missing one gives none.
    #[test]
    fn a_flyout_lists_its_buttons_and_images_decode_once() {
        use cadcraft_engine::cmd::cui::BarPlace;
        let mut app = app_with_menu();
        let ctx = egui::Context::default();
        let red = [255, 0, 0];
        app.session.cui.groups[0].images.insert("red.bmp".into(), crate::cui_icon::tests::bmp24(&[&[red, red], &[red, red]]));
        app.session.cui.groups[0].images.insert("bad.bmp".into(), b"BM broken".to_vec());
        let bar = &mut app.session.cui.groups[0].toolbars[0];
        bar.place = Some(BarPlace { dock: "floating".into(), shown: true, x: 0, y: 0 });
        bar.items.push(Item::Sub {
            label: "Draw".into(),
            items: vec![
                Item::Action { label: "Circle".into(), action: Action::Command("circle".into()), help: "A circle".into(), icon: "red.bmp".into() },
                Item::Action {
                    label: "LISP".into(),
                    action: Action::Unsupported("runs AutoLISP".into()),
                    help: String::new(),
                    icon: "bad.bmp".into(),
                },
            ],
        });
        sync_toolbars(&mut app, &ctx);
        let id = "cui.bar.LPCTOOLS.0";
        let held = app.ws.applied.toolbars.iter().find(|bar| bar.id == id).unwrap();
        assert_eq!(held.commands, vec!["cui.cmd:line".to_string(), format!("{FLYOUT}1")]);
        assert!(crate::toolbars::is_known(&format!("{FLYOUT}1")), "a flyout is not a placeholder");
        let buttons = bar_button_list(&app, id).unwrap();
        assert_eq!((buttons[1].label.as_str(), buttons[1].icon.as_str()), ("Draw", "red.bmp"), "a flyout shows its first button's image");
        let listed = flyout_buttons(&app, id, &format!("{FLYOUT}1"));
        assert_eq!(listed.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["cui.cmd:circle", UNSUPPORTED]);
        assert!(flyout_buttons(&app, id, &format!("{FLYOUT}0")).is_empty(), "item 0 is a button, not a flyout");
        assert!(flyout_buttons(&app, id, "cui.flyout:x").is_empty());

        let texture = icon_texture(&mut app, &ctx, id, "red.bmp").unwrap();
        assert_eq!(texture.size(), [2, 2]);
        assert_eq!(icon_texture(&mut app, &ctx, id, "red.bmp").unwrap().id(), texture.id(), "decoded once");
        assert!(icon_texture(&mut app, &ctx, id, "bad.bmp").is_none());
        assert!(icon_texture(&mut app, &ctx, id, "").is_none());
        assert!(icon_texture(&mut app, &ctx, "standard", "red.bmp").is_none());
        assert!(route(&mut app, &format!("{FLYOUT}1")).unwrap().is_err(), "a flyout started by id says where to choose");
    }

    /// V3-CU-01: a loaded menu is on the menu bar, its tool bar under it, a macro that does not
    /// run is greyed, and an item runs its macro.
    #[test]
    fn a_loaded_menu_is_on_the_menu_bar_and_runs_its_macro() {
        let mut app = app_with_menu();
        let tree = crate::menus::tree(&app);
        let (_, lpc) = tree.iter().find(|(m, _)| m == "LPC").unwrap();
        assert!(matches!(&lpc[0], Entry::Item { id, enabled: true, .. } if id == "cui.typed:_circle 0,0 5"));
        assert!(matches!(&lpc[1], Entry::Item { id, enabled: false, .. } if id == UNSUPPORTED));
        assert!(matches!(&lpc[2], Entry::Sub { children, .. } if matches!(&children[0], Entry::Sub { label, .. } if label == "Bar")));
        assert!(route(&mut app, "cui.typed:_circle 0,0 5").unwrap().is_ok());
        let doc = app.session.doc().unwrap();
        let circles = doc
            .space(&cadcraft_engine::doc::Space::Model)
            .unwrap()
            .iter()
            .filter(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Circle(_)))
            .count();
        assert_eq!(circles, 1);
        assert!(route(&mut app, UNSUPPORTED).unwrap().is_err());
        assert!(route(&mut app, "line").is_none());
        assert!(is_cui_file("C:/a/StructuralApps.CUIX") && is_cui_file("x.cui") && !is_cui_file("x.lsp"));
    }

    /// V3-CU-02: a file's shortcuts are previewed: a free key starts ticked, a key a command uses
    /// says which and starts unticked, keys UbotCAD keeps and macros that do not run cannot be
    /// ticked. Nothing is assigned by the preview.
    #[test]
    fn shortcuts_are_previewed_with_their_conflicts() {
        use cadcraft_engine::cmd::cui::Shortcut;
        let mut app = app_with_menu();
        let group = app.session.cui.groups.first_mut().unwrap();
        group.shortcuts = vec![
            Shortcut { keys: "CTRL+SHIFT+ALT+K".into(), label: "Grid line".into(), action: Action::Command("line".into()) },
            Shortcut { keys: "CTRL+S".into(), label: "Save".into(), action: Action::Typed("_qsave".into()) },
            Shortcut { keys: "Q".into(), label: "Bare key".into(), action: Action::Command("line".into()) },
            Shortcut { keys: "CTRL+SHIFT+ALT+J".into(), label: "LISP".into(), action: Action::Unsupported("runs AutoLISP".into()) },
        ];
        let active = crate::shortcuts::active(&app);
        let before = active.clone();
        let rows = key_rows(&active, &app.session.cui.groups[0]);
        assert_eq!(rows[0].status, KeyStatus::Free);
        assert!(rows[0].chosen);
        assert_eq!(rows[0].target.as_deref(), Some("cui.cmd:line"));
        assert!(matches!(&rows[1].status, KeyStatus::Replaces(other) if !other.is_empty()), "{:?}", rows[1].status);
        assert!(!rows[1].chosen);
        assert!(matches!(rows[2].status, KeyStatus::Refused(_)));
        assert!(matches!(rows[3].status, KeyStatus::Unsupported(_)));
        assert_eq!(crate::shortcuts::active(&app), before, "previewing assigns nothing");
        assert!(shortcut_loaded(&app, "cui.cmd:line"));
        assert!(!shortcut_loaded(&app, "cui.cmd:circle"));
        app.session.cui.groups.clear();
        assert!(!shortcut_loaded(&app, "cui.cmd:line"), "unloaded: the key no longer runs it");
    }

    /// A loaded file's tool bar is a window tool bar: floating where the file puts it, its buttons
    /// named and run as the file says; it is not drawn or listed while the file is unloaded, and a
    /// reload keeps where the user moved it while its buttons follow the file.
    #[test]
    fn a_loaded_tool_bar_floats_and_keeps_its_place() {
        use cadcraft_engine::cmd::cui::BarPlace;
        let mut app = app_with_menu();
        let ctx = egui::Context::default();
        app.session.cui.groups[0].toolbars[0].place = Some(BarPlace { dock: "floating".into(), shown: true, x: 0, y: 0 });
        app.session.cui.groups[0].toolbars[0].items.push(Item::Separator);
        app.session.cui.groups[0].toolbars[0].items.push(Item::Action {
            label: "LISP".into(),
            action: Action::Unsupported("runs AutoLISP".into()),
            help: String::new(),
            icon: String::new(),
        });
        sync_toolbars(&mut app, &ctx);
        let id = "cui.bar.LPCTOOLS.0";
        let bar = app.ws.applied.toolbars.iter().find(|bar| bar.id == id).unwrap().clone();
        assert_eq!(bar.dock, crate::wsprofile::schema::Dock::Floating);
        assert!(bar.visible);
        assert_eq!(bar.label, "Bar");
        assert_eq!(bar.commands, vec!["cui.cmd:line".to_string(), UNSUPPORTED.to_string()]);
        assert_eq!(bar_labels(&app, id), Some(vec!["Line".to_string(), "LISP".to_string()]));
        let listed =
            |app: &CadApp| crate::toolbars::menu_entries(app).iter().any(|entry| matches!(entry, Entry::Item { id: item, .. } if item.ends_with(id)));
        assert!(listed(&app), "Window > Toolbars lists it");
        assert!(crate::toolbars::is_known("cui.cmd:line"));

        // The user moves it; the file is unloaded: kept in the profile, not drawn or listed.
        app.run("ui.toolbar.float", serde_json::json!({"id": id, "x_ratio": 0.5, "y_ratio": 0.4})).unwrap();
        let group = app.session.cui.groups.remove(0);
        sync_toolbars(&mut app, &ctx);
        assert!(!bar_loaded(&app, id));
        assert!(!listed(&app));
        assert!(app.ws.applied.toolbars.iter().any(|bar| bar.id == id));

        // Loaded again from a changed file: the place stays, the buttons follow the file.
        let mut group = group;
        group.sha256 = "changed".into();
        group.toolbars[0].items.truncate(1);
        app.session.cui.groups.push(group);
        sync_toolbars(&mut app, &ctx);
        let bar = app.ws.applied.toolbars.iter().find(|bar| bar.id == id).unwrap();
        assert!((bar.x_ratio - 0.5).abs() < 1e-6 && (bar.y_ratio - 0.4).abs() < 1e-6, "{bar:?}");
        assert_eq!(bar.commands, vec!["cui.cmd:line".to_string()]);
        assert!(bar_loaded(&app, id) && listed(&app));
    }
}
