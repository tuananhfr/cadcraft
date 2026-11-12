//! The user's chats (the same list as pi-core's web app), newest first.

use egui::{Align, Layout};

use super::model::ChatSummary;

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

/// Draws the list; the id of the chat picked this frame.
pub(super) fn show(ui: &mut egui::Ui, chats: &[ChatSummary], current: Option<&str>) -> Option<String> {
    if chats.is_empty() {
        ui.add(egui::Label::new(crate::tl!("Chưa có chat nào.")).wrap());
    }
    let t = crate::theme::Tokens::get();
    let mut pick = None;
    for chat in chats {
        ui.push_id(&chat.id, |ui| {
            let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(short_time(&chat.updated)).small().color(t.text_dim));
                let selected = current == Some(chat.id.as_str());
                let button = egui::Button::selectable(selected, title(chat)).truncate().min_size(egui::vec2(ui.available_width(), 0.0));
                if ui.add(button).clicked() {
                    pick = Some(chat.id.clone());
                }
            });
        });
    }
    pick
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
        assert_eq!(title(&ChatSummary { id: "1".into(), title: " ".into(), updated: String::new() }), "Chat chưa đặt tên");
        assert_eq!(title(&ChatSummary { id: "1".into(), title: "Lưới trục".into(), updated: String::new() }), "Lưới trục");
    }
}
