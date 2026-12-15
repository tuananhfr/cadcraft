//! The spreadsheet editor of a pasted TABLE (UbotCAD P0 Embedded Interoperability, mode B): a
//! double click opens the whole table as a sheet (column letters, row numbers, the cells' fills
//! and colours, merged cells, a formula bar), edited as in Excel: arrows, Enter, Tab, F2, typing,
//! Delete, copy and paste. Formulas recalculate as you type; Save makes every change in one
//! TABLE.SETCELLS (one undo step), each cell keeping its font, colour and number format. It needs
//! no spreadsheet program; a linked workbook can still be opened or refreshed from here.
use crate::{CadApp, popup::Centered as _};
use cadcraft_engine::cmd::clipboard::xlsx;
use cadcraft_engine::doc::{EntityKind, Handle, Table, TableStyle};
use cadcraft_geom::Vec2;
use egui::{Color32, Key, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const DIALOG: &str = "sheet.cell";

/// Screen pixels per text height of the table: an 11 pt row is about 24 px, as in Excel.
const PX_PER_TEXT_HEIGHT: f64 = 18.0;
const HEADER_W: f32 = 46.0;
const HEADER_H: f32 = 22.0;
const FONT: f32 = 14.0;
/// The formula bar's mark, as in every spreadsheet (not a word to translate).
const FX: &str = "fx";

/// Where the selected cell is being typed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typing {
    Cell,
    Bar,
}

pub struct Editor {
    uid: u64,
    revision: u64,
    handle: Handle,
    link: Option<cadcraft_engine::doc::DataLink>,
    /// The table as it is in the drawing, its style, and the working copy with the edits made
    /// and recalculated.
    table: Table,
    style: TableStyle,
    work: Table,
    /// What each cell holds as typed: its formula, else its text.
    input: Vec<Vec<String>>,
    original: Vec<Vec<String>>,
    /// Each cell's anchor: itself, or the first cell of the merged area covering it.
    anchor: Vec<Vec<(usize, usize)>>,
    /// The selected cell and the other corner of the selected range.
    sel: (usize, usize),
    end: (usize, usize),
    typing: Option<Typing>,
    /// The selected cell's text before typing began (Esc puts it back).
    before: String,
    /// Put the caret at the end of the cell editor on its first frame.
    caret_end: bool,
    focus: bool,
    reveal: bool,
    error: Option<String>,
    /// The program that opens the linked workbook, found when the dialog first shows.
    program: Option<crate::sheetapp::App>,
    col_px: Vec<f32>,
    row_px: Vec<f32>,
}

fn input_of(cell: &cadcraft_engine::doc::TableCell) -> String {
    cell.formula.clone().unwrap_or_else(|| cadcraft_fonts::plain_mtext(&cell.text))
}

impl Editor {
    fn new(app: &CadApp, h: Handle, t: &Table, at: (usize, usize)) -> Option<Editor> {
        let s = &app.session;
        let state = s.state().ok()?;
        let d = s.doc().ok()?;
        let style = cadcraft_render::table_style_of(d, t);
        let rows = t.cells.len().min(t.row_heights.len());
        let cols = t.col_widths.len();
        if rows == 0 || cols == 0 {
            return None;
        }
        let mut anchor: Vec<Vec<(usize, usize)>> = (0..rows).map(|r| (0..cols).map(|c| (r, c)).collect()).collect();
        for (r, row) in t.cells.iter().enumerate().take(rows) {
            for (c, cell) in row.iter().enumerate().take(cols) {
                let Some((nr, nc)) = cell.merged else { continue };
                for a in anchor.iter_mut().skip(r).take(nr.max(1) as usize) {
                    for x in a.iter_mut().skip(c).take(nc.max(1) as usize) {
                        *x = (r, c);
                    }
                }
            }
        }
        let input: Vec<Vec<String>> =
            (0..rows).map(|r| (0..cols).map(|c| t.cells.get(r).and_then(|x| x.get(c)).map(input_of).unwrap_or_default()).collect()).collect();
        let th = t.text_height.max(1e-9);
        let px = |v: f64, lo: f32, hi: f32| ((v / th * PX_PER_TEXT_HEIGHT) as f32).clamp(lo, hi);
        let sel = anchor.get(at.0).and_then(|r| r.get(at.1)).copied().unwrap_or((0, 0));
        Some(Editor {
            uid: state.uid,
            revision: state.revision,
            handle: h,
            link: t.data_link.clone().filter(|l| xlsx::is_workbook(&l.path)),
            table: t.clone(),
            work: t.clone(),
            style,
            original: input.clone(),
            input,
            anchor,
            sel,
            end: sel,
            typing: None,
            before: String::new(),
            caret_end: false,
            focus: true,
            reveal: true,
            error: None,
            program: None,
            col_px: t.col_widths.iter().map(|w| px(*w, 32.0, 480.0)).collect(),
            row_px: t.row_heights.iter().take(rows).map(|h| px(*h, 20.0, 240.0)).collect(),
        })
    }

    fn rows(&self) -> usize {
        self.input.len()
    }
    fn cols(&self) -> usize {
        self.col_px.len()
    }
    fn changes(&self) -> Vec<(usize, usize, String)> {
        let mut out = Vec::new();
        for (r, row) in self.input.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                if self.original.get(r).and_then(|x| x.get(c)) != Some(v) {
                    out.push((r, c, v.clone()));
                }
            }
        }
        out
    }
    fn dirty(&self) -> bool {
        self.input != self.original
    }
    fn recompute(&mut self) {
        self.work = cadcraft_engine::cmd::preview_cells(&self.table, &self.style, &self.changes());
    }
    fn input_mut(&mut self, (r, c): (usize, usize)) -> Option<&mut String> {
        self.input.get_mut(r).and_then(|x| x.get_mut(c))
    }
    fn cell_input(&self, (r, c): (usize, usize)) -> &str {
        self.input.get(r).and_then(|x| x.get(c)).map_or("", String::as_str)
    }
    fn anchor_of(&self, (r, c): (usize, usize)) -> (usize, usize) {
        self.anchor.get(r).and_then(|x| x.get(c)).copied().unwrap_or((r, c))
    }
    /// The selected range, inclusive, widened to whole merged areas.
    fn range(&self) -> ((usize, usize), (usize, usize)) {
        let (mut r0, mut c0) = (self.sel.0.min(self.end.0), self.sel.1.min(self.end.1));
        let (mut r1, mut c1) = (self.sel.0.max(self.end.0), self.sel.1.max(self.end.1));
        for &(a, b) in [self.sel, self.end].iter() {
            let (sr, sc) = self.span((a, b));
            r1 = r1.max(a + sr - 1);
            c1 = c1.max(b + sc - 1);
        }
        r0 = r0.min(self.rows().saturating_sub(1));
        c0 = c0.min(self.cols().saturating_sub(1));
        ((r0, c0), (r1.min(self.rows().saturating_sub(1)), c1.min(self.cols().saturating_sub(1))))
    }
    /// Rows and columns a cell spans (1 × 1 unless merged).
    fn span(&self, (r, c): (usize, usize)) -> (usize, usize) {
        self.table.cells.get(r).and_then(|x| x.get(c)).and_then(|x| x.merged).map_or((1, 1), |(a, b)| (a.max(1) as usize, b.max(1) as usize))
    }
    /// The cell `d` steps from `from` (by whole merged areas), kept in the table.
    fn step(&self, from: (usize, usize), dr: isize, dc: isize) -> (usize, usize) {
        let a = self.anchor_of(from);
        let (sr, sc) = self.span(a);
        let r = if dr > 0 {
            a.0 + sr
        } else if dr < 0 {
            a.0.saturating_sub(1)
        } else {
            from.0
        };
        let c = if dc > 0 {
            a.1 + sc
        } else if dc < 0 {
            a.1.saturating_sub(1)
        } else {
            from.1
        };
        let to = (r.min(self.rows().saturating_sub(1)), c.min(self.cols().saturating_sub(1)));
        self.anchor_of(to)
    }
    fn select(&mut self, to: (usize, usize), extend: bool) {
        if extend {
            self.end = to;
        } else {
            self.sel = self.anchor_of(to);
            self.end = self.sel;
        }
        self.reveal = true;
    }
    fn begin_typing(&mut self, how: Typing, replace: Option<String>) {
        self.before = self.cell_input(self.sel).to_string();
        if let Some(text) = replace
            && let Some(v) = self.input_mut(self.sel)
        {
            *v = text;
        }
        self.typing = Some(how);
        self.caret_end = true;
        self.recompute();
    }
    fn end_typing(&mut self, keep: bool) {
        if !keep {
            let before = std::mem::take(&mut self.before);
            if let Some(v) = self.input_mut(self.sel) {
                *v = before;
            }
        }
        self.typing = None;
        self.focus = true;
        self.recompute();
    }
    fn clear_range(&mut self) {
        let ((r0, c0), (r1, c1)) = self.range();
        for r in r0..=r1 {
            for c in c0..=c1 {
                if self.anchor_of((r, c)) == (r, c)
                    && let Some(v) = self.input_mut((r, c))
                {
                    v.clear();
                }
            }
        }
        self.recompute();
    }
    /// The selected range as tab-separated text (what Excel copies).
    fn copy_text(&self) -> String {
        let ((r0, c0), (r1, c1)) = self.range();
        (r0..=r1)
            .map(|r| (c0..=c1).map(|c| self.cell_input((r, c)).replace(['\t', '\n'], " ")).collect::<Vec<_>>().join("\t"))
            .collect::<Vec<_>>()
            .join("\r\n")
    }
    /// Tab-separated text pasted from the selected cell on; cells past the table are left out.
    fn paste_text(&mut self, text: &str) {
        let (r0, c0) = self.sel;
        for (i, line) in text.trim_end_matches(['\r', '\n']).split('\n').enumerate() {
            for (j, v) in line.trim_end_matches('\r').split('\t').enumerate() {
                let at = (r0 + i, c0 + j);
                if at.0 < self.rows()
                    && at.1 < self.cols()
                    && self.anchor_of(at) == at
                    && let Some(x) = self.input_mut(at)
                {
                    *x = v.to_string();
                }
            }
        }
        self.recompute();
    }
}

/// The table and cell under `at`.
fn find(app: &CadApp, at: Vec2) -> Option<(Handle, Table, (usize, usize))> {
    let s = &app.session;
    let d = s.doc().ok()?;
    d.space(&s.space())?
        .iter()
        .filter_map(|e| {
            let EntityKind::Table(t) = &e.kind else { return None };
            if !d.is_visible(e) || d.layer(&e.common.layer).is_some_and(|l| l.locked) {
                return None;
            }
            Some((e.handle, t.clone(), t.cell_at_point(at)?))
        })
        .last()
}

fn pick(app: &CadApp, at: Vec2) -> Option<Editor> {
    let (h, t, rc) = find(app, at)?;
    Editor::new(app, h, &t, rc)
}

pub fn open(app: &mut CadApp, at: Vec2, settings: bool) -> bool {
    let Some((h, ..)) = find(app, at) else { return false };
    app.session.pending_window = None;
    let mut error = None;
    if !settings
        && cfg!(windows)
        && let Some((path, source)) = crate::sheetlink::existing(app, h)
    {
        let result =
            app.run("datalink", json!({"handle":h.hex(),"path":path,"sheet":source.sheet,"range":source.range,"startRow":0,"keepFormat":true}));
        match result {
            Ok(_) => {
                app.sheet_paths.insert(path.into());
            }
            Err(e) => error = Some(e),
        }
    }
    let Some(mut editor) = pick(app, at) else { return false };
    editor.error = error;
    // A double click opens the table as a sheet here, with or without a linked workbook and
    // whatever spreadsheet program is installed (P0 Embedded Interoperability R02/R03).
    app.sheet_cell = Some(editor);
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
    let mut close = ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter));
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

fn apply(app: &mut CadApp, ed: &Editor) -> Result<(), String> {
    if !app.session.state().is_ok_and(|s| s.uid == ed.uid && s.revision == ed.revision) {
        return Err(crate::tl!("Drawing changed. Reopen the table to edit it.").into());
    }
    let changes = ed.changes();
    for (r, c, v) in &changes {
        let v = v.trim();
        if v.starts_with('=') && cadcraft_engine::cmd::table_formula_check(v).is_err() {
            return Err(crate::tf!(
                "{cell}: UbotCAD can't calculate this formula. It calculates Sum, Average, Count, Min, Max, Abs, Round, cell references and + - * / ^.",
                cell = format!("{}{}", xlsx::col_name(*c), r + 1)
            )
            .to_string());
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    let cells: Vec<_> = changes.iter().map(|(r, c, v)| json!({"row":r,"col":c,"text":v})).collect();
    app.run("table.setcells", json!({"handle":ed.handle.hex(),"cells":cells,"local":ed.link.is_some()}))?;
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

fn open_workbook(app: &mut CadApp, ed: &Editor) -> Result<(), String> {
    let Some(link) = &ed.link else { return Ok(()) };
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
    app.sheet_return = Some(Return { uid: ed.uid, revision: ed.revision, handle: ed.handle, path, modified, away: false });
    Ok(())
}

fn color32(c: cadcraft_color::Color) -> Color32 {
    let black = cadcraft_color::Color::True(cadcraft_color::Rgb(0, 0, 0));
    let rgb = c.resolve(black, black);
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// The colour and weight a pasted cell's text codes give it (`\c<bgr>;`, `|b1|`).
fn text_look(mtext: &str) -> (Option<Color32>, bool) {
    let bold = mtext.contains("|b1|");
    let color = mtext.find("\\c").and_then(|i| {
        let rest = mtext.get(i + 2..)?;
        let end = rest.find(';')?;
        let v: u32 = rest.get(..end)?.parse().ok()?;
        let rgb = cadcraft_color::Rgb::from_u32(cadcraft_fonts::bgr_swap(v));
        Some(Color32::from_rgb(rgb.0, rgb.1, rgb.2))
    });
    (color, bold)
}

/// Sums of sizes: where each row or column starts, and the end.
fn starts(sizes: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(sizes.len() + 1);
    let mut at = 0.0;
    out.push(at);
    for s in sizes {
        at += s;
        out.push(at);
    }
    out
}

/// The index whose span holds `v` in `starts` (from [`starts`]).
fn index_at(starts: &[f32], v: f32) -> Option<usize> {
    if v < 0.0 || starts.last().is_none_or(|end| v >= *end) {
        return None;
    }
    Some(starts.partition_point(|s| *s <= v).saturating_sub(1))
}

/// The sheet: headers, cells, the selection and the cell being typed into.
fn grid(ui: &mut egui::Ui, ed: &mut Editor) {
    let xs = starts(&ed.col_px);
    let ys = starts(&ed.row_px);
    let size = vec2(HEADER_W + xs.last().copied().unwrap_or(0.0) + 1.0, HEADER_H + ys.last().copied().unwrap_or(0.0) + 1.0);
    let grid_id = egui::Id::new("sheet-grid");
    let v = ui.visuals().clone();
    let (header_bg, line, sel_fill, sel_line, text_default) = (
        v.faint_bg_color.gamma_multiply(2.0),
        Color32::from_gray(if v.dark_mode { 80 } else { 212 }),
        v.selection.bg_fill.gamma_multiply(0.25),
        v.selection.stroke.color,
        Color32::BLACK,
    );
    egui::ScrollArea::both().auto_shrink([false, false]).max_height(ui.available_height() - 72.0).show_viewport(ui, |ui, viewport| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let response = ui.interact(rect, grid_id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Cell);
        let origin = rect.min;
        let cell_rect = |r: usize, c: usize, rs: usize, cs: usize| -> Rect {
            let x0 = xs.get(c).copied().unwrap_or(0.0);
            let x1 = xs.get((c + cs).min(xs.len() - 1)).copied().unwrap_or(x0);
            let y0 = ys.get(r).copied().unwrap_or(0.0);
            let y1 = ys.get((r + rs).min(ys.len() - 1)).copied().unwrap_or(y0);
            Rect::from_min_max(origin + vec2(HEADER_W + x0, HEADER_H + y0), origin + vec2(HEADER_W + x1, HEADER_H + y1))
        };
        // Pointer: a click selects (Shift extends), a drag selects a range, a double click types.
        if let Some(p) = response.interact_pointer_pos() {
            let local = p - origin;
            let r = index_at(&ys, local.y - HEADER_H);
            let c = index_at(&xs, local.x - HEADER_W);
            let shift = ui.input(|i| i.modifiers.shift);
            if response.clicked() || response.drag_started() || response.double_clicked() {
                if ed.typing.is_some() {
                    ed.end_typing(true);
                }
                match (r, c) {
                    (Some(r), Some(c)) => ed.select((r, c), shift),
                    // A column or row header selects the whole column or row.
                    (None, Some(c)) if local.y < HEADER_H => {
                        ed.select((0, c), false);
                        ed.end = (ed.rows().saturating_sub(1), c);
                    }
                    (Some(r), None) if local.x < HEADER_W => {
                        ed.select((r, 0), false);
                        ed.end = (r, ed.cols().saturating_sub(1));
                    }
                    _ => {}
                }
                ed.focus = true;
            } else if response.dragged()
                && let (Some(r), Some(c)) = (r, c)
            {
                ed.end = (r, c);
            }
            if response.double_clicked() && r.is_some() && c.is_some() {
                ed.begin_typing(Typing::Cell, None);
            }
        }
        let painter = ui.painter_at(rect.intersect(viewport.translate(origin.to_vec2())));
        let first_row = index_at(&ys, (viewport.min.y - HEADER_H).max(0.0)).unwrap_or(0);
        let last_row = index_at(&ys, viewport.max.y - HEADER_H).unwrap_or(ed.rows().saturating_sub(1));
        let first_col = index_at(&xs, (viewport.min.x - HEADER_W).max(0.0)).unwrap_or(0);
        let last_col = index_at(&xs, viewport.max.x - HEADER_W).unwrap_or(ed.cols().saturating_sub(1));
        let ((r0, c0), (r1, c1)) = ed.range();
        let font = egui::FontId::proportional(FONT);
        // Cells (a merged area is drawn from its anchor, even when the anchor is scrolled away).
        let mut drawn = std::collections::HashSet::new();
        for r in first_row..=last_row {
            for c in first_col..=last_col {
                let a = ed.anchor_of((r, c));
                if !drawn.insert(a) {
                    continue;
                }
                let (rs, cs) = ed.span(a);
                let cr = cell_rect(a.0, a.1, rs, cs);
                let cs_style = ed.style.cell_style(ed.work.cell_style_name(a.0, a.1));
                painter.rect_filled(cr, 0.0, cs_style.fill.map_or(Color32::WHITE, color32));
                painter.rect_stroke(cr, 0.0, Stroke::new(1.0, line), StrokeKind::Inside);
                if ed.typing == Some(Typing::Cell) && a == ed.sel {
                    continue;
                }
                let mtext = ed.work.cells.get(a.0).and_then(|x| x.get(a.1)).map_or("", |x| x.text.as_str());
                let shown = cadcraft_fonts::plain_mtext(mtext);
                if shown.is_empty() {
                    continue;
                }
                let (color, bold) = text_look(mtext);
                let color = color.unwrap_or_else(|| {
                    let c = color32(cs_style.text_color);
                    if c == Color32::WHITE && cs_style.fill.is_none() { text_default } else { c }
                });
                let galley = painter.layout(shown, font.clone(), color, (cr.width() - 6.0).max(8.0));
                let align = cs_style.align.clamp(1, 9) - 1;
                let gx = match align % 3 {
                    0 => cr.min.x + 3.0,
                    1 => cr.center().x - galley.size().x / 2.0,
                    _ => cr.max.x - 3.0 - galley.size().x,
                };
                let gy = match align / 3 {
                    0 => cr.min.y + 2.0,
                    1 => cr.center().y - galley.size().y / 2.0,
                    _ => cr.max.y - 2.0 - galley.size().y,
                };
                let clip = painter.with_clip_rect(cr.shrink(1.0).intersect(painter.clip_rect()));
                clip.galley(pos2(gx, gy), galley.clone(), color);
                if bold {
                    clip.galley(pos2(gx + 0.6, gy), galley, color);
                }
            }
        }
        // The selection.
        let sel_rect = cell_rect(r0, c0, r1 + 1 - r0, c1 + 1 - c0);
        painter.rect_filled(sel_rect, 0.0, sel_fill);
        let (sr, sc) = ed.span(ed.sel);
        let active = cell_rect(ed.sel.0, ed.sel.1, sr, sc);
        painter.rect_stroke(active, 0.0, Stroke::new(2.0, sel_line), StrokeKind::Inside);
        if ed.reveal {
            ui.scroll_to_rect(active.expand2(vec2(HEADER_W, HEADER_H)), None);
            ed.reveal = false;
        }
        // Headers stay in view while the cells scroll.
        let top = origin.y + viewport.min.y;
        let left = origin.x + viewport.min.x;
        let head_font = egui::FontId::proportional(FONT - 1.0);
        for c in first_col..=last_col {
            let x0 = origin.x + HEADER_W + xs.get(c).copied().unwrap_or(0.0);
            let x1 = origin.x + HEADER_W + xs.get(c + 1).copied().unwrap_or(0.0);
            let hr = Rect::from_min_max(pos2(x0, top), pos2(x1, top + HEADER_H));
            let on = c >= c0 && c <= c1;
            painter.rect_filled(hr, 0.0, if on { v.selection.bg_fill.gamma_multiply(0.5) } else { header_bg });
            painter.rect_stroke(hr, 0.0, Stroke::new(1.0, line), StrokeKind::Inside);
            painter.text(hr.center(), egui::Align2::CENTER_CENTER, xlsx::col_name(c), head_font.clone(), v.text_color());
        }
        for r in first_row..=last_row {
            let y0 = origin.y + HEADER_H + ys.get(r).copied().unwrap_or(0.0);
            let y1 = origin.y + HEADER_H + ys.get(r + 1).copied().unwrap_or(0.0);
            let hr = Rect::from_min_max(pos2(left, y0), pos2(left + HEADER_W, y1));
            let on = r >= r0 && r <= r1;
            painter.rect_filled(hr, 0.0, if on { v.selection.bg_fill.gamma_multiply(0.5) } else { header_bg });
            painter.rect_stroke(hr, 0.0, Stroke::new(1.0, line), StrokeKind::Inside);
            painter.text(hr.center(), egui::Align2::CENTER_CENTER, (r + 1).to_string(), head_font.clone(), v.text_color());
        }
        let corner = Rect::from_min_size(pos2(left, top), vec2(HEADER_W, HEADER_H));
        painter.rect_filled(corner, 0.0, header_bg);
        painter.rect_stroke(corner, 0.0, Stroke::new(1.0, line), StrokeKind::Inside);
        // Typing in the cell.
        if ed.typing == Some(Typing::Cell) {
            let id = egui::Id::new("sheet-cell-edit");
            let sel = ed.sel;
            let mut text = ed.cell_input(sel).to_string();
            let edit = egui::TextEdit::singleline(&mut text).id(id).font(font.clone()).margin(vec2(3.0, 2.0)).text_color(Color32::BLACK);
            ui.painter().rect_filled(active.shrink(1.0), 0.0, Color32::WHITE);
            let resp = ui.put(active.shrink(2.0), edit.frame(egui::Frame::NONE).background_color(Color32::WHITE));
            if ed.caret_end {
                resp.request_focus();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                    let end = egui::text::CCursor::new(text.chars().count());
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(ui.ctx(), id);
                    ed.caret_end = false;
                }
            }
            if resp.changed() {
                if let Some(v) = ed.input_mut(sel) {
                    *v = text;
                }
                ed.recompute();
            }
            if resp.lost_focus() {
                let (enter, tab, esc, shift) =
                    ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Tab), i.key_pressed(Key::Escape), i.modifiers.shift));
                ed.end_typing(!esc);
                let d = if shift { -1 } else { 1 };
                if enter {
                    let to = ed.step(sel, d, 0);
                    ed.select(to, false);
                } else if tab {
                    let to = ed.step(sel, 0, d);
                    ed.select(to, false);
                }
            }
        } else {
            // The sheet has the keys while no cell is typed into.
            let focused = ui.memory(|m| m.has_focus(grid_id)) || ui.memory(|m| m.focused().is_none());
            if ed.focus && ed.typing.is_none() {
                response.request_focus();
                ed.focus = false;
            }
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(grid_id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false })
            });
            if focused && ed.typing.is_none() {
                keys(ui, ed);
            }
        }
    });
}

/// Keys and clipboard events on the sheet (no cell being typed into).
fn keys(ui: &mut egui::Ui, ed: &mut Editor) {
    let events = ui.input(|i| i.events.clone());
    for e in events {
        match e {
            egui::Event::Key { key, pressed: true, modifiers, .. } => {
                let shift = modifiers.shift;
                let (dr, dc) = match key {
                    Key::ArrowUp => (-1, 0),
                    Key::ArrowDown => (1, 0),
                    Key::ArrowLeft => (0, -1),
                    Key::ArrowRight => (0, 1),
                    Key::Enter => (if shift { -1 } else { 1 }, 0),
                    Key::Tab => (0, if shift { -1 } else { 1 }),
                    _ => (0, 0),
                };
                if (dr, dc) != (0, 0) {
                    let arrow = !matches!(key, Key::Enter | Key::Tab);
                    let from = if arrow && shift { ed.end } else { ed.sel };
                    let to = ed.step(from, dr, dc);
                    ed.select(to, arrow && shift);
                    continue;
                }
                match key {
                    Key::F2 => ed.begin_typing(Typing::Cell, None),
                    Key::Delete | Key::Backspace => ed.clear_range(),
                    Key::A if modifiers.command => {
                        ed.select((0, 0), false);
                        ed.end = (ed.rows().saturating_sub(1), ed.cols().saturating_sub(1));
                    }
                    _ => {}
                }
            }
            egui::Event::Text(t) if !t.chars().all(char::is_control) => ed.begin_typing(Typing::Cell, Some(t)),
            egui::Event::Copy => ui.ctx().copy_text(ed.copy_text()),
            egui::Event::Cut => {
                ui.ctx().copy_text(ed.copy_text());
                ed.clear_range();
            }
            egui::Event::Paste(t) => ed.paste_text(&t),
            _ => {}
        }
    }
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let Some(mut ed) = app.sheet_cell.take() else {
        *open = false;
        return;
    };
    let (mut save, mut cancel, mut link, mut launch, mut reload) = (false, false, false, false, false);
    // Esc while typing only puts the cell back.
    let was_typing = ed.typing.is_some();
    let program = ed.link.as_ref().map(|_| ed.program.get_or_insert_with(crate::sheetapp::find).clone());
    egui::Window::new(crate::tl!("Edit Table"))
        .id(egui::Id::new(DIALOG))
        .open(open)
        .centered(ctx)
        .collapsible(false)
        .resizable(true)
        .default_size([920.0, 560.0])
        .min_size([480.0, 300.0])
        .show(ctx, |ui| {
            // Formula bar: the selected cell's name and what it holds (its formula, else its text).
            ui.horizontal(|ui| {
                let (sr, sc) = ed.sel;
                ui.add_sized([64.0, 24.0], egui::Label::new(egui::RichText::new(format!("{}{}", xlsx::col_name(sc), sr + 1)).strong().size(15.0)));
                ui.label(egui::RichText::new(FX).italics());
                let mut text = ed.cell_input(ed.sel).to_string();
                let resp = ui.add(egui::TextEdit::singleline(&mut text).id(egui::Id::new("sheet-bar")).font(egui::FontId::proportional(15.0)).desired_width(f32::INFINITY));
                if resp.gained_focus() && ed.typing != Some(Typing::Bar) {
                    if ed.typing.is_some() {
                        ed.end_typing(true);
                    }
                    ed.begin_typing(Typing::Bar, None);
                }
                if resp.changed() {
                    if let Some(v) = ed.input_mut(ed.sel) {
                        *v = text;
                    }
                    ed.recompute();
                }
                if resp.lost_focus() && ed.typing == Some(Typing::Bar) {
                    let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                    ed.end_typing(!esc);
                    if enter {
                        let to = ed.step(ed.sel, 1, 0);
                        ed.select(to, false);
                    }
                }
            });
            ui.add_space(2.0);
            grid(ui, &mut ed);
            ui.add_space(4.0);
            if let (Some(source), Some(program)) = (&ed.link, &program) {
                let name = Path::new(&source.path).file_name().map_or_else(|| source.path.clone(), |n| n.to_string_lossy().into_owned());
                ui.label(crate::tf!(
                    "Linked to {file} · {sheet}!{range}. Save changes the table in this drawing; Refresh replaces it with the workbook's cells.",
                    file = name,
                    sheet = source.sheet.as_deref().unwrap_or_default(),
                    range = source.range.as_deref().unwrap_or_default()
                ));
                ui.horizontal_wrapped(|ui| {
                    launch = ui.add_enabled(!ed.dirty(), egui::Button::new(program.open_label())).clicked();
                    reload = ui.add_enabled(!ed.dirty(), egui::Button::new(crate::tl!("Refresh from Excel Office"))).clicked();
                });
            } else {
                ui.label(crate::tl!(
                    "Type in the cells as in Excel: Enter, Tab and the arrows move, F2 edits, Delete clears. Formulas (=SUM(B2:B5), =B2*C2) recalculate in CAD."
                ));
            }
            if let Some(e) = &ed.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                if ed.link.is_none() {
                    link = ui.add_enabled(!ed.dirty(), egui::Button::new(crate::tl!("Link Excel Office..."))).clicked();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel |= ui.button(crate::tl!("Cancel")).clicked();
                    save |= ui.add(egui::Button::new(egui::RichText::new(crate::tl!("Save")).strong())).clicked();
                });
            });
            save |= ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
            // Esc closes an unchanged table; with changes it only leaves the cell being typed.
            if !was_typing && ed.typing.is_none() && !ed.dirty() && ui.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
            }
        });
    if *open && !cancel && (link || launch || reload) {
        let result = if !app.session.state().is_ok_and(|s| s.uid == ed.uid && s.revision == ed.revision) {
            Err(crate::tl!("Drawing changed. Reopen the table to edit it.").to_string())
        } else if link {
            crate::datalinkdlg::from_cell(app, ctx, ed.handle);
            Ok(())
        } else if launch {
            open_workbook(app, &ed)
        } else {
            refresh(app, ed.handle)
        };
        match result {
            Ok(()) => {
                *open = false;
                return;
            }
            Err(e) => ed.error = Some(e),
        }
    }
    if cancel || !*open {
        *open = false;
        return;
    }
    if save {
        if ed.typing.is_some() {
            ed.end_typing(true);
        }
        match apply(app, &ed) {
            Ok(()) => {
                *open = false;
                return;
            }
            Err(e) => ed.error = Some(e),
        }
    }
    app.sheet_cell = Some(ed);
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

    fn table_of(app: &CadApp) -> Table {
        let d = app.session.doc().unwrap();
        d.model.iter().find_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t.clone()) } else { None }).unwrap()
    }

    fn shown(app: &CadApp, r: usize, c: usize) -> String {
        cadcraft_fonts::plain_mtext(&table_of(app).cells[r][c].text)
    }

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
        let ed = pick(&app, at).unwrap();
        assert!(ed.link.is_some());
        let pending = |uid| Return { uid, revision: ed.revision, handle: ed.handle, path: p.clone(), modified: SystemTime::UNIX_EPOCH, away: true };
        let ctx = egui::Context::default();
        ctx.input_mut(|i| i.focused = true);
        app.ui.dialog = None;
        save(3.0);
        app.sheet_return = Some(pending(ed.uid + 1));
        on_return(&mut app, &ctx);
        assert!(app.sheet_return.is_none(), "stale focus return should be discarded");
        assert_eq!(shown(&app, 0, 0), "2");
        app.sheet_return = Some(pending(ed.uid));
        on_return(&mut app, &ctx);
        assert_eq!(shown(&app, 0, 0), "3");
        assert!(app.sheet_return.is_none());
        let _ = std::fs::remove_file(p);
    }

    /// E02 (15/12): a table linked to `Tiến độ thiết kế.xlsx` on a computer without ERPCons
    /// Sheets. The double click opens the sheet at the clicked cell, Save changes it (one undo
    /// step) and the link stays.
    #[test]
    fn linked_table_edits_in_cad_without_sheets_installed() {
        use cadcraft_engine::cmd::clipboard::xlsx_write::{Out, workbook};
        let p = std::env::temp_dir().join(format!("cc-linked-{}.xlsx", std::process::id()));
        std::fs::write(&p, workbook("Biểu đồ Gantt", &[], &[vec![Out::Text("Hạng mục".into()), Out::Num(8.0)]])).unwrap();
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let h = app.session.execute("table", &json!({"at":[0,0],"rows":1,"cols":2})).unwrap()["handle"].clone();
        app.session.execute("datalink", &json!({"handle":h,"path":p,"startRow":0,"range":"A1:B1"})).unwrap();
        let t = table_of(&app);
        let at = Vec2::new(t.col_widths[0] + 0.1, -0.1);
        assert!(open(&mut app, at, false));
        assert_eq!(app.ui.dialog.as_deref(), Some(DIALOG), "the sheet opens instead of launching a program");
        let mut ed = app.sheet_cell.take().unwrap();
        assert!(ed.link.is_some());
        assert_eq!((ed.sel, ed.cell_input(ed.sel)), ((0, 1), "8"));
        *ed.input_mut((0, 1)).unwrap() = "9".into();
        apply(&mut app, &ed).unwrap();
        assert_eq!(shown(&app, 0, 1), "9");
        assert!(table_of(&app).data_link.is_some(), "the link stays");
        app.session.cmdline("U").unwrap();
        assert_eq!(shown(&app, 0, 1), "8");
        let _ = std::fs::remove_file(p);
    }

    /// Cells pasted as a block explain themselves on a double click; a pasted table opens.
    #[test]
    fn double_click_on_cells_pasted_as_a_block_explains_why() {
        use cadcraft_engine::cmd::clipboard::rich::PasteAs;
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        app.session.sheet_paste.paste_as = PasteAs::Block;
        let html = r#"<table><tr><td style="background:#ffeeaa">Hạng mục</td><td style="background:#ffeeaa">Tuần 1</td></tr></table>"#;
        assert!(clipboard::load_sheet_text(&mut app.session, "Hạng mục\tTuần 1\n", Some(html)));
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
        let t = table_of(&app);
        let p = Vec2::new(t.col_widths[0] + 0.1, -0.1);
        let mut ed = pick(&app, p).unwrap();
        assert_eq!(ed.sel, (0, 0), "a click in a merged area selects its anchor");
        assert_eq!(ed.cell_input(ed.sel), "Header");
        // Right from the merged header goes past it; down reaches row 2.
        assert_eq!(ed.step((0, 0), 0, 1), (0, 1).min(ed.anchor_of((0, 1))));
        assert_eq!(ed.step((0, 0), 1, 0), (1, 0));
        *ed.input_mut((0, 0)).unwrap() = "=A2+B2".into();
        ed.recompute();
        assert_eq!(cadcraft_fonts::plain_mtext(&ed.work.cells[0][0].text), "11", "the result shows while typing");
        apply(&mut app, &ed).unwrap();
        assert_eq!(table_of(&app).cells[0][0].formula.as_deref(), Some("=A2+B2"));
        assert_eq!(shown(&app, 0, 0), "11");
    }

    /// The editor of the 15/12 report: several cells at once, formulas recalculated, the cells'
    /// look kept, one undo step, and a stale editor refused.
    #[test]
    fn sheet_edit_several_cells_undo_and_stale_editor() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let html = r#"<table><tr><td style="font-weight:700;color:#C00000">Tên</td><td>SL</td></tr><tr><td>Cột</td><td x:num>4</td></tr><tr><td>Dầm</td><td x:num>6</td></tr></table>"#;
        assert!(clipboard::load_sheet_text(&mut app.session, "Tên\tSL\r\nCột\t4\r\nDầm\t6\r\n", Some(html)));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let p = Vec2::new(0.1, -0.1);
        assert!(open(&mut app, p, true));
        let mut ed = app.sheet_cell.take().unwrap();
        let d = app.session.doc().unwrap();
        let t = table_of(&app);
        let st = cadcraft_render::table_style_of(d, &t).cell_style(&t.cells[1][0].style);
        assert_eq!(st.fill, Some(Color::True(Rgb(255, 255, 255))));
        let before = t.cells[0][0].text.clone();
        assert!(before.starts_with('{'), "{before}");
        // Excel keys: Down twice, Right, then typing replaces the cell.
        ed.select(ed.step(ed.sel, 1, 0), false);
        ed.select(ed.step(ed.sel, 1, 0), false);
        ed.select(ed.step(ed.sel, 0, 1), false);
        assert_eq!(ed.sel, (2, 1));
        ed.begin_typing(Typing::Cell, Some("10".into()));
        ed.end_typing(true);
        *ed.input_mut((0, 0)).unwrap() = "Tên cấu kiện".into();
        ed.paste_text("=B2+B3\r\n");
        assert_eq!(ed.cell_input((2, 1)), "=B2+B3");
        ed.paste_text("7");
        *ed.input_mut((0, 1)).unwrap() = "=SUM(B2:B3)".into();
        apply(&mut app, &ed).unwrap();
        assert_eq!(shown(&app, 0, 1), "11");
        assert_eq!(shown(&app, 0, 0), "Tên cấu kiện");
        let after = table_of(&app).cells[0][0].text.clone();
        assert_eq!(after.split("Tên").next(), before.split("Tên").next(), "the bold red look is kept");
        assert!(apply(&mut app, &ed).is_err(), "a stale editor is refused");
        app.session.cmdline("U").unwrap();
        assert_eq!(table_of(&app), t, "one undo step");
        // Esc while typing puts the cell back.
        let mut ed = pick(&app, p).unwrap();
        ed.begin_typing(Typing::Cell, Some("x".into()));
        ed.end_typing(false);
        assert!(!ed.dirty());
        // Copy is tab-separated, Delete clears the range.
        ed.select((1, 0), false);
        ed.select((2, 1), true);
        assert_eq!(ed.copy_text(), "Cột\t4\r\nDầm\t6");
        ed.clear_range();
        assert_eq!(ed.changes().len(), 4);
    }

    #[test]
    fn a_formula_cad_cannot_calculate_is_refused_with_the_cell() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        assert!(clipboard::load_sheet_text(&mut app.session, "1\t2\r\n", None));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let mut ed = pick(&app, Vec2::new(0.1, -0.1)).unwrap();
        *ed.input_mut((0, 1)).unwrap() = "=VLOOKUP(A1,A1:B1,2)".into();
        let e = apply(&mut app, &ed).unwrap_err();
        assert!(e.starts_with("B1"), "{e}");
        assert_eq!(shown(&app, 0, 1), "2");
    }

    #[test]
    fn index_lookup() {
        let s = starts(&[10.0, 20.0, 5.0]);
        assert_eq!(s, vec![0.0, 10.0, 30.0, 35.0]);
        assert_eq!(index_at(&s, 0.0), Some(0));
        assert_eq!(index_at(&s, 10.0), Some(1));
        assert_eq!(index_at(&s, 34.9), Some(2));
        assert_eq!(index_at(&s, 35.0), None);
        assert_eq!(index_at(&s, -1.0), None);
    }
}
