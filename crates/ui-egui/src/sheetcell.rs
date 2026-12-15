//! Edit a TABLE cell using the engine's undoable TABLEDIT operation.
use crate::{CadApp, popup::Centered as _};
use cadcraft_engine::cmd::clipboard::xlsx;
use cadcraft_engine::doc::{EntityKind, Handle, mtext_literal};
use cadcraft_geom::Vec2;
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const DIALOG: &str = "sheet.cell";

pub struct Editor {
    uid: u64,
    revision: u64,
    handle: Handle,
    row: usize,
    col: usize,
    link: Option<cadcraft_engine::doc::DataLink>,
    original: String,
    text: String,
    focus: bool,
    error: Option<String>,
    /// The program that opens the linked workbook, found when the dialog first shows.
    program: Option<crate::sheetapp::App>,
}

fn pick(app: &CadApp, at: Vec2) -> Option<Editor> {
    let s = &app.session;
    let state = s.state().ok()?;
    let d = s.doc().ok()?;
    let (h, t, (mut r, mut c)) = d
        .space(&s.space())?
        .iter()
        .filter_map(|e| {
            let EntityKind::Table(t) = &e.kind else { return None };
            if !d.is_visible(e) || d.layer(&e.common.layer).is_some_and(|l| l.locked) {
                return None;
            }
            Some((e.handle, t, t.cell_at_point(at)?))
        })
        .last()?;
    // A click anywhere in a merged area edits its anchor.
    'outer: for (i, row) in t.cells.iter().enumerate().take(r.saturating_add(1)) {
        for (j, cell) in row.iter().enumerate().take(c.saturating_add(1)) {
            if let Some((nr, nc)) = cell.merged
                && r - i < nr as usize
                && c - j < nc as usize
            {
                (r, c) = (i, j);
                break 'outer;
            }
        }
    }
    let cell = t.cells.get(r).and_then(|row| row.get(c));
    let original = cell.map(|v| v.formula.clone().unwrap_or_else(|| cadcraft_fonts::plain_mtext(&v.text))).unwrap_or_default();
    Some(Editor {
        link: t.data_link.clone().filter(|l| r >= l.start_row && xlsx::is_workbook(&l.path)),
        uid: state.uid,
        revision: state.revision,
        handle: h,
        row: r,
        col: c,
        text: original.clone(),
        original,
        focus: true,
        error: None,
        program: None,
    })
}

pub fn open(app: &mut CadApp, at: Vec2, settings: bool) -> bool {
    let Some(mut cell) = pick(app, at) else { return false };
    app.session.pending_window = None;
    if !settings
        && cfg!(windows)
        && cell.link.is_none()
        && let Some((path, source)) = crate::sheetlink::existing(app, cell.handle)
    {
        let result = app.run(
            "datalink",
            json!({"handle":cell.handle.hex(),"path":path,"sheet":source.sheet,"range":source.range,"startRow":0,"keepFormat":true}),
        );
        match result {
            Ok(_) => {
                app.sheet_paths.insert(path.clone().into());
                cell.link =
                    Some(cadcraft_engine::doc::DataLink { path, sheet: Some(source.sheet), range: Some(source.range), start_row: 0, plain: false });
                if let Ok(state) = app.session.state() {
                    cell.revision = state.revision;
                }
            }
            Err(e) => cell.error = Some(e),
        }
    }
    // A double click edits the cell here, with or without a linked workbook and whatever
    // spreadsheet program is installed (P0 Embedded Interoperability R02/R03); opening the
    // workbook is a button of the dialog.
    app.sheet_cell = Some(cell);

    app.ui.dialog = Some(DIALOG.into());
    true
}

pub const BLOCK_DIALOG: &str = "sheet.block";

/// Whether `at` is on spreadsheet cells pasted as a block (Paste as: CAD objects): lines, fills
/// and texts with no cells to edit. Found within `aperture` drawing units, as a click picks.
pub fn is_sheet_block(app: &CadApp, at: Vec2, aperture: f64) -> bool {
    let Ok(st) = app.session.state() else { return false };
    let Some(h) = cadcraft_engine::select::pick(&st.doc, &st.edit_space(), at, aperture) else { return false };
    let Some(EntityKind::Insert(i)) = st.doc.entity(h).map(|e| &e.kind) else { return false };
    st.doc.block(&i.block).is_some_and(|b| b.description.starts_with(cadcraft_engine::cmd::clipboard::rich::BLOCK_DESCRIPTION))
}

/// A double click on spreadsheet cells pasted as a block says why no cell opens and how to paste
/// an editable table instead (it used to do nothing, as if editing needed a permission).
pub fn open_block_hint(app: &mut CadApp, at: Vec2, aperture: f64) -> bool {
    if !is_sheet_block(app, at, aperture) {
        return false;
    }
    app.session.pending_window = None;
    app.ui.dialog = Some(BLOCK_DIALOG.into());
    true
}

pub fn block_dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter));
    let mut change = false;
    egui::Window::new(crate::tl!("Cells pasted as a block"))
        .id(egui::Id::new(BLOCK_DIALOG))
        .open(open)
        .centered(ctx)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(crate::tl!(
                "These cells were pasted as a block of lines, fills and texts, so they have no cells to edit. No permission is missing."
            ));
            ui.add_space(4.0);
            ui.label(crate::tl!(
                "To edit cells: choose Table keeping its formatting in Paste Special, copy the cells in Excel again and paste them."
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                change = ui.button(crate::tl!("Paste Special...")).clicked();
                close |= ui.button(crate::tl!("OK")).clicked();
            });
        });
    if change {
        crate::sheetpaste::open(app, ctx, false);
        return;
    }
    if close {
        *open = false;
    }
}

fn apply(app: &mut CadApp, cell: &Editor) -> Result<(), String> {
    if !app.session.state().is_ok_and(|s| s.uid == cell.uid && s.revision == cell.revision) {
        return Err(crate::tl!("Drawing changed. Reopen the cell to edit it.").into());
    }
    if cell.text != cell.original {
        let text = if cell.text.trim_start().starts_with('=') { cell.text.clone() } else { mtext_literal(&cell.text) };
        app.run("tabledit", json!({"handle":cell.handle.hex(),"row":cell.row,"col":cell.col,"text":text,"local":cell.link.is_some()}))?;
    }
    Ok(())
}

/// Only an explicit Open action starts a one-shot refresh for this drawing and table.
pub struct Return {
    uid: u64,
    revision: u64,
    handle: Handle,
    path: PathBuf,
    modified: SystemTime,
    away: bool,
}

fn refresh(app: &mut CadApp, h: Handle) -> Result<(), String> {
    let result = app.run("datalinkupdate", json!({"handle":h.hex()}))?;
    if result["updated"].as_u64() != Some(1) {
        return Err(crate::i18n::echo(result["message"].as_str().unwrap_or_default()).to_string());
    }
    app.session.echo(crate::tl!("Table updated from Excel Office.").to_string());
    Ok(())
}

pub fn on_return(app: &mut CadApp, ctx: &egui::Context) {
    let Some(pending) = app.sheet_return.as_mut() else { return };
    if !ctx.input(|i| i.focused) {
        pending.away = true;
        return;
    }
    if !pending.away || app.ui.dialog.is_some() || app.session.prompting() || app.session.lisp_busy() {
        return;
    }
    let Some(mut pending) = app.sheet_return.take() else { return };
    if !app.session.state().is_ok_and(|s| s.uid == pending.uid && s.revision == pending.revision) {
        app.session.echo(crate::tl!("Drawing changed. Use Refresh from Excel Office to update the table.").to_string());
        return;
    }
    if std::fs::metadata(&pending.path).and_then(|m| m.modified()).ok() == Some(pending.modified) {
        pending.away = false;
        app.sheet_return = Some(pending);
        return;
    }
    if let Err(e) = refresh(app, pending.handle) {
        app.session.echo(e);
    }
}

fn open_workbook(app: &mut CadApp, cell: &Editor) -> Result<(), String> {
    let Some(link) = &cell.link else { return Ok(()) };
    let host = app.session.state().ok().and_then(|s| s.path.as_deref()).map(Path::new);
    let path = cadcraft_engine::doc_path::resolve(&link.path, host).map_err(|e| e.to_string())?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx")) || !path.is_file() {
        return Err(crate::tl!("Choose an existing .xlsx file to open in ERPCons Sheets.").into());
    }
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    let program = crate::sheetapp::find();
    if !(matches!(program, crate::sheetapp::App::Sheets(_)) && crate::sheetlink::focus_existing(&path)) {
        crate::sheetapp::open(&program, &path)?;
    }
    app.sheet_paths.insert(path.clone());
    app.sheet_return = Some(Return { uid: cell.uid, revision: cell.revision, handle: cell.handle, path, modified, away: false });
    Ok(())
}

fn preview(app: &CadApp, cell: &Editor, ui: &mut egui::Ui) {
    let Some(EntityKind::Table(t)) = app.session.doc().ok().and_then(|d| d.entity(cell.handle)).map(|e| &e.kind) else { return };
    let start = cell.col.saturating_sub(1).min(t.col_widths.len().saturating_sub(3));
    let top = cell.row.saturating_sub(1).min(t.cells.len().saturating_sub(3));
    egui::Grid::new("sheet-preview").striped(true).show(ui, |ui| {
        ui.label("");
        for c in start..(start + 3).min(t.col_widths.len()) {
            ui.strong(xlsx::col_name(c));
        }
        ui.end_row();
        for (r, row) in t.cells.iter().enumerate().skip(top).take(3) {
            ui.strong((r + 1).to_string());
            for (c, v) in row.iter().enumerate().skip(start).take(3) {
                let s = cadcraft_fonts::plain_mtext(&v.text).replace('\n', " ");
                let mut label = egui::RichText::new(&s).size(15.0);
                if (r, c) == (cell.row, cell.col) {
                    label = label.strong().background_color(ui.visuals().selection.bg_fill);
                }
                ui.add_sized([138.0, 24.0], egui::Label::new(label).truncate()).on_hover_text(s);
            }
            ui.end_row();
        }
    });
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let Some(mut cell) = app.sheet_cell.take() else {
        *open = false;
        return;
    };
    let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let (mut save, mut link, mut launch, mut reload) = (false, false, false, false);
    let program = cell.link.as_ref().map(|_| cell.program.get_or_insert_with(crate::sheetapp::find).clone());
    egui::Window::new(crate::tl!("Edit Table Cell")).id(egui::Id::new(DIALOG)).open(open).centered(ctx).collapsible(false).show(ctx, |ui| {
        ui.set_width(490.0);
        preview(app, &cell, ui);
        ui.separator();
        ui.strong(format!(
            "{}{}  ·  {}",
            xlsx::col_name(cell.col),
            cell.row + 1,
            crate::tf!("Row {row}, column {col}", row = cell.row + 1, col = cell.col + 1)
        ));
        save = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let response =
            ui.add(egui::TextEdit::multiline(&mut cell.text).font(egui::FontId::proportional(18.0)).desired_rows(2).desired_width(480.0));
        if cell.focus {
            response.request_focus();
            cell.focus = false;
        }
        if let (Some(source), Some(program)) = (&cell.link, &program) {
            ui.label(&source.path);
            ui.strong(format!("{}  {}", source.sheet.as_deref().unwrap_or_default(), source.range.as_deref().unwrap_or_default()));
            ui.label(crate::tl!(
                "OK changes the cell in this drawing. To recalculate formulas, open the workbook, save it and return to CAD; Refresh replaces the cells with the workbook's."
            ));
            ui.horizontal_wrapped(|ui| {
                launch = ui.add_enabled(cell.original == cell.text, egui::Button::new(program.open_label())).clicked();
                reload = ui.add_enabled(cell.original == cell.text, egui::Button::new(crate::tl!("Refresh from Excel Office"))).clicked();
            });
        } else {
            ui.label(crate::tl!("Local edits do not update Excel formulas. Link the original file to edit in Sheets."));
        }
        if let Some(e) = &cell.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        ui.horizontal_wrapped(|ui| {
            link = ui.add_enabled(cell.original == cell.text, egui::Button::new(crate::tl!("Link Excel Office..."))).clicked();
            save |= ui.button(crate::tl!("OK")).clicked();
            cancel |= ui.button(crate::tl!("Cancel")).clicked();
        });
    });
    if *open && !cancel && (link || launch || reload) {
        let result = if !app.session.state().is_ok_and(|s| s.uid == cell.uid && s.revision == cell.revision) {
            Err(crate::tl!("Drawing changed. Reopen the cell to edit it.").to_string())
        } else if link {
            crate::datalinkdlg::from_cell(app, ctx, cell.handle);
            Ok(())
        } else if launch {
            open_workbook(app, &cell)
        } else {
            refresh(app, cell.handle)
        };
        match result {
            Ok(()) => {
                *open = false;
                return;
            }
            Err(e) => cell.error = Some(e),
        }
    }
    if cancel || !*open {
        *open = false;
        return;
    }
    if save {
        match apply(app, &cell) {
            Ok(()) => {
                *open = false;
                return;
            }
            Err(e) => {
                cell.error = Some(e);
                cell.focus = true;
            }
        }
    }
    app.sheet_cell = Some(cell);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use cadcraft_engine::{
        Session,
        cmd::clipboard,
        doc::color::{Color, Rgb},
    };
    #[test]
    fn focus_return_refreshes_only_the_original_drawing_once() {
        use cadcraft_engine::cmd::clipboard::xlsx_write::{Out, workbook};
        let p = std::env::temp_dir().join(format!("cc-return-{}.xlsx", std::process::id()));
        let save = |v| std::fs::write(&p, workbook("Test", &[], &[vec![Out::Num(v)]])).unwrap();
        save(2.0);
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let h = app.session.execute("table", &json!({"at":[0,0],"rows":1,"cols":1})).unwrap()["handle"].clone();
        app.session.execute("datalink", &json!({"handle":h,"path":p,"startRow":0,"range":"A1"})).unwrap();
        let at = Vec2::new(0.1, -0.1);
        let cell = pick(&app, at).unwrap();
        assert!(cell.link.is_some());
        let pending =
            |uid| Return { uid, revision: cell.revision, handle: cell.handle, path: p.clone(), modified: SystemTime::UNIX_EPOCH, away: true };
        let ctx = egui::Context::default();
        ctx.input_mut(|i| i.focused = true);
        app.ui.dialog = None;
        save(3.0);
        app.sheet_return = Some(pending(cell.uid + 1));
        on_return(&mut app, &ctx);
        assert!(app.sheet_return.is_none(), "stale focus return should be discarded");
        assert_eq!(pick(&app, at).unwrap().text, "2");
        app.sheet_return = Some(pending(cell.uid));
        on_return(&mut app, &ctx);
        assert_eq!(pick(&app, at).unwrap().text, "3");
        assert!(app.sheet_return.is_none());
        let _ = std::fs::remove_file(p);
    }

    /// E02 (15/12): a table linked to `Tiến độ thiết kế.xlsx` on a computer without ERPCons
    /// Sheets. The double click must give an editable cell, OK must change it (one undo step) and
    /// the link must stay.
    #[test]
    fn linked_cell_edits_in_cad_without_sheets_installed() {
        use cadcraft_engine::cmd::clipboard::xlsx_write::{Out, workbook};
        let p = std::env::temp_dir().join(format!("cc-linked-{}.xlsx", std::process::id()));
        std::fs::write(&p, workbook("Biểu đồ Gantt", &[], &[vec![Out::Text("Hạng mục".into()), Out::Num(8.0)]])).unwrap();
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let h = app.session.execute("table", &json!({"at":[0,0],"rows":1,"cols":2})).unwrap()["handle"].clone();
        app.session.execute("datalink", &json!({"handle":h,"path":p,"startRow":0,"range":"A1:B1"})).unwrap();
        let d = app.session.doc().unwrap();
        let t = d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).unwrap();
        let at = Vec2::new(t.col_widths[0] + 0.1, -0.1);
        assert!(open(&mut app, at, false));
        assert_eq!(app.ui.dialog.as_deref(), Some(DIALOG), "the dialog opens instead of launching a program");
        let mut cell = app.sheet_cell.take().unwrap();
        assert!(cell.link.is_some());
        assert_eq!((cell.row, cell.col, cell.text.as_str()), (0, 1, "8"));
        cell.text = "9".into();
        apply(&mut app, &cell).unwrap();
        assert_eq!(pick(&app, at).unwrap().text, "9");
        assert!(pick(&app, at).unwrap().link.is_some(), "the link stays");
        app.session.cmdline("U").unwrap();
        assert_eq!(pick(&app, at).unwrap().text, "8");
        let _ = std::fs::remove_file(p);
    }

    /// Cells pasted as a block explain themselves on a double click; a pasted table opens its cell.
    #[test]
    fn double_click_on_cells_pasted_as_a_block_explains_why() {
        use cadcraft_engine::cmd::clipboard::rich::PasteAs;
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        app.session.sheet_paste.paste_as = PasteAs::Block;
        let html = r#"<table><tr><td style="background:#ffeeaa">Hạng mục</td><td style="background:#ffeeaa">Tuần 1</td></tr></table>"#;
        assert!(clipboard::load_sheet_text(
            &mut app.session,
            "Hạng mục	Tuần 1
",
            Some(html)
        ));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let d = app.session.doc().unwrap();
        let b = cadcraft_engine::doc::entity_bounds(d, d.model.iter().next().unwrap(), 0);
        let inside = b.center();
        assert!(pick(&app, inside).is_none(), "a block has no cells");
        assert!(!open(&mut app, inside, true));
        assert!(open_block_hint(&mut app, inside, 0.5));
        assert_eq!(app.ui.dialog.as_deref(), Some(BLOCK_DIALOG));
        app.ui.dialog = None;
        assert!(!open_block_hint(&mut app, Vec2::new(b.max.x + 100.0, b.max.y + 100.0), 0.5));
        assert!(app.ui.dialog.is_none());
    }

    #[test]
    fn merged_excel_cell_edit_targets_the_anchor() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let html = r#"<table><tr><td colspan="2" style="background:#ffeeaa">Header</td></tr><tr><td>5</td><td>6</td></tr></table>"#;
        assert!(clipboard::load_sheet_text(&mut app.session, "Header\t\r\n5\t6\r\n", Some(html)));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let d = app.session.doc().unwrap();
        let t = d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t) } else { None }).unwrap();
        let p = Vec2::new(t.col_widths[0] + 0.1, -0.1);
        let mut cell = pick(&app, p).unwrap();
        assert_eq!((cell.row, cell.col), (0, 0));
        assert_eq!(cell.text, "Header");
        cell.text = "=A2+B2".into();
        apply(&mut app, &cell).unwrap();
        assert_eq!(pick(&app, p).unwrap().text, "=A2+B2");
    }

    #[test]
    fn excel_grid_edit_undo_and_stale_editor() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        assert!(clipboard::load_sheet_text(&mut app.session, "Tên\tSL\r\nCột\t4\r\n", None));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let p = Vec2::new(0.1, -0.1);
        assert!(open(&mut app, p, true));
        let mut cell = app.sheet_cell.take().unwrap();
        let d = app.session.doc().unwrap();
        let t = d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t) } else { None }).unwrap();
        let st = cadcraft_render::table_style_of(d, t).cell_style(&t.cells[0][0].style);
        assert_eq!(st.fill, Some(Color::True(Rgb(255, 255, 255))));
        assert_eq!(st.text_color, Color::True(Rgb(0, 0, 0)));
        assert!(st.borders.top.visible && st.borders.left.visible && st.borders.bottom.visible && st.borders.right.visible);
        let geom = cadcraft_render::table_geometry(d, t);
        // Two rows and two columns must have all six lines, including shared edges.
        assert_eq!(geom.lines.iter().filter(|l| l.a.y == l.b.y).count(), 3);
        assert_eq!(geom.lines.iter().filter(|l| l.a.x == l.b.x).count(), 3);
        assert_eq!(cell.text, "Tên");
        cell.text = "Tên cột".into();
        apply(&mut app, &cell).unwrap();
        assert_eq!(pick(&app, p).unwrap().text, "Tên cột");
        assert!(apply(&mut app, &cell).is_err());
        app.session.cmdline("U").unwrap();
        assert_eq!(pick(&app, p).unwrap().text, "Tên");
    }
}
