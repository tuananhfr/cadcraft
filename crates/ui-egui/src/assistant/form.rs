//! A form the assistant asked the user to fill (`form_request`): per field its control, why the
//! assistant needs it and the "Chưa biết" / "Không áp dụng" choices, then "Gửi". The answers are
//! built as pi-core's web builds them (`apps/web/src/chat/form-values.ts`), so pi-core checks both alike.

use std::collections::HashMap;

use egui::{Margin, RichText, Stroke};
use serde_json::{Map, Number, Value, json};

use super::AssistantHost;
use super::model::{FieldKind, FormCard, FormField, FormState, UploadStatus};
use super::panel::size_text;

/// pi-core counts level heights against this field.
pub(super) const LEVEL_COUNT: &str = "bim.level_count";
/// A typo such as 1000 must not draw a thousand boxes; pi-core still checks the length.
const MAX_LEVELS: usize = 100;
/// More options than this take a combo box.
const MAX_RADIOS: usize = 4;
const LEVEL_WIDTH: f32 = 64.0;

/// How the user answers a field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Answer {
    #[default]
    Confirmed,
    /// "Chưa biết".
    Unknown,
    /// "Không áp dụng".
    NotApplicable,
}

/// What the user has entered for one field; it stays text until sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FieldDraft {
    pub answer: Answer,
    pub text: String,
    pub levels: Vec<String>,
    /// The X and Y spacings, comma separated.
    pub grid: (String, String),
    /// The host's upload keys.
    pub files: Vec<u64>,
}

fn known(card: &FormCard, id: &str) -> Option<Value> {
    card.known.iter().find(|(field, _)| field == id).and_then(|(_, value)| serde_json::from_str(value).ok())
}

fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn prefill(field: &FormField, value: Option<Value>) -> FieldDraft {
    let mut draft = FieldDraft::default();
    match (field.kind, value) {
        (_, None | Some(Value::Null)) => {}
        (FieldKind::Levels, Some(Value::Array(levels))) => draft.levels = levels.iter().map(as_text).collect(),
        (FieldKind::Grid, Some(Value::Object(grid))) => {
            let axis = |name: &str| {
                grid.get(name).and_then(Value::as_array).map_or_else(String::new, |values| values.iter().map(as_text).collect::<Vec<_>>().join(", "))
            };
            draft.grid = (axis("x"), axis("y"));
        }
        (_, Some(Value::Array(_) | Value::Object(_))) => {}
        (_, Some(value)) => draft.text = as_text(&value),
    }
    draft
}

/// One draft per field, prefilled from what pi-core already knows.
pub(super) fn initial_drafts(card: &FormCard) -> HashMap<String, FieldDraft> {
    card.fields.iter().map(|field| (field.id.clone(), prefill(field, known(card, &field.id)))).collect()
}

/// JavaScript's `Number(text)`, finite only: an empty text is 0.
fn js_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(0.0);
    }
    trimmed.parse::<f64>().ok().filter(|number| number.is_finite())
}

fn positive_integer(value: &Value) -> Option<usize> {
    let number = match value {
        Value::String(text) => js_number(text)?,
        other => other.as_f64()?,
    };
    (number.fract() == 0.0 && number > 0.0).then_some(number as usize)
}

/// How many level boxes `levels` shows: the count the form asks, or the one pi-core knows.
pub(super) fn level_count(card: &FormCard, drafts: &HashMap<String, FieldDraft>, levels: &FieldDraft) -> usize {
    let count = match drafts.get(LEVEL_COUNT) {
        Some(asked) if asked.answer == Answer::Confirmed => positive_integer(&Value::String(asked.text.trim().to_owned())),
        Some(_) => None,
        None => known(card, LEVEL_COUNT).as_ref().and_then(positive_integer),
    };
    count.unwrap_or(levels.levels.len().max(1)).min(MAX_LEVELS)
}

/// Unparsable text is sent as typed, so pi-core answers with its own field error.
fn to_number(text: &str) -> Value {
    let parsed = if text.trim().is_empty() { None } else { js_number(text) };
    match parsed {
        // 200 stays an integer in the JSON, as the web sends it.
        Some(number) if number.fract() == 0.0 && number.abs() < 9.0e15 => Value::from(number as i64),
        Some(number) => Number::from_f64(number).map_or_else(|| Value::String(text.to_owned()), Value::Number),
        None => Value::String(text.to_owned()),
    }
}

fn split_numbers(text: &str) -> Vec<Value> {
    text.split(',').map(str::trim).filter(|part| !part.is_empty()).map(to_number).collect()
}

fn draft_value(field: &FormField, draft: &FieldDraft, count: usize, file_id: &impl Fn(u64) -> Option<String>) -> Option<Value> {
    let blank = |text: &str| text.trim().is_empty();
    match field.kind {
        FieldKind::Levels => {
            let levels: Vec<&str> = (0..count).map(|index| draft.levels.get(index).map_or("", String::as_str)).collect();
            (!levels.iter().all(|level| blank(level))).then(|| Value::Array(levels.into_iter().map(to_number).collect()))
        }
        FieldKind::Grid => {
            let (x, y) = (split_numbers(&draft.grid.0), split_numbers(&draft.grid.1));
            (!x.is_empty() || !y.is_empty()).then(|| json!({"x": x, "y": y}))
        }
        FieldKind::Number => (!blank(&draft.text)).then(|| to_number(&draft.text)),
        FieldKind::Boolean => (!draft.text.is_empty()).then(|| Value::Bool(draft.text == "true")),
        FieldKind::File => {
            let ids: Vec<Value> = draft.files.iter().filter_map(|key| file_id(*key)).map(Value::String).collect();
            (!ids.is_empty()).then_some(Value::Array(ids))
        }
        FieldKind::Text | FieldKind::Enum => (!blank(&draft.text)).then(|| Value::String(draft.text.clone())),
    }
}

/// The answers as `forms.submit` takes them: per field `{status}` or `{status, value}`;
/// `file_id` gives a ready upload's pi-core id.
pub(super) fn submit_values(card: &FormCard, drafts: &HashMap<String, FieldDraft>, file_id: impl Fn(u64) -> Option<String>) -> Value {
    let empty = FieldDraft::default();
    let mut values = Map::new();
    for field in &card.fields {
        let draft = drafts.get(&field.id).unwrap_or(&empty);
        let answer = match draft.answer {
            Answer::Unknown => json!({"status": "UNKNOWN"}),
            Answer::NotApplicable => json!({"status": "NOT_APPLICABLE"}),
            Answer::Confirmed => match draft_value(field, draft, level_count(card, drafts, draft), &file_id) {
                Some(value) => json!({"status": "USER_CONFIRMED", "value": value}),
                None => json!({"status": "USER_CONFIRMED"}),
            },
        };
        values.insert(field.id.clone(), answer);
    }
    Value::Object(values)
}

/// The answers read back from the user turn the form posted, as the web's `answersFromText`.
fn answers_from_text(title: &str, text: &str) -> Vec<(String, String)> {
    let heading = format!("Đã điền {title}:");
    text.strip_prefix(&heading)
        .unwrap_or(text)
        .split('\n')
        .filter_map(|line| {
            let rest = line.strip_prefix("- ")?;
            // The label has at least one character, as in the web's `/^- (.+?): (.*)$/`.
            let at = rest.char_indices().skip(1).map(|(index, _)| index).find(|&index| rest[index..].starts_with(": "))?;
            Some((rest[..at].to_owned(), rest[at + 2..].to_owned()))
        })
        .collect()
}

fn pick_id(card: &FormCard) -> egui::Id {
    egui::Id::new(("assistant-form-pick", &card.instance_id))
}

/// The file field whose "Chọn tệp…" was pressed: the panel opens the picker, which a card cannot reach.
pub(super) fn take_pick(ui: &egui::Ui, card: &FormCard) -> Option<String> {
    ui.ctx().data_mut(|data| data.remove_temp::<String>(pick_id(card)))
}

/// Draws `card`; returns the answers when the user presses "Gửi".
pub(super) fn show(
    ui: &mut egui::Ui,
    card: &FormCard,
    drafts: &mut HashMap<String, FieldDraft>,
    state: &FormState,
    host: &dyn AssistantHost,
) -> Option<Value> {
    let t = crate::theme::Tokens::get();
    let mut submit = None;
    egui::Frame::NONE.stroke(Stroke::new(1.0, t.border)).corner_radius(6.0).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&card.title).strong()).wrap());
        ui.add_space(4.0);
        match (card.submitted.as_deref(), state) {
            (Some(text), _) if !text.is_empty() => {
                for (label, value) in answers_from_text(&card.title, text) {
                    ui.add(egui::Label::new(format!("{label}: {value}")).wrap());
                }
                ui.label(RichText::new(crate::tl!("Đã gửi")).color(t.accent));
            }
            // Answered on the web or cancelled: pi-core said why.
            (Some(_), FormState::Failed(message)) => {
                ui.add(egui::Label::new(RichText::new(message).color(t.text_dim)).wrap());
            }
            (Some(_), _) => {}
            (None, FormState::Submitted) => {
                ui.label(RichText::new(crate::tl!("Đã gửi")).color(t.accent));
            }
            (None, _) => submit = fields(ui, card, drafts, state, host),
        }
    });
    submit
}

fn fields(
    ui: &mut egui::Ui,
    card: &FormCard,
    drafts: &mut HashMap<String, FieldDraft>,
    state: &FormState,
    host: &dyn AssistantHost,
) -> Option<Value> {
    let t = crate::theme::Tokens::get();
    let sending = *state == FormState::Sending;
    let errors: &[(String, String)] = match state {
        FormState::Invalid(errors) => errors,
        _ => &[],
    };
    let mut uploading = false;
    for field in &card.fields {
        let count = drafts.get(&field.id).map_or(1, |draft| level_count(card, drafts, draft));
        let draft = drafts.entry(field.id.clone()).or_default();
        ui.push_id(&field.id, |ui| {
            let label = match &field.unit {
                Some(unit) => format!("{} ({unit})", field.label),
                None => field.label.clone(),
            };
            ui.add(egui::Label::new(RichText::new(label).strong()).wrap());
            ui.add_enabled_ui(!sending && draft.answer == Answer::Confirmed, |ui| control(ui, card, field, draft, count, host));
            if field.kind == FieldKind::File {
                uploading |= draft.files.iter().any(|key| {
                    matches!(host.upload_state(*key).map(|upload| upload.status), None | Some(UploadStatus::Uploading | UploadStatus::Processing))
                });
            }
            ui.add(egui::Label::new(RichText::new(crate::tf!("Vì sao cần: {why}", why = field.why)).small().color(t.text_dim)).wrap());
            ui.add_enabled_ui(!sending, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if field.allow_unknown {
                        choice(ui, draft, Answer::Unknown, crate::tl!("Chưa biết"));
                    }
                    if field.allow_not_applicable {
                        choice(ui, draft, Answer::NotApplicable, crate::tl!("Không áp dụng"));
                    }
                });
            });
            if let Some((_, message)) = errors.iter().find(|(id, _)| id == &field.id) {
                ui.add(egui::Label::new(RichText::new(message).color(t.warn)).wrap());
            }
        });
        ui.add_space(6.0);
    }
    let mut submit = None;
    ui.horizontal(|ui| {
        let button = ui.add_enabled(!sending && !uploading, egui::Button::new(crate::tl!("Gửi")));
        let button = if uploading { button.on_disabled_hover_text(crate::tl!("Chờ tệp tải lên xong")) } else { button };
        if button.clicked() {
            submit = Some(submit_values(card, drafts, |key| match host.upload_state(key)?.status {
                UploadStatus::Ready(id) => Some(id),
                _ => None,
            }));
        }
        if sending {
            ui.add(egui::Spinner::new().size(12.0));
        }
    });
    if let FormState::Failed(message) = state {
        ui.add(egui::Label::new(RichText::new(message).color(t.warn)).wrap());
    }
    // An error pi-core tied to no field of the card.
    for (_, message) in errors.iter().filter(|(id, _)| !card.fields.iter().any(|field| &field.id == id)) {
        ui.add(egui::Label::new(RichText::new(message).color(t.warn)).wrap());
    }
    submit
}

/// A "Chưa biết" / "Không áp dụng" box; checking it again goes back to answering.
fn choice(ui: &mut egui::Ui, draft: &mut FieldDraft, answer: Answer, label: &str) {
    let mut on = draft.answer == answer;
    if ui.checkbox(&mut on, label).changed() {
        draft.answer = if on { answer } else { Answer::Confirmed };
    }
}

fn control(ui: &mut egui::Ui, card: &FormCard, field: &FormField, draft: &mut FieldDraft, count: usize, host: &dyn AssistantHost) {
    match field.kind {
        FieldKind::Text | FieldKind::Number => {
            ui.add(egui::TextEdit::singleline(&mut draft.text).desired_width(f32::INFINITY));
        }
        FieldKind::Enum if field.options.len() <= MAX_RADIOS => {
            ui.horizontal_wrapped(|ui| {
                for (value, label) in &field.options {
                    ui.radio_value(&mut draft.text, value.clone(), label);
                }
            });
        }
        FieldKind::Enum => {
            let choose = crate::tl!("Chọn…");
            let shown = field.options.iter().find(|(value, _)| value == &draft.text).map_or(choose, |(_, label)| label.as_str());
            egui::ComboBox::from_id_salt("options").selected_text(shown).width(ui.available_width().min(240.0)).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut draft.text, String::new(), choose);
                for (value, label) in &field.options {
                    ui.selectable_value(&mut draft.text, value.clone(), label);
                }
            });
        }
        FieldKind::Boolean => {
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut draft.text, "true".to_owned(), crate::tl!("Có"));
                ui.radio_value(&mut draft.text, "false".to_owned(), crate::tl!("Không"));
            });
        }
        FieldKind::Levels => {
            ui.horizontal_wrapped(|ui| {
                for index in 0..count {
                    ui.horizontal(|ui| {
                        ui.label(crate::tf!("Tầng {n}", n = index + 1));
                        // Edited through a copy: boxes past the typed ones are not stored, as on the web.
                        let mut level = draft.levels.get(index).cloned().unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut level).id_salt(("level", index)).desired_width(LEVEL_WIDTH)).changed() {
                            if draft.levels.len() <= index {
                                draft.levels.resize(index + 1, String::new());
                            }
                            draft.levels[index] = level;
                        }
                    });
                }
            });
        }
        FieldKind::Grid => {
            for (axis, text) in [(crate::tl!("Trục X"), &mut draft.grid.0), (crate::tl!("Trục Y"), &mut draft.grid.1)] {
                ui.horizontal(|ui| {
                    ui.label(axis);
                    ui.add(egui::TextEdit::singleline(text).hint_text(crate::tl!("VD: 6000, 6000, 4500")).desired_width(f32::INFINITY));
                });
            }
        }
        FieldKind::File => files(ui, card, field, draft, host),
    }
}

/// The field's files as chips, like the input's, and "Chọn tệp…".
fn files(ui: &mut egui::Ui, card: &FormCard, field: &FormField, draft: &mut FieldDraft, host: &dyn AssistantHost) {
    let t = crate::theme::Tokens::get();
    let mut removed = None;
    ui.horizontal_wrapped(|ui| {
        for key in &draft.files {
            let upload = host.upload_state(*key);
            egui::Frame::NONE.fill(t.control).corner_radius(9.0).inner_margin(Margin::symmetric(6, 2)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.horizontal(|ui| {
                    if let Some(upload) = &upload {
                        ui.label(RichText::new(format!("{} · {}", upload.name, size_text(upload.size))).small().color(t.text));
                    }
                    let progress = match upload.map(|upload| upload.status) {
                        None | Some(UploadStatus::Uploading) => Some((crate::tl!("Đang tải lên…").to_owned(), t.text_dim)),
                        Some(UploadStatus::Processing) => Some((crate::tl!("Đang xử lý…").to_owned(), t.text_dim)),
                        Some(UploadStatus::Failed(reason)) => Some((crate::tf!("Lỗi: {reason}", reason = reason), t.warn)),
                        Some(UploadStatus::Unsupported) => Some((crate::tl!("Máy chủ pi-core chưa hỗ trợ đính kèm từ UbotCAD.").to_owned(), t.warn)),
                        Some(UploadStatus::Ready(_)) => None,
                    };
                    if let Some((text, color)) = progress {
                        ui.label(RichText::new(text).small().color(color));
                    }
                    if ui.small_button("×").on_hover_text(crate::tl!("Bỏ tệp này")).clicked() {
                        removed = Some(*key);
                    }
                });
            });
        }
    });
    if let Some(key) = removed {
        host.forget_upload(key);
        draft.files.retain(|file| *file != key);
    }
    if ui.button(crate::tl!("Chọn tệp…")).clicked() {
        let field_id = field.id.clone();
        ui.ctx().data_mut(|data| data.insert_temp(pick_id(card), field_id));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;
    use crate::assistant::model::{FieldKind, FormCard, FormField};

    fn field(id: &str, kind: FieldKind) -> FormField {
        FormField {
            id: id.into(),
            label: id.into(),
            kind,
            unit: None,
            options: Vec::new(),
            why: String::new(),
            allow_unknown: true,
            allow_not_applicable: true,
        }
    }

    fn card(fields: Vec<FormField>, known: &[(&str, &str)]) -> FormCard {
        FormCard {
            instance_id: "i1".into(),
            form_id: "F".into(),
            title: "T".into(),
            fields,
            known: known.iter().map(|(id, value)| ((*id).to_owned(), (*value).to_owned())).collect(),
            submitted: None,
        }
    }

    fn text(text: &str) -> FieldDraft {
        FieldDraft { text: text.into(), ..FieldDraft::default() }
    }

    #[test]
    fn submit_values_mirror_the_web() {
        let card = card(
            vec![
                field("scale", FieldKind::Enum),
                field("t", FieldKind::Number),
                field("x", FieldKind::Text),
                field("lv", FieldKind::Levels),
                field("g", FieldKind::Grid),
                field("b", FieldKind::Boolean),
                field("f", FieldKind::File),
            ],
            &[("bim.level_count", "2")],
        );
        let drafts = HashMap::from([
            ("scale".to_owned(), text("1:100")),
            ("t".to_owned(), text("200")),
            ("x".to_owned(), text("")),
            ("lv".to_owned(), FieldDraft { levels: vec!["3600".into(), "3300".into()], ..FieldDraft::default() }),
            ("g".to_owned(), FieldDraft { grid: ("6000, 6000".into(), "4500".into()), ..FieldDraft::default() }),
            ("b".to_owned(), text("true")),
            // Upload 8 is not ready, so only upload 7's id is sent.
            ("f".to_owned(), FieldDraft { files: vec![7, 8], ..FieldDraft::default() }),
        ]);
        let values = submit_values(&card, &drafts, |key| (key == 7).then(|| "f1".to_owned()));
        assert_eq!(
            values,
            json!({"scale":{"status":"USER_CONFIRMED","value":"1:100"},"t":{"status":"USER_CONFIRMED","value":200},"x":{"status":"USER_CONFIRMED"},"lv":{"status":"USER_CONFIRMED","value":[3600,3300]},"g":{"status":"USER_CONFIRMED","value":{"x":[6000,6000],"y":[4500]}},"b":{"status":"USER_CONFIRMED","value":true},"f":{"status":"USER_CONFIRMED","value":["f1"]}})
        );
    }

    #[test]
    fn unknown_and_not_applicable_send_no_value() {
        let card = card(vec![field("a", FieldKind::Text), field("b", FieldKind::Number)], &[]);
        let drafts = HashMap::from([
            ("a".to_owned(), FieldDraft { answer: Answer::Unknown, ..text("typed") }),
            ("b".to_owned(), FieldDraft { answer: Answer::NotApplicable, ..text("200") }),
        ]);
        assert_eq!(submit_values(&card, &drafts, |_| None), json!({"a":{"status":"UNKNOWN"},"b":{"status":"NOT_APPLICABLE"}}));
    }

    #[test]
    fn unparsable_numbers_are_sent_as_typed() {
        let card = card(vec![field("t", FieldKind::Number)], &[]);
        let drafts = HashMap::from([("t".to_owned(), text("abc"))]);
        assert_eq!(submit_values(&card, &drafts, |_| None), json!({"t":{"status":"USER_CONFIRMED","value":"abc"}}));
    }

    #[test]
    fn prefill_from_known() {
        let card = card(
            vec![
                field("geometry.wall_thickness", FieldKind::Number),
                field("g", FieldKind::Grid),
                field("scale", FieldKind::Enum),
                field("lv", FieldKind::Levels),
                field("x", FieldKind::Text),
            ],
            &[("geometry.wall_thickness", "200"), ("g", r#"{"x":[6000],"y":[4500]}"#), ("scale", r#""1:100""#), ("lv", "[3600,3300]")],
        );
        let drafts = initial_drafts(&card);
        assert_eq!(drafts["geometry.wall_thickness"].text, "200");
        assert_eq!(drafts["g"].grid, ("6000".to_owned(), "4500".to_owned()));
        assert_eq!(drafts["scale"].text, "1:100", "a string is not quoted");
        assert_eq!(drafts["lv"].levels, ["3600", "3300"]);
        assert_eq!(drafts["x"].text, "");
        assert_eq!(drafts["x"].answer, Answer::Confirmed);
    }

    #[test]
    fn the_level_count_is_capped_at_100() {
        let levels = field("lv", FieldKind::Levels);
        let asked = card(vec![field(LEVEL_COUNT, FieldKind::Number), levels.clone()], &[]);
        let drafts = HashMap::from([(LEVEL_COUNT.to_owned(), text("1000")), ("lv".to_owned(), FieldDraft::default())]);
        assert_eq!(level_count(&asked, &drafts, &drafts["lv"]), 100);
        let unanswered = HashMap::from([(LEVEL_COUNT.to_owned(), text("")), ("lv".to_owned(), FieldDraft::default())]);
        assert_eq!(level_count(&asked, &unanswered, &unanswered["lv"]), 1, "no count yet: one box");
        let known = card(vec![levels], &[(LEVEL_COUNT, "3")]);
        let drafts = HashMap::from([("lv".to_owned(), FieldDraft::default())]);
        assert_eq!(level_count(&known, &drafts, &drafts["lv"]), 3, "a known count without the field");
    }
}
