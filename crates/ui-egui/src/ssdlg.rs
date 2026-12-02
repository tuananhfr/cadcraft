//! SS (TK.dll): its dialog (frmMain), once for each schedule row selected. Tab "Sửa" has the
//! row's fields, filled from the row when one row was selected (the lengths its shape does not
//! have greyed out); with several rows the boxes start empty and keep what was typed, and only
//! the boxes filled change a row. Tab "Cài đặt" has the lap (× Ø) and the bar length. Space (or
//! "Chèn") writes the row, Esc leaves it as it is; Enter in a box works out `2000+350`.
//!
//! TK.dll's help window (SUSCONS' contacts) is left out.

use crate::popup::Centered as _;
use cadcraft_doc::Handle;
use cadcraft_engine::cmd::netlpc::tk;
use egui::vec2;

use crate::CadApp;

#[derive(Clone, Debug, Default)]
pub struct Form {
    /// The row the dialog shows.
    pub current: Option<Handle>,
    /// Rows the selection had (one: the dialog is filled from it).
    pub total: usize,
    pub fields: tk::SsFields,
    /// Which of L1, L2, L3 can be typed.
    pub lengths: [bool; 3],
    pub lap: String,
    pub module: String,
    pub settings_tab: bool,
}

/// `2000+350` → `2350` (TK.dll's numpad calculator); anything else is left as typed.
pub fn calc(text: &str) -> Option<String> {
    let t = text.trim();
    let (i, op) = t.char_indices().skip(1).find(|(_, c)| matches!(c, '+' | '-' | '*' | '/'))?;
    let a: f64 = t[..i].trim().parse().ok()?;
    let b: f64 = t[i + 1..].trim().parse().ok()?;
    let a = a.round_ties_even();
    let b = b.round_ties_even();
    let v = match op {
        '+' => a + b,
        '-' => a - b,
        '*' => a * b,
        _ if b != 0.0 => a / b,
        _ => return None,
    };
    Some(cadcraft_engine::cmd::netlpc::number_text(v))
}

/// The next row's turn: fill the dialog from it when it is the only one.
fn next(app: &mut CadApp, h: Handle) {
    let queue = app.session.netlpc.tk.ss_queue.len();
    let f = &mut app.ss;
    if f.current.is_none() {
        f.total = queue;
        let st = &app.session.netlpc.tk.settings;
        (f.lap, f.module) = (st.lap.to_string(), st.module.to_string());
    }
    f.current = Some(h);
    f.lengths = [true; 3];
    if f.total == 1
        && let Some((block, fields)) = tk::ss_read(&app.session, h)
    {
        f.fields = fields;
        f.lengths = tk::ss_lengths(&block);
    }
}

/// Write the dialog into the row shown, and go on to the next.
pub fn commit(app: &mut CadApp) {
    let Some(h) = app.ss.current else { return };
    let f = &app.ss.fields;
    let on = app.ss.lengths;
    let len = |i: usize, v: &String| if on[i] { v.clone() } else { String::new() };
    let p = serde_json::json!({
        "handles": [h.hex()], "sh": f.sh, "sl": f.sl, "fi": f.fi, "l1": len(0, &f.l1), "l2": len(1, &f.l2), "l3": len(2, &f.l3),
        "slck": f.slck, "lap": app.ss.lap, "module": app.ss.module,
    });
    if let Err(e) = app.run("ss", p) {
        app.session.echo(e);
    }
    skip(app);
}

/// Leave the row shown as it is (Esc).
pub fn skip(app: &mut CadApp) {
    let q = &mut app.session.netlpc.tk.ss_queue;
    if !q.is_empty() {
        q.remove(0);
    }
    if q.is_empty() {
        app.ss = Form::default();
    }
}

/// Every frame: the dialog while rows wait for it.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(&h) = app.session.netlpc.tk.ss_queue.first() else {
        if app.ss.current.is_some() {
            app.ss = Form::default();
        }
        return;
    };
    if app.ss.current != Some(h) {
        next(app, h);
    }
    // Space writes the row (it never goes into a box, as in TK.dll); Esc leaves it.
    let (space, esc, enter) = ctx.input_mut(|i| {
        let space = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Space, pressed: true, .. }));
        i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == " "));
        (space, i.consume_key(egui::Modifiers::NONE, egui::Key::Escape), i.key_pressed(egui::Key::Enter))
    });
    let mut ok = space;
    let mut cancel = esc;
    let title = if app.ss.total > 1 {
        let n = app.ss.total - app.session.netlpc.tk.ss_queue.len() + 1;
        let total = app.ss.total;
        crate::tf!("SS ({n}/{total})", n = n, total = total)
    } else {
        crate::tl!("SS").to_string()
    };
    egui::Window::new(title).id(egui::Id::new("cadcraft-ss")).collapsible(false).resizable(false).centered(ctx).show(ctx, |ui| {
        let f = &mut app.ss;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut f.settings_tab, false, crate::tl!("Sửa"));
            ui.selectable_value(&mut f.settings_tab, true, crate::tl!("Cài đặt"));
        });
        ui.separator();
        if f.settings_tab {
            egui::Grid::new("ss-settings").num_columns(3).show(ui, |ui| {
                ui.label(crate::tl!("Nối:"));
                let w = crate::fit::edit(ui, "", ["00"], 24.0);
                ui.add(egui::TextEdit::singleline(&mut f.lap).char_limit(2).desired_width(w).min_size(egui::vec2(w, 0.0)));
                ui.label(crate::tl!("d"));
                ui.end_row();
                ui.label(crate::tl!("Module thanh thép:"));
                let w = crate::fit::edit(ui, "", ["000000", f.module.as_str()], 50.0);
                ui.add(egui::TextEdit::singleline(&mut f.module).char_limit(6).desired_width(w).min_size(egui::vec2(w, 0.0)));
                ui.label(crate::tl!("mm"));
                ui.end_row();
            });
        } else {
            let on = f.lengths;
            let fl = &f.fields;
            let w = crate::fit::edit(ui, "", [&fl.sh, &fl.sl, &fl.fi, &fl.l1, &fl.l2, &fl.l3, &fl.slck].map(String::as_str), 76.0);
            egui::Grid::new("ss-fields").num_columns(2).spacing(vec2(6.0, 3.0)).show(ui, |ui| {
                let fl = &mut f.fields;
                let rows: [(&str, &mut String, bool, usize); 7] = [
                    ("SH", &mut fl.sh, true, 2),
                    ("SL", &mut fl.sl, true, 0),
                    ("FI", &mut fl.fi, true, 2),
                    ("L1", &mut fl.l1, on[0], 0),
                    ("L2", &mut fl.l2, on[1], 0),
                    ("L3", &mut fl.l3, on[2], 0),
                    ("SLCK", &mut fl.slck, true, 0),
                ];
                for (i, (label, text, enabled, max)) in rows.into_iter().enumerate() {
                    ui.label(label);
                    let mut edit = egui::TextEdit::singleline(text).desired_width(w).min_size(egui::vec2(w, 0.0)).horizontal_align(egui::Align::Max);
                    if max > 0 {
                        edit = edit.char_limit(max);
                    }
                    let r = ui.add_enabled(enabled, edit);
                    if i == 0 && r.ctx.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    if enter
                        && (r.has_focus() || r.lost_focus())
                        && let Some(v) = calc(text)
                    {
                        *text = v;
                        r.request_focus();
                    }
                    ui.end_row();
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ok |= ui.button(crate::tl!("Chèn")).clicked();
            cancel |= ui.button(crate::tl!("Bỏ qua")).clicked();
        });
    });
    if ok {
        commit(app);
    } else if cancel {
        skip(app);
    }
}
