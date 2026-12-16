//! "Giao việc theo mẫu": the user picks one of the task templates pi-core offers for the chat in
//! view, fills its fields and makes the task; its card then shows under the chat (`task_card`).
//!
//! pi-core answers in one of two forms. V3 fields carry `key`, `label`, `value` and `fixed`: every
//! field the user fills is needed before the task is made. V4 fields (`tasks.catalog_v4`) also carry
//! `section` (`main` shown at once, `input` and `more` folded), `kind` (`text`, `date`, `choice` with
//! its `options`) and `required` (needed before the task is confirmed, not to make it).
use super::{AssistantHost, RichText, Value};
use crate::i18n::fold::fold;

/// The most characters a field (or the request) takes; pi-core refuses more.
pub(super) const MAX_CHARS: usize = 4000;
/// TSK-0179's drawing open in the tab: pi-core fills it, the user never edits it (older cards do
/// not say `fixed`).
const DRAWING_KEY: &str = "pih_0179_1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    /// Scope, group or object, due date: always shown.
    Main,
    /// The template's inputs: folded, may come later, needed before the task is confirmed.
    Input,
    /// Stage, review purpose: folded.
    More,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    /// `YYYY-MM-DD`, or empty.
    Date,
    /// One of these, or empty.
    Choice(Vec<String>),
}

#[derive(Clone, Debug)]
pub(super) struct Field {
    key: String,
    label: String,
    value: String,
    /// Set by pi-core (the drawing's name): shown, not edited, not sent.
    fixed: bool,
    /// Needs a value before the task is confirmed (and before an edit is saved).
    required: bool,
    /// `None`: a V3 field, needed before the task is made.
    section: Option<Section>,
    kind: Kind,
}

impl Field {
    /// A field as pi-core sends it; `None` for one without a key or of a malformed shape.
    fn read(field: &Value) -> Option<Self> {
        let text = |key: &str| field.get(key).and_then(Value::as_str);
        let key = text("key").filter(|key| !key.trim().is_empty())?.to_owned();
        let fixed = field.get("fixed").and_then(Value::as_bool).unwrap_or(false) || key == DRAWING_KEY;
        let section = match field.get("section") {
            None | Some(Value::Null) => None,
            Some(Value::String(section)) => Some(match section.as_str() {
                "input" => Section::Input,
                "more" => Section::More,
                // `main`, and any section this app does not know yet: shown at once.
                _ => Section::Main,
            }),
            Some(_) => return None,
        };
        let kind = match (section, text("kind")) {
            (None, _) => Kind::Text,
            (Some(_), Some("date")) => Kind::Date,
            (Some(_), Some("choice")) => {
                let options: Vec<String> = field
                    .get("options")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|option| !option.trim().is_empty())
                    .map(str::to_owned)
                    .collect();
                if options.is_empty() {
                    return None;
                }
                Kind::Choice(options)
            }
            (Some(_), _) => Kind::Text,
        };
        let required = !fixed && (section.is_none() || field.get("required").and_then(Value::as_bool).unwrap_or(false));
        Some(Field {
            label: text("label").filter(|label| !label.trim().is_empty()).unwrap_or(&key).to_owned(),
            value: text("value").unwrap_or_default().to_owned(),
            fixed,
            required,
            section,
            kind,
            key,
        })
    }

    fn filled(&self) -> bool {
        !self.value.trim().is_empty()
    }

    /// A date or choice holds what pi-core takes (empty is fine).
    fn valid(&self) -> bool {
        valid_value(&self.kind, &self.value)
    }

    /// The task can be made with this field as it is: V4 only checks dates and choices; a V3 field
    /// needs a value.
    fn ready_to_create(&self) -> bool {
        self.fixed || (self.valid() && (self.section.is_some() || self.filled()))
    }

    /// An edit can be saved with this field as it is.
    fn ready_to_save(&self) -> bool {
        self.fixed || (self.valid() && (!self.required || self.filled()))
    }

    /// Shown in place of the chat's reading of the card: what pi-core holds, or "missing" when needed.
    pub(super) fn shown_on_card(&self) -> Option<(&str, &str)> {
        let value = self.value.trim();
        if value.is_empty() && !self.required && self.section.is_some() {
            return None;
        }
        Some((self.label.as_str(), value))
    }
}

fn valid_value(kind: &Kind, value: &str) -> bool {
    let value = value.trim();
    value.is_empty()
        || match kind {
            Kind::Text => true,
            Kind::Date => is_date(value),
            Kind::Choice(options) => options.iter().any(|option| option == value),
        }
}

/// `YYYY-MM-DD` naming a day of the calendar.
fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return false;
    }
    let number = |range: std::ops::Range<usize>| text.get(range).filter(|part| part.bytes().all(|b| b.is_ascii_digit()))?.parse::<u32>().ok();
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else { return false };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// The fields of a template or card (`fields`), the malformed ones left out.
pub(super) fn read_fields(owner: &Value) -> Vec<Field> {
    owner.get("fields").and_then(Value::as_array).into_iter().flatten().filter_map(Field::read).collect()
}

/// "Tạo phiếu" can be pressed: V4 needs valid dates and choices, V3 every field filled.
fn can_create(fields: &[Field]) -> bool {
    fields.iter().all(Field::ready_to_create)
}

/// "Lưu thay đổi" can be pressed: every required field has a value, dates and choices are valid.
pub(super) fn can_save(fields: &[Field]) -> bool {
    fields.iter().all(Field::ready_to_save)
}

/// `values` of `create`/`edit`: every field the user may fill, trimmed (empty ones too).
pub(super) fn values(fields: &[Field]) -> Value {
    Value::Object(fields.iter().filter(|field| !field.fixed).map(|field| (field.key.clone(), Value::String(field.value.trim().to_owned()))).collect())
}

/// `Rủi ro R3 · <review>` of a template or card, when pi-core says either.
pub(super) fn risk_line(owner: &Value) -> Option<String> {
    let text = |key: &str| owner.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    match (text("risk"), text("review")) {
        (Some(risk), Some(review)) => Some(format!("{} {risk} · {review}", crate::tl!("Rủi ro"))),
        (Some(risk), None) => Some(format!("{} {risk}", crate::tl!("Rủi ro"))),
        (None, Some(review)) => Some(review.to_owned()),
        (None, None) => None,
    }
}

/// The fields in the form's order: the main ones (and fixed ones) at once, the template's inputs
/// folded under "Dữ liệu đầu vào (n)" (`open_input`: set it once when shown, then left to the user),
/// the rest folded under "Thêm chi tiết". A folded group with a wrong value opens.
pub(super) fn show_fields(ui: &mut egui::Ui, fields: &mut [Field], open_input: &mut Option<bool>) {
    for field in fields.iter_mut().filter(|field| field.fixed || matches!(field.section, None | Some(Section::Main))) {
        field_row(ui, field);
    }
    let folded = |field: &Field, section: Section| !field.fixed && field.section == Some(section);
    let inputs = fields.iter().filter(|field| folded(field, Section::Input)).count();
    if inputs > 0 {
        let wrong = fields.iter().any(|field| folded(field, Section::Input) && !field.valid());
        let open = if wrong { Some(true) } else { open_input.take() };
        egui::CollapsingHeader::new(format!("{} ({inputs})", crate::tl!("Dữ liệu đầu vào"))).id_salt("task-inputs").open(open).show(ui, |ui| {
            let dim = crate::theme::Tokens::get().text_dim;
            ui.add(egui::Label::new(RichText::new(crate::tl!("Có thể bổ sung sau; cần đủ trước khi xác nhận.")).small().color(dim)).wrap());
            for field in fields.iter_mut().filter(|field| folded(field, Section::Input)) {
                field_row(ui, field);
            }
        });
    }
    if fields.iter().any(|field| folded(field, Section::More)) {
        let wrong = fields.iter().any(|field| folded(field, Section::More) && !field.valid());
        egui::CollapsingHeader::new(crate::tl!("Thêm chi tiết")).id_salt("task-more").default_open(false).open(wrong.then_some(true)).show(
            ui,
            |ui| {
                for field in fields.iter_mut().filter(|field| folded(field, Section::More)) {
                    field_row(ui, field);
                }
            },
        );
    }
}

/// One field: its label, then its value (fixed), a text box, a date box or a list of choices.
fn field_row(ui: &mut egui::Ui, field: &mut Field) {
    let t = crate::theme::Tokens::get();
    ui.push_id(&field.key, |ui| {
        let label = ui.label(field.label.as_str());
        if field.fixed {
            ui.add(egui::Label::new(RichText::new(field.value.as_str()).strong()).wrap());
            return;
        }
        let Field { kind, value, .. } = field;
        let (response, hint) = match &*kind {
            Kind::Text => {
                let edit = egui::TextEdit::multiline(&mut *value).desired_rows(2).desired_width(f32::INFINITY).char_limit(MAX_CHARS);
                (ui.add(edit).labelled_by(label.id), "")
            }
            Kind::Date => {
                let hint = crate::tl!("Ngày dạng YYYY-MM-DD");
                let edit = egui::TextEdit::singleline(&mut *value).hint_text(hint).desired_width(f32::INFINITY).char_limit(10);
                (ui.add(edit).labelled_by(label.id), hint)
            }
            Kind::Choice(options) => {
                let pick = crate::tl!("Chọn giá trị");
                let shown = if value.trim().is_empty() { pick.to_owned() } else { value.clone() };
                let combo = egui::ComboBox::from_id_salt("choice").selected_text(shown).width(ui.available_width()).show_ui(ui, |ui| {
                    ui.selectable_value(&mut *value, String::new(), pick);
                    for option in options.iter() {
                        ui.selectable_value(&mut *value, option.clone(), option.as_str());
                    }
                });
                (combo.response.labelled_by(label.id), pick)
            }
        };
        if !valid_value(kind, value) {
            ui.painter().rect_stroke(response.rect, 2.0, egui::Stroke::new(1.0, t.warn), egui::StrokeKind::Outside);
            ui.add(egui::Label::new(RichText::new(hint).small().color(t.warn)).wrap());
        }
    });
}

/// The template being filled.
struct Picked {
    id: String,
    /// `TSK-xxxx · title`.
    heading: String,
    output: String,
    criteria: String,
    risk: Option<String>,
    request: String,
    fields: Vec<Field>,
    /// "Dữ liệu đầu vào" starts folded on every template picked.
    open_input: Option<bool>,
}

impl Picked {
    fn from_template(template: &Value) -> Option<Self> {
        let text = |key: &str| template.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let id = text("id");
        if id.is_empty() {
            return None;
        }
        Some(Picked {
            heading: template_title(template),
            output: text("output"),
            criteria: text("criteria"),
            risk: risk_line(template),
            request: String::new(),
            fields: read_fields(template),
            open_input: Some(false),
            id,
        })
    }

    fn complete(&self) -> bool {
        can_create(&self.fields)
    }

    fn values(&self) -> Value {
        values(&self.fields)
    }
}

#[derive(Default)]
pub(super) struct TaskForm {
    /// The form shows in place of the chat.
    open: bool,
    /// The chat (pi-core session id) the form was opened in; `None` for a new chat, which the task
    /// made here opens (the form then closes on the chat it opened).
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

/// The template's code or name holds `query` ([`fold`]ed: any case, with or without Vietnamese marks).
fn matches(template: &Value, query: &str) -> bool {
    let query = fold(query.trim());
    query.is_empty() || ["id", "title"].iter().any(|key| template.get(*key).and_then(Value::as_str).is_some_and(|text| fold(text).contains(&query)))
}

/// The templates under their `group`, in the order pi-core lists them; those without one first,
/// under no heading (all of a V3 catalog).
fn grouped<'a>(templates: impl Iterator<Item = &'a Value>) -> Vec<(&'a str, Vec<&'a Value>)> {
    let mut groups: Vec<(&str, Vec<&Value>)> = vec![("", Vec::new())];
    for template in templates {
        let group = template.get("group").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, list)) => list.push(template),
            None => groups.push((group, vec![template])),
        }
    }
    groups.retain(|(_, list)| !list.is_empty());
    groups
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
        host.load_task_catalog();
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
            if let Some(risk) = &picked.risk {
                ui.add(egui::Label::new(RichText::new(risk.as_str()).small().color(t.text_dim)).wrap());
            }
            ui.add_space(4.0);
            let label = ui.label(crate::tl!("Mô tả yêu cầu"));
            ui.add(egui::TextEdit::multiline(&mut picked.request).desired_rows(2).desired_width(f32::INFINITY).char_limit(MAX_CHARS))
                .labelled_by(label.id);
            show_fields(ui, &mut picked.fields, &mut picked.open_input);
            if !picked.criteria.is_empty() {
                let criteria = format!("{}: {}", crate::tl!("Tiêu chí nghiệm thu"), picked.criteria);
                ui.add(egui::Label::new(RichText::new(criteria).small().color(t.text_dim)).wrap());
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
        ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(crate::tl!("Tìm mẫu theo mã hoặc tên")).desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let shown = catalog
            .iter()
            .filter(|template| template.get("id").and_then(Value::as_str).is_some_and(|id| !id.is_empty()) && matches(template, &self.query));
        let groups = grouped(shown);
        if groups.is_empty() {
            ui.label(RichText::new(crate::tl!("Không có mẫu khớp")).color(t.text_dim));
            return;
        }
        for (group, templates) in groups {
            if !group.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(format!("{group} ({})", templates.len())).strong()).wrap());
            }
            for template in templates {
                let id = template.get("id").and_then(Value::as_str).unwrap_or_default();
                ui.push_id(id, |ui| {
                    let risk = template.get("risk").and_then(Value::as_str).map(str::trim).filter(|risk| !risk.is_empty());
                    let mut picked = false;
                    ui.horizontal(|ui| {
                        if let Some(risk) = risk {
                            let color = if risk.eq_ignore_ascii_case("R4") { t.warn } else { t.text_dim };
                            ui.label(RichText::new(risk).small().strong().color(color));
                        }
                        let title = RichText::new(template_title(template)).strong();
                        picked = ui.add(egui::Button::new(title).wrap().min_size(egui::vec2(ui.available_width(), 0.0))).clicked();
                    });
                    if picked {
                        self.picked = Picked::from_template(template);
                        self.failed = false;
                    }
                    // A V3 catalog has no groups: each line says what it delivers, as before.
                    let output = template.get("output").and_then(Value::as_str).unwrap_or_default();
                    if group.is_empty() && !output.is_empty() {
                        ui.add(egui::Label::new(RichText::new(crate::tf!("Đầu ra: {output}", output = output)).small().color(t.text_dim)).wrap());
                    }
                    ui.add_space(4.0);
                });
            }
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
        assert!(!picked.complete(), "a V3 field is needed before the task is made");
        picked.fields[1].value = " Tầng 1 ".into();
        assert!(picked.complete());
        assert_eq!(picked.values(), json!({"pih_0179_2":"Tầng 1"}), "the fixed drawing is not sent");
        assert_eq!(template_title(&template), "TSK-0179 · Kiểm tra layer");
        assert!(matches(&template, "layer") && matches(&template, "tsk-0179") && !matches(&template, "cửa"));
        assert!(!matches(&template, "Báo cáo"), "the code and the name only");
        assert_eq!(risk_line(&template), None);
    }

    fn v4_template() -> Value {
        json!({"id":"STR-14","title":"Vẽ mặt bằng kết cấu","output":"Bản vẽ","criteria":"Đúng trục","group":"Kết cấu","risk":"R3",
            "review":"Q0 kiểm tra tự động · Q2 kiểm độc lập bắt buộc","stages":"Thiết kế cơ sở","fields":[
            {"key":"pih_0179_1","label":"Bản vẽ","value":"Tầng 1.dwg","fixed":true,"required":false,"section":"main","kind":"text"},
            {"key":"pih_str14_scope","label":"Phạm vi","value":"Toàn bộ","fixed":false,"required":false,"section":"main","kind":"choice",
                "options":["Toàn bộ","Theo nhóm","Theo đối tượng"]},
            {"key":"pih_str14_due","label":"Hạn hoàn thành","value":"","fixed":false,"required":false,"section":"main","kind":"date"},
            {"key":"pih_str14_axes","label":"Lưới trục","value":"","fixed":false,"required":true,"section":"input","kind":"text","extra":1},
            {"key":"pih_str14_stage","label":"Giai đoạn","value":"","fixed":false,"required":false,"section":"more","kind":"choice",
                "options":["Thiết kế cơ sở"]},
            {"key":"bad_choice","label":"x","value":"","section":"main","kind":"choice"},
            {"key":"bad_section","label":"x","value":"","section":3},
            {"label":"no key","value":""}]})
    }

    #[test]
    fn a_v4_template_reads_sections_kinds_options_and_risk() {
        let picked = Picked::from_template(&v4_template()).unwrap();
        let keys: Vec<&str> = picked.fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(keys, ["pih_0179_1", "pih_str14_scope", "pih_str14_due", "pih_str14_axes", "pih_str14_stage"], "malformed fields are left out");
        let field = |key: &str| picked.fields.iter().find(|field| field.key == key).unwrap();
        assert!(field("pih_0179_1").fixed && !field("pih_0179_1").required);
        assert_eq!(field("pih_str14_scope").kind, Kind::Choice(vec!["Toàn bộ".into(), "Theo nhóm".into(), "Theo đối tượng".into()]));
        assert_eq!(field("pih_str14_scope").value, "Toàn bộ", "pi-core's default is kept");
        assert_eq!((field("pih_str14_due").kind.clone(), field("pih_str14_due").section), (Kind::Date, Some(Section::Main)));
        assert_eq!((field("pih_str14_axes").required, field("pih_str14_axes").section), (true, Some(Section::Input)));
        assert_eq!(field("pih_str14_stage").section, Some(Section::More));
        assert_eq!(picked.risk.as_deref(), Some("Rủi ro R3 · Q0 kiểm tra tự động · Q2 kiểm độc lập bắt buộc"));
        assert_eq!(picked.criteria, "Đúng trục");
        let catalog = [v4_template(), json!({"id":"TSK-1"})];
        let groups = grouped(catalog.iter());
        assert_eq!(groups.iter().map(|(group, list)| (*group, list.len())).collect::<Vec<_>>(), [("", 1), ("Kết cấu", 1)]);
    }

    #[test]
    fn a_v4_task_is_made_without_its_inputs_but_only_with_valid_dates_and_choices() {
        let mut picked = Picked::from_template(&v4_template()).unwrap();
        assert!(picked.complete(), "inputs may come later");
        assert!(!can_save(&picked.fields), "but an edit needs them");
        assert_eq!(
            picked.values(),
            json!({"pih_str14_scope":"Toàn bộ","pih_str14_due":"","pih_str14_axes":"","pih_str14_stage":""}),
            "every field but the fixed one, empty ones too"
        );
        let index = |key: &str| picked.fields.iter().position(|field| field.key == key).unwrap();
        let (due, scope, axes) = (index("pih_str14_due"), index("pih_str14_scope"), index("pih_str14_axes"));
        for (date, ok) in
            [("2026-12-31", true), ("2028-02-29", true), ("2027-02-29", false), ("2026-13-01", false), ("31/12/2026", false), ("2026-1-1", false)]
        {
            picked.fields[due].value = date.into();
            assert_eq!(picked.complete(), ok, "{date}");
        }
        picked.fields[due].value = String::new();
        picked.fields[scope].value = "Khác".into();
        assert!(!picked.complete(), "a choice outside the options");
        picked.fields[scope].value = String::new();
        assert!(picked.complete(), "a choice may be left empty");
        picked.fields[axes].value = "A-D, 1-5".into();
        assert!(can_save(&picked.fields));
    }

    #[test]
    fn search_ignores_case_and_vietnamese_marks() {
        let template = json!({"id":"STR-14","title":"Vẽ mặt bằng kết cấu đà"});
        for query in ["str-14", "ve mat bang", "KẾT CẤU", "ket cau da", " Mặt "] {
            assert!(matches(&template, query), "{query}");
        }
        assert!(!matches(&template, "kiến trúc"));
    }

    #[test]
    fn a_v3_card_needs_every_field_to_save_and_never_sends_the_drawing() {
        let card = json!({"fields":[{"key":"pih_0179_1","label":"DWG","value":"A.dwg"},{"key":"pih_0179_2","label":"Phạm vi","value":""}]});
        let mut fields = read_fields(&card);
        assert!(!can_save(&fields));
        fields[1].value = "Tầng 1".into();
        assert!(can_save(&fields));
        assert_eq!(values(&fields), json!({"pih_0179_2":"Tầng 1"}));
        assert_eq!(fields[1].shown_on_card(), Some(("Phạm vi", "Tầng 1")));
    }
}
