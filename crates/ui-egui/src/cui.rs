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

/// Load the customization file at `path`, reporting a refusal where the user sees it.
pub fn load_path(app: &mut CadApp, path: &str) {
    if let Err(e) = app.session.execute("cuiload", &serde_json::json!({ "path": path })) {
        app.open_failed(e.to_string());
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
}
