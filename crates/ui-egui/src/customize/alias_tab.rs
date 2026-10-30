use std::collections::{BTreeMap, BTreeSet};

use cadcraft_engine::{command_specs, find_command};
use serde_json::{Value, json};

use super::{edit, run};
use crate::wsprofile::{self, schema::WorkspaceLayout};
use crate::{CadApp, FileKind};

const MAX_BYTES: usize = 256 * 1024;
const MAX_ALIASES: usize = cadcraft_engine::cmd::file::pgp::MAX_ALIASES;
const ALIAS_FILE: FileKind = FileKind { label: "Aliases (JSON)", extensions: &["json"] };

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AliasIssue {
    NotAscii,
    Empty,
    TooLong,
    IsCommandName { command: &'static str },
    OverridesBuiltin { command: &'static str },
    DuplicateUser { command: String },
}

impl AliasIssue {
    fn needs_confirmation(&self) -> bool {
        matches!(self, Self::OverridesBuiltin { .. } | Self::DuplicateUser { .. })
    }

    pub fn message(&self) -> String {
        match self {
            Self::NotAscii => crate::tl!("Use letters A–Z, digits 0–9, _ or - for aliases").into(),
            Self::Empty => crate::tl!("Alias cannot be empty").into(),
            Self::TooLong => crate::tl!("Alias must be at most 16 characters").into(),
            Self::IsCommandName { command } => crate::tf!("{command} is a command name and cannot be an alias", command = command),
            Self::OverridesBuiltin { command } => crate::tf!("Alias already runs {command}; confirm to replace", command = command),
            Self::DuplicateUser { command } => crate::tf!("Alias already runs {command}; confirm to replace", command = command),
        }
    }
}

pub fn check_alias(layout: &WorkspaceLayout, alias: &str, command: &str) -> Vec<AliasIssue> {
    let mut issues = Vec::new();
    if alias.is_empty() {
        issues.push(AliasIssue::Empty);
    }
    if alias.len() > 16 {
        issues.push(AliasIssue::TooLong);
    }
    if !alias.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')) {
        issues.push(AliasIssue::NotAscii);
    }
    if !issues.is_empty() {
        return issues;
    }
    if let Some(spec) = find_command(alias) {
        issues.push(AliasIssue::IsCommandName { command: spec.id });
    }
    if let Some((id, _, _, _)) = crate::menus::UI_COMMANDS.iter().find(|entry| entry.0.eq_ignore_ascii_case(alias)) {
        issues.push(AliasIssue::IsCommandName { command: id });
    }
    let target = find_command(command).map_or(command, |spec| spec.id);
    // A built-in alias the user turned off is free to reuse without asking.
    let user = layout.aliases.iter().find(|(held, _)| held.eq_ignore_ascii_case(alias)).map(|(_, command)| command.as_str());
    if let Some(spec) = builtin(alias)
        && user.is_none()
        && !spec.id.eq_ignore_ascii_case(target)
    {
        issues.push(AliasIssue::OverridesBuiltin { command: spec.id });
    }
    if let Some(held) = user
        && !held.is_empty()
        && !held.eq_ignore_ascii_case(target)
    {
        issues.push(AliasIssue::DuplicateUser { command: held.to_string() });
    }
    issues
}

/// The command that ships with `alias`, if any.
fn builtin(alias: &str) -> Option<&'static cadcraft_engine::CommandSpec> {
    command_specs().iter().find(|spec| spec.aliases.iter().any(|held| held.eq_ignore_ascii_case(alias)))
}

fn checked_command(layout: &WorkspaceLayout, alias: &str, command: &str, confirm: bool) -> Result<&'static str, String> {
    // An empty command turns a built-in alias off (imported from an export of this tab).
    if command.trim().is_empty() {
        return builtin(alias).map(|_| "").ok_or_else(|| crate::tl!("Expected a command name").to_string());
    }
    if let Some(issue) = check_alias(layout, alias, command).iter().find(|issue| !issue.needs_confirmation() || !confirm) {
        return Err(issue.message());
    }
    find_command(command).map(|spec| spec.id).ok_or_else(|| crate::tf!("Unknown command: {id}", id = command))
}

fn insert(layout: &mut WorkspaceLayout, alias: &str, command: &str) -> Result<(), String> {
    let exists = layout.aliases.keys().any(|held| held.eq_ignore_ascii_case(alias));
    if !exists && layout.aliases.len() >= MAX_ALIASES {
        return Err(crate::tl!("Too many aliases").into());
    }
    layout.aliases.retain(|held, _| !held.eq_ignore_ascii_case(alias));
    layout.aliases.insert(alias.to_ascii_uppercase(), command.into());
    Ok(())
}

fn required<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params.get(key).and_then(Value::as_str).ok_or_else(|| crate::tf!("{key} is required", key = key))
}

pub(crate) fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    Some(match id {
        "ui.alias.set" => set(app, params),
        "ui.alias.remove" => remove(app, params),
        "ui.alias.reset" => wsprofile::edit_layout(app, |layout| {
            layout.aliases.clear();
            Ok(())
        })
        .map(|changed| json!({"changed": changed})),
        "ui.alias.export" => export(app, params),
        "ui.alias.import" => import(app, params),
        _ => return None,
    })
}

fn set(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let alias = required(params, "alias")?;
    let command = required(params, "command")?;
    let confirm = params.get("confirm").and_then(Value::as_bool).unwrap_or(false);
    let command = checked_command(&app.ws.effective.layout, alias, command, confirm)?;
    let changed = wsprofile::edit_layout(app, |layout| insert(layout, alias, command))?;
    Ok(json!({"alias": alias.to_ascii_uppercase(), "command": command, "changed": changed}))
}

/// Removes a user alias; a built-in alias is turned off instead (Reset Aliases brings it back).
fn remove(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let alias = required(params, "alias")?;
    let off = builtin(alias).is_some();
    let changed = wsprofile::edit_layout(app, |layout| {
        if off {
            insert(layout, alias, "")
        } else {
            layout.aliases.retain(|held, _| !held.eq_ignore_ascii_case(alias));
            Ok(())
        }
    })?;
    Ok(json!({"changed": changed, "off": off}))
}

fn export(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let aliases: BTreeMap<_, _> = app.ws.effective.layout.aliases.iter().map(|(alias, command)| (alias.to_ascii_uppercase(), command)).collect();
    let text = serde_json::to_string_pretty(&json!({"aliases": aliases})).map_err(|error| error.to_string())?;
    let path = match params.get("path").and_then(Value::as_str) {
        Some(path) => Some(path.to_string()),
        None if params.is_null() => app.services.pick_save.as_ref().and_then(|pick| pick("Aliases.json")),
        None => None,
    };
    if let Some(path) = &path {
        cadcraft_engine::cmd::file::store_file("ui.alias.export", path, text.as_bytes()).map_err(|error| error.to_string())?;
    }
    Ok(json!({"text": text, "path": path}))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_file(path: &str) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut text = String::new();
    file.take(MAX_BYTES as u64 + 1).read_to_string(&mut text).map_err(|error| error.to_string())?;
    Ok(text)
}

#[cfg(target_arch = "wasm32")]
fn read_file(_path: &str) -> Result<String, String> {
    Err(crate::tl!("Paste alias JSON to import in the browser").into())
}

fn import(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let text = match (params.get("text").and_then(Value::as_str), params.get("path").and_then(Value::as_str)) {
        (Some(text), _) if text.len() <= MAX_BYTES => text.to_string(),
        (Some(_), _) => return Err(crate::tl!("Alias file is too large").into()),
        (None, Some(path)) => read_file(path)?,
        (None, None) if params.is_null() => match app.services.open_file(&ALIAS_FILE) {
            Some(path) => read_file(&path)?,
            None => return Ok(json!({"cancelled": true})),
        },
        _ => return Err(crate::tl!("Paste alias JSON to import").into()),
    };
    if text.len() > MAX_BYTES {
        return Err(crate::tl!("Alias file is too large").into());
    }
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let aliases = value.get("aliases").and_then(Value::as_object).ok_or_else(|| crate::tl!("Expected an aliases object").to_string())?;
    let confirm = params.get("confirm").and_then(Value::as_bool).unwrap_or(false);
    let mut next = app.ws.effective.layout.clone();
    let mut accepted = Vec::new();
    let mut skipped = 0usize;
    for (alias, command) in aliases {
        let result = command
            .as_str()
            .ok_or_else(|| crate::tl!("Expected a command name").to_string())
            .and_then(|command| checked_command(&next, alias, command, confirm))
            .and_then(|command| {
                insert(&mut next, alias, command)?;
                Ok(command)
            });
        match result {
            Ok(command) => accepted.push((alias.clone(), command)),
            Err(_) => skipped = skipped.saturating_add(1),
        }
    }
    let changed = wsprofile::edit_layout(app, |layout| {
        for (alias, command) in &accepted {
            insert(layout, alias, command)?;
        }
        Ok(())
    })?;
    let imported = accepted.len();
    let message = crate::tf!("{imported} imported, {skipped} skipped", imported = imported, skipped = skipped);
    app.set_status(message.clone());
    Ok(json!({"changed": changed, "imported": imported, "skipped": skipped, "message": message}))
}

#[derive(Default)]
pub(super) struct State {
    alias: String,
    command: String,
    query: String,
    text: String,
    pending: Option<(String, String)>,
    notice: Option<String>,
    /// Lists commands that have no alias too, so one can be given.
    all: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    BuiltIn,
    User,
    Off,
    None,
}

/// One table row per alias (built-in, user or turned off), and with `all` one per command without an alias.
fn rows(app: &CadApp, all: bool) -> Vec<(String, String, Source)> {
    let mut rows: BTreeMap<String, (String, Source)> = command_specs()
        .iter()
        .flat_map(|spec| spec.aliases.iter().map(move |alias| (alias.to_ascii_uppercase(), (spec.id.to_string(), Source::BuiltIn))))
        .collect();
    for (alias, command) in app.ws.effective.layout.aliases.iter().take(MAX_ALIASES) {
        let row = match (command.is_empty(), builtin(alias)) {
            (true, Some(spec)) => (spec.id.to_string(), Source::Off),
            (true, None) => continue,
            (false, _) => (command.clone(), Source::User),
        };
        rows.insert(alias.to_ascii_uppercase(), row);
    }
    let mut rows: Vec<_> = rows.into_iter().map(|(alias, (command, source))| (alias, command, source)).collect();
    if all {
        let held: BTreeSet<String> = rows.iter().filter(|row| row.2 != Source::Off).map(|row| row.1.clone()).collect();
        rows.extend(command_specs().iter().filter(|spec| !held.contains(spec.id)).map(|spec| (String::new(), spec.id.to_string(), Source::None)));
    }
    rows
}

pub(super) fn show(app: &mut CadApp, ui: &mut egui::Ui, state: &mut super::State) {
    let index = crate::quick_access::cached_index(app);
    let matching: BTreeSet<_> =
        index.search(&state.aliases.query, &[], &[], 50).iter().filter_map(|hit| index.entry(hit).map(|entry| entry.id)).collect();
    let query = state.aliases.query.to_ascii_uppercase();
    let rows = rows(app, state.aliases.all);
    ui.columns(2, |columns| {
        if let Some(ui) = columns.get_mut(0) {
            edit(ui, &mut state.aliases.query, crate::tl!("Filter aliases"));
            ui.checkbox(&mut state.aliases.all, crate::tl!("Show commands without aliases"));
            egui::ScrollArea::vertical()
                .id_salt("aliases_table")
                .min_scrolled_height(state.list_height)
                .max_height(state.list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("aliases_grid").striped(true).show(ui, |ui| {
                        ui.label(crate::tl!("Alias"));
                        ui.label(crate::tl!("Command"));
                        ui.label(crate::tl!("Source"));
                        ui.end_row();
                        for (alias, command, source) in rows {
                            if !query.is_empty()
                                && !(!alias.is_empty() && alias.contains(&query))
                                && !matching.contains(command.as_str())
                                && !command.to_ascii_uppercase().contains(&query)
                            {
                                continue;
                            }
                            let selected = state.aliases.alias == alias && state.aliases.command == command;
                            if super::row(ui, selected, if alias.is_empty() { "—" } else { &alias }) {
                                state.aliases.alias = alias;
                                state.aliases.command = command.clone();
                            }
                            let label = find_command(&command).map_or(command.as_str(), |spec| spec.label);
                            ui.label(format!("{} ({command})", crate::i18n::t(label)));
                            ui.label(match source {
                                Source::BuiltIn => crate::tl!("Built-in"),
                                Source::User => crate::tl!("User"),
                                Source::Off => crate::tl!("Turned off"),
                                Source::None => "",
                            });
                            ui.end_row();
                        }
                    });
                });
        }
        if let Some(ui) = columns.get_mut(1) {
            let alias = edit(ui, &mut state.aliases.alias, crate::tl!("Alias"));
            let command = edit(ui, &mut state.aliases.command, crate::tl!("Alias command"));
            // The command is picked from the catalog rather than trusted as typed.
            match find_command(state.aliases.command.trim()) {
                Some(spec) => {
                    ui.label(crate::tf!("Runs: {command}", command = crate::i18n::t(spec.label)));
                }
                None => {
                    for hit in index.search(&state.aliases.command, &[], &[], 8) {
                        if let Some(entry) = index.entry(&hit)
                            && find_command(entry.id).is_some()
                            && ui
                                .add(egui::Button::selectable(false, format!("{} ({})", crate::i18n::t(entry.label_en), entry.id)).truncate())
                                .clicked()
                        {
                            state.aliases.command = entry.id.to_string();
                        }
                    }
                }
            }
            let enter = (alias.has_focus() || command.has_focus() || alias.lost_focus() || command.lost_focus())
                && !state.ime_composing
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            let add = ui.button(crate::tl!("Assign Alias")).clicked();
            if add || enter {
                let alias = state.aliases.alias.clone();
                let command = state.aliases.command.clone();
                let issues = check_alias(&app.ws.effective.layout, &alias, &command);
                if !issues.is_empty() && issues.iter().all(AliasIssue::needs_confirmation) {
                    state.aliases.pending = Some((alias, command));
                } else {
                    let _ = run(app, "ui.alias.set", json!({"alias": alias, "command": command}), state);
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button(crate::tl!("Remove Alias")).clicked() {
                    let _ = run(app, "ui.alias.remove", json!({"alias": state.aliases.alias}), state);
                }
                if ui.button(crate::tl!("Reset Aliases")).clicked() {
                    let _ = run(app, "ui.alias.reset", json!({}), state);
                }
                if ui.button(crate::tl!("Export Aliases...")).clicked() {
                    let _ = run(app, "ui.alias.export", Value::Null, state);
                }
            });
            if (app.services.pick_open.is_some() || app.services.pick_open_kind.is_some())
                && ui.button(crate::tl!("Import Alias File...")).clicked()
                && let Some(result) = run(app, "ui.alias.import", Value::Null, state)
            {
                state.aliases.notice = result.get("message").and_then(Value::as_str).map(str::to_string);
            }
            ui.collapsing(crate::tl!("Import Aliases..."), |ui| {
                ui.label(crate::tl!("Paste alias JSON to import"));
                ui.add(egui::TextEdit::multiline(&mut state.aliases.text).char_limit(MAX_BYTES).desired_rows(3));
                if ui.button(crate::tl!("Import Aliases")).clicked()
                    && let Some(result) = run(app, "ui.alias.import", json!({"text": state.aliases.text}), state)
                {
                    state.aliases.notice = result.get("message").and_then(Value::as_str).map(str::to_string);
                }
            });
            if let Some(notice) = &state.aliases.notice {
                ui.label(notice);
            }
        }
    });
    if let Some((alias, command)) = state.aliases.pending.clone() {
        egui::Modal::new(egui::Id::new("confirm_alias")).show(ui.ctx(), |ui| {
            ui.label(crate::tl!("Replace Alias?"));
            for issue in check_alias(&app.ws.effective.layout, &alias, &command) {
                ui.label(issue.message());
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button(crate::tl!("Replace Alias")).clicked() {
                    let _ = run(app, "ui.alias.set", json!({"alias": alias, "command": command, "confirm": true}), state);
                    state.aliases.pending = None;
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    state.aliases.pending = None;
                }
            });
        });
    }
}
