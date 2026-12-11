//! Master V3 WP0: the command inventory comes from the registry, by a command anyone can run again,
//! not from a hand-written list.
//!
//! `cargo test -p cadcraft-engine --test command_inventory -- --ignored` writes
//! `docs/master-v3/command-inventory.csv` (or the file `UBOTCAD_INVENTORY` names): one row per
//! engine command with its menu, aliases, how it takes input (an interactive prompt sequence, the
//! JSON form), undo, Desktop/Web status, risk class, whether it is a stub that only says "not
//! available yet", and how many test files name it. A command is never counted as done from the
//! registry alone (V3 §7): the test count is what says how far it is covered.

use std::path::{Path, PathBuf};

use cadcraft_engine::cmd::registry::{CommandStatus, Target, command_registry, status_on};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Rust test sources: every file under a crate's `tests/`, and source files named `*tests*.rs`
/// or holding `#[cfg(test)]`.
fn test_sources(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.join("crates"), root.join("apps")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "target" && !name.starts_with('.') {
                    stack.push(path);
                }
                continue;
            }
            if !name.ends_with(".rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let in_tests = path.components().any(|c| c.as_os_str() == "tests");
            if in_tests || name.contains("tests") || text.contains("#[cfg(test)]") {
                out.push(text.to_ascii_lowercase());
            }
        }
    }
    out
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_string() }
}

fn status(s: CommandStatus) -> &'static str {
    match s {
        CommandStatus::Available => "available",
        CommandStatus::Unsupported => "unsupported",
    }
}

fn rows(tests: &[String]) -> Vec<String> {
    let metas = command_registry();
    cadcraft_engine::command_specs()
        .iter()
        .map(|spec| {
            let risk = metas.iter().find(|m| m.stable_id == spec.id).map(|m| format!("{:?}", m.risk_class).to_ascii_lowercase()).unwrap_or_default();
            let quoted = format!("\"{}\"", spec.id.to_ascii_lowercase());
            let typed = format!("{}\\n", spec.id.to_ascii_lowercase());
            let covered = tests.iter().filter(|t| t.contains(&quoted) || t.contains(&typed)).count();
            let stub = spec.params.trim().eq_ignore_ascii_case("not available yet");
            [
                spec.id.to_string(),
                spec.label.to_string(),
                spec.menu.join(" > "),
                spec.aliases.join(" "),
                spec.shortcut.unwrap_or("").to_string(),
                if spec.interactive.is_some() { "prompts" } else { "json-only" }.to_string(),
                spec.undoable.to_string(),
                spec.transparent.to_string(),
                status(status_on(spec.id, Target::Desktop)).to_string(),
                status(status_on(spec.id, Target::Web)).to_string(),
                risk,
                if stub { "stub" } else { "implemented" }.to_string(),
                covered.to_string(),
            ]
            .iter()
            .map(|f| csv_field(f))
            .collect::<Vec<_>>()
            .join(",")
        })
        .collect()
}

const HEADER: &str = "command,label,menu,aliases,shortcut,input,undoable,transparent,desktop,web,risk,state,test_files";

#[test]
fn every_command_has_one_inventory_row() {
    let rows = rows(&[]);
    assert_eq!(rows.len(), cadcraft_engine::command_specs().len());
    let mut ids: Vec<&str> = cadcraft_engine::command_specs().iter().map(|s| s.id).collect();
    ids.sort_unstable();
    let before = ids.len();
    ids.dedup();
    assert_eq!(before, ids.len(), "command ids are unique");
    assert!(rows.iter().all(|r| r.split(',').count() >= HEADER.split(',').count()));
}

#[test]
#[ignore = "writes docs/master-v3/command-inventory.csv"]
fn write_command_inventory() {
    let root = workspace();
    let out = std::env::var_os("UBOTCAD_INVENTORY").map_or_else(|| root.join("docs/master-v3/command-inventory.csv"), PathBuf::from);
    let tests = test_sources(&root);
    let mut text = String::from(HEADER);
    text.push('\n');
    for row in rows(&tests) {
        text.push_str(&row);
        text.push('\n');
    }
    std::fs::write(&out, text).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}
