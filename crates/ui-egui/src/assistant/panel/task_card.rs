//! Task receipts come from the authenticated panel connection, never from the assistant's prose.
use super::{AssistantHost, RichText, Value, json};
use std::time::{Duration, Instant};

type Draft = (String, String, u64, Vec<(String, String, String)>);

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
                    if !get("warning").is_empty() {
                        ui.colored_label(crate::theme::Tokens::get().warn, get("warning"));
                    }
                    if self.edit.as_ref().is_some_and(|(c, i, r, _)| c == chat && i == id && (*r != rev || !can_edit)) {
                        self.edit = None;
                    }
                    if let Some((c, i, _, fields)) = &mut self.edit
                        && c == chat
                        && i == id
                    {
                        for (key, label, text) in fields.iter_mut() {
                            ui.label(label.as_str());
                            if key == "pih_0179_1" {
                                ui.label(text.as_str());
                                continue;
                            }
                            ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY).char_limit(4000));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(writable && !busy, egui::Button::new(crate::tl!("Lưu thay đổi"))).clicked() {
                                values = Value::Object(fields.iter().map(|(key, _, value)| (key.clone(), Value::String(value.clone()))).collect());
                                action = Some("edit");
                            }
                            if ui.button(crate::tl!("Hủy sửa")).clicked() {
                                action = Some("cancel_edit");
                            }
                        });
                    } else {
                        ui.add(egui::Label::new(get("summary")).wrap());
                        for field in card.get("fields").and_then(Value::as_array).into_iter().flatten() {
                            let Some(label) = field.get("label").and_then(Value::as_str) else { continue };
                            let value = field.get("value").and_then(Value::as_str).filter(|v| !v.trim().is_empty()).unwrap_or("Chưa điền");
                            ui.strong(label);
                            ui.add(egui::Label::new(value).wrap());
                        }
                        if !get("result").is_empty() {
                            ui.separator();
                            ui.strong(crate::tl!("Kết quả"));
                            ui.add(egui::Label::new(get("result")).wrap());
                        }
                        ui.horizontal_wrapped(|ui| {
                            if can_edit && ui.add_enabled(writable && !busy, egui::Button::new(crate::tl!("Chỉnh sửa"))).clicked() {
                                let fields = card
                                    .get("fields")
                                    .and_then(Value::as_array)
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|f| {
                                        Some((
                                            f.get("key")?.as_str()?.to_owned(),
                                            f.get("label")?.as_str()?.to_owned(),
                                            f.get("value")?.as_str()?.to_owned(),
                                        ))
                                    })
                                    .collect();
                                self.edit = Some((chat.to_owned(), id.to_owned(), rev, fields));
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
