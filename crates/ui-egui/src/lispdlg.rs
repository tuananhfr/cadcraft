//! DCL dialogs of LISP routines (Master V2 WP3): while a routine waits in `start_dialog`, the
//! dialog it prepared is drawn here from its tiles (rows, columns, boxes, buttons, edit boxes,
//! lists, toggles, radio buttons, images, sliders) and what the user does goes back to the
//! routine through [`Session::lisp_dialog_event`], which runs the tile's action.
//!
//! Edit boxes report their text when they lose focus or on Enter (as AutoCAD does); a button
//! pressed while an edit box still holds typed text reports the text first, so OK's action reads
//! it with `get_tile`. Esc (through [`Session::cancel`]) and the window's × press the dialog's
//! Cancel button.

use std::collections::HashMap;

use cadcraft_engine::Session;
use cadcraft_engine::lisp::dcl::{self, Active, ImageOp, Tile};
use egui::{Color32, RichText, vec2};

use crate::CadApp;

/// Points per DCL character width and height.
const CHAR_W: f32 = 7.0;
const CHAR_H: f32 = 18.0;

/// Text typed in edit boxes and not reported yet, for the dialog with this id.
#[derive(Clone, Default)]
struct Edits {
    id: u64,
    typed: HashMap<String, String>,
    focused: bool,
}

fn edits_id() -> egui::Id {
    egui::Id::new("cc_lisp_dialog_edits")
}

/// An event for the routine: tile key, new value (`None` for a button), reason.
type Event = (String, Option<String>, i32);

struct Ui<'a> {
    d: &'a Active,
    edits: &'a mut Edits,
    events: Vec<Event>,
    /// Edit boxes whose typed text is to be reported before the other events.
    flush: Vec<Event>,
}

/// Draw the dialog a LISP routine waits on, if one does.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(d) = app.session.lisp_dialog().cloned() else { return };
    let mut edits: Edits = ctx.data(|m| m.get_temp(edits_id())).unwrap_or_default();
    if edits.id != d.id {
        edits = Edits { id: d.id, ..Edits::default() };
    }
    let mut ui_state = Ui { d: &d, edits: &mut edits, events: Vec::new(), flush: Vec::new() };
    let mut open = true;
    let title = d.root.attr("label").filter(|l| !l.is_empty()).unwrap_or(&d.name).to_string();
    egui::Window::new(title)
        .id(egui::Id::new(("cc_lisp_dialog", d.id)))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            ui.vertical(|ui| {
                for c in &d.root.children {
                    tile(&mut ui_state, ui, c);
                }
            });
        });
    let mut events = std::mem::take(&mut ui_state.flush);
    let clicked = !ui_state.events.is_empty();
    events.append(&mut ui_state.events);
    if clicked {
        // Text typed in edit boxes reaches the routine before the button that was pressed.
        for (key, text) in edits.typed.drain() {
            if !events.iter().any(|(k, _, _)| *k == key) {
                events.insert(0, (key, Some(text), dcl::REASON_EDIT_LOST_FOCUS));
            }
        }
    }
    ctx.data_mut(|m| m.insert_temp(edits_id(), edits));
    let session: &mut Session = &mut app.session;
    for (key, value, reason) in events {
        // An action may close the dialog (done_dialog): the events after it are dropped.
        if session.lisp_dialog().is_none_or(|now| now.id != d.id) {
            break;
        }
        session.lisp_dialog_event(&key, value.as_deref(), reason);
    }
    // The window's ×; Esc goes through the command line's cancel, which presses Cancel too.
    if !open && session.lisp_dialog().is_some_and(|now| now.id == d.id) {
        session.lisp_dialog_cancel();
    }
    ctx.request_repaint();
}

fn label_of(t: &Tile) -> String {
    let l = t.label();
    // The standard buttons speak the interface's language.
    match (t.key(), l) {
        (Some("accept"), "OK") => crate::tl!("OK").to_string(),
        (Some("cancel"), "Cancel") => crate::tl!("Cancel").to_string(),
        (Some("help"), "Help...") => crate::tl!("Help").to_string(),
        _ => l.replace('&', ""),
    }
}

fn width_pt(t: &Tile, attr: &str, default: f32) -> f32 {
    t.num(attr).map_or(default, |w| w as f32 * CHAR_W)
}

fn on(d: &Active, t: &Tile) -> bool {
    t.key().is_none_or(|k| !d.disabled.contains(k))
}

fn value<'a>(d: &'a Active, t: &Tile) -> &'a str {
    t.key().and_then(|k| d.values.get(k)).map_or("", String::as_str)
}

fn tile(st: &mut Ui<'_>, ui: &mut egui::Ui, t: &Tile) {
    let enabled = on(st.d, t);
    ui.add_enabled_ui(enabled, |ui| draw(st, ui, t));
}

fn children(st: &mut Ui<'_>, ui: &mut egui::Ui, t: &Tile, row: bool) {
    if row {
        ui.horizontal_top(|ui| {
            for c in &t.children {
                tile(st, ui, c);
            }
        });
    } else {
        ui.vertical(|ui| {
            for c in &t.children {
                tile(st, ui, c);
            }
        });
    }
}

fn draw(st: &mut Ui<'_>, ui: &mut egui::Ui, t: &Tile) {
    let key = t.key().unwrap_or("").to_string();
    match t.kind.as_str() {
        "row" | "radio_row" | "concatenation" => children(st, ui, t, true),
        "column" | "radio_column" | "paragraph" => children(st, ui, t, false),
        "boxed_row" | "boxed_column" | "boxed_radio_row" | "boxed_radio_column" => {
            let row = t.kind.ends_with("row");
            ui.group(|ui| {
                let l = label_of(t);
                if !l.is_empty() {
                    ui.label(RichText::new(l).strong());
                }
                children(st, ui, t, row);
            });
        }
        "text" | "text_part" => {
            let shown =
                if key.is_empty() { label_of(t) } else { st.d.values.get(&key).filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| label_of(t)) };
            if t.flag("is_error_tile") {
                if !shown.is_empty() {
                    ui.label(RichText::new(shown).color(crate::theme::Tokens::get().warn));
                }
            } else {
                ui.label(shown);
            }
        }
        "button" => {
            let w = width_pt(t, "width", 0.0).max(if t.flag("fixed_width") { 8.0 * CHAR_W } else { 0.0 });
            let mut b = egui::Button::new(label_of(t)).min_size(vec2(w, 0.0));
            if t.flag("is_default") {
                b = b.stroke(egui::Stroke::new(1.5, ui.visuals().selection.bg_fill));
            }
            if ui.add(b).clicked() {
                st.events.push((key, None, dcl::REASON_SELECTED));
            }
        }
        "edit_box" => {
            ui.horizontal(|ui| {
                let l = label_of(t);
                if !l.is_empty() {
                    ui.label(l);
                }
                let current = value(st.d, t).to_string();
                let mut text = st.edits.typed.get(&key).cloned().unwrap_or_else(|| current.clone());
                let w = width_pt(t, "edit_width", 10.0 * CHAR_W).max(4.0 * CHAR_W);
                let id = egui::Id::new(("cc_lisp_edit", st.d.id, key.as_str()));
                let mut edit = egui::TextEdit::singleline(&mut text).id(id).desired_width(w);
                if t.attr("password_char").is_some_and(|c| !c.is_empty()) {
                    edit = edit.password(true);
                }
                let r = ui.add(edit);
                if st.d.focus.as_deref() == Some(key.as_str()) && !st.edits.focused {
                    r.request_focus();
                    st.edits.focused = true;
                }
                if r.changed() {
                    st.edits.typed.insert(key.clone(), text.clone());
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if r.lost_focus() && (st.edits.typed.contains_key(&key) || enter) {
                    st.edits.typed.remove(&key);
                    st.flush.push((key.clone(), Some(text), if enter { dcl::REASON_SELECTED } else { dcl::REASON_EDIT_LOST_FOCUS }));
                    // Enter in an edit box that allows it presses the default button.
                    if enter
                        && t.flag("allow_accept")
                        && let Some(b) = st.d.root.walk().into_iter().find(|b| b.kind == "button" && b.flag("is_default")).and_then(|b| b.key())
                    {
                        st.events.push((b.to_string(), None, dcl::REASON_SELECTED));
                    }
                }
            });
        }
        "popup_list" => {
            ui.horizontal(|ui| {
                let l = label_of(t);
                if !l.is_empty() {
                    ui.label(l);
                }
                let items = st.d.lists.get(&key).cloned().unwrap_or_default();
                let sel = value(st.d, t).trim().parse::<usize>().ok();
                let shown = sel.and_then(|i| items.get(i)).cloned().unwrap_or_default();
                let w = width_pt(t, "edit_width", width_pt(t, "width", 12.0 * CHAR_W)).max(6.0 * CHAR_W);
                egui::ComboBox::from_id_salt(("cc_lisp_popup", st.d.id, key.as_str())).selected_text(shown).width(w).show_ui(ui, |ui| {
                    for (i, item) in items.iter().enumerate() {
                        if ui.selectable_label(sel == Some(i), item).clicked() && sel != Some(i) {
                            st.events.push((key.clone(), Some(i.to_string()), dcl::REASON_SELECTED));
                        }
                    }
                });
            });
        }
        "list_box" => {
            ui.vertical(|ui| {
                let l = label_of(t);
                if !l.is_empty() {
                    ui.label(l);
                }
                let items = st.d.lists.get(&key).cloned().unwrap_or_default();
                let multi = t.flag("multiple_select");
                let chosen: Vec<usize> = value(st.d, t).split_whitespace().filter_map(|v| v.parse().ok()).collect();
                let h = t.num("height").map_or(6.0 * CHAR_H, |h| h as f32 * CHAR_H * 0.8);
                let w = width_pt(t, "width", 24.0 * CHAR_W);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(w);
                    egui::ScrollArea::vertical().id_salt(("cc_lisp_list", st.d.id, key.as_str())).max_height(h).min_scrolled_height(h).show(
                        ui,
                        |ui| {
                            ui.set_min_width(w);
                            for (i, item) in items.iter().enumerate() {
                                let r = ui.selectable_label(chosen.contains(&i), item);
                                let double = r.double_clicked();
                                if r.clicked() || double {
                                    let v = if multi {
                                        let mut next = chosen.clone();
                                        if let Some(at) = next.iter().position(|&c| c == i) {
                                            next.remove(at);
                                        } else {
                                            next.push(i);
                                            next.sort_unstable();
                                        }
                                        next.iter().map(usize::to_string).collect::<Vec<_>>().join(" ")
                                    } else {
                                        i.to_string()
                                    };
                                    st.events.push((key.clone(), Some(v), if double { dcl::REASON_DOUBLE_CLICK } else { dcl::REASON_SELECTED }));
                                }
                            }
                        },
                    );
                });
            });
        }
        "toggle" => {
            let mut checked = value(st.d, t).trim() == "1";
            if ui.checkbox(&mut checked, label_of(t)).changed() {
                st.events.push((key, Some(if checked { "1" } else { "0" }.into()), dcl::REASON_SELECTED));
            }
        }
        "radio_button" => {
            let checked = value(st.d, t).trim() == "1";
            if ui.radio(checked, label_of(t)).clicked() && !checked {
                st.events.push((key, Some("1".into()), dcl::REASON_SELECTED));
            }
        }
        "slider" => {
            let lo = t.num("min_value").unwrap_or(0.0);
            let hi = t.num("max_value").unwrap_or(10000.0);
            let mut v = value(st.d, t).trim().parse::<f64>().unwrap_or(lo);
            let r = ui.add(egui::Slider::new(&mut v, lo.min(hi)..=hi.max(lo)).show_value(false));
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                st.events.push((key, Some(format!("{}", v.round())), dcl::REASON_SELECTED));
            } else if r.changed() {
                st.events.push((key, Some(format!("{}", v.round())), dcl::REASON_SLIDER_DRAGGING));
            }
        }
        "image" | "image_button" => {
            let w = width_pt(t, "width", 10.0 * CHAR_W);
            let h = t
                .num("height")
                .map(|h| h as f32 * CHAR_H * 0.8)
                .or_else(|| t.num("aspect_ratio").filter(|a| *a > 0.0).map(|a| w * a as f32))
                .unwrap_or(w);
            let sense = if t.kind == "image_button" { egui::Sense::click() } else { egui::Sense::hover() };
            let (rect, r) = ui.allocate_exact_size(vec2(w, h), sense);
            let p = ui.painter_at(rect);
            let bg = t.num("color").map_or(Color32::BLACK, |c| aci(c as i32, ui));
            p.rect_filled(rect, 0.0, bg);
            // The routine draws in pixels of `dimx_tile` × `dimy_tile`.
            let px = (dcl::PX_PER_CHAR_X as f32, dcl::PX_PER_CHAR_Y as f32);
            let sx = rect.width() / (t.num("width").unwrap_or(10.0) as f32 * px.0).max(1.0);
            let sy = rect.height() / (t.num("height").unwrap_or(1.0) as f32 * px.1).max(1.0);
            let at = |x: i32, y: i32| rect.min + vec2(x as f32 * sx, y as f32 * sy);
            for op in st.d.images.get(&key).map(Vec::as_slice).unwrap_or_default() {
                match op {
                    ImageOp::Fill { x, y, w, h, color } => {
                        p.rect_filled(egui::Rect::from_min_max(at(*x, *y), at(x + w, y + h)), 0.0, aci(*color, ui));
                    }
                    ImageOp::Vector { x1, y1, x2, y2, color } => {
                        p.line_segment([at(*x1, *y1), at(*x2, *y2)], egui::Stroke::new(1.0, aci(*color, ui)));
                    }
                    ImageOp::Slide { x, y, w, h, name } => {
                        let r = egui::Rect::from_min_max(at(*x, *y), at(x + w, y + h));
                        p.text(r.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(10.0), Color32::GRAY);
                    }
                }
            }
            if r.clicked() {
                st.events.push((key, None, dcl::REASON_SELECTED));
            }
        }
        "spacer" => {
            let w = width_pt(t, "width", CHAR_W);
            let h = t.num("height").map_or(CHAR_H * 0.5, |h| h as f32 * CHAR_H * 0.5);
            ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
        }
        // `dialog` inside a dialog, or a kind the parser knows but nothing draws: its children.
        _ => children(st, ui, t, false),
    }
}

/// A DCL colour: an ACI number, or -2 (dialog background), -15 (dialog face), -16 (foreground).
fn aci(c: i32, ui: &egui::Ui) -> Color32 {
    match c {
        -2 | -15 => ui.visuals().panel_fill,
        -16 => ui.visuals().text_color(),
        -18 => ui.visuals().selection.bg_fill,
        0..=255 => {
            let rgb = cadcraft_color::aci_rgb(c as u8);
            Color32::from_rgb(rgb.0, rgb.1, rgb.2)
        }
        _ => Color32::BLACK,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DCL: &str = r#"
t : dialog { label = "Thử"; initial_focus = "a";
  : boxed_column { label = "Nhóm";
    : edit_box { key = "a"; label = "A"; edit_width = 6; allow_accept = true; }
    : popup_list { key = "p"; list = "x\ny"; }
    : list_box { key = "l"; height = 4; multiple_select = true; }
    : toggle { key = "g"; label = "G"; }
    : slider { key = "s"; min_value = 0; max_value = 10; }
  }
  : boxed_radio_row { key = "r"; : radio_button { key = "r1"; label = "1"; value = "1"; } : radio_button { key = "r2"; label = "2"; } }
  : image_button { key = "img"; width = 10; height = 3; color = 1; }
  ok_cancel_help_errtile;
}
"#;

    fn frame(app: &mut CadApp, ctx: &egui::Context) {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0))), ..Default::default() };
        ctx.run_ui(raw, |ui| show(app, ui.ctx())).textures_delta.clear();
    }

    fn open(app: &mut CadApp, file: &str, name: &str) {
        let code = format!("(progn (new_dialog \"{name}\" (load_dialog \"{}\")) (setq st (start_dialog)))", file.replace('\\', "/"));
        app.session.cmdline(&code).unwrap();
    }

    #[test]
    fn draws_the_routines_dialog_until_it_closes() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let ctx = egui::Context::default();
        app.session.lisp_keep_dcl_file("t.dcl", DCL).unwrap();
        open(&mut app, "t", "t");
        let id = app.session.lisp_dialog().map(|d| d.id).unwrap();
        frame(&mut app, &ctx);
        frame(&mut app, &ctx);
        assert!(ctx.memory(|m| m.focused()) == Some(egui::Id::new(("cc_lisp_edit", id, "a"))), "initial_focus");
        // Esc at the command line presses Cancel.
        app.session.cancel();
        assert!(app.session.lisp_dialog().is_none());
        assert_eq!(cadcraft_engine::lisp::value::to_text(&app.session.lisp_var("ST"), true), "0");
        frame(&mut app, &ctx);
    }

    #[test]
    fn colours_follow_the_aci_palette() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(aci(1, ui), Color32::from_rgb(255, 0, 0));
            assert_eq!(aci(7, ui), Color32::from_rgb(255, 255, 255));
            assert_eq!(aci(-15, ui), ui.visuals().panel_fill);
        })
        .textures_delta
        .clear();
    }

    /// Every dialog of a folder of real `.dcl` files draws:
    /// `UBOTCAD_DCL_CORPUS=<folder> cargo test -p cadcraft-ui-egui --lib lisp_dialog_corpus -- --ignored`.
    #[test]
    #[ignore]
    fn lisp_dialog_corpus() {
        let Ok(dir) = std::env::var("UBOTCAD_DCL_CORPUS") else { return };
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        let ctx = egui::Context::default();
        let mut shown = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dcl")) {
                continue;
            }
            let bytes = std::fs::read(&p).unwrap();
            let text = String::from_utf8(bytes.clone()).unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect());
            let file = cadcraft_engine::lisp::dcl::parse(&text).unwrap();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            app.session.lisp_keep_dcl_file(&name, &text).unwrap();
            for dialog in &file.dialogs {
                open(&mut app, &name, dialog);
                assert!(app.session.lisp_dialog().is_some(), "{name} {dialog}");
                frame(&mut app, &ctx);
                frame(&mut app, &ctx);
                app.session.cancel();
                assert!(app.session.lisp_dialog().is_none(), "{name} {dialog}");
                shown += 1;
            }
        }
        println!("{shown} dialogs drawn");
        assert!(shown > 0);
    }
}
