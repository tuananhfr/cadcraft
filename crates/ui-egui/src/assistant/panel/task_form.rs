//! "Giao việc theo mẫu": the user picks one of the task templates pi-core offers for the chat in
//! view, fills its fields and makes the task; its card then shows under the chat (`task_card`).
//!
//! pi-core answers in one of three forms (the app asks for `"form": 3`):
//!
//! - V3 (no `section`): fields carry `key`, `label`, `value` and `fixed`; every field the user
//!   fills is needed before the task is made.
//! - form 2 (`tasks.catalog_v4`): also `section` (`main` shown at once, `input` and `more` folded),
//!   `kind` (`text`, `date` as `YYYY-MM-DD`, `choice` with its `options`) and `required` (needed
//!   before the task is confirmed, not to make it).
//! - form 3 (`"form": 3` on the template or card): kinds `file`, `text` (one line), `longtext`,
//!   `choice`, `multi` (sent in the options' order joined by `"; "`), `number` (sent as typed) and
//!   `date` (typed and shown `dd/mm/yyyy`, sent `YYYY-MM-DD`, with quick buttons), and `hint`,
//!   `attach`, `unit`, `suggest`, `showWhen`. "Hồ sơ đầu vào" is open; a `file` field (and an
//!   `attach` one) takes files, and "Tệp đính kèm cho cả phiếu" the task's own. They go up as the
//!   chat's attachments do (the host's uploads, [`Files`]) and go with `create` / `edit` as
//!   `files: [{id, field}]`; the files attached in the chat's box move into the open form, and
//!   back when it closes unsent.
use super::{AssistantHost, DraftFile, MAX_DRAFTS, RichText, UploadStatus, Value, attachments, json, size_text};
use crate::i18n::fold::fold;

/// The most characters a field (or the request) takes; pi-core refuses more.
pub(super) const MAX_CHARS: usize = 4000;
/// pi-core takes at most this many files with one task.
pub(super) const MAX_TASK_FILES: usize = 10;
/// TSK-0179's drawing open in the tab: pi-core fills it, the user never edits it (older cards do
/// not say `fixed`).
const DRAWING_KEY: &str = "pih_0179_1";
/// The `form` of a form 3 template or card.
const FORM3: u64 = 3;
/// Vietnam's time, the clock "Hôm nay" counts days by.
const UTC_OFFSET_MS: f64 = 7.0 * 3600.0 * 1000.0;
const DAY_MS: f64 = 86_400_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    /// Scope, group or object, due date: always shown.
    Main,
    /// The template's inputs: folded (form 2) or open (form 3), may come later, needed before the
    /// task is confirmed.
    Input,
    /// Stage, review purpose: folded.
    More,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// Form 3: one line; form 2 and V3: the two-line box as before.
    Text,
    /// Form 3: about three lines.
    LongText,
    /// Form 3: digits with `.`, `,` and spaces, the `unit` beside it; sent as typed.
    Number,
    /// `YYYY-MM-DD` (form 3: typed `dd/mm/yyyy`), or empty.
    Date,
    /// One of these, or empty.
    Choice(Vec<String>),
    /// Form 3: some of these.
    Multi(Vec<String>),
    /// Form 3: an input answered with files, and a line saying where the rest is.
    File,
}

/// Form 3: the field shows only while field `key`'s value is one of `values`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ShowWhen {
    key: String,
    values: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct Field {
    key: String,
    label: String,
    /// As typed; a form 3 date as shown (`dd/mm/yyyy`), sent as `YYYY-MM-DD` ([`Field::sent`]).
    value: String,
    /// Set by pi-core (the drawing's name): shown, not edited, not sent.
    fixed: bool,
    /// Needs a value before the task is confirmed (and before an edit is saved).
    required: bool,
    /// `None`: a V3 field, needed before the task is made.
    section: Option<Section>,
    kind: Kind,
    /// Of a form 3 template or card.
    form3: bool,
    /// Form 3: the box's placeholder; under a file, choice or multi box a small line.
    hint: String,
    /// Takes files (a form 3 `file` field always).
    attach: bool,
    /// A number's unit, beside its box.
    unit: String,
    /// Values a press puts in a text box.
    suggest: Vec<String>,
    show_when: Option<ShowWhen>,
}

/// The non-empty strings of `holder[key]`.
fn strings(holder: &Value, key: &str) -> Vec<String> {
    holder
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|item| !item.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

/// A template or card of form 3.
pub(super) fn is_form3(holder: &Value) -> bool {
    holder.get("form").and_then(Value::as_u64) == Some(FORM3)
}

impl Field {
    /// A field as pi-core sends it (`form3`: its template or card is of form 3); `None` for one
    /// without a key or of a malformed shape.
    fn read(field: &Value, form3: bool) -> Option<Self> {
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
        // A V3 field in a form 3 answer stays a V3 one.
        let form3 = form3 && section.is_some();
        let options = strings(field, "options");
        let kind = match (section, text("kind")) {
            (None, _) => Kind::Text,
            (Some(_), Some("date")) => Kind::Date,
            (Some(_), Some("choice")) if options.is_empty() => return None,
            (Some(_), Some("choice")) => Kind::Choice(options),
            (Some(_), Some("multi")) if form3 && !options.is_empty() => Kind::Multi(options),
            (Some(_), Some("number")) if form3 => Kind::Number,
            (Some(_), Some("longtext")) if form3 => Kind::LongText,
            (Some(_), Some("file")) if form3 => Kind::File,
            // `text`, and a kind this app does not know yet.
            (Some(_), _) => Kind::Text,
        };
        let required = !fixed && (section.is_none() || field.get("required").and_then(Value::as_bool).unwrap_or(false));
        let value = text("value").unwrap_or_default();
        let value = if form3 && kind == Kind::Date { date_shown(value) } else { value.to_owned() };
        let own = |name: &str| if form3 { text(name).unwrap_or_default().trim().to_owned() } else { String::new() };
        let show_when = field.get("showWhen").filter(|_| form3).and_then(|when| {
            let key = when.get("key")?.as_str()?.trim();
            (!key.is_empty()).then(|| ShowWhen { key: key.to_owned(), values: strings(when, "values") })
        });
        Some(Field {
            label: text("label").filter(|label| !label.trim().is_empty()).unwrap_or(&key).to_owned(),
            value,
            fixed,
            required,
            section,
            attach: !fixed && (kind == Kind::File || (form3 && field.get("attach").and_then(Value::as_bool).unwrap_or(false))),
            kind,
            form3,
            hint: own("hint"),
            unit: own("unit"),
            suggest: if form3 { strings(field, "suggest") } else { Vec::new() },
            show_when,
            key,
        })
    }

    fn filled(&self) -> bool {
        !self.value.trim().is_empty()
    }

    /// A value pi-core takes (empty is fine): a date, a choice, choices among the options, a number.
    fn valid(&self) -> bool {
        let value = self.value.trim();
        value.is_empty()
            || match &self.kind {
                Kind::Text | Kind::LongText | Kind::File => true,
                Kind::Date if self.form3 => date_iso(value).is_some(),
                Kind::Date => is_date(value),
                Kind::Choice(options) => options.iter().any(|option| option == value),
                Kind::Multi(options) => multi_parts(value).iter().all(|part| options.contains(part)),
                Kind::Number => is_number(value),
            }
    }

    /// The value as sent, trimmed: a form 3 date as `YYYY-MM-DD`, choices in the options' order, a
    /// number as typed.
    fn sent(&self) -> String {
        let value = self.value.trim();
        match &self.kind {
            Kind::Date if self.form3 => date_iso(value).unwrap_or_else(|| value.to_owned()),
            Kind::Multi(options) => multi_join(options, &multi_parts(value)),
            _ => value.to_owned(),
        }
    }

    /// The task can be made with this field as it is: V4 only checks the values; a V3 field needs one.
    fn ready_to_create(&self) -> bool {
        self.fixed || (self.valid() && (self.section.is_some() || self.filled()))
    }

    /// An edit can be saved with this field as it is (`has_files`: the field has a file of its own).
    fn ready_to_save(&self, has_files: bool) -> bool {
        self.fixed || (self.valid() && (!self.required || self.filled() || has_files))
    }

    /// The field's key: its files say it as their `field`.
    pub(super) fn key(&self) -> &str {
        &self.key
    }

    pub(super) fn label(&self) -> &str {
        &self.label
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

/// `YYYY-MM-DD` naming a day of the calendar.
fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return false;
    }
    let number = |range: std::ops::Range<usize>| text.get(range).filter(|part| part.bytes().all(|b| b.is_ascii_digit()))?.parse::<u32>().ok();
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else { return false };
    (1..=month_days(i64::from(year), month)).contains(&day)
}

/// The days of `month` (1–12) in `year`; 0 for no month.
fn month_days(year: i64, month: u32) -> u32 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    }
}

/// A date typed `dd/mm/yyyy` (day and month of one or two digits) or `yyyy-mm-dd`, as pi-core takes
/// it (`YYYY-MM-DD`); empty stays empty; `None` when it is no day.
fn date_iso(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || is_date(text) {
        return Some(text.to_owned());
    }
    let parts: Vec<&str> = text.split('/').map(str::trim).collect();
    let &[day, month, year] = parts.as_slice() else { return None };
    let digits = |part: &str, len: std::ops::RangeInclusive<usize>| {
        (len.contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())).then(|| part.parse::<u32>().ok()).flatten()
    };
    let (day, month, year) = (digits(day, 1..=2)?, digits(month, 1..=2)?, digits(year, 4..=4)?);
    let iso = format!("{year:04}-{month:02}-{day:02}");
    is_date(&iso).then_some(iso)
}

/// `YYYY-MM-DD` as shown and typed (`dd/mm/yyyy`); anything else as it is.
fn date_shown(text: &str) -> String {
    let text = text.trim();
    if !is_date(text) {
        return text.to_owned();
    }
    format!("{}/{}/{}", &text[8..10], &text[5..7], &text[0..4])
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The civil date of a day number.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    (if month <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, month, day)
}

/// The quick buttons of a date box and the day each puts in it (`dd/mm/yyyy`), from `today` (a day number).
fn quick_dates(today: i64) -> [(&'static str, String); 5] {
    let shown = |day: i64| {
        let (year, month, day) = civil_from_days(day);
        format!("{day:02}/{month:02}/{year:04}")
    };
    let (year, month, _) = civil_from_days(today);
    let month_end = days_from_civil(year, month, month_days(year, month));
    [
        (crate::tl!("Hôm nay"), shown(today)),
        (crate::tl!("+3 ngày"), shown(today + 3)),
        (crate::tl!("+1 tuần"), shown(today + 7)),
        (crate::tl!("+2 tuần"), shown(today + 14)),
        (crate::tl!("Cuối tháng"), shown(month_end)),
    ]
}

/// Today's day number on this computer's clock, counted in Vietnam's time (UTC+7).
fn today() -> i64 {
    ((crate::now_ms() + UTC_OFFSET_MS) / DAY_MS).floor() as i64
}

/// A number as pi-core reads it (`120`, `1.200,5`, `1,200.5`, `12,5`): a digit first, then digits,
/// `.`, `,` and spaces.
fn is_number(text: &str) -> bool {
    let text = text.trim();
    text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',') || c.is_whitespace())
}

/// The choices of a multi value (`"a; b"`).
fn multi_parts(value: &str) -> Vec<String> {
    value.split(';').map(str::trim).filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

/// `chosen` as sent: in the order of `options`, joined by `"; "` (others left out).
fn multi_join(options: &[String], chosen: &[String]) -> String {
    options.iter().filter(|option| chosen.contains(option)).map(String::as_str).collect::<Vec<_>>().join("; ")
}

/// `value` with `option` ticked (`on`) or not.
fn multi_toggle(options: &[String], value: &str, option: &str, on: bool) -> String {
    let mut chosen = multi_parts(value);
    chosen.retain(|part| part != option);
    if on {
        chosen.push(option.to_owned());
    }
    multi_join(options, &chosen)
}

/// The fields of a template or card (`fields`), the malformed ones left out.
pub(super) fn read_fields(owner: &Value) -> Vec<Field> {
    let form3 = is_form3(owner);
    owner.get("fields").and_then(Value::as_array).into_iter().flatten().filter_map(|field| Field::read(field, form3)).collect()
}

/// Field `field` shows now: no `showWhen`, field `key`'s value among its values, or no such field.
fn shown(field: &Field, fields: &[Field]) -> bool {
    let Some(when) = &field.show_when else { return true };
    fields.iter().find(|other| other.key == when.key).is_none_or(|other| when.values.iter().any(|value| value.trim() == other.value.trim()))
}

/// "Tạo phiếu" can be pressed: V4 needs valid values, V3 every field filled; no file still on its
/// way and at most [`MAX_TASK_FILES`] files.
fn can_create(fields: &[Field], files: &Files) -> bool {
    files.hold().is_none() && fields.iter().all(Field::ready_to_create)
}

/// "Lưu thay đổi" can be pressed: every required field has a value (form 3: or a file of its own),
/// the values are valid, and the files as for "Tạo phiếu".
pub(super) fn can_save(fields: &[Field], files: &Files) -> bool {
    files.hold().is_none() && fields.iter().all(|field| field.ready_to_save(files.has(&field.key)))
}

/// `values` of `create`/`edit`: every field the user may fill, trimmed (empty and hidden ones too).
pub(super) fn values(fields: &[Field]) -> Value {
    Value::Object(fields.iter().filter(|field| !field.fixed).map(|field| (field.key.clone(), Value::String(field.sent()))).collect())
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

/// A file a card has already (its `files`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TaskFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    /// The field's key; `None`: the task's own.
    pub field: Option<String>,
}

/// A card's files (`[{id, name, size, field}]`); one without an id is left out.
pub(super) fn task_files(card: &Value) -> Vec<TaskFile> {
    let rows = card.get("files").and_then(Value::as_array).into_iter().flatten();
    rows.filter_map(|row| {
        let get = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default().trim();
        let id = get("id");
        if id.is_empty() {
            return None;
        }
        let name = if get("name").is_empty() { id } else { get("name") };
        let field = Some(get("field")).filter(|key| !key.is_empty()).map(str::to_owned);
        Some(TaskFile { id: id.to_owned(), name: name.to_owned(), size: row.get("size").and_then(Value::as_u64).unwrap_or(0), field })
    })
    .collect()
}

/// A file picked for the form or a card being edited (or taken from the chat's box): the host's upload `file.key`.
pub(super) struct FormUpload {
    file: DraftFile,
    /// The field's key; `None`: the task's own.
    field: Option<String>,
    /// As the host last said; `None` before it said.
    status: Option<UploadStatus>,
    /// Bytes pi-core has while it goes up.
    sent: u64,
}

impl FormUpload {
    fn failed(&self) -> bool {
        matches!(self.status, Some(UploadStatus::Failed(_) | UploadStatus::Unsupported))
    }

    /// Still going up, or pi-core still reads it.
    fn on_its_way(&self) -> bool {
        matches!(self.status, None | Some(UploadStatus::Uploading | UploadStatus::Processing))
    }
}

/// Where the files a "Chọn tệp…" or "Đính kèm" picks go: a field of the form (`None`: the task's
/// own), or of the card `task` being edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PickFor {
    Form(Option<String>),
    Card { task: String, field: Option<String> },
}

/// The files of the form or of a card being edited: the card's own (`kept`, edit only) and the uploads.
#[derive(Default)]
pub(super) struct Files {
    kept: Vec<TaskFile>,
    uploads: Vec<FormUpload>,
    /// How many came from the chat's box.
    taken: usize,
    /// A file was refused: the task has [`MAX_TASK_FILES`].
    full: bool,
}

impl Files {
    /// A card's files, for its edit.
    pub(super) fn kept(kept: Vec<TaskFile>) -> Self {
        Files { kept, ..Files::default() }
    }

    /// Uploads that may still go (not failed).
    fn live(&self) -> impl Iterator<Item = &FormUpload> {
        self.uploads.iter().filter(|upload| !upload.failed())
    }

    fn count(&self) -> usize {
        self.kept.len() + self.live().count()
    }

    /// Room for more before [`MAX_TASK_FILES`].
    fn room(&self) -> usize {
        MAX_TASK_FILES.saturating_sub(self.count())
    }

    /// Field `key` has a file.
    pub(super) fn has(&self, key: &str) -> bool {
        self.kept.iter().any(|file| file.field.as_deref() == Some(key)) || self.live().any(|upload| upload.field.as_deref() == Some(key))
    }

    /// Why "Tạo phiếu" / "Lưu thay đổi" waits: a file still going up or being read, or too many files.
    pub(super) fn hold(&self) -> Option<&'static str> {
        if self.uploads.iter().any(FormUpload::on_its_way) {
            Some(crate::tl!("Đang tải tệp…"))
        } else if self.count() > MAX_TASK_FILES {
            Some(crate::tl!("Tối đa 10 tệp mỗi phiếu."))
        } else {
            None
        }
    }

    /// `files` as `create` / `edit` send them: the kept ones, then the ready uploads (a failed one stays behind).
    pub(super) fn sent(&self) -> Vec<Value> {
        let kept = self.kept.iter().map(|file| json!({"id": file.id, "field": file.field}));
        let ready = self.uploads.iter().filter_map(|upload| match &upload.status {
            Some(UploadStatus::Ready(id)) => Some(json!({"id": id, "field": upload.field})),
            _ => None,
        });
        kept.chain(ready).collect()
    }

    /// Whether one more file may join; says why not ([`Files::full`]).
    pub(super) fn take_room(&mut self) -> bool {
        self.full = self.room() == 0;
        !self.full
    }

    /// Upload `file` (just started) joins field `field` (`None`: the task's own).
    pub(super) fn add(&mut self, file: DraftFile, field: Option<String>) {
        self.uploads.push(FormUpload { file, field, status: None, sent: 0 });
    }

    /// Each upload as the host has it now.
    pub(super) fn refresh(&mut self, host: &dyn AssistantHost) {
        for upload in &mut self.uploads {
            if let Some(state) = host.upload_state(upload.file.key) {
                upload.sent = state.sent;
                if state.size > 0 {
                    upload.file.size = state.size;
                }
                upload.status = Some(state.status);
            }
        }
        if self.room() > 0 {
            self.full = false;
        }
    }

    /// The uploads are done with (made into the task, or dropped): the host forgets them.
    pub(super) fn forget(&mut self, host: &dyn AssistantHost) {
        for upload in self.uploads.drain(..) {
            host.forget_upload(upload.file.key);
        }
    }

    /// "Lấy tệp ở ô chat": the files attached in the chat's box (ready or still going up, not a
    /// failed one) move here, as the task's own, while there is room; the rest stay in the chat.
    pub(super) fn take_from_chat(&mut self, drafts: &mut Vec<DraftFile>, host: &dyn AssistantHost) {
        if drafts.is_empty() {
            return;
        }
        let states: Vec<(u64, Option<UploadStatus>)> =
            drafts.iter().map(|draft| (draft.key, host.upload_state(draft.key).map(|upload| upload.status))).collect();
        let keys = takeable(&states, self.room());
        if keys.is_empty() {
            return;
        }
        let mut stay = Vec::with_capacity(drafts.len());
        for draft in drafts.drain(..) {
            if keys.contains(&draft.key) {
                let status = states.iter().find(|(key, _)| *key == draft.key).and_then(|(_, status)| status.clone());
                self.uploads.push(FormUpload { file: draft, field: None, status, sent: 0 });
            } else {
                stay.push(draft);
            }
        }
        *drafts = stay;
        self.taken += keys.len();
    }

    /// The form closed unsent: its uploads go back to the chat's box (a failed one, or one past its
    /// room, is dropped).
    pub(super) fn give_back(&mut self, drafts: &mut Vec<DraftFile>, host: &dyn AssistantHost) {
        for upload in self.uploads.drain(..) {
            if upload.failed() || drafts.len() >= MAX_DRAFTS {
                host.forget_upload(upload.file.key);
            } else {
                drafts.push(upload.file);
            }
        }
        self.taken = 0;
    }
}

/// The chat's uploads (`key`, the host's state) the open form takes: every one but a failed one, in
/// order, at most `room`.
fn takeable(chat: &[(u64, Option<UploadStatus>)], room: usize) -> Vec<u64> {
    chat.iter()
        .filter(|(_, status)| !matches!(status, Some(UploadStatus::Failed(_) | UploadStatus::Unsupported)))
        .map(|(key, _)| *key)
        .take(room)
        .collect()
}

/// The line under a form's file chip, and whether it says a failure; `None` once the file is read.
fn upload_line(upload: &FormUpload) -> Option<(String, bool)> {
    match &upload.status {
        None | Some(UploadStatus::Uploading) => Some((attachments::uploading_text(upload.sent, upload.file.size), false)),
        Some(UploadStatus::Processing) => Some((crate::tl!("Đang đọc…").to_owned(), false)),
        Some(UploadStatus::Ready(_)) => None,
        Some(UploadStatus::Failed(reason)) => Some((crate::tf!("Lỗi: {reason}", reason = reason), true)),
        Some(UploadStatus::Unsupported) => Some((crate::tl!("Máy chủ pi-core chưa hỗ trợ đính kèm từ UbotCAD.").to_owned(), true)),
    }
}

/// The fields in the form's order, and in form 3 their files: the main ones (and fixed ones) at
/// once; the template's inputs under "Dữ liệu đầu vào (n)" folded (`open_input`: set it once when
/// shown, then left to the user) or, in form 3, "Hồ sơ đầu vào (đã có a/n)" open; then, in form 3,
/// "Tệp đính kèm cho cả phiếu"; the rest folded under "Thêm chi tiết". A folded group with a wrong
/// value opens. Returns the field whose "Chọn tệp…" or "Đính kèm" was pressed (`Some(None)`: the
/// task's own files).
pub(super) fn show_fields(
    ui: &mut egui::Ui,
    fields: &mut [Field],
    files: &mut Files,
    host: &dyn AssistantHost,
    open_input: &mut Option<bool>,
    form3: bool,
) -> Option<Option<String>> {
    let mut pick = None;
    let visible: Vec<bool> = fields.iter().map(|field| shown(field, fields)).collect();
    let main = |field: &Field| field.fixed || matches!(field.section, None | Some(Section::Main));
    for (field, _) in fields.iter_mut().zip(&visible).filter(|(field, visible)| **visible && main(field)) {
        if field_row(ui, field, files, host) {
            pick = Some(Some(field.key.clone()));
        }
    }
    let folded = |field: &Field, section: Section| !field.fixed && field.section == Some(section);
    let inputs = fields.iter().filter(|field| folded(field, Section::Input)).count();
    if inputs > 0 {
        let wrong = fields.iter().any(|field| folded(field, Section::Input) && !field.valid());
        let (title, salt, open) = if form3 {
            let done = fields.iter().filter(|field| folded(field, Section::Input) && (field.filled() || files.has(&field.key))).count();
            let title = format!("{} ({})", crate::tl!("Hồ sơ đầu vào"), crate::tf!("đã có {a}/{n}", a = done, n = inputs));
            (title, "task-file-inputs", wrong.then_some(true))
        } else {
            let open = if wrong { Some(true) } else { open_input.take() };
            (format!("{} ({inputs})", crate::tl!("Dữ liệu đầu vào")), "task-inputs", open)
        };
        egui::CollapsingHeader::new(title).id_salt(salt).default_open(form3).open(open).show(ui, |ui| {
            let dim = crate::theme::Tokens::get().text_dim;
            ui.add(egui::Label::new(RichText::new(crate::tl!("Có thể bổ sung sau; cần đủ trước khi xác nhận.")).small().color(dim)).wrap());
            for (field, _) in fields.iter_mut().zip(&visible).filter(|(field, visible)| **visible && folded(field, Section::Input)) {
                if field_row(ui, field, files, host) {
                    pick = Some(Some(field.key.clone()));
                }
            }
        });
    }
    if form3 && task_files_box(ui, files, host) {
        pick = Some(None);
    }
    if fields.iter().any(|field| folded(field, Section::More)) {
        let wrong = fields.iter().any(|field| folded(field, Section::More) && !field.valid());
        egui::CollapsingHeader::new(crate::tl!("Thêm chi tiết")).id_salt("task-more").default_open(false).open(wrong.then_some(true)).show(
            ui,
            |ui| {
                for (field, _) in fields.iter_mut().zip(&visible).filter(|(field, visible)| **visible && folded(field, Section::More)) {
                    if field_row(ui, field, files, host) {
                        pick = Some(Some(field.key.clone()));
                    }
                }
            },
        );
    }
    pick
}

/// "Tệp đính kèm cho cả phiếu": the task's own files, what came from the chat, and "Chọn tệp…";
/// true when pressed.
fn task_files_box(ui: &mut egui::Ui, files: &mut Files, host: &dyn AssistantHost) -> bool {
    let t = crate::theme::Tokens::get();
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(crate::tl!("Tệp đính kèm cho cả phiếu")).strong()).wrap());
    if files.taken > 0 {
        let taken = crate::tf!("Đã lấy {n} tệp đang đính kèm ở ô chat.", n = files.taken);
        ui.add(egui::Label::new(RichText::new(taken).small().color(t.accent)).wrap());
    }
    ui.push_id("task-own-files", |ui| chips(ui, files, None, host));
    let room = files.room() > 0;
    let pressed = ui.add_enabled(room, egui::Button::new(crate::tl!("Chọn tệp…"))).clicked();
    full_note(ui, files);
    pressed
}

/// "Tối đa 10 tệp mỗi phiếu." once the task has no room left or a file was refused.
fn full_note(ui: &mut egui::Ui, files: &Files) {
    if files.room() == 0 || files.full {
        let warn = crate::theme::Tokens::get().warn;
        ui.add(egui::Label::new(RichText::new(crate::tl!("Tối đa 10 tệp mỗi phiếu.")).small().color(warn)).wrap());
    }
}

/// The chips of field `field`'s files (`None`: the task's own), the card's ones then the uploads; ×
/// drops one (the host forgets an upload).
fn chips(ui: &mut egui::Ui, files: &mut Files, field: Option<&str>, host: &dyn AssistantHost) {
    let mut unkept = None;
    for (i, file) in files.kept.iter().enumerate().filter(|(_, file)| file.field.as_deref() == field) {
        ui.push_id(("kept", i), |ui| {
            if chip(ui, &file.name, file.size, None) {
                unkept = Some(i);
            }
        });
    }
    if let Some(i) = unkept {
        files.kept.remove(i);
    }
    let mut dropped = None;
    for upload in files.uploads.iter().filter(|upload| upload.field.as_deref() == field) {
        ui.push_id(("upload", upload.file.key), |ui| {
            if chip(ui, &upload.file.name, upload.file.size, upload_line(upload)) {
                dropped = Some(upload.file.key);
            }
        });
    }
    if let Some(key) = dropped {
        host.forget_upload(key);
        files.uploads.retain(|upload| upload.file.key != key);
    }
}

/// One file chip: ×, the name and size (cut short, never wider than the panel), and how its upload
/// goes; true when × was clicked.
fn chip(ui: &mut egui::Ui, name: &str, size: u64, status: Option<(String, bool)>) -> bool {
    let t = crate::theme::Tokens::get();
    egui::Frame::NONE
        .fill(t.control)
        .corner_radius(9.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = 4.0;
            let clicked = ui
                .horizontal(|ui| {
                    let clicked = ui.small_button("×").on_hover_text(crate::tl!("Bỏ tệp")).clicked();
                    let label = format!("{name} · {}", size_text(size));
                    ui.add(egui::Label::new(RichText::new(label).small().color(t.text)).truncate()).on_hover_text(name);
                    clicked
                })
                .inner;
            if let Some((line, failed)) = status {
                ui.add(egui::Label::new(RichText::new(line).small().color(if failed { t.warn } else { t.text_dim })).wrap());
            }
            clicked
        })
        .inner
}

/// The card's files as its view lists them: those of field `field` (`None`: the task's own), "name · size" a line.
pub(super) fn file_lines(ui: &mut egui::Ui, files: &[TaskFile], field: Option<&str>) {
    let dim = crate::theme::Tokens::get().text_dim;
    for file in files.iter().filter(|file| file.field.as_deref() == field) {
        let line = format!("{} · {}", file.name, size_text(file.size));
        ui.add(egui::Label::new(RichText::new(line).small().color(dim)).truncate()).on_hover_text(&file.name);
    }
}

/// A small dim line under a box (its hint), when there is one.
fn note(ui: &mut egui::Ui, words: &str) {
    if !words.is_empty() {
        ui.add(egui::Label::new(RichText::new(words).small().color(crate::theme::Tokens::get().text_dim)).wrap());
    }
}

/// A wrong value: the box's outline and what it takes, in the warning colour.
fn wrong(ui: &mut egui::Ui, rect: egui::Rect, why: &str) {
    let warn = crate::theme::Tokens::get().warn;
    ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(1.0, warn), egui::StrokeKind::Outside);
    ui.add(egui::Label::new(RichText::new(why).small().color(warn)).wrap());
}

/// One field: its label, then its value (fixed), or a box for its kind; true when its "Chọn tệp…"
/// or "Đính kèm" was pressed.
fn field_row(ui: &mut egui::Ui, field: &mut Field, files: &mut Files, host: &dyn AssistantHost) -> bool {
    ui.push_id(field.key.clone(), |ui| {
        if field.form3 && !field.fixed {
            return typed_row(ui, field, files, host);
        }
        plain_row(ui, field);
        false
    })
    .inner
}

/// A V3, form 2 or fixed field: its label, then its value (fixed), a text box, a date box or a list of choices.
fn plain_row(ui: &mut egui::Ui, field: &mut Field) {
    let label = ui.label(field.label.as_str());
    if field.fixed {
        ui.add(egui::Label::new(RichText::new(field.value.as_str()).strong()).wrap());
        return;
    }
    let valid = field.valid();
    let Field { kind, value, .. } = field;
    let (response, hint) = match &*kind {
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
        _ => {
            let edit = egui::TextEdit::multiline(&mut *value).desired_rows(2).desired_width(f32::INFINITY).char_limit(MAX_CHARS);
            (ui.add(edit).labelled_by(label.id), "")
        }
    };
    if !valid {
        wrong(ui, response.rect, hint);
    }
}

/// A form 3 field: its label (✓ once it has a value or a file), then the box its kind takes, its
/// files and hint; true when its "Chọn tệp…" or "Đính kèm" was pressed.
fn typed_row(ui: &mut egui::Ui, field: &mut Field, files: &mut Files, host: &dyn AssistantHost) -> bool {
    let t = crate::theme::Tokens::get();
    let done = field.filled() || files.has(&field.key);
    let label = ui
        .horizontal_wrapped(|ui| {
            let label = ui.add(egui::Label::new(field.label.as_str()).wrap());
            if done {
                ui.label(RichText::new("✓").small().color(t.accent));
            }
            label
        })
        .inner;
    let width = ui.available_width();
    let room = files.room() > 0;
    let valid = field.valid();
    let mut pick = false;
    let Field { kind, value, hint, unit, suggest, key, .. } = field;
    match &*kind {
        Kind::File => {
            chips(ui, files, Some(key.as_str()), host);
            pick = ui.add_enabled(room, egui::Button::new(crate::tl!("Chọn tệp…"))).clicked();
            let edit = egui::TextEdit::singleline(&mut *value)
                .hint_text(crate::tl!("Hoặc ghi chỗ lấy hồ sơ (CDE, tên bản vẽ…)"))
                .desired_width(width)
                .char_limit(MAX_CHARS);
            ui.add(edit).labelled_by(label.id);
            note(ui, hint.as_str());
        }
        Kind::Text | Kind::LongText => {
            let edit =
                if *kind == Kind::Text { egui::TextEdit::singleline(&mut *value) } else { egui::TextEdit::multiline(&mut *value).desired_rows(3) };
            ui.add(edit.hint_text(hint.as_str()).desired_width(width).char_limit(MAX_CHARS)).labelled_by(label.id);
            if !suggest.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(crate::tl!("Gợi ý:")).small().color(t.text_dim));
                    for option in suggest.iter() {
                        if ui.add(egui::Button::new(option.as_str()).small().wrap()).clicked() {
                            value.clone_from(option);
                        }
                    }
                });
            }
        }
        Kind::Number => {
            let response = ui
                .horizontal(|ui| {
                    let unit_width = if unit.is_empty() { 0.0 } else { 56.0 };
                    let edit =
                        egui::TextEdit::singleline(&mut *value).hint_text(hint.as_str()).desired_width((width - unit_width).max(40.0)).char_limit(64);
                    let response = ui.add(edit).labelled_by(label.id);
                    if !unit.is_empty() {
                        ui.add(egui::Label::new(unit.as_str()).truncate());
                    }
                    response
                })
                .inner;
            if !valid {
                wrong(ui, response.rect, crate::tl!("Số không hợp lệ"));
            }
        }
        Kind::Date => {
            let placeholder = if hint.is_empty() { crate::tl!("Ngày dạng dd/mm/yyyy") } else { hint.as_str() };
            let edit = egui::TextEdit::singleline(&mut *value).hint_text(placeholder).desired_width(width.min(160.0)).char_limit(10);
            let response = ui.add(edit).labelled_by(label.id);
            ui.horizontal_wrapped(|ui| {
                for (words, day) in quick_dates(today()) {
                    if ui.small_button(words).on_hover_text(&day).clicked() {
                        *value = day;
                    }
                }
            });
            if !valid {
                wrong(ui, response.rect, crate::tl!("Ngày dạng dd/mm/yyyy"));
            }
        }
        Kind::Choice(options) => {
            let choose = crate::tl!("Chọn…");
            let shown = if value.trim().is_empty() { choose.to_owned() } else { value.clone() };
            let combo = egui::ComboBox::from_id_salt("choice").selected_text(shown).width(width).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut *value, String::new(), choose);
                for option in options.iter() {
                    ui.selectable_value(&mut *value, option.clone(), option.as_str());
                }
            });
            combo.response.labelled_by(label.id);
            note(ui, hint.as_str());
        }
        Kind::Multi(options) => {
            ui.horizontal_wrapped(|ui| {
                let chosen = multi_parts(value);
                for option in options.iter() {
                    let mut on = chosen.contains(option);
                    if ui.checkbox(&mut on, option.as_str()).changed() {
                        *value = multi_toggle(options, value, option, on);
                    }
                }
            });
            note(ui, hint.as_str());
        }
    }
    if field.attach && field.kind != Kind::File {
        chips(ui, files, Some(&field.key), host);
        pick = ui.add_enabled(room, egui::Button::new(crate::tl!("Đính kèm")).small()).on_hover_text(crate::tl!("Chọn tệp…")).clicked();
    }
    ui.add_space(4.0);
    pick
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
    /// "Dữ liệu đầu vào" starts folded on every form 2 template picked.
    open_input: Option<bool>,
    /// Form 3: fields with kinds, and files.
    form3: bool,
    files: Files,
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
            form3: is_form3(template),
            files: Files::default(),
            id,
        })
    }

    fn complete(&self) -> bool {
        can_create(&self.fields, &self.files)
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
    /// Whether the form shows in place of chat `chat`.
    pub(super) fn is_open(&self, chat: Option<&str>) -> bool {
        self.open && self.chat.as_deref() == chat
    }

    /// Another chat came into view: the form closes. Its files go back to the chat's box, unless the
    /// task made in a new chat opened that chat (they are the task's then).
    pub(super) fn follow_chat(&mut self, chat: Option<&str>, drafts: &mut Vec<DraftFile>, host: &dyn AssistantHost) {
        if !self.open || self.chat.as_deref() == chat {
            return;
        }
        if self.sent
            && let Some(picked) = &mut self.picked
        {
            picked.files.forget(host);
        }
        self.close(drafts, host);
    }

    pub(super) fn open(&mut self, host: &dyn AssistantHost, chat: Option<&str>) {
        *self = TaskForm { open: true, chat: chat.map(str::to_owned), ..TaskForm::default() };
        host.load_task_catalog();
    }

    /// Closes the form; the files it still holds go back to the chat's box.
    pub(super) fn close(&mut self, drafts: &mut Vec<DraftFile>, host: &dyn AssistantHost) {
        if let Some(picked) = &mut self.picked {
            picked.files.give_back(drafts, host);
        }
        *self = TaskForm::default();
    }

    /// The files of the open form 3 form, where the chat's attachments and the files picked for it go.
    pub(super) fn form3_files(&mut self) -> Option<&mut Files> {
        if !self.open {
            return None;
        }
        self.picked.as_mut().filter(|picked| picked.form3).map(|picked| &mut picked.files)
    }

    /// Draws the form; returns the field whose "Chọn tệp…" or "Đính kèm" was pressed (`Some(None)`:
    /// the task's own files). "Quay lại" and "Hủy" give the form's files back to the chat's box (`drafts`).
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        host: &dyn AssistantHost,
        writable: bool,
        drafts: &mut Vec<DraftFile>,
    ) -> Option<Option<String>> {
        let (catalog, loading, error) = host.task_catalog();
        if self.sent && !loading {
            self.sent = false;
            if error.is_none() {
                // The task has the files now.
                if let Some(picked) = &mut self.picked {
                    picked.files.forget(host);
                }
                self.close(drafts, host);
                return None;
            }
            self.failed = true;
        }
        let t = crate::theme::Tokens::get();
        let mut back = false;
        ui.horizontal(|ui| {
            back = ui.button(crate::tl!("Quay lại")).clicked();
            ui.strong(crate::tl!("Giao việc theo mẫu"));
        });
        if back {
            self.close(drafts, host);
            return None;
        }
        ui.add_space(4.0);
        let Some(picked) = &mut self.picked else {
            self.list(ui, host, catalog, loading, error);
            return None;
        };
        picked.files.refresh(host);
        let mut pick = None;
        let cancel = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(picked.heading.as_str()).strong()).wrap());
            if !picked.output.is_empty() {
                ui.add(egui::Label::new(RichText::new(crate::tf!("Đầu ra: {output}", output = picked.output)).small()).wrap());
            }
            if let Some(risk) = &picked.risk {
                ui.add(egui::Label::new(RichText::new(risk.as_str()).small().color(t.text_dim)).wrap());
            }
            ui.add_space(4.0);
            let label = ui.label(crate::tl!("Mô tả yêu cầu"));
            ui.add(egui::TextEdit::multiline(&mut picked.request).desired_rows(2).desired_width(f32::INFINITY).char_limit(MAX_CHARS))
                .labelled_by(label.id);
            pick = show_fields(ui, &mut picked.fields, &mut picked.files, host, &mut picked.open_input, picked.form3);
            if !picked.criteria.is_empty() {
                let criteria = format!("{}: {}", crate::tl!("Tiêu chí nghiệm thu"), picked.criteria);
                ui.add(egui::Label::new(RichText::new(criteria).small().color(t.text_dim)).wrap());
            }
            if self.failed
                && let Some(error) = &error
            {
                ui.add(egui::Label::new(RichText::new(error.as_str()).color(t.warn)).wrap());
            }
            if let Some(why) = picked.files.hold() {
                ui.add(egui::Label::new(RichText::new(why).small().color(t.warn)).wrap());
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
                if picked.form3 {
                    host.create_task_with_files(&picked.id, picked.request.trim(), picked.values(), picked.files.sent());
                } else {
                    host.create_task(&picked.id, picked.request.trim(), picked.values());
                }
            } else if cancel {
                self.failed = false;
                self.sent = false;
            }
            cancel
        });
        if cancel.inner {
            if let Some(picked) = &mut self.picked {
                picked.files.give_back(drafts, host);
            }
            self.picked = None;
            return None;
        }
        pick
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
mod tests;
