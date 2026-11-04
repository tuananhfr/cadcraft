//! No placeholder buttons (V6.3 GOV-03): every command a shipped workspace puts on the ribbon,
//! a tool bar, the quick access bar, favourites, shortcuts or aliases, and every shipped tool bar,
//! runs a real command, an engine command or a UI command. A user's own profile may keep ids this
//! build doesn't run (they show as disabled placeholders); a shipped one may not.

use cadcraft_ui_egui::menus::is_ui_command;
use cadcraft_ui_egui::toolbars::{BUILTIN, builtin_toolbar_commands};
use cadcraft_ui_egui::wsprofile::presets::{PRESET_IDS, preset};

fn runs(id: &str) -> bool {
    cadcraft_engine::find_command(id).is_some() || is_ui_command(id)
}

#[test]
fn every_command_in_a_shipped_workspace_runs_something() {
    let mut missing = Vec::new();
    let mut checked = 0;
    for preset_id in PRESET_IDS {
        let Some(profile) = preset(preset_id) else {
            missing.push(format!("{preset_id}: the preset doesn't load"));
            continue;
        };
        let layout = &profile.layout;
        let mut ids: Vec<(&str, &str)> = Vec::new();
        for tab in &layout.ribbon.tabs {
            ids.extend(tab.groups.iter().flat_map(|g| &g.commands).map(|c| ("ribbon", c.as_str())));
        }
        for bar in &layout.toolbars {
            ids.extend(bar.commands.iter().map(|c| ("toolbar", c.as_str())));
        }
        ids.extend(layout.quick_access.iter().map(|c| ("quick access", c.as_str())));
        ids.extend(layout.favorites.iter().map(|c| ("favorites", c.as_str())));
        ids.extend(layout.shortcuts.keys().map(|c| ("shortcut", c.as_str())));
        ids.extend(layout.aliases.values().map(|c| ("alias", c.as_str())));
        for (place, id) in ids {
            checked += 1;
            if !runs(id) {
                missing.push(format!("{preset_id} {place}: {id}"));
            }
        }
    }
    assert!(missing.is_empty(), "commands that run nothing:\n{}", missing.join("\n"));
    assert!(checked > 500, "only {checked} commands checked: the presets were not read");
}

#[test]
fn every_shipped_tool_bar_button_runs_something() {
    let mut missing = Vec::new();
    for (id, _) in BUILTIN {
        let commands = builtin_toolbar_commands(id);
        assert!(!commands.is_empty(), "tool bar {id} has no buttons");
        missing.extend(commands.into_iter().filter(|c| !runs(c)).map(|c| format!("{id}: {c}")));
    }
    assert!(missing.is_empty(), "tool bar buttons that run nothing:\n{}", missing.join("\n"));
}
