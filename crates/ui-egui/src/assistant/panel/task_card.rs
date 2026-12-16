//! Task receipts come from the authenticated panel connection, never from the assistant's prose.
use super::task_form::{self, Field};
use super::{AssistantHost, RichText, Value, json};
use std::time::{Duration, Instant};

/// A card being edited: its chat, task id and revision, the fields as typed, and whether
/// "Dữ liệu đầu vào" opens when the edit starts (the card says something is missing).
struct Draft {
    chat: String,
    id: String,
    revision: u64,
    fields: Vec<Field>,
    open_input: Option<bool>,
}

#[derive(Default)]
pub(super) struct TaskCards {
    edit: Option<Draft>,
    poll: Option<Instant>,
}

impl TaskCards {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, host: &dyn AssistantHost, chat: &str, writable: bool) {
        let (cards, busy) = host.task_cards();
        let mut running = false;
        for card in &cards {
            let get = |k: &str| card.get(k).and_then(Value::as_str).unwrap_or_default();
            let id = get("id");
            let Some(rev) = card.get("revision").and_then(Value::as_u64) else { continue };
            if id.is_empty() {
                continue;
            }
            let state = get("state");
            running |= state == "RUNNING";
            // pi-core's `canEdit` when it says; else the states the requester can still correct.
            let can_edit = card.get("canEdit").and_then(Value::as_bool).unwrap_or(matches!(state, "NEW" | "CLARIFY" | "BLOCKED"));
            let mut action = None;
            let mut values = json!({});
            ui.push_id((chat, id), |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(get("title"));
                        ui.label(RichText::new(get("status")).color(crate::theme::Tokens::get().accent));
                    });
                    ui.label(RichText::new(get("drawing")).strong());
                    ui.small(format!("Phiếu {} · Bản {}", id, rev));
                    if let Some(risk) = task_form::risk_line(card) {
                        ui.add(egui::Label::new(RichText::new(risk).small().color(crate::theme::Tokens::get().text_dim)).wrap());
                    }
                    if !get("warning").is_empty() {
                        ui.colored_label(crate::theme::Tokens::get().warn, get("warning"));
                    }
                    if self.edit.as_ref().is_some_and(|draft| draft.chat == chat && draft.id == id && (draft.revision != rev || !can_edit)) {
                        self.edit = None;
                    }
                    if let Some(draft) = &mut self.edit
                        && draft.chat == chat
                        && draft.id == id
                    {
                        task_form::show_fields(ui, &mut draft.fields, &mut draft.open_input);
                        ui.horizontal_wrapped(|ui| {
                            let ready = task_form::can_save(&draft.fields);
                            if ui.add_enabled(writable && !busy && ready, egui::Button::new(crate::tl!("Lưu thay đổi"))).clicked() {
                                values = task_form::values(&draft.fields);
                                action = Some("edit");
                            }
                            if ui.button(crate::tl!("Hủy sửa")).clicked() {
                                action = Some("cancel_edit");
                            }
                        });
                    } else {
                        ui.add(egui::Label::new(get("summary")).wrap());
                        // Optional V4 fields left empty say nothing; a needed one says it is missing.
                        for field in task_form::read_fields(card) {
                            let Some((label, value)) = field.shown_on_card() else { continue };
                            ui.strong(label);
                            ui.add(egui::Label::new(if value.is_empty() { crate::tl!("Chưa điền") } else { value }).wrap());
                        }
                        if !get("result").is_empty() {
                            ui.separator();
                            ui.strong(crate::tl!("Kết quả"));
                            ui.add(egui::Label::new(get("result")).wrap());
                        }
                        ui.horizontal_wrapped(|ui| {
                            if can_edit && ui.add_enabled(writable && !busy, egui::Button::new(crate::tl!("Chỉnh sửa"))).clicked() {
                                // A card missing something opens on the template's inputs.
                                let open_input = Some(!get("warning").trim().is_empty());
                                self.edit = Some(Draft {
                                    chat: chat.to_owned(),
                                    id: id.to_owned(),
                                    revision: rev,
                                    fields: task_form::read_fields(card),
                                    open_input,
                                });
                            }
                            let can_confirm = can_edit && card.get("canConfirm").and_then(Value::as_bool).unwrap_or(state == "NEW");
                            if can_confirm && ui.add_enabled(writable && !busy, egui::Button::new(crate::tl!("Xác nhận"))).clicked() {
                                action = Some("confirm");
                            }
                            if state == "READY" && ui.add_enabled(writable && !busy, egui::Button::new(crate::tl!("Bắt đầu"))).clicked() {
                                action = Some("start");
                            }
                            if busy {
                                ui.spinner();
                            } else if ui.small_button(crate::tl!("Cập nhật")).clicked() {
                                action = Some("list");
                            }
                        });
                    }
                });
            });
            ui.add_space(6.0);
            if let Some(step) = action {
                if step == "cancel_edit" {
                    self.edit = None;
                } else {
                    host.task_action(json!({"action":step,"taskId":id,"revision":rev,"values":values}));
                }
            }
        }
        if running && !busy {
            let now = Instant::now();
            if self.poll.is_none_or(|at| now >= at) {
                self.poll = now.checked_add(Duration::from_secs(4));
                host.task_action(json!({"action":"list"}));
            }
            ui.ctx().request_repaint_after(Duration::from_secs(2));
        }
    }
}
