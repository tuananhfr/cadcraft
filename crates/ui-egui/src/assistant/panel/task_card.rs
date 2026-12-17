//! Task receipts come from the authenticated panel connection, never from the assistant's prose.
//!
//! A form 3 card lists its files (by field, then "Tệp của phiếu"); its edit adds and drops files
//! and sends the whole list with `edit` (`files: [{id, field}]`). Files picked for an edit not saved
//! are forgotten.
use super::task_form::{self, Field, Files};
use super::{AssistantHost, RichText, Value, json};
use std::time::{Duration, Instant};

/// A card being edited: its chat, task id and revision, the fields as typed, whether
/// "Dữ liệu đầu vào" opens when the edit starts (the card says something is missing), and a form 3
/// card's files.
struct Draft {
    chat: String,
    id: String,
    revision: u64,
    fields: Vec<Field>,
    open_input: Option<bool>,
    form3: bool,
    files: Files,
}

#[derive(Default)]
pub(super) struct TaskCards {
    edit: Option<Draft>,
    poll: Option<Instant>,
}

impl TaskCards {
    /// The files of card `task` while it is edited (form 3), where the files picked for it go.
    pub(super) fn files_for(&mut self, task: &str) -> Option<&mut Files> {
        self.edit.as_mut().filter(|draft| draft.form3 && draft.id == task).map(|draft| &mut draft.files)
    }

    /// The edit is done with (saved, gone, or cancelled): the files picked for it are forgotten.
    fn end_edit(&mut self, host: &dyn AssistantHost) {
        if let Some(mut draft) = self.edit.take() {
            draft.files.forget(host);
        }
    }

    /// Draws the chat's cards; returns the card (task id) and field whose "Chọn tệp…" or "Đính kèm"
    /// was pressed in its edit (`None`: the task's own files).
    pub(super) fn show(&mut self, ui: &mut egui::Ui, host: &dyn AssistantHost, chat: &str, writable: bool) -> Option<(String, Option<String>)> {
        let (cards, busy) = host.task_cards();
        let mut running = false;
        let mut pick = None;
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
            let mut files = None;
            if self.edit.as_ref().is_some_and(|draft| draft.chat == chat && draft.id == id && (draft.revision != rev || !can_edit)) {
                self.end_edit(host);
            }
            ui.push_id((chat, id), |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let t = crate::theme::Tokens::get();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(get("title"));
                        ui.label(RichText::new(get("status")).color(t.accent));
                    });
                    ui.label(RichText::new(get("drawing")).strong());
                    ui.small(format!("Phiếu {} · Bản {}", id, rev));
                    if let Some(risk) = task_form::risk_line(card) {
                        ui.add(egui::Label::new(RichText::new(risk).small().color(t.text_dim)).wrap());
                    }
                    if !get("warning").is_empty() {
                        ui.colored_label(t.warn, get("warning"));
                    }
                    if let Some(draft) = &mut self.edit
                        && draft.chat == chat
                        && draft.id == id
                    {
                        draft.files.refresh(host);
                        let asked = task_form::show_fields(ui, &mut draft.fields, &mut draft.files, host, &mut draft.open_input, draft.form3);
                        if let Some(field) = asked {
                            pick = Some((id.to_owned(), field));
                        }
                        if let Some(why) = draft.files.hold() {
                            ui.add(egui::Label::new(RichText::new(why).small().color(t.warn)).wrap());
                        }
                        ui.horizontal_wrapped(|ui| {
                            let ready = task_form::can_save(&draft.fields, &draft.files);
                            if ui.add_enabled(writable && !busy && ready, egui::Button::new(crate::tl!("Lưu thay đổi"))).clicked() {
                                values = task_form::values(&draft.fields);
                                // Form 3: the whole list, kept and new; one dropped is not sent.
                                files = draft.form3.then(|| draft.files.sent());
                                action = Some("edit");
                            }
                            if ui.button(crate::tl!("Hủy sửa")).clicked() {
                                action = Some("cancel_edit");
                            }
                        });
                    } else {
                        ui.add(egui::Label::new(get("summary")).wrap());
                        // Optional V4 fields left empty say nothing; a needed one says it is missing,
                        // unless files answer it.
                        let card_files = task_form::task_files(card);
                        for field in task_form::read_fields(card) {
                            let has_files = card_files.iter().any(|file| file.field.as_deref() == Some(field.key()));
                            let Some((label, value)) = field.shown_on_card() else {
                                if has_files {
                                    ui.strong(field.label());
                                    task_form::file_lines(ui, &card_files, Some(field.key()));
                                }
                                continue;
                            };
                            ui.strong(label);
                            if !value.is_empty() || !has_files {
                                ui.add(egui::Label::new(if value.is_empty() { crate::tl!("Chưa điền") } else { value }).wrap());
                            }
                            task_form::file_lines(ui, &card_files, Some(field.key()));
                        }
                        if card_files.iter().any(|file| file.field.is_none()) {
                            ui.strong(crate::tl!("Tệp của phiếu"));
                            task_form::file_lines(ui, &card_files, None);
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
                                let form3 = task_form::is_form3(card);
                                self.end_edit(host);
                                self.edit = Some(Draft {
                                    chat: chat.to_owned(),
                                    id: id.to_owned(),
                                    revision: rev,
                                    fields: task_form::read_fields(card),
                                    open_input,
                                    form3,
                                    files: if form3 { Files::kept(task_form::task_files(card)) } else { Files::default() },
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
            match action {
                Some("cancel_edit") => self.end_edit(host),
                Some(step) => {
                    let mut payload = json!({"action":step,"taskId":id,"revision":rev,"values":values});
                    if let Some(files) = files {
                        payload["files"] = Value::Array(files);
                    }
                    host.task_action(payload);
                }
                None => {}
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
        pick
    }
}
