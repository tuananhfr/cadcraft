//! Edit a TABLE cell using the engine's undoable TABLEDIT operation.
use crate::{CadApp, popup::Centered as _};
use cadcraft_engine::doc::{EntityKind, Handle, mtext_literal};
use cadcraft_geom::Vec2;
use serde_json::json;

pub const DIALOG: &str = "sheet.cell";

pub struct Editor {
    uid: u64,
    revision: u64,
    handle: Handle,
    row: usize,
    col: usize,
    original: String,
    text: String,
    focus: bool,
    error: Option<String>,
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
    Some(Editor { uid: state.uid, revision: state.revision, handle: h, row: r, col: c, text: original.clone(), original, focus: true, error: None })
}

pub fn open(app: &mut CadApp, at: Vec2) -> bool {
    let Some(cell) = pick(app, at) else { return false };
    app.sheet_cell = Some(cell);
    app.session.pending_window = None;

    app.ui.dialog = Some(DIALOG.into());
    true
}

fn apply(app: &mut CadApp, cell: &Editor) -> Result<(), String> {
    if !app.session.state().is_ok_and(|s| s.uid == cell.uid && s.revision == cell.revision) {
        return Err(crate::tl!("Drawing changed. Reopen the cell to edit it.").into());
    }
    if cell.text != cell.original {
        let text = if cell.text.trim_start().starts_with('=') { cell.text.clone() } else { mtext_literal(&cell.text) };
        app.run("tabledit", json!({"handle":cell.handle.hex(),"row":cell.row,"col":cell.col,"text":text}))?;
    }
    Ok(())
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let Some(mut cell) = app.sheet_cell.take() else {
        *open = false;
        return;
    };
    let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut save = false;
    egui::Window::new(crate::tl!("Edit Table Cell")).id(egui::Id::new(DIALOG)).open(open).centered(ctx).collapsible(false).show(ctx, |ui| {
        ui.label(crate::tf!("Row {row}, column {col}", row = cell.row + 1, col = cell.col + 1));
        save = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let response = ui.add(egui::TextEdit::multiline(&mut cell.text).desired_rows(3).desired_width(360.0));
        if cell.focus {
            response.request_focus();
            cell.focus = false;
        }
        if let Some(e) = &cell.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        ui.horizontal(|ui| {
            save |= ui.button(crate::tl!("OK")).clicked();
            cancel |= ui.button(crate::tl!("Cancel")).clicked();
        });
    });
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
        assert!(open(&mut app, p));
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
