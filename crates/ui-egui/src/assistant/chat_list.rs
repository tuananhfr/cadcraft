//! The user's chats (the same list as pi-core's web app), newest first, with a search box on top.
//! A right-click on a chat renames or deletes it.

use std::time::Duration;

use egui::{Align, Key, Layout, RichText};

use super::AssistantHost;
use super::model::{ChatSummary, SearchHit};

/// pi-core is asked once typing has paused this long.
const SEARCH_IDLE_MS: f64 = 400.0;
/// pi-core's longest chat title.
const MAX_TITLE_CHARS: usize = 120;

/// What the list keeps between frames.
#[derive(Default)]
pub(super) struct ListState {
    query: String,
    /// The query last sent to pi-core.
    searched: Option<String>,
    /// When the query last changed (ms).
    edited_at: f64,
    /// The chat being renamed, and its name as typed.
    renaming: Option<(String, String)>,
    /// The chat whose deletion waits for the user's answer.
    deleting: Option<String>,
}

/// A chat's name, or a stand-in until pi-core names it.
pub(super) fn title(chat: &ChatSummary) -> &str {
    if chat.title.trim().is_empty() { crate::tl!("Chat chưa đặt tên") } else { chat.title.as_str() }
}

/// `YYYY-MM-DD HH:MM` of an RFC 3339 time, as pi-core sent it.
fn short_time(updated: &str) -> String {
    match (updated.get(..10), updated.get(11..16)) {
        (Some(day), Some(time)) => format!("{day} {time}"),
        _ => updated.chars().take(16).collect(),
    }
}

/// The chats whose title holds `query`, then the other chats pi-core found; each with its snippet when pi-core found it.
fn rows(chats: &[ChatSummary], query: &str, hits: Option<&[SearchHit]>) -> Vec<(ChatSummary, Option<String>)> {
    let needle = query.trim().to_lowercase();
    let snippet = |id: &str| hits.and_then(|hits| hits.iter().find(|hit| hit.id == id)).map(|hit| hit.snippet.clone());
    let mut rows: Vec<(ChatSummary, Option<String>)> =
        chats.iter().filter(|chat| title(chat).to_lowercase().contains(&needle)).map(|chat| (chat.clone(), snippet(&chat.id))).collect();
    for hit in hits.unwrap_or_default() {
        if !rows.iter().any(|(chat, _)| chat.id == hit.id) {
            let known = chats.iter().find(|chat| chat.id == hit.id).cloned().unwrap_or_default();
            rows.push((ChatSummary { id: hit.id.clone(), title: hit.title.clone(), ..known }, Some(hit.snippet.clone())));
        }
    }
    rows
}

/// The chats of the drawing in view first, each group under its header; no headers when no chat is of that drawing.
fn headed(mut rows: Vec<(ChatSummary, Option<String>)>) -> Vec<(Option<&'static str>, (ChatSummary, Option<String>))> {
    if !rows.iter().any(|(chat, _)| chat.this_drawing) {
        return rows.into_iter().map(|row| (None, row)).collect();
    }
    rows.sort_by_key(|(chat, _)| !chat.this_drawing);
    let mut last = None;
    rows.into_iter()
        .map(|row| {
            let group = row.0.this_drawing;
            let header = (last != Some(group)).then(|| if group { crate::tl!("Bản vẽ này") } else { crate::tl!("Bản vẽ khác") });
            last = Some(group);
            (header, row)
        })
        .collect()
}

/// Draws the search box and the list; the id of the chat picked this frame.
pub(super) fn show(
    ui: &mut egui::Ui,
    state: &mut ListState,
    host: &dyn AssistantHost,
    chats: &[ChatSummary],
    current: Option<&str>,
) -> Option<String> {
    search_box(ui, state, host);
    let query = state.query.trim().to_owned();
    let hits = if !query.is_empty() && state.searched.as_deref() == Some(query.as_str()) { host.search_results() } else { None };
    let rows = rows(chats, &query, hits.as_deref());
    if chats.is_empty() && query.is_empty() {
        ui.add(egui::Label::new(crate::tl!("Chưa có chat nào.")).wrap());
    } else if rows.is_empty() {
        ui.add(egui::Label::new(crate::tl!("Không tìm thấy chat nào.")).wrap());
    }
    let t = crate::theme::Tokens::get();
    let mut pick = None;
    for (header, (chat, snippet)) in &headed(rows) {
        if let Some(header) = header {
            ui.label(RichText::new(*header).small().strong().color(t.text_dim));
        }
        ui.push_id(&chat.id, |ui| {
            if state.renaming.as_ref().is_some_and(|(id, _)| *id == chat.id) {
                rename_box(ui, state, host);
                return;
            }
            let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            let response = ui
                .allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(short_time(&chat.updated)).small().color(t.text_dim));
                    let selected = current == Some(chat.id.as_str());
                    ui.add(egui::Button::selectable(selected, title(chat)).truncate().min_size(egui::vec2(ui.available_width(), 0.0)))
                })
                .inner;
            if response.clicked() {
                pick = Some(chat.id.clone());
            }
            response.context_menu(|ui| {
                if ui.button(crate::tl!("Đổi tên")).clicked() {
                    state.renaming = Some((chat.id.clone(), chat.title.clone()));
                    state.deleting = None;
                    ui.close();
                }
                if ui.button(crate::tl!("Xoá")).clicked() {
                    state.deleting = Some(chat.id.clone());
                    state.renaming = None;
                    ui.close();
                }
            });
            if let Some(drawing) = &chat.drawing_title {
                ui.add(egui::Label::new(RichText::new(drawing).small().color(t.text_dim)).truncate());
            }
            if let Some(snippet) = snippet {
                ui.add(egui::Label::new(RichText::new(snippet).small().color(t.text_dim)).truncate());
            }
            if state.deleting.as_deref() == Some(chat.id.as_str()) {
                confirm_delete(ui, state, host);
            }
        });
    }
    pick
}

/// Titles filter as the user types; pi-core searches the messages on Enter or after a pause.
fn search_box(ui: &mut egui::Ui, state: &mut ListState, host: &dyn AssistantHost) {
    let response = ui.add(egui::TextEdit::singleline(&mut state.query).hint_text(crate::tl!("Tìm chat…")).desired_width(f32::INFINITY));
    let now = crate::now_ms();
    if response.changed() {
        state.edited_at = now;
        if state.query.trim().is_empty() && state.searched.take().is_some() {
            host.search("");
        }
    }
    let query = state.query.trim();
    if query.is_empty() || state.searched.as_deref() == Some(query) {
        return;
    }
    let enter = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let idle = now - state.edited_at;
    if enter || idle >= SEARCH_IDLE_MS {
        host.search(query);
        state.searched = Some(query.to_owned());
    } else {
        ui.ctx().request_repaint_after(Duration::from_millis((SEARCH_IDLE_MS - idle).ceil() as u64));
    }
}

/// The new name box: it takes the keys with the old name selected; Enter saves, Esc or a click elsewhere cancels.
fn rename_box(ui: &mut egui::Ui, state: &mut ListState, host: &dyn AssistantHost) {
    let Some((id, name)) = &mut state.renaming else { return };
    let edit_id = ui.make_persistent_id("rename");
    let opening = egui::TextEdit::load_state(ui.ctx(), edit_id).is_none();
    let response = ui.add(egui::TextEdit::singleline(name).id(edit_id).char_limit(MAX_TITLE_CHARS).desired_width(f32::INFINITY));
    if opening {
        response.request_focus();
        if let Some(mut edit) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(name.chars().count()));
            edit.cursor.set_char_range(Some(all));
            edit.store(ui.ctx(), edit_id);
        }
    }
    let escape = ui.input(|input| input.key_pressed(Key::Escape));
    if response.lost_focus() || escape {
        let enter = ui.input(|input| input.key_pressed(Key::Enter));
        if enter && !escape && !name.trim().is_empty() {
            host.rename_chat(id, name.trim());
        }
        ui.ctx().data_mut(|data| data.remove::<egui::text_edit::TextEditState>(edit_id));
        state.renaming = None;
    }
}

fn confirm_delete(ui: &mut egui::Ui, state: &mut ListState, host: &dyn AssistantHost) {
    let Some(id) = state.deleting.clone() else { return };
    let t = crate::theme::Tokens::get();
    egui::Frame::NONE.fill(t.header).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(crate::tl!("Xoá chat này? Không hoàn tác được.")).wrap());
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Xoá")).clicked() {
                host.delete_chat(&id);
                state.deleting = None;
            }
            if ui.button(crate::tl!("Thôi")).clicked() {
                state.deleting = None;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_show_to_the_minute() {
        assert_eq!(short_time("2026-11-12T09:30:15.123Z"), "2026-11-12 09:30");
        assert_eq!(short_time("bad"), "bad");
    }

    #[test]
    fn an_unnamed_chat_has_a_stand_in_title() {
        assert_eq!(
            title(&ChatSummary { id: "1".into(), title: " ".into(), updated: String::new(), this_drawing: false, ..Default::default() }),
            "Chat chưa đặt tên"
        );
        assert_eq!(
            title(&ChatSummary { id: "1".into(), title: "Lưới trục".into(), updated: String::new(), this_drawing: false, ..Default::default() }),
            "Lưới trục"
        );
    }

    #[test]
    fn title_matches_come_first_then_the_other_hits() {
        let chat = |id: &str, title: &str| ChatSummary {
            id: id.into(),
            title: title.into(),
            updated: String::new(),
            this_drawing: false,
            ..Default::default()
        };
        let chats = [chat("c1", "Nhà phố"), chat("c2", "Biệt thự"), chat("c3", "Phố cổ")];
        let hits = [SearchHit { id: "c2".into(), title: "Biệt thự".into(), snippet: "…phố…".into() }];
        let ids: Vec<_> = rows(&chats, " PHỐ ", Some(&hits)).into_iter().map(|(chat, snippet)| (chat.id, snippet)).collect();
        assert_eq!(ids, [("c1".to_owned(), None), ("c3".to_owned(), None), ("c2".to_owned(), Some("…phố…".to_owned()))]);
        assert_eq!(rows(&chats, "", None).len(), 3);
    }

    #[test]
    fn chats_of_the_drawing_come_first_under_their_header() {
        let chat = |id: &str, this_drawing: bool| {
            (ChatSummary { id: id.into(), title: id.into(), updated: String::new(), this_drawing, ..Default::default() }, None)
        };
        let shown: Vec<_> =
            headed(vec![chat("c1", false), chat("c2", true), chat("c3", false)]).into_iter().map(|(header, (chat, _))| (header, chat.id)).collect();
        assert_eq!(shown, [(Some("Bản vẽ này"), "c2".to_owned()), (Some("Bản vẽ khác"), "c1".to_owned()), (None, "c3".to_owned())]);
        assert_eq!(headed(vec![chat("c1", false)])[0].0, None, "no headers without a chat of the drawing");
    }
}
