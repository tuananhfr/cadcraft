use super::*;
use crate::assistant::model::Upload;
use crate::assistant::panel::tests::{Fake, online};
use serde_json::json;

fn none() -> Files {
    Files::default()
}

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
    assert!(!picked.form3);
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
    assert!(picked.fields.iter().all(|field| !field.form3 && !field.attach), "form 2");
    let catalog = [v4_template(), json!({"id":"TSK-1"})];
    let groups = grouped(catalog.iter());
    assert_eq!(groups.iter().map(|(group, list)| (*group, list.len())).collect::<Vec<_>>(), [("", 1), ("Kết cấu", 1)]);
}

#[test]
fn a_v4_task_is_made_without_its_inputs_but_only_with_valid_dates_and_choices() {
    let mut picked = Picked::from_template(&v4_template()).unwrap();
    assert!(picked.complete(), "inputs may come later");
    assert!(!can_save(&picked.fields, &none()), "but an edit needs them");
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
    assert!(can_save(&picked.fields, &none()));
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
    assert!(!can_save(&fields, &none()));
    fields[1].value = "Tầng 1".into();
    assert!(can_save(&fields, &none()));
    assert_eq!(values(&fields), json!({"pih_0179_2":"Tầng 1"}));
    assert_eq!(fields[1].shown_on_card(), Some(("Phạm vi", "Tầng 1")));
    // A V3 field in a form 3 answer stays a V3 one.
    let v3 = read_fields(&json!({"form": 3, "fields": [{"key": "a", "label": "Độ dốc", "kind": "number"}]}));
    assert_eq!((v3[0].kind.clone(), v3[0].form3, v3[0].required), (Kind::Text, false, true));
}

/// A form 3 template as pi-core sends it with `tasks.form_v3`.
fn form3() -> Value {
    json!({"id": "STR-14", "title": "Vẽ mặt bằng kết cấu", "form": 3, "fields": [
        {"key": "pih_0179_1", "label": "Bản vẽ", "value": "Tầng 1.dwg", "fixed": true, "section": "main", "kind": "text"},
        {"key": "scope", "label": "Phạm vi", "value": "Toàn bộ", "section": "main", "kind": "choice",
         "options": ["Toàn bộ", "Theo nhóm", "Theo đối tượng"]},
        {"key": "which", "label": "Nhóm hoặc đối tượng", "value": "", "section": "main", "kind": "text",
         "showWhen": {"key": "scope", "values": ["Theo nhóm", "Theo đối tượng"]}},
        {"key": "due", "label": "Hạn hoàn thành", "value": "2026-12-31", "section": "main", "kind": "date"},
        {"key": "arch", "label": "Hồ sơ kiến trúc", "value": "", "required": true, "section": "input", "kind": "file",
         "hint": "Bản vẽ kiến trúc làm nền (DWG/PDF/IFC)."},
        {"key": "load", "label": "Tải trọng", "value": "", "required": true, "section": "input", "kind": "number", "unit": "kN/m²",
         "attach": true, "hint": "Ví dụ 2,5"},
        {"key": "grade", "label": "Cấp bê tông", "value": "", "required": true, "section": "input", "kind": "text",
         "suggest": ["B25", "B30"]},
        {"key": "parts", "label": "Cấu kiện", "value": "", "required": false, "section": "input", "kind": "multi",
         "options": ["Dầm", "Sàn", "Cột"]},
        {"key": "note", "label": "Ghi chú", "value": "", "section": "more", "kind": "longtext"},
        {"key": "odd", "label": "Lạ", "value": "x", "section": "more", "kind": "sketch"}
    ]})
}

fn field<'a>(fields: &'a mut [Field], key: &str) -> &'a mut Field {
    fields.iter_mut().find(|field| field.key == key).unwrap()
}

#[test]
fn a_form_3_template_is_read_with_its_kinds_hints_units_suggestions_and_show_when() {
    assert!(is_form3(&form3()) && !is_form3(&v4_template()));
    let picked = Picked::from_template(&form3()).unwrap();
    assert!(picked.form3);
    let mut fields = picked.fields;
    let kinds: Vec<Kind> = fields.iter().map(|field| field.kind.clone()).collect();
    let options = |list: &[&str]| list.iter().map(|option| (*option).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            Kind::Text,
            Kind::Choice(options(&["Toàn bộ", "Theo nhóm", "Theo đối tượng"])),
            Kind::Text,
            Kind::Date,
            Kind::File,
            Kind::Number,
            Kind::Text,
            Kind::Multi(options(&["Dầm", "Sàn", "Cột"])),
            Kind::LongText,
            Kind::Text
        ],
        "a kind the app does not know is text"
    );
    assert!(fields[0].fixed && !fields[0].attach, "the drawing stays pinned");
    assert!(fields.iter().all(|field| field.form3));
    assert_eq!(field(&mut fields, "which").show_when, Some(ShowWhen { key: "scope".into(), values: options(&["Theo nhóm", "Theo đối tượng"]) }));
    assert_eq!(field(&mut fields, "due").value, "31/12/2026", "a date is shown dd/mm/yyyy");
    let arch = field(&mut fields, "arch");
    assert!(arch.attach, "a file field takes files");
    assert_eq!(arch.hint, "Bản vẽ kiến trúc làm nền (DWG/PDF/IFC).");
    let load = field(&mut fields, "load");
    assert_eq!((load.unit.as_str(), load.attach, load.hint.as_str()), ("kN/m²", true, "Ví dụ 2,5"));
    let grade = field(&mut fields, "grade");
    assert_eq!(grade.suggest, ["B25", "B30"]);
    assert!(!grade.attach);
    // Form 2 reads none of form 3's keys.
    let mut two = form3();
    two["form"] = json!(2);
    let mut fields = read_fields(&two);
    assert_eq!(field(&mut fields, "arch").kind, Kind::Text);
    assert!(fields.iter().all(|field| !field.attach && field.unit.is_empty() && field.suggest.is_empty() && field.show_when.is_none()));
    assert_eq!(field(&mut fields, "due").value, "2026-12-31");
}

#[test]
fn show_when_hides_a_field_until_its_field_takes_one_of_its_values() {
    let mut fields = read_fields(&form3());
    let which = fields.iter().position(|field| field.key == "which").unwrap();
    assert!(!shown(&fields[which], &fields), "Phạm vi: Toàn bộ");
    field(&mut fields, "scope").value = "Theo nhóm".into();
    assert!(shown(&fields[which], &fields));
    field(&mut fields, "scope").value = String::new();
    assert!(!shown(&fields[which], &fields));
    assert!(shown(&fields[1], &fields), "no showWhen");
    let orphan = Field { show_when: Some(ShowWhen { key: "none".into(), values: vec!["x".into()] }), ..fields[which].clone() };
    assert!(shown(&orphan, &fields), "no such field: shown");
    // Hidden, its value still goes (empty when never typed).
    assert_eq!(values(&fields)["which"], "");
}

#[test]
fn multi_values_are_joined_in_the_options_order() {
    let options: Vec<String> = ["Dầm", "Sàn", "Cột"].map(str::to_owned).to_vec();
    assert_eq!(multi_parts(" Cột ;Dầm;; "), ["Cột", "Dầm"]);
    assert_eq!(multi_join(&options, &["Cột".into(), "Dầm".into(), "Móng".into()]), "Dầm; Cột", "the options' order; others out");
    let value = multi_toggle(&options, "", "Cột", true);
    let value = multi_toggle(&options, &value, "Dầm", true);
    assert_eq!(value, "Dầm; Cột");
    assert_eq!(multi_toggle(&options, &value, "Dầm", false), "Cột");
    let mut fields = read_fields(&form3());
    field(&mut fields, "parts").value = "Cột; Dầm".into();
    assert_eq!(values(&fields)["parts"], "Dầm; Cột");
    field(&mut fields, "parts").value = "Cột; Móng".into();
    assert!(!field(&mut fields, "parts").valid(), "not one of the options");
    assert!(!can_create(&fields, &none()));
}

#[test]
fn numbers_take_digits_dots_commas_and_spaces_and_go_as_typed() {
    for good in ["120", "1.200,5", "1,200.5", "12,5", "1 200", " 7 "] {
        assert!(is_number(good), "{good}");
    }
    for bad in ["", ",5", "-3", "1e3", "12 m", "abc", "１２"] {
        assert!(!is_number(bad), "{bad}");
    }
    let mut fields = read_fields(&form3());
    field(&mut fields, "load").value = "1.200,5".into();
    assert!(field(&mut fields, "load").valid());
    assert_eq!(values(&fields)["load"], "1.200,5", "pi-core reads it");
    field(&mut fields, "load").value = "2,5 kN".into();
    assert!(!field(&mut fields, "load").valid());
    assert!(!can_create(&fields, &none()), "a wrong number holds Tạo phiếu");
}

#[test]
fn dates_are_typed_dd_mm_yyyy_and_sent_yyyy_mm_dd() {
    assert_eq!(date_iso("31/12/2026").as_deref(), Some("2026-12-31"));
    assert_eq!(date_iso("1/2/2026").as_deref(), Some("2026-02-01"));
    assert_eq!(date_iso(" 2026-12-31 ").as_deref(), Some("2026-12-31"), "yyyy-mm-dd too");
    assert_eq!(date_iso("").as_deref(), Some(""));
    for bad in ["31/02/2026", "31/12/26", "12/2026", "2026/12/31", "31-12-2026", "x/y/2026"] {
        assert_eq!(date_iso(bad), None, "{bad}");
    }
    assert_eq!(date_shown("2026-01-05"), "05/01/2026");
    assert_eq!(date_shown("hôm nay"), "hôm nay");
    let mut fields = read_fields(&form3());
    assert_eq!(values(&fields)["due"], "2026-12-31");
    field(&mut fields, "due").value = "5/1/2027".into();
    assert_eq!(values(&fields)["due"], "2027-01-05");
    field(&mut fields, "due").value = "2027-01-06".into();
    assert_eq!(values(&fields)["due"], "2027-01-06");
    field(&mut fields, "due").value = "32/01/2027".into();
    assert!(!field(&mut fields, "due").valid() && !can_create(&fields, &none()));
}

#[test]
fn the_quick_dates_count_from_today() {
    let day = days_from_civil(2026, 12, 17);
    assert_eq!(civil_from_days(day), (2026, 12, 17));
    let quick = quick_dates(day);
    let shown: Vec<(&str, &str)> = quick.iter().map(|(label, day)| (*label, day.as_str())).collect();
    assert_eq!(
        shown,
        [("Hôm nay", "17/12/2026"), ("+3 ngày", "20/12/2026"), ("+1 tuần", "24/12/2026"), ("+2 tuần", "31/12/2026"), ("Cuối tháng", "31/12/2026")]
    );
    let quick = quick_dates(days_from_civil(2028, 2, 20));
    assert_eq!((quick[2].1.as_str(), quick[4].1.as_str()), ("27/02/2028", "29/02/2028"), "a leap February");
    let quick = quick_dates(days_from_civil(2026, 12, 30));
    assert_eq!(quick[1].1, "02/01/2027", "into the next year");
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert!(today() > days_from_civil(2026, 1, 1));
}

fn draft(key: u64) -> DraftFile {
    DraftFile { key, name: format!("tep-{key}.pdf"), size: 10, path: None, bytes: None }
}

fn upload(key: u64, field: Option<&str>, status: Option<UploadStatus>) -> FormUpload {
    FormUpload { file: draft(key), field: field.map(str::to_owned), status, sent: 0 }
}

fn kept(id: &str, field: Option<&str>) -> TaskFile {
    TaskFile { id: id.into(), name: format!("{id}.pdf"), size: 10, field: field.map(str::to_owned) }
}

#[test]
fn a_card_lists_its_files_by_field() {
    let card = json!({"form": 3, "files": [
        {"id": "f-1", "name": "KT.pdf", "size": 2048, "field": "arch"},
        {"id": "f-2", "name": "Ảnh.png", "size": 10, "field": null},
        {"id": "", "name": "không id"},
        {"id": "f-3"}
    ]});
    assert_eq!(
        task_files(&card),
        [
            TaskFile { id: "f-1".into(), name: "KT.pdf".into(), size: 2048, field: Some("arch".into()) },
            TaskFile { id: "f-2".into(), name: "Ảnh.png".into(), size: 10, field: None },
            TaskFile { id: "f-3".into(), name: "f-3".into(), size: 0, field: None },
        ]
    );
    assert!(task_files(&json!({})).is_empty());
}

#[test]
fn files_go_as_id_and_field_kept_ones_first_and_only_ready_uploads() {
    let files = Files {
        kept: vec![kept("f-1", Some("arch"))],
        uploads: vec![
            upload(1, Some("load"), Some(UploadStatus::Ready("f-2".into()))),
            upload(2, None, Some(UploadStatus::Ready("f-3".into()))),
            upload(3, None, Some(UploadStatus::Failed("hỏng".into()))),
            upload(4, None, Some(UploadStatus::Unsupported)),
        ],
        ..Files::default()
    };
    assert_eq!(files.sent(), [json!({"id": "f-1", "field": "arch"}), json!({"id": "f-2", "field": "load"}), json!({"id": "f-3", "field": null})]);
    assert_eq!((files.count(), files.room()), (3, 7), "a failed one takes no room");
    assert!(files.has("arch") && files.has("load") && !files.has("grade"));
    assert_eq!(files.hold(), None);
}

#[test]
fn create_and_save_wait_for_files_on_their_way_and_a_file_answers_a_required_field() {
    let mut fields = read_fields(&form3());
    for status in [None, Some(UploadStatus::Uploading), Some(UploadStatus::Processing)] {
        let files = Files { uploads: vec![upload(1, Some("arch"), status.clone())], ..Files::default() };
        assert_eq!(files.hold(), Some("Đang tải tệp…"), "{status:?}");
        assert!(!can_create(&fields, &files), "{status:?}");
        assert!(upload_line(&files.uploads[0]).is_some());
    }
    assert_eq!(upload_line(&upload(1, None, Some(UploadStatus::Processing))).map(|line| line.0).as_deref(), Some("Đang đọc…"));
    let mut files = Files { uploads: vec![upload(1, Some("arch"), Some(UploadStatus::Ready("f-1".into())))], ..Files::default() };
    assert!(upload_line(&files.uploads[0]).is_none());
    assert!(can_create(&fields, &files), "the inputs may wait");
    assert!(!can_save(&fields, &files), "Tải trọng, Cấp bê tông empty");
    field(&mut fields, "load").value = "2,5".into();
    field(&mut fields, "grade").value = "B25".into();
    assert!(can_save(&fields, &files), "Hồ sơ kiến trúc has a file");
    files.uploads[0].status = Some(UploadStatus::Failed("hỏng".into()));
    assert!(!can_save(&fields, &files), "a failed file answers nothing");
    field(&mut fields, "arch").value = "CDE: KT-01 rev B".into();
    assert!(can_save(&fields, &files), "or where to find it");
    // More than pi-core takes.
    let many = Files { kept: (0..11).map(|i| kept(&format!("f{i}"), None)).collect(), ..Files::default() };
    assert_eq!(many.hold(), Some("Tối đa 10 tệp mỗi phiếu."));
    assert!(!can_create(&fields, &many));
    let mut full = Files { kept: (0..10).map(|i| kept(&format!("f{i}"), None)).collect(), ..Files::default() };
    assert!(!full.take_room() && full.full, "no eleventh");
    full.kept.pop();
    assert!(full.take_room() && !full.full);
}

#[test]
fn the_open_form_takes_the_chat_files_but_a_failed_one_and_only_while_there_is_room() {
    let chat = [
        (1, Some(UploadStatus::Ready("f-1".into()))),
        (2, Some(UploadStatus::Uploading)),
        (3, Some(UploadStatus::Failed("hỏng".into()))),
        (4, None),
        (5, Some(UploadStatus::Processing)),
        (6, Some(UploadStatus::Unsupported)),
    ];
    assert_eq!(takeable(&chat, 10), [1, 2, 4, 5]);
    assert_eq!(takeable(&chat, 2), [1, 2]);
    assert!(takeable(&chat, 0).is_empty());
}

fn host_upload(fake: &Fake, key: u64, status: UploadStatus) {
    fake.upload_states.borrow_mut().insert(key, Upload { name: String::new(), mime: String::new(), size: 0, sent: 0, status });
}

#[test]
fn the_chat_files_move_into_the_form_and_back_when_it_closes_unsent() {
    let fake = online();
    host_upload(&fake, 1, UploadStatus::Ready("f-1".into()));
    host_upload(&fake, 2, UploadStatus::Failed("hỏng".into()));
    host_upload(&fake, 3, UploadStatus::Uploading);
    let mut drafts = vec![draft(1), draft(2), draft(3)];
    let mut files = Files::default();
    files.take_from_chat(&mut drafts, fake.as_ref());
    assert_eq!(drafts.iter().map(|draft| draft.key).collect::<Vec<_>>(), [2], "the failed one stays in the chat");
    assert_eq!(files.taken, 2);
    assert_eq!(files.hold(), Some("Đang tải tệp…"), "one still goes up");
    host_upload(&fake, 3, UploadStatus::Ready("f-3".into()));
    files.refresh(fake.as_ref());
    assert_eq!(files.sent(), [json!({"id": "f-1", "field": null}), json!({"id": "f-3", "field": null})], "the task's own files");
    // Closed unsent: back to the chat's box, nothing forgotten.
    files.give_back(&mut drafts, fake.as_ref());
    assert_eq!(drafts.iter().map(|draft| draft.key).collect::<Vec<_>>(), [2, 1, 3]);
    assert!(fake.forgotten.borrow().is_empty());
    assert_eq!((files.taken, files.uploads.len()), (0, 0));
    // Only while there is room.
    let mut full = Files { kept: (0..9).map(|i| kept(&format!("k{i}"), None)).collect(), ..Files::default() };
    let mut drafts = vec![draft(1), draft(3)];
    full.take_from_chat(&mut drafts, fake.as_ref());
    assert_eq!((full.uploads.len(), drafts.len()), (1, 1));
    // Made into the task: the host forgets them.
    full.forget(fake.as_ref());
    assert_eq!(*fake.forgotten.borrow(), [1]);
}
