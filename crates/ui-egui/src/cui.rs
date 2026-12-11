//! The menus and tool bars of customization files loaded with CUILOAD or MENULOAD (UbotCAD
//! Master V3, WP1): each loaded menu goes on the menu bar after the built-in ones, the file's tool
//! bars under its menu (Toolbars ▸ name), and an item runs its macro as AutoCAD does: Esc, then
//! the command or the typed line. A macro UbotCAD does not run (AutoLISP, DIESEL, pauses) shows
//! greyed, and the load report at the command line says why.
//!
//! CUILOAD typed alone or chosen from Tools ▸ Customize opens the host's file picker; with a path,
//! in a script or as a JSON call it keeps the command-line and JSON forms.

use cadcraft_engine::cmd::cui::{Action, Item, Menu};
use serde_json::Value;

use crate::menus::Entry;
use crate::popup::Centered as _;
use crate::{CadApp, FileKind};

/// A menu item that types `name` at `Command:` after Esc.
pub const RUN_COMMAND: &str = "cui.cmd:";
/// A menu item that types a line after Esc.
pub const RUN_TYPED: &str = "cui.typed:";
/// A greyed item: its macro does not run in UbotCAD.
pub const UNSUPPORTED: &str = "cui.unsupported";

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
    if id == UNSUPPORTED {
        return Some(Err(crate::tl!("This menu item's macro does not run in UbotCAD.").to_string()));
    }
    let line = line?.to_string();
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

    fn app_with_menu() -> CadApp {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        app.session.cui.groups.push(Group {
            name: "LPCTOOLS".into(),
            display: "LPC Tools".into(),
            menus: vec![Menu {
                label: "LPC".into(),
                items: vec![
                    Item::Action { label: "Circle".into(), action: Action::Typed("_circle 0,0 5".into()), help: String::new() },
                    Item::Separator,
                    Item::Action { label: "LISP".into(), action: Action::Unsupported("runs AutoLISP".into()), help: String::new() },
                ],
            }],
            toolbars: vec![Menu {
                label: "Bar".into(),
                items: vec![Item::Action { label: "Line".into(), action: Action::Command("line".into()), help: String::new() }],
            }],
            ..Group::default()
        });
        app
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
}
