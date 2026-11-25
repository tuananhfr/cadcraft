//! The Data Link dialog (DATALINK from the Insert menu, Master V2 §C2): links the selected table —
//! or a new one at the centre of the view — to an Excel workbook (a sheet, a range, keeping the
//! cells' formatting or not) or a CSV / tab-separated file. DATALINKUPDATE reads the file again;
//! when it can't be found the table keeps its cells.

use cadcraft_engine::cmd::clipboard::xlsx;
use cadcraft_engine::doc::{EntityKind, Handle};
use egui::{RichText, vec2};
use serde_json::{Value, json};

use crate::{CadApp, FileKind};

pub const DIALOG: &str = "datalink";

/// What a data link reads.
pub const LINK_FILE: FileKind =
    FileKind { label: "Excel workbooks and CSV (XLSX, XLSM, CSV, TXT)", extensions: &["xlsx", "xlsm", "xltx", "xltm", "csv", "txt", "tsv"] };

#[derive(Clone, Default)]
struct State {
    ready: bool,
    table: Option<Handle>,
    linked: bool,
    path: String,
    /// The path whose sheets are listed, and them (name, hidden).
    listed: String,
    sheets: Vec<(String, bool)>,
    sheet: String,
    range: String,
    plain: bool,
    error: Option<String>,
}

fn state_id() -> egui::Id {
    egui::Id::new("cc_datalink_state")
}

/// The selected table, if one is.
fn selected_table(app: &CadApp) -> Option<Handle> {
    let d = app.session.doc().ok()?;
    app.session.selection().into_iter().find(|h| d.entity(*h).is_some_and(|e| matches!(e.kind, EntityKind::Table(_))))
}

fn start_state(app: &CadApp) -> State {
    let mut st = State { ready: true, table: selected_table(app), ..State::default() };
    if let Some(h) = st.table
        && let Ok(d) = app.session.doc()
        && let Some(EntityKind::Table(t)) = d.entity(h).map(|e| &e.kind)
        && let Some(link) = &t.data_link
    {
        st.linked = true;
        st.path = link.path.clone();
        st.sheet = link.sheet.clone().unwrap_or_default();
        st.range = link.range.clone().unwrap_or_default();
        st.plain = link.plain;
    }
    st
}

/// List the sheets of the workbook at `st.path` when it changed.
fn list_sheets(st: &mut State) {
    let path = st.path.trim().trim_matches('"').to_string();
    if path == st.listed {
        return;
    }
    st.listed = path.clone();
    st.sheets.clear();
    st.error = None;
    // The browser has no file paths to read.
    #[cfg(not(target_arch = "wasm32"))]
    if xlsx::is_workbook(&path) {
        read_sheets(st, &path);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_sheets(st: &mut State, path: &str) {
    match std::fs::read(path) {
        Ok(bytes) => match xlsx::sheet_names(&bytes) {
            Ok(names) => st.sheets = names,
            Err(e) => st.error = Some(e),
        },
        Err(e) => st.error = Some(crate::tf!("Can't read {path}: {error}", path = path, error = e.to_string())),
    }
}

/// Link: a new table first when none is selected; the result or the reason it failed.
fn link(app: &mut CadApp, st: &State) -> Result<Value, String> {
    let path = st.path.trim().trim_matches('"').to_string();
    let handle = match st.table {
        Some(h) => h.hex(),
        None => {
            let at = app.session.state().map(|s| s.view().center).map_err(|e| e.to_string())?;
            let r = app.run("table", json!({ "at": [at.x, at.y], "rows": 1, "cols": 1 }))?;
            r.get("handle").and_then(Value::as_str).unwrap_or_default().to_string()
        }
    };
    let mut p = json!({ "handle": handle, "path": path, "keepFormat": !st.plain });
    if !st.sheet.trim().is_empty() {
        p["sheet"] = json!(st.sheet.trim());
    }
    if !st.range.trim().is_empty() {
        p["range"] = json!(st.range.trim());
    }
    app.run("datalink", p)
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let t = crate::theme::Tokens::get();
    let mut st: State = ctx.data(|d| d.get_temp(state_id())).unwrap_or_default();
    if !st.ready {
        st = start_state(app);
    }
    let has_picker = app.services.pick_open_kind.is_some() || app.services.pick_open.is_some();
    let web = cfg!(target_arch = "wasm32");
    let mut pick = false;
    let mut action: Option<&str> = None;
    egui::Window::new(crate::tl!("Data Link"))
        .id(egui::Id::new("Data Link"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(if st.table.is_some() {
                crate::tl!("The selected table shows the file's cells.")
            } else {
                crate::tl!("No table is selected: a new table is made at the centre of the view.")
            }));
            if web {
                ui.label(RichText::new(crate::tl!("Data links read files on this computer: use the UbotCAD desktop app.")).color(t.text_dim));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(crate::tl!("File"));
                ui.add(
                    egui::TextEdit::singleline(&mut st.path)
                        .hint_text(crate::tl!("Excel (.xlsx) or CSV file"))
                        .desired_width((ui.available_width() - 100.0).max(80.0)),
                );
                if has_picker && ui.button(crate::tl!("Browse...")).clicked() {
                    pick = true;
                }
            });
            list_sheets(&mut st);
            let workbook = xlsx::is_workbook(st.path.trim().trim_matches('"'));
            if workbook {
                ui.horizontal(|ui| {
                    ui.label(crate::tl!("Worksheet"));
                    let first = crate::tl!("(the first visible worksheet)").to_string();
                    let shown = if st.sheet.is_empty() { first.clone() } else { st.sheet.clone() };
                    egui::ComboBox::from_id_salt("cc_datalink_sheet").selected_text(shown).width(220.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.sheet, String::new(), first);
                        for (name, hidden) in &st.sheets {
                            let label = if *hidden { crate::tf!("{name} (hidden)", name = name) } else { name.clone() };
                            ui.selectable_value(&mut st.sheet, name.clone(), label);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(crate::tl!("Cells"));
                    ui.add(egui::TextEdit::singleline(&mut st.range).hint_text(crate::tl!("A1:F20 — empty: the cells in use")).desired_width(180.0));
                });
                let mut keep = !st.plain;
                ui.checkbox(&mut keep, crate::tl!("Keep Excel's formatting (fills, fonts, borders, merged cells, column widths, row heights)"));
                st.plain = !keep;
            }
            ui.label(
                RichText::new(crate::tl!(
                    "Formula cells show the values Excel saved. DATALINKUPDATE reads the file again; when it can't be found the table keeps its cells."
                ))
                .small()
                .color(t.text_dim),
            );
            if let Some(e) = &st.error {
                ui.label(RichText::new(crate::i18n::echo(e)).color(t.warn));
            }
            ui.separator();
            ui.horizontal(|ui| {
                let can = !web && !st.path.trim().is_empty();
                if ui.add_enabled(can, egui::Button::new(RichText::new(crate::tl!("Link")).strong()).min_size(vec2(90.0, 24.0))).clicked() {
                    action = Some("link");
                }
                if st.linked && ui.button(crate::tl!("Remove Link")).clicked() {
                    action = Some("remove");
                }
                if ui.button(crate::tl!("Cancel")).clicked() {
                    action = Some("cancel");
                }
            });
        });
    if pick && let Some(path) = app.services.open_file(&LINK_FILE) {
        st.path = path;
    }
    match action {
        Some("link") => match link(app, &st) {
            Ok(r) => {
                let rows = r.get("rows").and_then(Value::as_u64).unwrap_or(0);
                let cols = r.get("cols").and_then(Value::as_u64).unwrap_or(0);
                let file = st.path.trim().trim_matches('"').rsplit(['/', '\\']).next().unwrap_or_default().to_string();
                app.session.echo(crate::tf!("Data link: {rows} rows × {cols} columns from {file}.", rows = rows, cols = cols, file = file));
                *open = false;
            }
            Err(e) => st.error = Some(e),
        },
        Some("remove") => {
            if let Some(h) = st.table {
                match app.run("datalink", json!({ "handle": h.hex(), "remove": true })) {
                    Ok(_) => *open = false,
                    Err(e) => st.error = Some(e),
                }
            }
        }
        Some(_) => *open = false,
        None => {}
    }
    if *open {
        ctx.data_mut(|d| d.insert_temp(state_id(), st));
    } else {
        ctx.data_mut(|d| d.remove_temp::<State>(state_id()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK01: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/fixtures/sheet/link01.xlsx");

    #[test]
    fn lists_sheets_and_links_a_new_table() {
        let mut app = CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        let mut st = start_state(&app);
        assert!(st.table.is_none() && !st.linked);
        st.path = format!("\"{LINK01}\"");
        list_sheets(&mut st);
        assert_eq!(st.sheets, vec![("Thep".to_string(), false), ("Khac".to_string(), false)]);
        assert!(st.error.is_none());
        st.range = "A1:B2".into();
        let r = link(&mut app, &st).unwrap();
        assert_eq!((r["sheet"].as_str(), r["range"].as_str(), r["rows"].as_u64()), (Some("Thep"), Some("A1:B2"), Some(2)));
        // The new table is linked; selected, the dialog shows its link.
        let h = Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
        app.session.set_selection(vec![h]);
        let again = start_state(&app);
        assert_eq!((again.table, again.linked, again.range.as_str()), (Some(h), true, "A1:B2"));
    }

    #[test]
    fn a_damaged_workbook_says_why() {
        let dir = std::env::temp_dir().join(format!("cc-datalinkdlg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.xlsx");
        std::fs::write(&bad, b"not a zip").unwrap();
        let mut st = State { path: bad.to_string_lossy().into_owned(), ..State::default() };
        list_sheets(&mut st);
        assert!(st.error.as_deref().is_some_and(|e| e.contains("not an Excel")), "{:?}", st.error);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
