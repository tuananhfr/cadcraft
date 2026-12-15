//! "Giao việc theo mẫu": the user picks one of the task templates pi-core offers for the chat in
//! view, fills its fields and makes the task; its card then shows under the chat (`task_card`).
use super::{AssistantHost, RichText, Value};

/// The most characters a field (or the request) takes; pi-core refuses more.
const MAX_CHARS: usize = 4000;

struct Field {
    key: String,
    label: String,
    value: String,
    /// Set by pi-core (the drawing's name): shown, not edited.
    fixed: bool,
}

/// The template being filled.
struct Picked {
    id: String,
    /// `TSK-xxxx · title`.
    heading: String,
    output: String,
    request: String,
    fields: Vec<Field>,
}

impl Picked {
    fn from_template(template: &Value) -> Option<Self> {
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let id = text(template, "id");
        if id.is_empty() {
            return None;
        }
        let fields = template
            .get("fields")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|field| {
                let key = text(field, "key");
                (!key.is_empty()).then(|| Field {
                    label: Some(text(field, "label")).filter(|label| !label.is_empty()).unwrap_or_else(|| key.clone()),
                    value: text(field, "value"),
                    fixed: field.get("fixed").and_then(Value::as_bool).unwrap_or(false),
                    key,
                })
            })
            .collect();
        Some(Picked { heading: template_title(template), output: text(template, "output"), request: String::new(), fields, id })
    }

    /// Every field the user fills has text.
    fn complete(&self) -> bool {
        self.fields.iter().all(|field| field.fixed || !field.value.trim().is_empty())
    }

    fn values(&self) -> Value {
        Value::Object(self.fields.iter().map(|field| (field.key.clone(), Value::String(field.value.trim().to_owned()))).collect())
    }
}

#[derive(Default)]
pub(super) struct TaskForm {
    /// The form shows in place of the chat.
    open: bool,
    /// The chat (pi-core session id) the form was opened in; `None` for a new chat, which has no
    /// session until its first message (pi-core has no request that opens one).
    chat: Option<String>,
    query: String,
    picked: Option<Picked>,
    /// "Tạo phiếu" was pressed and pi-core has not answered yet.
    sent: bool,
    /// The last "Tạo phiếu" failed: its error shows in the form.
    failed: bool,
}

/// What [`TaskForm::show`] asks of the panel.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Stay,
    /// Back to the chat ("Quay lại", or the task was made).
    Close,
}

/// A template's line in the list: `TSK-xxxx · title`.
fn template_title(template: &Value) -> String {
    let text = |key: &str| template.get(key).and_then(Value::as_str).unwrap_or_default();
    match (text("id"), text("title")) {
        (id, "") => id.to_owned(),
        (id, title) if title.starts_with(id) => title.to_owned(),
        (id, title) => format!("{id} · {title}"),
    }
}

fn matches(template: &Value, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || ["id", "title", "output"]
            .iter()
            .any(|key| template.get(*key).and_then(Value::as_str).is_some_and(|text| text.to_lowercase().contains(&query)))
}

impl TaskForm {
    /// Whether the form shows in place of chat `chat`; it closes when another chat comes into view.
    pub(super) fn is_open(&mut self, chat: Option<&str>) -> bool {
        if self.open && self.chat.as_deref() != chat {
            *self = TaskForm::default();
        }
        self.open
    }

    pub(super) fn open(&mut self, host: &dyn AssistantHost, chat: Option<&str>) {
        *self = TaskForm { open: true, chat: chat.map(str::to_owned), ..TaskForm::default() };
        if chat.is_some() {
            host.load_task_catalog();
        }
    }

    pub(super) fn close(&mut self) {
        *self = TaskForm::default();
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, host: &dyn AssistantHost, writable: bool) -> Outcome {
        let (catalog, loading, error) = host.task_catalog();
        if self.sent && !loading {
            self.sent = false;
            if error.is_none() {
                self.close();
                return Outcome::Close;
            }
            self.failed = true;
        }
        let t = crate::theme::Tokens::get();
        let mut outcome = Outcome::Stay;
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Quay lại")).clicked() {
                outcome = Outcome::Close;
            }
            ui.strong(crate::tl!("Giao việc theo mẫu"));
        });
        if outcome == Outcome::Close {
            self.close();
            return outcome;
        }
        ui.add_space(4.0);
        if self.chat.is_none() {
            let t = crate::theme::Tokens::get();
            ui.add(
                egui::Label::new(RichText::new(crate::tl!("Hãy gửi một tin nhắn để bắt đầu cuộc trò chuyện trước khi giao việc.")).color(t.text_dim))
                    .wrap(),
            );
            return outcome;
        }
        let Some(picked) = &mut self.picked else {
            self.list(ui, host, catalog, loading, error);
            return outcome;
        };
        let cancel = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(picked.heading.as_str()).strong()).wrap());
            if !picked.output.is_empty() {
                ui.small(crate::tf!("Đầu ra: {output}", output = picked.output));
            }
            ui.add_space(4.0);
            let label = ui.label(crate::tl!("Mô tả yêu cầu"));
            ui.add(egui::TextEdit::multiline(&mut picked.request).desired_rows(2).desired_width(f32::INFINITY).char_limit(MAX_CHARS))
                .labelled_by(label.id);
            for field in &mut picked.fields {
                ui.push_id(&field.key, |ui| {
                    let label = ui.label(field.label.as_str());
                    if field.fixed {
                        ui.add(egui::Label::new(RichText::new(field.value.as_str()).strong()).wrap());
                    } else {
                        ui.add(egui::TextEdit::multiline(&mut field.value).desired_rows(2).desired_width(f32::INFINITY).char_limit(MAX_CHARS))
                            .labelled_by(label.id);
                    }
                });
            }
            if self.failed
                && let Some(error) = &error
            {
                ui.add(egui::Label::new(RichText::new(error.as_str()).color(t.warn)).wrap());
            }
            let mut create = false;
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                create = ui.add_enabled(writable && !loading && picked.complete(), egui::Button::new(crate::tl!("Tạo phiếu"))).clicked();
                cancel = ui.button(crate::tl!("Hủy")).clicked();
                if loading {
                    ui.spinner();
                }
            });
            if create {
                self.failed = false;
                self.sent = true;
                host.create_task(&picked.id, picked.request.trim(), picked.values());
            } else if cancel {
                self.failed = false;
                self.sent = false;
            }
            cancel
        });
        if cancel.inner {
            self.picked = None;
        }
        outcome
    }

    fn list(&mut self, ui: &mut egui::Ui, host: &dyn AssistantHost, catalog: Option<Vec<Value>>, loading: bool, error: Option<String>) {
        let t = crate::theme::Tokens::get();
        let Some(catalog) = catalog else {
            if loading {
                ui.spinner();
                return;
            }
            let text = error.unwrap_or_else(|| crate::tl!("Máy chủ PI chưa hỗ trợ giao việc theo mẫu.").to_owned());
            ui.add(egui::Label::new(RichText::new(text).color(t.warn)).wrap());
            if ui.button(crate::tl!("Thử lại")).clicked() {
                host.load_task_catalog();
            }
            return;
        };
        if let Some(error) = &error {
            ui.add(egui::Label::new(RichText::new(error.as_str()).color(t.warn)).wrap());
        }
        if catalog.is_empty() {
            if loading {
                ui.spinner();
            } else {
                ui.add(egui::Label::new(crate::tl!("Chưa có mẫu giao việc nào bạn dùng được trong ứng dụng này.")).wrap());
            }
            return;
        }
        ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(crate::tl!("Tìm mẫu…")).desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let mut shown = 0;
        for template in catalog.iter().filter(|template| matches(template, &self.query)) {
            let Some(id) = template.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else { continue };
            shown += 1;
            ui.push_id(id, |ui| {
                let output = template.get("output").and_then(Value::as_str).unwrap_or_default();
                let title = RichText::new(template_title(template)).strong();
                if ui.add(egui::Button::new(title).wrap().min_size(egui::vec2(ui.available_width(), 0.0))).clicked() {
                    self.picked = Picked::from_template(template);
                    self.failed = false;
                }
                if !output.is_empty() {
                    ui.add(egui::Label::new(RichText::new(crate::tf!("Đầu ra: {output}", output = output)).small().color(t.text_dim)).wrap());
                }
                ui.add_space(4.0);
            });
        }
        if shown == 0 {
            ui.label(RichText::new(crate::tl!("Không có mẫu nào khớp.")).color(t.text_dim));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_template_reads_its_fields_and_fills_only_the_unfixed_ones() {
        let template = json!({"id":"TSK-0179","title":"Kiểm tra layer","output":"Báo cáo","fields":[
            {"key":"pih_0179_1","label":"Bản vẽ","fixed":true,"value":"Tầng 1.dwg"},
            {"key":"pih_0179_2","label":"Phạm vi","fixed":false,"value":""}]});
        let mut picked = Picked::from_template(&template).unwrap();
        assert!(!picked.complete());
        picked.fields[1].value = " Tầng 1 ".into();
        assert!(picked.complete());
        assert_eq!(picked.values(), json!({"pih_0179_1":"Tầng 1.dwg","pih_0179_2":"Tầng 1"}));
        assert_eq!(template_title(&template), "TSK-0179 · Kiểm tra layer");
        assert!(matches(&template, "layer") && matches(&template, "tsk-0179") && !matches(&template, "cửa"));
    }
}
