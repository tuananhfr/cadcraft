//! The "Bản nháp AI" panel (AI Draft v2, pi-core's ADR-V3-02 §2) at the right of the drawing while
//! the tab in view holds a draft whose turn ended: the counts per kind of object, the changes with a
//! check box each (and one per kind), all on; Trước / Sau; "Áp dụng phần đã chọn" and Từ chối.
//!
//! A row's click selects its object (the tab's own selection, so the canvas and the row agree; a
//! selection made on the canvas lights the rows of the objects it holds) and zooms to it; a removed
//! object has nothing to select, so its row stays lit and the view zooms to its ghost. Checking a
//! change checks what it needs; unchecking one unchecks what needs it
//! ([`cadcraft_engine::live_draft::scope`]); the panel says so.

use std::collections::{BTreeMap, BTreeSet};

use cadcraft_engine::doc::Handle;
use cadcraft_engine::live_draft::scope::{Mark, Scope};
use egui::{Rect, RichText, Sense, Stroke, vec2};
use serde_json::json;

use super::{APPLY_SELECTED, BEFORE, PANEL, PartApplied, REJECT};
use crate::theme::Tokens;
use crate::{AiTurn, CadApp};

/// Rows a kind lists at most; the counts and the check boxes cover them all.
const MAX_ROWS: usize = 300;

/// A draft as the panel keys it: its tab and its run.
pub type Key = (u64, String);

/// The key of `turn`'s draft.
pub fn key_of(turn: &AiTurn) -> Option<Key> {
    turn.draft.as_ref().map(|draft| (turn.uid, draft.turn.clone()))
}

/// What the panel remembers between frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Drafts whose panel the person closed (the bar's "Chi tiết" opens it again).
    closed: BTreeSet<Key>,
    /// What the dependency closure checked or unchecked besides the last change of a check box.
    pub note: Option<(Key, String)>,
    /// A removed object's row the person clicked: it has nothing to select, so the row stays lit.
    pub focus: Option<(u64, Handle)>,
}

impl State {
    pub fn is_open(&self, key: &Key) -> bool {
        !self.closed.contains(key)
    }

    pub fn set_open(&mut self, key: Key, open: bool) {
        if open {
            self.closed.remove(&key);
        } else {
            self.closed.insert(key);
        }
    }
}

/// Whether the row of `h` is lit in the tab in view: its object is selected (on the canvas or by
/// the row), or it is the removed object whose row was clicked.
pub fn lit(app: &CadApp, h: Handle) -> bool {
    let Ok(st) = app.session.state() else { return false };
    // A selection made since replaces the removed row's light.
    st.selection.contains(&h) || (st.selection.is_empty() && app.ai_draft_panel.focus == Some((st.uid, h)))
}

/// The sign and colour of `mark`, on the canvas and in the panel.
pub fn mark_color(mark: Mark, t: &Tokens) -> egui::Color32 {
    match mark {
        Mark::Added => t.draft_added,
        Mark::Changed => t.draft_changed,
        Mark::Removed => t.draft_removed,
    }
}

/// What `mark` means, in words (the legend).
pub fn mark_words(mark: Mark) -> &'static str {
    match mark {
        Mark::Added => crate::tl!("Thêm mới (nét liền)"),
        Mark::Changed => crate::tl!("Đã sửa (nét đứt)"),
        Mark::Removed => crate::tl!("Đã xoá (bóng mờ nét đứt)"),
    }
}

/// The badge of `mark`: its sign on its colour, readable in both themes.
pub fn badge(ui: &mut egui::Ui, mark: Mark) {
    let t = Tokens::get();
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, mark_color(mark, &t));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, mark.symbol(), egui::FontId::monospace(12.0), egui::Color32::BLACK);
}

/// The legend: each mark's badge and its meaning.
pub fn legend_body(ui: &mut egui::Ui) {
    for mark in Mark::ALL {
        ui.horizontal(|ui| {
            badge(ui, mark);
            ui.label(mark_words(mark));
        });
    }
}

/// One kind of object in the panel: its noun, its changes in the items' order.
struct Kind {
    noun: String,
    items: Vec<(Handle, Mark)>,
}

fn kinds(scope: &Scope) -> Vec<Kind> {
    let mut by: BTreeMap<String, Vec<(Handle, Mark)>> = BTreeMap::new();
    for item in &scope.items {
        by.entry(crate::i18n::t(item.kind).to_string()).or_default().push((item.handle, item.mark));
    }
    by.into_iter().map(|(noun, items)| Kind { noun, items }).collect()
}

/// What the person did in the panel this frame.
enum Action {
    /// Check (`true`) or uncheck these changes.
    Check(Vec<Handle>, bool),
    /// Select the object and zoom to it.
    Show(Handle, Mark),
    Before(bool),
    Run(&'static str),
}

/// The changes a check box moves besides `asked`: what they need when checked, what needs them
/// when unchecked; only those whose state changes.
fn spread(scope: &Scope, left_out: &BTreeSet<Handle>, asked: &[Handle], on: bool) -> (BTreeSet<Handle>, usize) {
    let mut all: BTreeSet<Handle> = asked.iter().copied().collect();
    for h in asked {
        all.extend(if on { scope.needs(*h) } else { scope.needed_by(*h) });
    }
    let asked: BTreeSet<Handle> = asked.iter().copied().collect();
    let moved = all.iter().filter(|h| !asked.contains(h) && left_out.contains(h) == on).count();
    (all, moved)
}

/// The panel's contents for the tab in view's draft; runs what the person pressed.
pub fn body(ui: &mut egui::Ui, app: &mut CadApp) {
    let Some(uid) = app.session.state().ok().map(|st| st.uid) else { return };
    let Some(index) = app.pending_draft(uid, true) else { return };
    let Some(scope) = app.ai_draft_scope(index) else { return };
    let Some(key) = app.ai_turns.get(index).and_then(key_of) else { return };
    let left_out = app.ai_turns.get(index).and_then(|turn| turn.draft.as_ref()).map(|draft| draft.left_out.clone()).unwrap_or_default();
    let before = app.draft_before_shown(uid);
    let t = Tokens::get();
    let mut action = None;

    let count = |mark: Mark| scope.items.iter().filter(|item| item.mark == mark).count();
    let (added, changed, erased) = (count(Mark::Added), count(Mark::Changed), count(Mark::Removed));
    ui.label(
        RichText::new(crate::tf!("Thêm {added} · Sửa {changed} · Xoá {erased}", added = added, changed = changed, erased = erased)).color(t.text_dim),
    );
    ui.horizontal(|ui| {
        if ui.selectable_label(before, crate::tl!("Trước")).on_hover_text(crate::tl!("Xem bản vẽ như trước bản nháp; không sửa được.")).clicked()
            && !before
        {
            action = Some(Action::Before(true));
        }
        if ui.selectable_label(!before, crate::tl!("Sau")).on_hover_text(crate::tl!("Xem bản vẽ như hiện tại, có bản nháp.")).clicked() && before
        {
            action = Some(Action::Before(false));
        }
    });
    if before {
        ui.add(egui::Label::new(RichText::new(crate::tl!("Đang xem Trước: bản vẽ không sửa được cho đến khi chọn Sau.")).color(t.warn)).wrap());
    }
    ui.separator();
    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
        for kind in kinds(&scope) {
            let kept = kind.items.iter().filter(|(h, _)| !left_out.contains(h)).count();
            let mut on = kept > 0;
            let signs: Vec<String> = Mark::ALL
                .iter()
                .filter_map(|mark| {
                    let n = kind.items.iter().filter(|(_, m)| m == mark).count();
                    (n > 0).then(|| format!("{}{n}", mark.symbol()))
                })
                .collect();
            let head = format!("{} ({}) {}", kind.noun, kind.items.len(), signs.join(" "));
            ui.push_id(&kind.noun, |ui| {
                let box_ = egui::Checkbox::new(&mut on, head).indeterminate(kept > 0 && kept < kind.items.len());
                if ui.add(box_).changed() {
                    action = Some(Action::Check(kind.items.iter().map(|(h, _)| *h).collect(), on));
                }
                ui.indent("rows", |ui| {
                    for (h, mark) in kind.items.iter().take(MAX_ROWS) {
                        ui.horizontal(|ui| {
                            let mut keep = !left_out.contains(h);
                            if ui.checkbox(&mut keep, "").on_hover_text(crate::tl!("Giữ thay đổi này khi áp dụng phần đã chọn.")).changed()
                            {
                                action = Some(Action::Check(vec![*h], keep));
                            }
                            badge(ui, *mark);
                            let shown = lit(app, *h);
                            let label = format!("{} {}", kind.noun, h.hex());
                            if ui.selectable_label(shown, label).clicked() {
                                action = Some(Action::Show(*h, *mark));
                            }
                        });
                    }
                    if kind.items.len() > MAX_ROWS {
                        ui.label(RichText::new(crate::tf!("… và {n} thay đổi nữa", n = kind.items.len() - MAX_ROWS)).color(t.text_dim));
                    }
                });
            });
        }
    });
    if let Some((_, note)) = app.ai_draft_panel.note.as_ref().filter(|(k, _)| *k == key) {
        ui.add(egui::Label::new(RichText::new(note.as_str()).color(t.warn)).wrap());
    }
    ui.separator();
    let kept = scope.len() - left_out.iter().filter(|h| scope.item(**h).is_some()).count();
    ui.label(RichText::new(crate::tf!("Giữ {kept}/{all} thay đổi", kept = kept, all = scope.len())).color(t.text_dim));
    ui.horizontal(|ui| {
        let apply = egui::Button::new(crate::tl!("Áp dụng phần đã chọn"));
        if ui.add(apply).on_hover_text(crate::tl!("Giữ các thay đổi đã chọn, hoàn lại phần còn lại thành một bước hoàn tác.")).clicked()
        {
            action = Some(Action::Run(APPLY_SELECTED));
        }
        if ui.button(crate::tl!("Từ chối")).on_hover_text(crate::tl!("Bỏ các thay đổi của AI trong lượt này; các sửa của bạn vẫn giữ.")).clicked()
        {
            action = Some(Action::Run(REJECT));
        }
    });
    let Some(action) = action else { return };
    let tab = uid.to_string();
    match action {
        Action::Check(asked, on) => {
            let (moved, extra) = spread(&scope, &left_out, &asked, on);
            if let Some(draft) = app.ai_turns.get_mut(index).and_then(|turn| turn.draft.as_mut()) {
                for h in moved {
                    if on {
                        draft.left_out.remove(&h);
                    } else {
                        draft.left_out.insert(h);
                    }
                }
            }
            app.ai_draft_panel.note = (extra > 0).then(|| {
                let note = if on {
                    crate::tf!("Giữ thêm {n} thay đổi mà phần đã chọn cần (kích thước, mặt cắt gắn với hình).", n = extra)
                } else {
                    crate::tf!("Bỏ thêm {n} thay đổi gắn với phần đã bỏ.", n = extra)
                };
                (key.clone(), note)
            });
        }
        Action::Show(h, mark) => show_object(app, index, uid, h, mark),
        Action::Before(on) => {
            if let Err(error) = app.run(BEFORE, json!({"tab": tab, "on": on})) {
                app.set_status(crate::i18n::echo(&error).into_owned());
            }
        }
        Action::Run(id) => {
            if let Err(error) = app.run(id, json!({"tab": tab})) {
                app.set_status(crate::i18n::echo(&error).into_owned());
            }
        }
    }
}

/// A row's click: select the object (one there is) and zoom to it, or to a removed one's ghost.
fn show_object(app: &mut CadApp, index: usize, uid: u64, h: Handle, mark: Mark) {
    let present = app.session.state().is_ok_and(|st| st.uid == uid && st.doc.entity(h).is_some());
    let result = if mark != Mark::Removed && present {
        app.ai_draft_panel.focus = None;
        app.run("drawing.goto", json!({"handles": [h.hex()]})).map(drop)
    } else {
        app.ai_draft_panel.focus = Some((uid, h));
        let ghost = app.ai_turns.get(index).and_then(|turn| turn.ledger.before().get(&h).cloned());
        let _ = app.run("select", json!({"clear": true}));
        crate::canvas::ai_highlight::view_on_tab(app, uid, |doc| match &ghost {
            Some(e) => cadcraft_doc::entity_bounds(doc, e, 0),
            None => cadcraft_geom::Bounds2::EMPTY,
        })
    };
    if let Err(error) = result {
        app.set_status(crate::i18n::echo(&error).into_owned());
    }
}

/// The status line after "Áp dụng phần đã chọn": what was kept, what was taken back, and what the
/// closure kept besides.
pub fn applied_message(done: &PartApplied) -> String {
    let kept = done.decided.applied.map(|a| a.added + a.changed + a.removed).unwrap_or_else(|| done.decided.report.count());
    let mut text = crate::tf!("Đã áp dụng một phần bản nháp AI: giữ {kept}, hoàn lại {reverted}.", kept = kept, reverted = done.reverted);
    if !done.closure.is_empty() {
        text.push(' ');
        text.push_str(&crate::tf!("Kèm theo {n} thay đổi liên quan.", n = done.closure.len()));
    }
    text
}

/// The panel at the right of the drawing, while the tab in view holds a draft whose turn ended and
/// the person has not closed its panel.
pub fn show(app: &mut CadApp, ctx: &egui::Context, rect: Rect) {
    let Some(uid) = app.session.state().ok().map(|st| st.uid) else { return };
    let Some(index) = app.pending_draft(uid, true) else { return };
    let Some(key) = app.ai_turns.get(index).and_then(key_of) else { return };
    if !app.ai_draft_panel.is_open(&key) {
        return;
    }
    let t = Tokens::get();
    let mut close = false;
    // Under the ViewCube and its coordinate-system menu, when they are shown.
    let top = if app.ui.show_viewcube { crate::viewcube::Layout::new(rect).pill.bottom() + 8.0 } else { rect.top() + 8.0 };
    let at = egui::pos2(rect.right() - 8.0, top);
    egui::Area::new(egui::Id::new("cc_ai_draft_panel")).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(at).show(ctx, |ui| {
        egui::Frame::new().fill(t.panel).stroke(Stroke::new(1.0, t.ai_highlight)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
            ui.set_width(300.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::tl!("Bản nháp AI")).strong().color(t.ai_highlight));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").on_hover_text(crate::tl!("Đóng bảng; nút Chi tiết trên thanh bản nháp mở lại.")).clicked()
                    {
                        close = true;
                    }
                });
            });
            body(ui, app);
        });
    });
    if close {
        let _ = app.run(PANEL, json!({"tab": uid.to_string(), "open": false}));
    }
}
