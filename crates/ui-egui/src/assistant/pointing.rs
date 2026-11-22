//! What the user points the AI at from the "Trợ lý AI" panel: the points and regions AIPICK picked
//! on the drawing in view and that drawing's selection, shown as chips above the input.

use cadcraft_engine::doc::{Handle, Space};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::{AiPick, Input};
use egui::{Margin, RichText};
use serde_json::json;

use super::panel::State;
use crate::CadApp;
use crate::docking::Panel;

pub mod payload;

/// One message points at most this many points and as many regions.
const MAX_EACH: usize = 10;

/// The panel's chips: picks belonging to one tab, and whether the selection chip shows.
pub struct Pointing {
    pub items: Vec<AiPick>,
    pub selection_on: bool,
    /// The tab (`DocState::uid`) the items were picked on.
    tab: Option<u64>,
    /// The selection when its chip was removed: a different selection brings the chip back.
    dismissed: Vec<Handle>,
}

impl Default for Pointing {
    fn default() -> Self {
        Pointing { items: Vec::new(), selection_on: true, tab: None, dismissed: Vec::new() }
    }
}

impl Pointing {
    /// The tab the items belong to.
    pub fn tab(&self) -> Option<u64> {
        self.tab
    }

    /// The 1-based number of item `i` among the items of its kind, as its chip and pin show it.
    pub fn number(&self, i: usize) -> usize {
        let Some(item) = self.items.get(i) else { return 0 };
        let same = |other: &AiPick| std::mem::discriminant(other) == std::mem::discriminant(item);
        self.items[..i].iter().filter(|other| same(other)).count() + 1
    }

    fn count(&self, kind: &AiPick) -> usize {
        self.items.iter().filter(|item| std::mem::discriminant(*item) == std::mem::discriminant(kind)).count()
    }
}

/// Makes the chips the tab in view's. Chips of another tab are dropped, since their coordinates
/// mean nothing in this drawing.
fn follow(state: &mut State, tab: Option<u64>) {
    if state.pointing.tab != tab {
        if !state.pointing.items.is_empty() {
            state.pointing.items.clear();
            state.notify(crate::tl!("Đã bỏ các chỉ trỏ của bản vẽ trước"));
        }
        state.pointing.tab = tab;
    }
}

/// Adds picks as chips, up to [`MAX_EACH`] of each kind.
fn add(state: &mut State, picks: Vec<AiPick>) {
    let mut dropped = false;
    for pick in picks {
        if state.pointing.count(&pick) < MAX_EACH {
            state.pointing.items.push(pick);
        } else {
            dropped = true;
        }
    }
    if dropped {
        state.notify(crate::tl!("Mỗi tin nhắn chỉ trỏ tối đa 10 điểm và 10 vùng."));
    }
}

/// Every frame the panel shows: take AIPICK's new picks into chips of the tab in view.
pub(super) fn resume(app: &mut CadApp) {
    let tab = app.session.state().ok().map(|st| st.uid);
    let picks = app.session.take_ai_picks();
    let state = &mut app.assistant;
    follow(state, tab);
    if tab.is_some() {
        add(state, picks);
    }
    let selection = app.session.state().map(|st| st.selection.as_slice()).unwrap_or_default();
    if !app.assistant.pointing.selection_on && selection != app.assistant.pointing.dismissed.as_slice() {
        app.assistant.pointing.selection_on = true;
    }
}

/// The canvas menu's "Hỏi Trợ lý AI về chỗ này": the right-clicked point `at` becomes a chip (the
/// selection chip already covers the selected objects), and the panel opens with the input focused.
pub fn ask_about(app: &mut CadApp, at: Option<Vec2>) {
    let tab = app.session.state().ok().map(|st| st.uid);
    let state = &mut app.assistant;
    follow(state, tab);
    if tab.is_some()
        && let Some(point) = at
    {
        add(state, vec![AiPick::Point(point)]);
    }
    state.focus_input = true;
    if !crate::docking::showing(&app.ui.docking.layout, Panel::Assistant)
        && let Err(error) = crate::docking::command(app, false, &json!({"operation": "open", "panel": Panel::Assistant.id()}))
    {
        app.set_status(error);
    }
}

/// The buttons that start AIPICK and the chips, one row above the input.
pub(super) fn row(ui: &mut egui::Ui, app: &mut CadApp, state: &mut State) {
    let Ok(st) = app.session.state() else { return };
    let in_model = st.space == Space::Model;
    let selected = st.selection.len();
    let mut pick = None;
    let mut remove = None;
    let mut hide_selection = false;
    ui.horizontal_wrapped(|ui| {
        for (label, keyword) in [(crate::tl!("Chỉ điểm"), "Point"), (crate::tl!("Chỉ vùng"), "Region")] {
            if ui.add_enabled(in_model, egui::Button::new(label)).on_disabled_hover_text(crate::tl!("Chuyển sang Model để chỉ cho AI")).clicked()
            {
                pick = Some(keyword);
            }
        }
        for (i, item) in state.pointing.items.iter().enumerate() {
            let n = state.pointing.number(i);
            let text = match item {
                AiPick::Point(_) => crate::tf!("Điểm {n}", n = n),
                AiPick::Region(..) => crate::tf!("Vùng {n}", n = n),
            };
            if ui.push_id(i, |ui| chip(ui, &text)).inner {
                remove = Some(i);
            }
        }
        if selected > 0 && state.pointing.selection_on && chip(ui, &crate::tf!("Đã chọn {n} đối tượng", n = selected)) {
            hide_selection = true;
        }
    });
    if let Some(i) = remove {
        state.pointing.items.remove(i);
    }
    if hide_selection {
        state.pointing.selection_on = false;
        state.pointing.dismissed = app.session.selection();
    }
    if let Some(keyword) = pick {
        start(app, keyword);
    }
}

/// A chip and its ×; true when × was clicked.
fn chip(ui: &mut egui::Ui, text: &str) -> bool {
    let t = crate::theme::Tokens::get();
    egui::Frame::NONE
        .fill(t.control)
        .corner_radius(9.0)
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).small().color(t.text));
                ui.small_button("×").on_hover_text(crate::tl!("Remove")).clicked()
            })
            .inner
        })
        .inner
}

/// Runs AIPICK in `keyword`'s mode; the panel stays open while the user picks on the canvas.
fn start(app: &mut CadApp, keyword: &str) {
    app.start("aipick");
    if app.session.running.as_ref().is_some_and(|running| running.id == "aipick")
        && let Err(error) = app.session.input(Input::Keyword(keyword.into()))
    {
        app.session.echo(error.to_string());
    }
}
