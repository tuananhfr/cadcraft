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
    pasted: bool,
    uid_revision: Option<(u64, u64)>,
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
    let mut st =
        State { ready: true, table: selected_table(app), uid_revision: app.session.state().ok().map(|s| (s.uid, s.revision)), ..State::default() };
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

pub fn from_cell(app: &mut CadApp, ctx: &egui::Context, h: Handle) {
    app.session.set_selection(vec![h]);
    let mut st = start_state(app);
    st.pasted = !st.linked;
    ctx.data_mut(|d| d.insert_temp(state_id(), st));
    app.ui.dialog = Some(DIALOG.into());
}

// Compare the saved number with either Excel's invariant punctuation or the
// decimal-comma presentation from ERPCons. Text such as a room code is literal.
fn same_display(source: &cadcraft_engine::cmd::clipboard::rich::RichCell, pasted: &str) -> bool {
    let display = source.display.trim();
    display == pasted
        || (source.numeric
            && display.contains(['.', ','])
            && display
                .chars()
                .map(|c| match c {
                    '.' => ',',
                    ',' => '.',
                    _ => c,
                })
                .eq(pasted.chars()))
}

// Match only an exact, unique rectangle in the selected worksheet. Empty or
// repeated selections and very expensive comparisons require an explicit range.
pub(crate) fn locate(o: &xlsx::Opened, t: &cadcraft_engine::doc::Table) -> Option<String> {
    unique_range(o, t).ok().flatten()
}

// An ambiguous or truncated sheet invalidates an automatic match across the book.
pub(crate) fn unique_range(o: &xlsx::Opened, t: &cadcraft_engine::doc::Table) -> Result<Option<String>, ()> {
    if o.table.truncated {
        return Err(());
    }
    let (nr, nc) = (t.cells.len(), t.col_widths.len());
    let Some(last_r) = o.visible_rows.len().checked_sub(nr) else { return Ok(None) };
    let Some(last_c) = o.visible_cols.len().checked_sub(nc) else { return Ok(None) };
    let mut cells = Vec::new();
    for (r, row) in t.cells.iter().enumerate() {
        if row.len() != nc {
            return Err(());
        }
        for (c, cell) in row.iter().enumerate() {
            cells.push((r, c, cadcraft_fonts::plain_mtext(&cell.text).trim().to_string()));
        }
    }
    let anchor = cells.iter().position(|(_, _, v)| !v.is_empty()).ok_or(())?;
    cells.swap(0, anchor);
    let mut found = None;
    let mut budget = 2_000_000usize;
    for i in 0..=last_r {
        'candidate: for j in 0..=last_c {
            for (r, c, v) in &cells {
                budget = budget.checked_sub(1).ok_or(())?;
                if !same_display(o.table.cell(i + r, j + c).ok_or(())?, v) {
                    continue 'candidate;
                }
            }
            if found.is_some() {
                return Err(());
            }
            found = Some(format!(
                "{}{}:{}{}",
                xlsx::col_name(o.visible_cols[j]),
                o.visible_rows[i] + 1,
                xlsx::col_name(o.visible_cols[j + nc - 1]),
                o.visible_rows[i + nr - 1] + 1
            ));
        }
    }
    Ok(found)
}

fn find_selection(app: &CadApp, st: &mut State) -> Result<(), String> {
    let path = st.path.trim().trim_matches('"');
    st.range.clear();
    let bytes = read_book(path)?;
    let o = xlsx::read(&bytes, (!st.sheet.is_empty()).then_some(st.sheet.as_str()), None)?;
    st.sheet = o.sheet.clone();
    let table = app.session.doc().ok().and_then(|d| d.entity(st.table?)).and_then(|e| match &e.kind {
        EntityKind::Table(t) => Some(t),
        _ => None,
    });
    st.range = table
        .and_then(|t| locate(&o, t))
        .ok_or_else(|| crate::tl!("No unique match. Choose a worksheet and enter the original range.").to_string())?;
    Ok(())
}

pub(crate) fn read_book(path: &str) -> Result<Vec<u8>, String> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > xlsx::MAX_FILE as u64) {
        return Err(crate::tl!("Workbook exceeds 32 MB.").into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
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
    match read_book(path) {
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
    if st.table.is_some() && st.uid_revision != app.session.state().ok().map(|s| (s.uid, s.revision)) {
        return Err(crate::tl!("Drawing changed. Reopen the cell to edit it.").into());
    }
    if st.pasted && xlsx::is_workbook(&path) && st.range.trim().is_empty() {
        return Err(crate::tl!("No unique match. Choose a worksheet and enter the original range.").into());
    }
    let mut sheet = st.sheet.trim().to_string();
    if st.pasted && xlsx::is_workbook(&path) {
        let book = xlsx::read(&read_book(&path)?, (!sheet.is_empty()).then_some(sheet.as_str()), Some(st.range.trim()))?;
        if !book.missing_results.is_empty() {
            return Err(crate::tl!("Save calculated formula results in Excel Office before updating.").into());
        }
        sheet = book.sheet;
    }
    let handle = match st.table {
        Some(h) => h.hex(),
        None => {
            let at = app.session.state().map(|s| s.view().center).map_err(|e| e.to_string())?;
            let r = app.run("table", json!({ "at": [at.x, at.y], "rows": 1, "cols": 1 }))?;
            r.get("handle").and_then(Value::as_str).unwrap_or_default().to_string()
        }
    };
    let mut p = json!({ "handle": handle, "path": path, "keepFormat": !st.plain });
    if st.pasted {
        p["startRow"] = json!(0);
    }
    if !sheet.is_empty() {
        p["sheet"] = json!(sheet);
    }
    if !st.range.trim().is_empty() {
        p["range"] = json!(st.range.trim());
    }
    let result = app.run("datalink", p)?;
    if xlsx::is_workbook(&path) {
        app.sheet_paths.insert(path.into());
    }
    Ok(result)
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
    let mut search = false;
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
                let previous=st.sheet.clone();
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
                if st.pasted{
                    search=previous!=st.sheet || ui.button(crate::tl!("Find pasted range")).clicked();
                    ui.small(crate::tl!("Check the range before linking. Excel will replace the pasted values."));
                }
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
        st.sheet.clear();
        st.range.clear();
        list_sheets(&mut st);
        search = st.pasted && xlsx::is_workbook(&st.path);
    }
    if search {
        st.error = find_selection(app, &mut st).err();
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
#[allow(clippy::unreachable)]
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
    fn pasted_table_matches_unique_range_and_uses_source_dimensions() {
        use cadcraft_engine::cmd::clipboard::{
            self,
            xlsx_write::{Out, workbook},
        };
        let mut app = CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        let html = r#"<table><tr><td style="width:40pt">5</td><td width="160">10</td></tr></table>"#;
        assert!(clipboard::load_sheet_text(&mut app.session, "5\t10\r\n", Some(html)));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let e = app.session.doc().unwrap().model.iter().next().unwrap();
        let h = e.handle;
        let EntityKind::Table(t) = &e.kind else { unreachable!() };
        assert!((t.col_widths[1] / t.col_widths[0] - 3.0).abs() < 1e-6);
        let row = vec![Out::Num(4.0), Out::Num(5.0), Out::Num(10.0)];
        let dup = workbook("Test", &[], &[row.clone(), row.clone()]);
        assert_eq!(locate(&xlsx::read(&dup, None, None).unwrap(), t), None);
        let p = std::env::temp_dir().join(format!("cc-unique-{}.xlsx", std::process::id()));
        std::fs::write(&p, workbook("Test", &["Header".into()], &[row])).unwrap();
        app.session.set_selection(vec![h]);
        let mut st = start_state(&app);
        st.path = p.to_string_lossy().into_owned();
        st.pasted = true;
        assert!(link(&mut app, &st).is_err());
        find_selection(&app, &mut st).unwrap();
        assert_eq!((&*st.sheet, &*st.range), ("Test", "B2:C2"));
        link(&mut app, &st).unwrap();
        let EntityKind::Table(t) = &app.session.doc().unwrap().entity(h).unwrap().kind else { unreachable!() };
        assert_eq!(t.cells.len(), 1);
        assert_eq!(t.col_widths[0], t.col_widths[1]);
        assert!(t.data_link.is_some());
        let _ = std::fs::remove_file(p);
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
